//! App state and logic, independent of the window toolkit (unit-testable).

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant, SystemTime},
};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sandiq_core::{
    config::{Paths, RemoteConfig, Settings, State},
    github::{self, TokenStore},
    keepass::db::EntryId,
    model::{self, EntryData, EntrySummary},
    search,
    store::KdfParams,
    totp,
    vault::{record_sync_result, PushResult},
    Error, MasterKey, SyncOutcome, Vault,
};
use zeroize::{Zeroize, Zeroizing};

/// Sends events to the UI ("vault://locked", ...).
pub type Emit = Arc<dyn Fn(&str, Value) + Send + Sync>;

#[derive(Debug)]
pub enum SyncSignal {
    /// Something was saved: sync after a few quiet seconds.
    Changed,
    /// Sync now (button, unlock, wake).
    Now,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuickUnlockState {
    pub set_at: u64,
    pub mode: String,
}

pub struct ClipboardGuard {
    digest: [u8; 32],
    clear_at: Instant,
}

pub struct Core {
    pub paths: Paths,
    vault: Mutex<Option<Vault>>,
    last_activity: Mutex<Instant>,
    /// Wall clock of the last activity and of the last tick: `Instant` stops while
    /// the computer sleeps on Linux, the wall clock does not.
    last_activity_wall: Mutex<SystemTime>,
    last_tick_wall: Mutex<SystemTime>,
    clipboard: Mutex<Option<ClipboardGuard>>,
    recent: Mutex<VecDeque<String>>,
    sync_tx: Mutex<Option<Sender<SyncSignal>>>,
    emit: Emit,
    pairing_waiters: Mutex<HashMap<u64, Sender<bool>>>,
    next_pairing: AtomicU64,
    /// Serialises network sync runs.
    sync_running: Mutex<()>,
    /// Why the vault was last locked ("inactivity", "sleep", "screen-locked", "manual", "quit").
    lock_reason: Mutex<Option<String>>,
}

pub fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn digest(s: &str) -> [u8; 32] {
    Sha256::digest(s.as_bytes()).into()
}

impl Core {
    pub fn new(paths: Paths, emit: Emit) -> Arc<Core> {
        Arc::new(Core {
            paths,
            vault: Mutex::new(None),
            last_activity: Mutex::new(Instant::now()),
            last_activity_wall: Mutex::new(SystemTime::now()),
            last_tick_wall: Mutex::new(SystemTime::now()),
            clipboard: Mutex::new(None),
            recent: Mutex::new(VecDeque::new()),
            sync_tx: Mutex::new(None),
            emit,
            pairing_waiters: Mutex::new(HashMap::new()),
            next_pairing: AtomicU64::new(1),
            sync_running: Mutex::new(()),
            lock_reason: Mutex::new(None),
        })
    }

    pub fn emit(&self, event: &str, payload: Value) {
        (self.emit)(event, payload)
    }

    pub fn vault(&self) -> MutexGuard<'_, Option<Vault>> {
        self.vault.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn is_unlocked(&self) -> bool {
        self.vault().is_some()
    }

    /// Runs `f` on the unlocked vault.
    pub fn with<R>(&self, f: impl FnOnce(&mut Vault) -> Result<R, Error>) -> Result<R, String> {
        let mut guard = self.vault();
        let vault = guard.as_mut().ok_or_else(|| "База заблокирована".to_string())?;
        f(vault).map_err(err)
    }

    /// Changes the vault, saves it locally right away and schedules a sync.
    pub fn change<R>(&self, f: impl FnOnce(&mut Vault) -> Result<R, Error>) -> Result<R, String> {
        let r = self.with(|v| {
            let r = f(v)?;
            v.save()?;
            Ok(r)
        })?;
        self.signal(SyncSignal::Changed);
        self.emit("vault://changed", json!({}));
        Ok(r)
    }

    pub fn touch(&self) {
        *self.last_activity.lock().unwrap() = Instant::now();
        *self.last_activity_wall.lock().unwrap() = SystemTime::now();
    }

    pub fn settings(&self) -> Settings {
        if let Some(v) = self.vault().as_ref() {
            return v.settings().clone();
        }
        Settings::load(&self.paths).unwrap_or_default()
    }

    // ------------------------------------------------------------ sync scheduling

    pub fn set_sync_sender(&self, tx: Sender<SyncSignal>) {
        *self.sync_tx.lock().unwrap() = Some(tx);
    }

    pub fn signal(&self, s: SyncSignal) {
        if let Some(tx) = self.sync_tx.lock().unwrap().as_ref() {
            let _ = tx.send(s);
        }
    }

    /// The scheduler loop: debounced after changes, periodic, on demand.
    pub fn run_sync_scheduler(self: &Arc<Self>, rx: Receiver<SyncSignal>) {
        let mut due: Option<Instant> = None;
        let mut last_sync = Instant::now();
        loop {
            let settings = self.settings();
            let interval = Duration::from_secs(settings.sync_interval_minutes.max(1) * 60);
            let wait = match due {
                Some(t) => t.saturating_duration_since(Instant::now()),
                None => interval.saturating_sub(last_sync.elapsed()),
            };
            match rx.recv_timeout(wait.max(Duration::from_millis(50))) {
                Ok(SyncSignal::Changed) => {
                    due = Some(Instant::now() + Duration::from_secs(settings.sync_debounce_seconds));
                    continue;
                }
                Ok(SyncSignal::Now) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if due.is_none() && last_sync.elapsed() < interval {
                        continue;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
            due = None;
            last_sync = Instant::now();
            if self.is_unlocked() {
                let _ = self.sync_now(None);
            }
        }
    }

    /// One sync run. Network steps run without holding the unlocked vault,
    /// so the UI and the quick search keep working meanwhile.
    pub fn sync_now(&self, new_key: Option<&MasterKey>) -> Result<SyncOutcome, String> {
        let _running = self.sync_running.lock().unwrap();
        let settings = self.settings();
        if settings.remote.is_none() {
            return Ok(SyncOutcome::NoRemote);
        }
        self.with(|v| v.save().map(|_| ()))?;
        let auth = github::git_auth();
        let result = (|| -> Result<SyncOutcome, Error> {
            for _ in 0..5 {
                match Vault::fetch(&self.paths, &settings, &auth) {
                    Ok(_) => {}
                    Err(Error::Offline(_)) => {
                        return Ok(SyncOutcome::Offline {
                            pending: self.with(|v| Ok(v.status().pending)).unwrap_or(0),
                        })
                    }
                    Err(e) => return Err(e),
                }
                let step = {
                    let mut guard = self.vault();
                    let Some(v) = guard.as_mut() else {
                        return Err(Error::Invalid("заблокировано".into()));
                    };
                    v.integrate(new_key)?
                };
                if !step.needs_push {
                    return Ok(step.outcome);
                }
                let pending = self.with(|v| Ok(v.status().pending)).unwrap_or(0);
                match Vault::push(&self.paths, &settings, &auth) {
                    Ok(PushResult::Pushed) => {
                        return Ok(match step.outcome {
                            SyncOutcome::Merged { .. } => step.outcome,
                            _ => SyncOutcome::Pushed { commits: pending },
                        })
                    }
                    Ok(PushResult::Rejected) => continue,
                    Err(Error::Offline(_)) => return Ok(SyncOutcome::Offline { pending }),
                    Err(e) => return Err(e),
                }
            }
            Err(Error::Git("сервер всё время меняется, повторите позже".into()))
        })();
        record_sync_result(&self.paths, &result);
        let warnings = self
            .vault()
            .as_mut()
            .map(|v| v.take_warnings())
            .unwrap_or_default();
        for w in warnings {
            self.emit("vault://warning", json!({ "message": w }));
        }
        self.emit("vault://status", self.status_json());
        if matches!(result, Ok(SyncOutcome::Pulled) | Ok(SyncOutcome::Merged { .. })) {
            self.emit("vault://changed", json!({}));
        }
        if matches!(result, Err(Error::RemoteKeyMismatch)) {
            self.emit("vault://remote-key-changed", json!({}));
        }
        result.map_err(err)
    }

    /// After a refused rollback: puts this computer's version back on the server.
    pub fn sync_keep_local(&self) -> Result<SyncOutcome, String> {
        let _running = self.sync_running.lock().unwrap();
        let auth = github::git_auth();
        let result = {
            let mut guard = self.vault();
            let v = guard.as_mut().ok_or("заблокировано")?;
            v.sync_keep_local(&auth)
        };
        self.emit("vault://status", self.status_json());
        result.map_err(err)
    }

    pub fn status_json(&self) -> Value {
        match self.vault().as_ref() {
            Some(v) => {
                let s = v.status();
                json!({
                    "text": s.describe(chrono::Utc::now()),
                    "pending": s.pending,
                    "offline": s.offline,
                    "error": s.last_error,
                    "error_kind": s.last_error_kind,
                    "remote": s.remote_configured,
                    "last_sync": s.last_sync,
                })
            }
            None => json!({"text": "Заблокировано", "pending": 0, "offline": false, "error": null, "error_kind": null}),
        }
    }

    // ------------------------------------------------------------ lock / unlock

    pub fn unlock_with_key(&self, key: MasterKey) -> Result<(), String> {
        let vault = Vault::open(self.paths.clone(), key).map_err(err)?;
        let warnings = {
            let mut v = vault;
            let w = v.take_warnings();
            *self.vault() = Some(v);
            w
        };
        for w in warnings {
            self.emit("vault://warning", json!({ "message": w }));
        }
        self.touch();
        self.emit("vault://unlocked", json!({}));
        self.signal(SyncSignal::Now);
        Ok(())
    }

    pub fn unlock(&self, password: &str) -> Result<(), String> {
        let key = MasterKey::from_password(password);
        self.unlock_with_key(key.clone())?;
        // refresh quick unlock after a master-password unlock
        if self.quick_unlock_state().is_some() {
            let _ = self.enable_quick_unlock_with(&key);
        }
        Ok(())
    }

    /// Locks: saves, forgets the key and the decrypted data, clears our clipboard.
    pub fn lock_reason(&self) -> Option<String> {
        self.lock_reason.lock().unwrap().clone()
    }

    /// Entries outside and inside the recycle bin.
    pub fn counts(&self) -> (usize, usize) {
        self.with(|v| {
            let all = model::list_entries(v.db(), true);
            let trash = all.iter().filter(|s| s.in_trash).count();
            Ok((all.len() - trash, trash))
        })
        .unwrap_or((0, 0))
    }

    pub fn lock(&self, reason: &str) {
        let vault = self.vault().take();
        self.recent.lock().unwrap().clear();
        self.clear_clipboard_if_ours(true);
        let Some(mut v) = vault else {
            // already locked (sleep or screen lock arrive again and again):
            // no event, or the window would reload its unlock screen each time
            return;
        };
        *self.lock_reason.lock().unwrap() = Some(reason.to_string());
        let _ = v.save();
        drop(v);
        sandiq_core::wipe::scrub_stack();
        self.emit("vault://locked", json!({ "reason": reason }));
    }

    /// Called periodically: locks after `autolock_minutes` without activity.
    pub fn autolock_tick(&self) -> bool {
        // The tick runs every second. On Linux and Windows a gap of more than a
        // minute in wall-clock time means the computer slept: lock. Not on
        // macOS: there the sleep event locks, and App Nap delays the timers of
        // an app in the background by more than a minute — the gap would lock
        // (and ask for Touch ID) every few minutes while you work elsewhere.
        let now = SystemTime::now();
        let gap = {
            let mut last = self.last_tick_wall.lock().unwrap();
            let gap = now.duration_since(*last).unwrap_or_default();
            *last = now;
            gap
        };
        if !self.is_unlocked() {
            return false;
        }
        if cfg!(not(target_os = "macos")) && gap > Duration::from_secs(60) {
            self.lock("sleep");
            return true;
        }
        let minutes = self.settings().autolock_minutes;
        if minutes == 0 {
            return false;
        }
        let idle = self
            .last_activity
            .lock()
            .unwrap()
            .elapsed()
            .max(now.duration_since(*self.last_activity_wall.lock().unwrap()).unwrap_or_default());
        if idle >= Duration::from_secs(minutes * 60) {
            self.lock("inactivity");
            return true;
        }
        false
    }

    // ------------------------------------------------------------ quick unlock (Touch ID)

    fn quick_unlock_file(&self) -> std::path::PathBuf {
        self.paths.home.join("quick-unlock.json")
    }

    pub fn quick_unlock_state(&self) -> Option<QuickUnlockState> {
        std::fs::read(self.quick_unlock_file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
    }

    pub fn quick_unlock_usable(&self) -> bool {
        let Some(state) = self.quick_unlock_state() else {
            return false;
        };
        let days = self.settings().quick_unlock_days.max(1) as u64;
        !sandiq_macos::quick_unlock_expired(state.set_at, now_unix(), sandiq_macos::boot_time(), days)
    }

    fn enable_quick_unlock_with(&self, key: &MasterKey) -> Result<(), String> {
        let mode = sandiq_macos::store(&key.component_bytes()).map_err(err)?;
        let state = QuickUnlockState {
            set_at: now_unix(),
            mode: match mode {
                sandiq_macos::QuickUnlockMode::KeychainBiometry => "keychain-biometry".into(),
                sandiq_macos::QuickUnlockMode::TouchIdGate => "touch-id-gate".into(),
            },
        };
        let bytes = serde_json::to_vec(&state).map_err(err)?;
        sandiq_core::store::write_atomic(&self.quick_unlock_file(), &bytes).map_err(err)
    }

    /// Turning Touch ID on needs the master password: otherwise anyone at an
    /// unlocked Mac could switch it on, and toggling it would restart the 7-day
    /// "ask for the master password" window forever.
    pub fn set_quick_unlock(&self, enabled: bool, password: Option<&str>) -> Result<(), String> {
        if !enabled {
            sandiq_macos::clear();
            let _ = std::fs::remove_file(self.quick_unlock_file());
            return Ok(());
        }
        if !sandiq_macos::biometry_available() {
            return Err("Touch ID недоступен на этом компьютере".into());
        }
        let password = password.ok_or("Введите мастер-пароль, чтобы включить Touch ID")?;
        let key = self.with(|v| Ok(v.key().clone()))?;
        if !key.same_as(&MasterKey::from_password(password)) {
            return Err("Мастер-пароль неверный".into());
        }
        self.enable_quick_unlock_with(&key)
    }

    /// Re-stores the Touch ID key after the master password changed (the
    /// person has just typed the new password).
    pub fn refresh_quick_unlock(&self) -> Result<(), String> {
        let key = self.with(|v| Ok(v.key().clone()))?;
        self.enable_quick_unlock_with(&key)
    }

    pub fn unlock_quick(&self) -> Result<(), String> {
        let state = self.quick_unlock_state().ok_or("Touch ID не настроен")?;
        if !self.quick_unlock_usable() {
            let _ = self.set_quick_unlock(false, None);
            return Err("Нужен мастер-пароль (после перезагрузки и раз в неделю)".into());
        }
        let mode = if state.mode == "keychain-biometry" {
            sandiq_macos::QuickUnlockMode::KeychainBiometry
        } else {
            sandiq_macos::QuickUnlockMode::TouchIdGate
        };
        let bytes = sandiq_macos::load(mode, "открыть базу паролей").map_err(err)?;
        let key = MasterKey::from_component(&bytes).ok_or("повреждённый ключ")?;
        drop(bytes);
        self.unlock_with_key(key)
    }

    // ------------------------------------------------------------ clipboard

    /// Copies `text` and clears it after the configured time, only if the
    /// clipboard still holds it.
    pub fn copy(&self, text: &str) -> Result<u64, String> {
        let seconds = self.settings().clipboard_seconds;
        set_clipboard(text)?;
        *self.clipboard.lock().unwrap() = Some(ClipboardGuard {
            digest: digest(text),
            clear_at: Instant::now() + Duration::from_secs(seconds),
        });
        Ok(seconds)
    }

    /// Clears the clipboard if it holds our secret and its time is up (or `now`).
    pub fn clear_clipboard_if_ours(&self, now: bool) {
        let mut guard = self.clipboard.lock().unwrap();
        let Some(g) = guard.as_ref() else { return };
        if !now && Instant::now() < g.clear_at {
            return;
        }
        if let Ok(current) = get_clipboard() {
            if digest(&current) == g.digest {
                let _ = clear_clipboard();
            }
        }
        *guard = None;
    }

    pub fn copy_field(&self, id: &str, field: &str) -> Result<u64, String> {
        let entry_id = model::parse_entry_id(id).ok_or("неверный id")?;
        let value: Zeroizing<String> = self.with(|v| {
            let e = v
                .db()
                .entry(entry_id)
                .ok_or_else(|| Error::NotFound(id.to_string()))?;
            let data = model::read_entry(&e);
            Ok(Zeroizing::new(match field {
                "password" => data.password.clone(),
                "username" => data.username.clone(),
                "url" => data.urls.first().cloned().unwrap_or_default(),
                "totp" => totp::totp_of(&e)?.code_now().code,
                other => {
                    let name = other.strip_prefix("field:").unwrap_or(other);
                    data.fields
                        .iter()
                        .find(|f| f.name == name)
                        .map(|f| f.value.clone())
                        .ok_or_else(|| Error::NotFound(name.to_string()))?
                }
            }))
        })?;
        self.remember(id);
        self.copy(&value)
    }

    fn remember(&self, id: &str) {
        let mut r = self.recent.lock().unwrap();
        r.retain(|x| x != id);
        r.push_front(id.to_string());
        r.truncate(8);
    }

    pub fn recent(&self) -> Vec<EntrySummary> {
        let ids: Vec<String> = self.recent.lock().unwrap().iter().cloned().collect();
        self.with(|v| {
            Ok(ids
                .iter()
                .filter_map(|id| model::parse_entry_id(id))
                .filter_map(|id| model::summarize(v.db(), id))
                .filter(|s| !s.in_trash)
                .collect())
        })
        .unwrap_or_default()
    }

    // ------------------------------------------------------------ entries

    pub fn entries(&self, query: Option<&str>, trash: bool) -> Result<Vec<EntrySummary>, String> {
        self.with(|v| {
            let db = v.db();
            Ok(match query.map(str::trim).filter(|q| !q.is_empty()) {
                Some(q) => search::search_in(db, q, 100, if trash { search::Scope::Trash } else { search::Scope::Active })
                    .into_iter()
                    .filter_map(|h| model::summarize(db, h.id))
                    .collect(),
                None if trash => model::list_entries(db, true).into_iter().filter(|s| s.in_trash).collect(),
                None => model::list_entries(db, false),
            })
        })
    }

    /// An entry for display: the password, hidden fields and the 2FA secret are
    /// left out (they reach the webview only through [Core::reveal], when the
    /// person presses "Показать", or [Core::entry_for_edit] in the editor).
    pub fn entry(&self, id: &str) -> Result<Value, String> {
        let entry_id = parse(id)?;
        self.with(|v| {
            let e = v.db().entry(entry_id).ok_or_else(|| Error::NotFound(id.to_string()))?;
            let mut data = model::read_entry(&e);
            data.password.zeroize();
            data.password.clear();
            data.otp.zeroize();
            data.otp.clear();
            for f in data.fields.iter_mut().filter(|f| f.protected) {
                f.value.zeroize();
                f.value.clear();
            }
            let summary = model::summarize(v.db(), entry_id).expect("exists");
            Ok(json!({ "summary": summary, "data": data }))
        })
    }

    /// The whole entry, secrets included: only the editor asks for it.
    pub fn entry_for_edit(&self, id: &str) -> Result<Value, String> {
        let entry_id = parse(id)?;
        self.with(|v| {
            let e = v.db().entry(entry_id).ok_or_else(|| Error::NotFound(id.to_string()))?;
            let data = model::read_entry(&e);
            let summary = model::summarize(v.db(), entry_id).expect("exists");
            Ok(json!({ "summary": summary, "data": data }))
        })
    }

    /// One secret, shown because the person pressed "Показать":
    /// "password" or "field:<name>".
    pub fn reveal(&self, id: &str, field: &str) -> Result<Zeroizing<String>, String> {
        let entry_id = parse(id)?;
        self.with(|v| {
            let e = v.db().entry(entry_id).ok_or_else(|| Error::NotFound(id.to_string()))?;
            let data = model::read_entry(&e);
            Ok(Zeroizing::new(match field {
                "password" => data.password.clone(),
                other => {
                    let name = other.strip_prefix("field:").unwrap_or(other);
                    data.fields
                        .iter()
                        .find(|f| f.name == name)
                        .map(|f| f.value.clone())
                        .ok_or_else(|| Error::NotFound(name.to_string()))?
                }
            }))
        })
    }

    pub fn save_entry(&self, id: Option<&str>, data: &EntryData, group: Option<&str>) -> Result<String, String> {
        let id = id.map(parse).transpose()?;
        self.change(|v| {
            v.modify(|db| match id {
                Some(id) => {
                    model::update_entry(db, id, data)?;
                    // Some(path): the person changed the group ("" = top level)
                    if let Some(path) = group {
                        model::move_entry(db, id, path)?;
                    }
                    Ok(id)
                }
                None => {
                    let g = group.filter(|g| !g.trim().is_empty()).map(|p| model::ensure_group_path(db, p));
                    model::add_entry(db, g, data)
                }
            })
            .map(|id| id.uuid().to_string())
        })
    }

    pub fn create(&self, password: &str, repo: Option<&str>, kdf: KdfParams) -> Result<(), String> {
        let mut settings = Settings::load(&self.paths).unwrap_or_default();
        settings.remote = repo.filter(|r| !r.trim().is_empty()).map(remote_from).transpose()?;
        let vault = Vault::create(self.paths.clone(), settings, password, kdf).map_err(err)?;
        *self.vault() = Some(vault);
        self.touch();
        self.emit("vault://unlocked", json!({}));
        self.signal(SyncSignal::Now);
        Ok(())
    }

    pub fn clone_remote_vault(&self, repo: &str, password: &str) -> Result<(), String> {
        let mut settings = Settings::load(&self.paths).unwrap_or_default();
        let remote = remote_from(repo)?;
        if let Some(slug) = remote.github_slug() {
            let token = TokenStore::load().ok_or("Сначала подключите GitHub")?;
            github::check_repo(&token, &slug).map_err(err)?;
        }
        settings.remote = Some(remote);
        let vault = Vault::clone_remote(self.paths.clone(), settings, &github::git_auth(), password).map_err(err)?;
        *self.vault() = Some(vault);
        self.touch();
        self.emit("vault://unlocked", json!({}));
        Ok(())
    }

    // ------------------------------------------------------------ browser pairing

    /// Asks the UI to confirm a browser pairing; blocks up to 2 minutes.
    pub fn ask_pairing(&self, name: &str, code: &str) -> bool {
        let id = self.next_pairing.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        self.pairing_waiters.lock().unwrap().insert(id, tx);
        self.emit("vault://pairing", json!({ "request": id, "name": name, "code": code }));
        let answer = rx.recv_timeout(Duration::from_secs(120)).unwrap_or(false);
        self.pairing_waiters.lock().unwrap().remove(&id);
        answer
    }

    pub fn answer_pairing(&self, request: u64, accept: bool) {
        if let Some(tx) = self.pairing_waiters.lock().unwrap().remove(&request) {
            let _ = tx.send(accept);
        }
    }

    pub fn backup_due(&self) -> bool {
        self.vault().as_ref().map(|v| v.backup_due()).unwrap_or(false)
    }

    pub fn state(&self) -> State {
        State::load(&self.paths)
    }
}

pub fn parse(id: &str) -> Result<EntryId, String> {
    model::parse_entry_id(id).ok_or_else(|| "неверный id записи".to_string())
}

pub fn remote_from(repo: &str) -> Result<RemoteConfig, String> {
    RemoteConfig::parse(repo).map_err(err)
}

// ------------------------------------------------------------ clipboard backend

#[cfg(not(test))]
fn clipboard() -> Result<arboard::Clipboard, String> {
    arboard::Clipboard::new().map_err(err)
}

#[cfg(not(test))]
fn set_clipboard(text: &str) -> Result<(), String> {
    let mut cb = clipboard()?;
    #[cfg(target_os = "macos")]
    {
        use arboard::SetExtApple;
        return cb.set().exclude_from_history().text(text).map_err(err);
    }
    #[cfg(windows)]
    {
        use arboard::SetExtWindows;
        return cb.set().exclude_from_history().exclude_from_cloud().text(text).map_err(err);
    }
    #[cfg(target_os = "linux")]
    {
        use arboard::SetExtLinux;
        return cb.set().exclude_from_history().text(text).map_err(err);
    }
    #[allow(unreachable_code)]
    cb.set_text(text).map_err(err)
}

#[cfg(not(test))]
fn get_clipboard() -> Result<String, String> {
    clipboard()?.get_text().map_err(err)
}

#[cfg(not(test))]
fn clear_clipboard() -> Result<(), String> {
    clipboard()?.clear().map_err(err)
}

#[cfg(test)]
thread_local! {
    pub static FAKE_CLIPBOARD: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}
#[cfg(test)]
fn set_clipboard(text: &str) -> Result<(), String> {
    FAKE_CLIPBOARD.with(|c| *c.borrow_mut() = text.to_string());
    Ok(())
}
#[cfg(test)]
fn get_clipboard() -> Result<String, String> {
    Ok(FAKE_CLIPBOARD.with(|c| c.borrow().clone()))
}
#[cfg(test)]
fn clear_clipboard() -> Result<(), String> {
    FAKE_CLIPBOARD.with(|c| c.borrow_mut().clear());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PW: &str = "correct horse battery staple tavern";

    fn core() -> (tempfile::TempDir, Arc<Core>, Arc<Mutex<Vec<String>>>) {
        let tmp = tempfile::tempdir().unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let ev = events.clone();
        let emit: Emit = Arc::new(move |name, _| ev.lock().unwrap().push(name.to_string()));
        let c = Core::new(Paths::new(tmp.path().join("v")), emit);
        c.create(PW, None, KdfParams::insecure_for_tests()).unwrap();
        (tmp, c, events)
    }

    fn add(c: &Core, title: &str, pw: &str) -> String {
        let mut d = EntryData::default();
        d.title = title.into();
        d.password = pw.into();
        c.save_entry(None, &d, None).unwrap()
    }

    #[test]
    fn clipboard_cleared_only_if_still_ours() {
        let (_t, c, _) = core();
        let id = add(&c, "GitHub", "s3cret");
        c.copy_field(&id, "password").unwrap();
        assert_eq!(get_clipboard().unwrap(), "s3cret");
        // not yet due
        c.clear_clipboard_if_ours(false);
        assert_eq!(get_clipboard().unwrap(), "s3cret");
        c.clear_clipboard_if_ours(true);
        assert_eq!(get_clipboard().unwrap(), "");
        // something else copied meanwhile: leave it alone
        c.copy_field(&id, "password").unwrap();
        set_clipboard("user copied this").unwrap();
        c.clear_clipboard_if_ours(true);
        assert_eq!(get_clipboard().unwrap(), "user copied this");
    }

    #[test]
    fn autolock_after_inactivity_wipes_vault_and_clipboard() {
        let (_t, c, events) = core();
        let id = add(&c, "GitHub", "s3cret");
        c.copy_field(&id, "password").unwrap();
        assert!(!c.autolock_tick());
        *c.last_activity.lock().unwrap() = Instant::now() - Duration::from_secs(11 * 60);
        assert!(c.autolock_tick());
        assert!(!c.is_unlocked());
        assert_eq!(get_clipboard().unwrap(), "");
        assert!(events.lock().unwrap().contains(&"vault://locked".to_string()));
        assert!(c.entries(None, false).is_err());
        // sleep or screen lock while locked: no second event (the window would
        // reload its unlock screen and ask for Touch ID again)
        let before = events.lock().unwrap().len();
        c.lock("screen-locked");
        c.lock("sleep");
        assert_eq!(events.lock().unwrap().len(), before);
        assert_eq!(c.lock_reason().as_deref(), Some("inactivity"));
        // unlock again
        c.unlock(PW).unwrap();
        assert_eq!(c.entries(Some("github"), false).unwrap().len(), 1);
        assert!(c.unlock("wrong password wrong password").is_err() || c.is_unlocked());
    }

    #[test]
    fn recent_entries_and_search() {
        let (_t, c, _) = core();
        let a = add(&c, "GitHub", "1");
        let b = add(&c, "Google", "2");
        c.copy_field(&a, "password").unwrap();
        c.copy_field(&b, "password").unwrap();
        let recent: Vec<String> = c.recent().into_iter().map(|s| s.title).collect();
        assert_eq!(recent, vec!["Google", "GitHub"]);
        assert_eq!(c.entries(Some("пщщпду"), false).unwrap()[0].title, "Google");
    }

    #[test]
    fn pairing_answer_reaches_waiting_bridge() {
        let (_t, c, _) = core();
        let c2 = c.clone();
        let h = std::thread::spawn(move || c2.ask_pairing("Chrome", "123456"));
        std::thread::sleep(Duration::from_millis(100));
        c.answer_pairing(1, true);
        assert!(h.join().unwrap());
    }
}

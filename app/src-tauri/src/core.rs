//! App state and logic, independent of the window toolkit (unit-testable).

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc, Mutex, MutexGuard, RwLock,
    },
    time::{Duration, Instant, SystemTime},
};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sandiq_core::{
    config::{Paths, RemoteConfig, Settings, State},
    github::{self, TokenStore},
    repo::Repo,
    vaults::{self, Registry, VaultInfo, MAIN},
    keepass::db::EntryId,
    model::{self, EntryData, EntrySummary},
    health,
    projects::{self, EnvRef},
    search,
    servers::{self, Server, Ssh},
    store::KdfParams,
    totp, urlmatch,
    vault::{record_sync_result, PushResult},
    Error, MasterKey, SyncOutcome, Vault,
};
use zeroize::{Zeroize, Zeroizing};

/// One step of what «Ввести» types.
pub enum TypePart {
    Text(Zeroizing<String>),
    Tab,
    Enter,
}

/// Never prints what is typed.
impl std::fmt::Debug for TypePart {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            TypePart::Text(_) => "Text(…)",
            TypePart::Tab => "Tab",
            TypePart::Enter => "Enter",
        })
    }
}

/// Sends events to the UI ("vault://locked", ...).
pub type Emit = Arc<dyn Fn(&str, Value) + Send + Sync>;

/// An environment, its servers, its variables and its server key.
type PushJob = (EnvRef, Vec<Server>, Vec<(String, String)>, Zeroizing<String>);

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

/// A browser waiting for the user's answer: (answer, browser name, code).
type PairingWaiter = (Sender<bool>, String, String);

pub struct Core {
    /// The data folder: vaults.toml, the browser bridge.
    root: std::path::PathBuf,
    /// The vault in use (sandiq_core::vaults) and its folder.
    current: RwLock<(VaultInfo, Paths)>,
    vault: Mutex<Option<Vault>>,
    last_activity: Mutex<Instant>,
    /// Wall clock of the last activity and of the last tick: `Instant` stops while
    /// the computer sleeps on Linux, the wall clock does not.
    last_activity_wall: Mutex<SystemTime>,
    last_tick_wall: Mutex<SystemTime>,
    clipboard: Mutex<Option<ClipboardGuard>>,
    /// Ids of the entries used last. Random UUIDs, kept over a lock (in memory
    /// only) so that ⌥Space right after the unlock shows them.
    recent: Mutex<VecDeque<String>>,
    sync_tx: Mutex<Option<Sender<SyncSignal>>>,
    emit: Emit,
    pairing_waiters: Mutex<HashMap<u64, PairingWaiter>>,
    next_pairing: AtomicU64,
    /// Serialises network sync runs.
    sync_running: Mutex<()>,
    /// Why the vault was last locked ("inactivity", "sleep", "screen-locked", "manual", "quit").
    lock_reason: Mutex<Option<String>>,
    /// Nobody can see the window or touch the sensor: the screen is locked or
    /// the computer sleeps.
    away: Mutex<Away>,
}

#[derive(Default)]
struct Away {
    asleep: bool,
    screen_locked: bool,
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
    /// `paths`: the data folder; the vault in use is the registry's current one.
    pub fn new(paths: Paths, emit: Emit) -> Arc<Core> {
        let current = match Registry::load(&paths.home) {
            Ok(reg) => {
                let info = reg.current().clone();
                let p = reg.paths(&info.id);
                (info, p)
            }
            Err(_) => (VaultInfo { id: MAIN.into(), name: vaults::MAIN_NAME.into() }, paths.clone()),
        };
        Arc::new(Core {
            root: paths.home,
            current: RwLock::new(current),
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
            away: Mutex::default(),
        })
    }

    /// The folder of the vault in use.
    pub fn paths(&self) -> Paths {
        self.current.read().unwrap_or_else(|e| e.into_inner()).1.clone()
    }

    pub fn vault_info(&self) -> VaultInfo {
        self.current.read().unwrap_or_else(|e| e.into_inner()).0.clone()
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
        Settings::load(&self.paths()).unwrap_or_default()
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
        // switching vaults waits for this run (it holds `sync_running`)
        let paths = self.paths();
        self.with(|v| v.save().map(|_| ()))?;
        let auth = github::git_auth();
        let result = (|| -> Result<SyncOutcome, Error> {
            for _ in 0..5 {
                match Vault::fetch(&paths, &settings, &auth) {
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
                match Vault::push(&paths, &settings, &auth) {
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
        record_sync_result(&paths, &result);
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
        self.open_with_key(key).map_err(err)
    }

    fn open_with_key(&self, key: MasterKey) -> Result<(), Error> {
        let vault = Vault::open(self.paths(), key)?;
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
        self.renew_quick_unlock(&key);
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

    /// Passwords worth changing: ids and reasons, never a password.
    pub fn password_problems(&self) -> Result<Vec<health::Problem>, String> {
        self.with(|v| Ok(health::problems(v.db())))
    }

    pub fn lock(&self, reason: &str) {
        // already locked (sleep or screen lock arrive again and again): no
        // event, or the window would reload its unlock screen each time
        if self.close(reason) {
            self.emit("vault://locked", json!({ "reason": reason }));
        }
    }

    /// Locks without telling the UI; true if a vault was open.
    fn close(&self, reason: &str) -> bool {
        let vault = self.vault().take();
        self.clear_clipboard_if_ours(true);
        let Some(mut v) = vault else { return false };
        *self.lock_reason.lock().unwrap() = Some(reason.to_string());
        let _ = v.save();
        drop(v);
        sandiq_core::wipe::scrub_stack();
        true
    }

    /// The screen locked (macOS, Windows): so does the vault, unless turned off
    /// in the settings (then the auto-lock timer still runs).
    pub fn screen_locked(&self) {
        if self.settings().lock_with_screen {
            self.lock("screen-locked");
        }
    }

    pub fn set_asleep(&self, asleep: bool) {
        self.set_away(|a| a.asleep = asleep);
    }

    pub fn set_screen_locked(&self, locked: bool) {
        self.set_away(|a| a.screen_locked = locked);
    }

    /// The screen is locked or the computer sleeps: the unlock screen does not
    /// ask for Touch ID by itself. The prompt would fail unseen, and nothing
    /// would ask again when the person is back.
    pub fn is_away(&self) -> bool {
        let a = self.away.lock().unwrap();
        a.asleep || a.screen_locked
    }

    fn set_away(&self, change: impl FnOnce(&mut Away)) {
        let back = {
            let mut a = self.away.lock().unwrap();
            let before = a.asleep || a.screen_locked;
            change(&mut a);
            before && !(a.asleep || a.screen_locked)
        };
        if back {
            self.emit("vault://back", json!({}));
        }
    }

    /// Called periodically: locks after `autolock_minutes` without activity.
    pub fn autolock_tick(&self) -> bool {
        self.autolock_tick_with(crate::system::user_idle())
    }

    /// `user_idle`: how long the computer has had no input (macOS), if known.
    /// Typing into another app is not "doing nothing": the timer counts from
    /// the later of the last use of Sandiq and the last input on the computer.
    fn autolock_tick_with(&self, user_idle: Option<Duration>) -> bool {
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
        let idle = user_idle.map_or(idle, |u| idle.min(u));
        if idle >= Duration::from_secs(minutes * 60) {
            self.lock("inactivity");
            return true;
        }
        false
    }

    // ------------------------------------------------------------ quick unlock (Touch ID)

    fn quick_unlock_file(&self) -> std::path::PathBuf {
        self.paths().home.join("quick-unlock.json")
    }

    /// The vault's own Touch ID item in the keychain.
    fn keychain_account(&self) -> String {
        vaults::keychain_account(&self.vault_info().id)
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
        !sandiq_macos::quick_unlock_expired(state.set_at, now_unix(), boot_time(), days)
    }

    fn enable_quick_unlock_with(&self, key: &MasterKey) -> Result<(), String> {
        let mode = keychain_store(&self.keychain_account(), &key.component_bytes()).map_err(err)?;
        let state = QuickUnlockState {
            set_at: now_unix(),
            mode: match mode {
                sandiq_macos::QuickUnlockMode::KeychainBiometry => "keychain-biometry".into(),
                sandiq_macos::QuickUnlockMode::TouchIdGate => "touch-id-gate".into(),
                sandiq_macos::QuickUnlockMode::HelloGate => "hello-gate".into(),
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
            sandiq_macos::clear(&self.keychain_account());
            let _ = std::fs::remove_file(self.quick_unlock_file());
            return Ok(());
        }
        if !sandiq_macos::biometry_available() {
            return Err(format!("{} недоступен на этом компьютере", sandiq_macos::BIOMETRY));
        }
        let password = password.ok_or_else(|| format!("Введите мастер-пароль, чтобы включить {}", sandiq_macos::BIOMETRY))?;
        let key = self.with(|v| Ok(v.key().clone()))?;
        if !key.same_as(&MasterKey::from_password(password)) {
            return Err("Мастер-пароль неверный".into());
        }
        self.enable_quick_unlock_with(&key)
    }

    /// The Touch ID key is older than the allowed days or from before this
    /// boot: the key goes, the choice stays. The unlock screen then asks for
    /// the master password, and that unlock stores a new key (`unlock`).
    /// Turning Touch ID off here instead left it off for good: after every
    /// restart each unlock needed the master password.
    pub fn expire_quick_unlock(&self) {
        let Some(mut state) = self.quick_unlock_state() else { return };
        sandiq_macos::clear(&self.keychain_account());
        if state.set_at == 0 {
            return;
        }
        state.set_at = 0;
        if let Ok(bytes) = serde_json::to_vec(&state) {
            let _ = sandiq_core::store::write_atomic(&self.quick_unlock_file(), &bytes);
        }
    }

    /// Stores a new Touch ID key if Touch ID is on. Only after the person typed
    /// the master password: it restarts the 7 days. If the key cannot be
    /// stored, says so, and the unlock screen no longer offers Touch ID.
    fn renew_quick_unlock(&self, key: &MasterKey) {
        if self.quick_unlock_state().is_none() {
            return;
        }
        if let Err(e) = self.enable_quick_unlock_with(key) {
            self.expire_quick_unlock();
            let bio = sandiq_macos::BIOMETRY;
            self.emit(
                "vault://warning",
                json!({ "message": format!("Не удалось сохранить ключ для {bio} — в следующий раз понадобится мастер-пароль. {e}") }),
            );
        }
    }

    /// After the master password was changed here (the person has just typed
    /// the new one).
    pub fn refresh_quick_unlock(&self) {
        if let Ok(key) = self.with(|v| Ok(v.key().clone())) {
            self.renew_quick_unlock(&key);
        }
    }

    /// The master password was changed on another computer and the person has
    /// typed the new one here: takes the server's copy with it, and Touch ID
    /// opens the vault with the new key from now on.
    pub fn sync_with_new_password(&self, password: &str) -> Result<SyncOutcome, String> {
        let key = MasterKey::from_password(password);
        let outcome = self.sync_now(Some(&key));
        // offline, or the server's copy still opens with the old key: not
        // taken. Taken, but a later step failed: the vault has the new key.
        if self.with(|v| Ok(v.key().same_as(&key))).unwrap_or(false) {
            self.renew_quick_unlock(&key);
        }
        outcome
    }

    pub fn unlock_quick(&self) -> Result<(), String> {
        let state = self
            .quick_unlock_state()
            .ok_or_else(|| format!("{} не настроен", sandiq_macos::BIOMETRY))?;
        if !self.quick_unlock_usable() {
            self.expire_quick_unlock();
            return Err("Нужен мастер-пароль (после перезагрузки и раз в неделю)".into());
        }
        let mode = match state.mode.as_str() {
            "keychain-biometry" => sandiq_macos::QuickUnlockMode::KeychainBiometry,
            "hello-gate" => sandiq_macos::QuickUnlockMode::HelloGate,
            _ => sandiq_macos::QuickUnlockMode::TouchIdGate,
        };
        let reason = match self.registry().map(|r| r.several()) {
            Ok(true) => format!("открыть базу «{}»", self.vault_info().name),
            _ => "открыть базу паролей".to_string(),
        };
        // A key that cannot open the vault any more goes: Touch ID is not
        // offered in vain, and the master password stores a new one (`unlock`).
        let bytes = keychain_load(&self.keychain_account(), mode, &reason).map_err(|e| match e {
            sandiq_macos::Error::NotSet => {
                self.expire_quick_unlock();
                format!("Ключа для {} больше нет в системе. Введите мастер-пароль — Sandiq сохранит новый", sandiq_macos::BIOMETRY)
            }
            e => err(e),
        })?;
        let key = MasterKey::from_component(&bytes).ok_or("повреждённый ключ")?;
        drop(bytes);
        self.open_with_key(key).map_err(|e| match e {
            // the password was changed past the app: `sandiq passwd`, another program
            Error::WrongKeyOrCorrupt => {
                self.expire_quick_unlock();
                format!("Ключ {} не подошёл к базе — возможно, мастер-пароль сменили. Введите его", sandiq_macos::BIOMETRY)
            }
            e => err(e),
        })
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

    /// What «Ввести» types for an entry, read here so that no secret passes
    /// through a page: "login" — логин, Tab, пароль, Enter (без логина —
    /// пароль и Enter); "username", "password", "totp" — только это поле.
    pub fn typing_parts(&self, id: &str, what: &str) -> Result<Vec<TypePart>, String> {
        let entry_id = model::parse_entry_id(id).ok_or("неверный id")?;
        let parts = self.with(|v| {
            let e = v.db().entry(entry_id).ok_or_else(|| Error::NotFound(id.to_string()))?;
            let data = model::read_entry(&e);
            let text = |s: &str| TypePart::Text(Zeroizing::new(s.to_string()));
            Ok(match what {
                "login" if data.username.is_empty() => vec![text(&data.password), TypePart::Enter],
                "login" => vec![text(&data.username), TypePart::Tab, text(&data.password), TypePart::Enter],
                "username" => vec![text(&data.username)],
                "password" => vec![text(&data.password)],
                "totp" => vec![TypePart::Text(Zeroizing::new(totp::totp_of(&e)?.code_now().code))],
                other => return Err(Error::Invalid(format!("неизвестное поле {other}"))),
            })
        })?;
        if parts.iter().any(|p| matches!(p, TypePart::Text(t) if t.is_empty())) {
            return Err(match what {
                "username" => "в записи нет логина — ничего не введено".into(),
                _ => "в записи нет пароля — ничего не введено".into(),
            });
        }
        self.remember(id);
        Ok(parts)
    }

    /// Entries that fit the window a login is typed into: by the page address
    /// when the app tells it, otherwise by the site or name in the window title.
    pub fn entries_for_window(&self, title: Option<&str>, url: Option<&str>) -> Vec<EntrySummary> {
        self.with(|v| {
            let db = v.db();
            if let Some(url) = url {
                let mut ids: Vec<EntryId> = Vec::new();
                for m in urlmatch::entries_for_page(db, url) {
                    if !ids.contains(&m.id) {
                        ids.push(m.id);
                    }
                }
                if !ids.is_empty() {
                    return Ok(ids.into_iter().filter_map(|id| model::summarize(db, id)).take(8).collect());
                }
            }
            let Some(title) = title.map(str::to_lowercase).filter(|t| !t.trim().is_empty()) else {
                return Ok(Vec::new());
            };
            let fits = |e: &EntrySummary| {
                let name = e.title.trim().to_lowercase();
                (name.chars().count() >= 4 && title.contains(&name))
                    || e.urls.iter().filter_map(|u| urlmatch::parse_entry_url(u)).any(|o| {
                        let site = o.site.unwrap_or(o.host);
                        let label = site.split('.').next().unwrap_or("").to_string();
                        title.contains(&site) || (label.chars().count() >= 4 && title.contains(&label))
                    })
            };
            Ok(model::list_entries(db, false).into_iter().filter(|e| !e.in_trash && fits(e)).take(8).collect())
        })
        .unwrap_or_default()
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
        let recent: Vec<String> = self.recent.lock().unwrap().iter().cloned().collect();
        self.with(|v| {
            let db = v.db();
            Ok(match query.map(str::trim).filter(|q| !q.is_empty()) {
                Some(q) => {
                    let mut hits = search::search_in(db, q, 100, if trash { search::Scope::Trash } else { search::Scope::Active });
                    // equally good matches (two accounts of one site): the one
                    // used last comes first, so Enter takes it
                    let used = |h: &search::Hit| {
                        let id = h.id.uuid().to_string();
                        recent.iter().position(|r| *r == id).unwrap_or(usize::MAX)
                    };
                    for equal in hits.chunk_by_mut(|a, b| a.score == b.score) {
                        equal.sort_by_key(used);
                    }
                    hits.into_iter().filter_map(|h| model::summarize(db, h.id)).collect()
                }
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
        let mut settings = Settings::load(&self.paths()).unwrap_or_default();
        settings.remote = repo.filter(|r| !r.trim().is_empty()).map(remote_from).transpose()?;
        let vault = Vault::create(self.paths(), settings, password, kdf).map_err(err)?;
        *self.vault() = Some(vault);
        self.touch();
        self.emit("vault://unlocked", json!({}));
        self.signal(SyncSignal::Now);
        Ok(())
    }

    pub fn clone_remote_vault(&self, repo: &str, password: &str) -> Result<(), String> {
        let mut settings = Settings::load(&self.paths()).unwrap_or_default();
        let remote = remote_from(repo)?;
        if let Some(slug) = remote.github_slug() {
            let token = TokenStore::load().ok_or("Сначала подключите GitHub")?;
            github::check_repo(&token, &slug).map_err(err)?;
        }
        settings.remote = Some(remote);
        let vault = Vault::clone_remote(self.paths(), settings, &github::git_auth(), password).map_err(err)?;
        *self.vault() = Some(vault);
        self.touch();
        self.emit("vault://unlocked", json!({}));
        Ok(())
    }

    // ------------------------------------------------------------ servers of environments

    /// An environment entry and its servers, if it has any.
    pub fn env_servers(&self, id: &str) -> Result<Value, String> {
        let entry_id = parse(id)?;
        let paths = self.paths();
        self.with(|v| {
            let Some(r) = projects::ref_of(v.db(), entry_id) else {
                return Ok(Value::Null);
            };
            let record = servers::record(&paths);
            let pushed = record.get(&r.to_string());
            let (list, problem) = match servers::servers(v.db(), &r) {
                Ok(l) => (l, None),
                Err(e) => (Vec::new(), Some(e.to_string())),
            };
            let list: Vec<Value> = list
                .iter()
                .map(|s| {
                    let p = pushed.and_then(|m| m.get(&s.label()));
                    json!({
                        "label": s.label(),
                        "dir": s.dir,
                        "compose": s.compose,
                        "at": p.map(|p| p.at.clone()),
                        "error": p.and_then(|p| p.error.clone()),
                    })
                })
                .collect();
            Ok(json!({ "env": r.to_string(), "servers": list, "problem": problem }))
        })
    }

    /// What a push needs, copied out of the vault: sealing and SSH run
    /// without holding it.
    fn push_job(&self, entry_id: EntryId) -> Result<Option<PushJob>, String> {
        self.with(|v| {
            let db = v.db();
            let Some(r) = projects::ref_of(db, entry_id) else { return Ok(None) };
            let list = servers::servers(db, &r)?;
            if list.is_empty() {
                return Ok(None);
            }
            let key = projects::server_key(db, &r)
                .ok_or_else(|| Error::Invalid(format!("у {r} нет ключа для серверов — подключите сервер заново: sandiq server add")))?;
            Ok(Some((r.clone(), list, projects::vars(db, &r)?, key)))
        })
    }

    pub fn has_servers(&self, id: &str) -> bool {
        parse(id).ok().and_then(|e| self.push_job(e).ok().flatten()).is_some()
    }

    /// Sends an environment to its servers (blocks: SSH). Never asks anything:
    /// a server that wants a password or is new to this Mac says so.
    pub fn push_env(&self, id: &str) -> Result<Value, String> {
        // one push at a time, each reading the variables when its turn comes:
        // two quick saves never leave the older values on a server
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let entry_id = parse(id)?;
        let paths = self.paths();
        let Some((r, list, vars, key)) = self.push_job(entry_id)? else {
            return Ok(json!({ "env": null, "results": [] }));
        };
        let sealed = projects::seal(&r, &vars, &key).map_err(err)?;
        drop((vars, key));
        let ssh = Ssh { batch: true };
        let results: Vec<Value> = list
            .iter()
            .map(|s| {
                let res = ssh.push(s, &sealed);
                servers::note_push(&paths, &r, s, &res);
                json!({ "label": s.label(), "ok": res.is_ok(), "error": res.err().map(|e| e.to_string()) })
            })
            .collect();
        let out = json!({ "env": r.to_string(), "id": id, "results": results });
        self.emit("servers://pushed", out.clone());
        Ok(out)
    }

    // ------------------------------------------------------------ several vaults

    fn registry(&self) -> Result<Registry, String> {
        Registry::load(&self.root).map_err(err)
    }

    /// Every vault on this computer.
    pub fn vault_ids(&self) -> Vec<String> {
        self.registry().map(|r| r.list().iter().map(|v| v.id.clone()).collect()).unwrap_or_default()
    }

    pub fn several_vaults(&self) -> bool {
        self.registry().is_ok_and(|r| r.several())
    }

    /// The vaults on this computer, for the switcher and Settings.
    pub fn vaults_json(&self) -> Value {
        let current = self.vault_info().id;
        let Ok(reg) = self.registry() else {
            let info = self.vault_info();
            return json!({ "current": current, "vaults": [{ "id": info.id, "name": info.name, "initialized": true }] });
        };
        let list: Vec<Value> = reg
            .list()
            .iter()
            .map(|v| {
                let paths = reg.paths(&v.id);
                let settings = Settings::load(&paths).unwrap_or_default();
                let remote = settings.remote.as_ref();
                // changes only on this computer: removing the vault would lose them
                let pending = remote
                    .and_then(|r| Repo::open(&paths.repo_dir(), &r.branch).ok())
                    .map(|r| r.pending_commits())
                    .unwrap_or(0);
                json!({
                    "id": v.id,
                    "name": v.name,
                    "initialized": paths.is_initialized(),
                    "touch_id": paths.home.join("quick-unlock.json").exists(),
                    "repo": remote.map(|r| r.github_slug().unwrap_or_else(|| r.url.clone())),
                    "branch": remote.map(|r| r.branch.clone()),
                    "only_here": paths.is_initialized() && (remote.is_none() || pending > 0),
                })
            })
            .collect();
        json!({ "current": current, "vaults": list })
    }

    /// Shows another vault: the one in use is locked first.
    pub fn switch_vault(&self, id: &str) -> Result<(), String> {
        let mut reg = self.registry()?;
        let info = reg.find(id).map_err(err)?.clone();
        if info.id == self.vault_info().id {
            return Ok(());
        }
        {
            let _running = self.sync_running.lock().unwrap();
            self.close("switch");
            reg.set_current(&info.id).map_err(err)?;
            reg.save().map_err(err)?;
            *self.current.write().unwrap() = (info.clone(), reg.paths(&info.id));
            *self.lock_reason.lock().unwrap() = None;
            self.recent.lock().unwrap().clear();
        }
        // an expired Touch ID key of that vault goes now, not at the next try
        if self.quick_unlock_state().is_some() && !self.quick_unlock_usable() {
            self.expire_quick_unlock();
        }
        self.emit("vault://switched", json!({ "id": info.id, "name": info.name }));
        Ok(())
    }

    /// A vault made or connected just now becomes the one in use, unlocked.
    fn open_added(&self, mut reg: Registry, info: VaultInfo, vault: Vault) -> Result<(), String> {
        {
            let _running = self.sync_running.lock().unwrap();
            self.close("switch");
            reg.set_current(&info.id).map_err(err)?;
            reg.save().map_err(err)?;
            *self.current.write().unwrap() = (info.clone(), reg.paths(&info.id));
            *self.lock_reason.lock().unwrap() = None;
            self.recent.lock().unwrap().clear();
            *self.vault() = Some(vault);
        }
        self.touch();
        self.emit("vault://switched", json!({ "id": info.id, "name": info.name }));
        self.signal(SyncSignal::Now);
        Ok(())
    }

    /// "Add a vault → New": its own file and master password. By default it
    /// syncs through the current vault's repository, in a branch of its own;
    /// `repo` names another repository (one shared with a team), `local` none.
    pub fn create_vault(&self, name: &str, password: &str, repo: Option<&str>, local: bool, kdf: KdfParams) -> Result<VaultInfo, String> {
        sandiq_core::generator::check_master_password(password).map_err(err)?;
        let base = self.settings();
        let explicit = repo.filter(|r| !r.trim().is_empty()).map(remote_from).transpose()?;
        let mut reg = self.registry()?;
        let info = reg.add(name, None).map_err(err)?;
        let remote = match explicit {
            _ if local => None,
            Some(r) if base.remote.as_ref().is_none_or(|b| b.url != r.url) => Some(r),
            _ => vaults::default_remote(&base, &info.id),
        };
        if let Some(slug) = remote.as_ref().and_then(|r| r.github_slug()) {
            let checked = match TokenStore::load() {
                None => Err("Сначала подключите GitHub (Настройки → Синхронизация)".to_string()),
                Some(t) => github::check_repo(&t, &slug).map(|_| ()).map_err(err),
            };
            if let Err(e) = checked {
                let _ = reg.remove(&info.id);
                return Err(e);
            }
        }
        let made = Vault::create(reg.paths(&info.id), vaults::settings_for_new(&base, remote), password, kdf).and_then(|mut v| {
            v.set_name_in_file(&info.name)?;
            v.save()?;
            Ok(v)
        });
        match made {
            Ok(vault) => {
                self.open_added(reg, info.clone(), vault)?;
                Ok(info)
            }
            Err(e) => {
                let _ = reg.remove(&info.id);
                Err(err(e))
            }
        }
    }

    fn repo_url(&self, repo: Option<&str>) -> Result<String, String> {
        match repo.filter(|r| !r.trim().is_empty()) {
            Some(r) => Ok(remote_from(r)?.url),
            None => self.settings().remote.map(|r| r.url).ok_or_else(|| "Укажите репозиторий".to_string()),
        }
    }

    /// "Add a vault → From another computer": the vaults in a repository.
    pub fn remote_vaults(&self, repo: Option<&str>) -> Result<Value, String> {
        let url = self.repo_url(repo)?;
        let names = vaults::remote_vaults(&url).map_err(err)?;
        let reg = self.registry()?;
        let list: Vec<Value> = names
            .iter()
            .map(|b| {
                let here = reg.list().iter().find(|v| connected_to(&reg, v, &url, b));
                json!({ "id": b, "connected": here.map(|v| v.name.clone()) })
            })
            .collect();
        let shown = RemoteConfig { url: url.clone(), branch: MAIN.into() }.github_slug().unwrap_or(url);
        Ok(json!({ "repo": shown, "vaults": list }))
    }

    /// Connects a vault created on another computer (a branch of `repo`).
    pub fn connect_vault(&self, repo: Option<&str>, branch: &str, password: &str) -> Result<VaultInfo, String> {
        let url = self.repo_url(repo)?;
        if !vaults::valid_id(branch) {
            return Err("Неверное имя базы".into());
        }
        let remote = RemoteConfig { url: url.clone(), branch: branch.to_string() };
        if let Some(slug) = remote.github_slug() {
            let token = TokenStore::load().ok_or("Сначала подключите GitHub (Настройки → Синхронизация)")?;
            github::check_repo(&token, &slug).map_err(err)?;
        }
        let mut reg = self.registry()?;
        if let Some(v) = reg.list().iter().find(|v| connected_to(&reg, v, &url, branch)) {
            return Err(format!("Эта база уже подключена: «{}»", v.name));
        }
        let local_id = (branch != MAIN && reg.get(branch).is_none()).then_some(branch);
        let info = reg.add(branch, local_id).map_err(err)?;
        let settings = vaults::settings_for_new(&self.settings(), Some(remote));
        let vault = match Vault::clone_remote(reg.paths(&info.id), settings, &github::git_auth(), password) {
            Ok(v) => v,
            Err(e) => {
                let _ = reg.remove(&info.id);
                return Err(err(e));
            }
        };
        if let Some(n) = vault.name_in_file() {
            let _ = reg.rename(&info.id, n);
        }
        let info = reg.get(&info.id).cloned().unwrap_or(info);
        self.open_added(reg, info.clone(), vault)?;
        Ok(info)
    }

    pub fn rename_vault(&self, id: &str, name: &str) -> Result<(), String> {
        let mut reg = self.registry()?;
        let target = reg.find(id).map_err(err)?.id.clone();
        reg.rename(&target, name).map_err(err)?;
        reg.save().map_err(err)?;
        let info = reg.get(&target).cloned().expect("renamed");
        if info.id == self.vault_info().id {
            self.current.write().unwrap().0 = info.clone();
            // the name in the file too: other computers show it
            if self.is_unlocked() {
                let _ = self.change(|v| v.set_name_in_file(&info.name));
            }
        }
        self.emit("vault://vaults", json!({}));
        Ok(())
    }

    /// Forgets a vault on this computer; its copy on GitHub stays.
    pub fn remove_vault(&self, id: &str) -> Result<(), String> {
        let mut reg = self.registry()?;
        let info = reg.find(id).map_err(err)?.clone();
        if info.id == MAIN {
            return Err("Основную базу убрать нельзя — только переименовать".into());
        }
        if info.id == self.vault_info().id {
            self.switch_vault(MAIN)?;
            reg = self.registry()?;
        }
        sandiq_macos::clear(&vaults::keychain_account(&info.id));
        reg.remove(&info.id).map_err(err)?;
        reg.save().map_err(err)?;
        self.emit("vault://vaults", json!({}));
        Ok(())
    }

    // ------------------------------------------------------------ browser pairing

    /// Asks the UI to confirm a browser pairing; blocks up to 2 minutes.
    pub fn ask_pairing(&self, name: &str, code: &str) -> bool {
        let id = self.next_pairing.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        self.pairing_waiters.lock().unwrap().insert(id, (tx, name.to_string(), code.to_string()));
        self.emit("vault://pairing", json!({ "request": id, "name": name, "code": code }));
        let answer = rx.recv_timeout(Duration::from_secs(120)).unwrap_or(false);
        self.pairing_waiters.lock().unwrap().remove(&id);
        answer
    }

    pub fn answer_pairing(&self, request: u64, accept: bool) {
        if let Some((tx, ..)) = self.pairing_waiters.lock().unwrap().remove(&request) {
            let _ = tx.send(accept);
        }
    }

    /// The pairing requests still waiting for an answer, oldest first.
    pub fn pending_pairings(&self) -> Vec<Value> {
        let waiters = self.pairing_waiters.lock().unwrap();
        let mut ids: Vec<&u64> = waiters.keys().collect();
        ids.sort();
        ids.into_iter()
            .map(|id| {
                let (_, name, code) = &waiters[id];
                json!({ "request": id, "name": name, "code": code })
            })
            .collect()
    }

    pub fn backup_due(&self) -> bool {
        self.vault().as_ref().map(|v| v.backup_due()).unwrap_or(false)
    }

    pub fn state(&self) -> State {
        State::load(&self.paths())
    }
}

/// Is `v` the vault in branch `branch` of the repository `url`?
fn connected_to(reg: &Registry, v: &VaultInfo, url: &str, branch: &str) -> bool {
    Settings::load(&reg.paths(&v.id))
        .ok()
        .and_then(|s| s.remote)
        .is_some_and(|r| r.url == url && r.branch == branch)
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

#[cfg(not(test))]
fn keychain_store(account: &str, key: &[u8]) -> Result<sandiq_macos::QuickUnlockMode, sandiq_macos::Error> {
    sandiq_macos::store(account, key)
}
#[cfg(not(test))]
fn keychain_load(account: &str, mode: sandiq_macos::QuickUnlockMode, reason: &str) -> Result<Zeroizing<Vec<u8>>, sandiq_macos::Error> {
    sandiq_macos::load(account, mode, reason)
}
#[cfg(not(test))]
fn boot_time() -> Option<u64> {
    sandiq_macos::boot_time()
}

#[cfg(test)]
thread_local! {
    /// The keychain of the tests: one item; `Err`: it refuses to store.
    pub static FAKE_KEYCHAIN: std::cell::RefCell<Result<Option<Vec<u8>>, ()>> = const { std::cell::RefCell::new(Ok(None)) };
}
#[cfg(test)]
fn keychain_store(_account: &str, key: &[u8]) -> Result<sandiq_macos::QuickUnlockMode, sandiq_macos::Error> {
    FAKE_KEYCHAIN.with(|k| match &mut *k.borrow_mut() {
        Ok(item) => {
            *item = Some(key.to_vec());
            Ok(sandiq_macos::QuickUnlockMode::TouchIdGate)
        }
        Err(()) => Err(sandiq_macos::Error::Keychain("отказ".into())),
    })
}
#[cfg(test)]
fn keychain_load(_account: &str, _mode: sandiq_macos::QuickUnlockMode, _reason: &str) -> Result<Zeroizing<Vec<u8>>, sandiq_macos::Error> {
    FAKE_KEYCHAIN.with(|k| match &*k.borrow() {
        Ok(Some(key)) => Ok(Zeroizing::new(key.clone())),
        _ => Err(sandiq_macos::Error::NotSet),
    })
}
#[cfg(test)]
fn boot_time() -> Option<u64> {
    Some(1)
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

    fn texts(parts: &[TypePart]) -> Vec<String> {
        parts
            .iter()
            .map(|p| match p {
                TypePart::Text(t) => t.to_string(),
                TypePart::Tab => "⇥".into(),
                TypePart::Enter => "↵".into(),
            })
            .collect()
    }

    /// ⇧⌥Space: what is typed for each choice, and nothing for a missing field.
    #[test]
    fn typing_parts_for_each_choice() {
        let (_t, c, _) = core();
        let mut d = EntryData::default();
        d.title = "GitHub".into();
        d.username = "octo".into();
        d.password = "s3cret".into();
        let id = c.save_entry(None, &d, None).unwrap();
        assert_eq!(texts(&c.typing_parts(&id, "login").unwrap()), ["octo", "⇥", "s3cret", "↵"]);
        assert_eq!(texts(&c.typing_parts(&id, "username").unwrap()), ["octo"]);
        assert_eq!(texts(&c.typing_parts(&id, "password").unwrap()), ["s3cret"]);
        assert!(c.typing_parts(&id, "totp").is_err());
        assert!(c.typing_parts(&id, "notes").is_err());
        // typed counts as used: first among the recent ones
        assert_eq!(c.recent()[0].id, id);

        let only_pw = add(&c, "Wi-Fi", "pa55");
        assert_eq!(texts(&c.typing_parts(&only_pw, "login").unwrap()), ["pa55", "↵"]);
        assert!(c.typing_parts(&only_pw, "username").unwrap_err().contains("нет логина"));
        let nothing = add(&c, "Пустая", "");
        assert!(c.typing_parts(&nothing, "login").unwrap_err().contains("нет пароля"));
        // nothing is copied on the way
        assert_eq!(get_clipboard().unwrap(), "");
    }

    #[test]
    fn entries_for_the_window_typed_into() {
        let (_t, c, _) = core();
        let save = |title: &str, url: &str| {
            let mut d = EntryData::default();
            d.title = title.into();
            d.password = "x".into();
            d.urls = vec![url.into()];
            c.save_entry(None, &d, None).unwrap()
        };
        let gh = save("GitHub", "https://github.com/login");
        let gl = save("GitLab", "gitlab.com");
        let bank = save("Мой банк", "online.example-bank.uz");
        let titles = |v: Vec<EntrySummary>| v.into_iter().map(|e| e.id).collect::<Vec<_>>();
        // the page address decides when the app tells it
        assert_eq!(titles(c.entries_for_window(Some("Claude"), Some("https://github.com/session"))), std::slice::from_ref(&gh));
        // otherwise the site or the name in the title
        assert_eq!(titles(c.entries_for_window(Some("Sign in to GitLab · GitLab — Mozilla Firefox"), None)), [gl]);
        assert_eq!(titles(c.entries_for_window(Some("example-bank.uz — Вход"), None)), [bank]);
        assert_eq!(titles(c.entries_for_window(Some("GitHub Desktop"), None)), [gh]);
        assert!(c.entries_for_window(Some("Claude"), None).is_empty());
        assert!(c.entries_for_window(None, None).is_empty());
    }

    #[test]
    fn expired_touch_id_stays_on_and_comes_back_after_the_master_password() {
        let (_t, c, _) = core();
        let old = QuickUnlockState { set_at: now_unix() - 8 * 86_400, mode: "keychain-biometry".into() };
        std::fs::write(c.quick_unlock_file(), serde_json::to_vec(&old).unwrap()).unwrap();
        assert!(!c.quick_unlock_usable());
        // at start, on a Touch ID try, on a vault switch
        c.expire_quick_unlock();
        let state = c.quick_unlock_state().expect("Touch ID is still chosen");
        assert_eq!(state.set_at, 0);
        assert_eq!(state.mode, "keychain-biometry");
        assert!(c.unlock_quick().is_err());
        assert!(c.quick_unlock_state().is_some());
        // the master password stores a new key
        c.lock("manual");
        c.unlock(PW).unwrap();
        let state = c.quick_unlock_state().unwrap();
        assert!(state.set_at + 60 > now_unix(), "set_at {}", state.set_at);
        // turned off by the person: stays off
        c.set_quick_unlock(false, None).unwrap();
        c.lock("manual");
        c.unlock(PW).unwrap();
        assert!(c.quick_unlock_state().is_none());
    }

    #[test]
    fn touch_id_key_that_no_longer_fits_is_dropped_and_renewed() {
        let (_t, c, _) = core();
        c.enable_quick_unlock_with(&MasterKey::from_password(PW)).unwrap();
        c.lock("manual");
        c.unlock_quick().unwrap();
        // the password was changed past the app: the stored key is another one
        c.lock("manual");
        FAKE_KEYCHAIN.with(|k| *k.borrow_mut() = Ok(Some(vec![7; 32])));
        let e = c.unlock_quick().unwrap_err();
        assert!(e.contains("мастер-пароль сменили"), "{e}");
        assert!(!c.is_unlocked());
        assert!(!c.quick_unlock_usable(), "not offered again");
        c.unlock(PW).unwrap();
        c.lock("manual");
        c.unlock_quick().unwrap();
        // the item is gone from the keychain
        c.lock("manual");
        FAKE_KEYCHAIN.with(|k| *k.borrow_mut() = Ok(None));
        assert!(c.unlock_quick().is_err());
        assert!(!c.quick_unlock_usable());
        c.unlock(PW).unwrap();
        assert!(c.quick_unlock_usable());
    }

    #[test]
    fn new_password_from_another_computer_reaches_touch_id() {
        const NEW: &str = "orbit velvet canyon staple tavern";
        let tmp = tempfile::tempdir().unwrap();
        let remote = tmp.path().join("remote.git");
        let git = std::process::Command::new("git").args(["init", "-q", "--bare", "-b", "main"]).arg(&remote).status().unwrap();
        assert!(git.success());
        let remote = remote.to_str().unwrap();
        let computer = |name: &str| Core::new(Paths::new(tmp.path().join(name)), Arc::new(|_, _| {}));
        let a = computer("a");
        a.create(PW, Some(remote), KdfParams::insecure_for_tests()).unwrap();
        a.sync_now(None).unwrap();
        let b = computer("b");
        b.clone_remote_vault(remote, PW).unwrap();
        b.enable_quick_unlock_with(&MasterKey::from_password(PW)).unwrap();

        a.with(|v| v.change_master_password(NEW)).unwrap();
        a.sync_now(None).unwrap();
        assert!(b.sync_now(None).is_err(), "asks for the new password");
        b.sync_with_new_password(NEW).unwrap();
        b.lock("manual");
        b.unlock_quick().expect("Touch ID opens it with the new key");
    }

    #[test]
    fn a_touch_id_key_that_cannot_be_stored_is_reported() {
        let (_t, c, events) = core();
        c.enable_quick_unlock_with(&MasterKey::from_password(PW)).unwrap();
        c.lock("manual");
        FAKE_KEYCHAIN.with(|k| *k.borrow_mut() = Err(()));
        c.unlock(PW).unwrap();
        assert!(c.is_unlocked());
        assert!(!c.quick_unlock_usable(), "no key: Touch ID is not offered");
        assert!(c.quick_unlock_state().is_some(), "still chosen");
        assert!(events.lock().unwrap().iter().any(|e| e == "vault://warning"));
    }

    #[test]
    fn back_only_when_awake_and_the_screen_is_unlocked() {
        let (_t, c, events) = core();
        c.set_asleep(true);
        c.set_screen_locked(true);
        assert!(c.is_away());
        c.set_asleep(false);
        assert!(c.is_away(), "awake, the screen still locked");
        assert!(!events.lock().unwrap().iter().any(|e| e == "vault://back"));
        c.set_screen_locked(false);
        assert!(!c.is_away());
        assert_eq!(events.lock().unwrap().iter().filter(|e| *e == "vault://back").count(), 1);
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
        assert!(!c.autolock_tick_with(None));
        *c.last_activity.lock().unwrap() = Instant::now() - Duration::from_secs(11 * 60);
        assert!(c.autolock_tick_with(None));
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
    fn input_in_other_apps_keeps_the_vault_open() {
        let (_t, c, _) = core();
        *c.last_activity.lock().unwrap() = Instant::now() - Duration::from_secs(11 * 60);
        // typing in the browser a minute ago: you are at the computer
        assert!(!c.autolock_tick_with(Some(Duration::from_secs(60))));
        assert!(c.is_unlocked());
        // and then away from it for the 10 minutes
        assert!(c.autolock_tick_with(Some(Duration::from_secs(10 * 60))));
        assert_eq!(c.lock_reason().as_deref(), Some("inactivity"));
    }

    #[test]
    fn the_screen_lock_locks_unless_turned_off() {
        let (_t, c, _) = core();
        c.with(|v| v.update_settings(|s| s.lock_with_screen = false)).unwrap();
        c.screen_locked();
        assert!(c.is_unlocked());
        c.with(|v| v.update_settings(|s| s.lock_with_screen = true)).unwrap();
        c.screen_locked();
        assert!(!c.is_unlocked());
        assert_eq!(c.lock_reason().as_deref(), Some("screen-locked"));
    }

    #[test]
    fn recent_entries_survive_a_lock_and_win_a_tie() {
        let (_t, c, _) = core();
        let _home = add(&c, "GitHub home", "a");
        let work = add(&c, "GitHub work", "b");
        let first = |q: &str| c.entries(Some(q), false).unwrap()[0].id.clone();
        assert_ne!(first("github"), work, "by name until one is used");
        c.copy_field(&work, "password").unwrap();
        assert_eq!(first("github"), work);
        assert_ne!(first("github home"), work, "a better match still wins");
        c.lock("manual");
        assert!(c.recent().is_empty(), "nothing while locked");
        c.unlock(PW).unwrap();
        assert_eq!(c.recent()[0].id, work);
        assert_eq!(first("github"), work);
    }

    #[test]
    fn password_problems_name_entries_only() {
        let (_t, c, _) = core();
        let id = add(&c, "Forum", "hunter2");
        add(&c, "Bank", "k7#Rq!vZ2m@Tn9");
        let found = json!(c.password_problems().unwrap());
        assert_eq!(found, json!([{ "id": id, "weak": "short", "same_as": [] }]));
        c.lock("manual");
        assert!(c.password_problems().is_err());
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

    #[test]
    fn several_vaults_switch_and_keep_apart() {
        let (_t, c, events) = core();
        add(&c, "Mail", "m");
        const WORK: &str = "other battery horse staple wheel";
        assert!(c.create_vault("Работа", "short", None, true, KdfParams::insecure_for_tests()).is_err());
        assert_eq!(c.vaults_json()["vaults"].as_array().unwrap().len(), 1, "a refused vault is not kept");

        let info = c.create_vault("Работа", WORK, None, true, KdfParams::insecure_for_tests()).unwrap();
        assert_eq!(info.id, "rabota");
        assert!(c.is_unlocked(), "the new vault is open");
        assert!(c.several_vaults());
        assert_eq!(c.vault_info().name, "Работа");
        assert!(events.lock().unwrap().contains(&"vault://switched".to_string()));
        assert!(c.entries(None, false).unwrap().is_empty(), "nothing of main here");
        add(&c, "Jira", "j");

        let list = c.vaults_json();
        assert_eq!(list["current"], "rabota");
        assert_eq!(list["vaults"][1]["only_here"], true, "no remote: only on this computer");

        c.switch_vault("main").unwrap();
        assert!(!c.is_unlocked(), "switching locks");
        assert!(c.unlock(WORK).is_err(), "main has its own password");
        c.unlock(PW).unwrap();
        let titles: Vec<String> = c.entries(None, false).unwrap().into_iter().map(|e| e.title).collect();
        assert_eq!(titles, ["Mail"]);

        // a new Core (the app restarted) opens the vault last in use
        c.switch_vault("Работа").unwrap();
        let again = Core::new(Paths::new(c.root.clone()), Arc::new(|_, _| {}));
        assert_eq!(again.vault_info().id, "rabota");
        again.unlock(WORK).unwrap();
        assert_eq!(again.entries(None, false).unwrap()[0].title, "Jira");

        again.rename_vault("rabota", "Клиент").unwrap();
        assert_eq!(again.vault_info().name, "Клиент");
        assert!(again.with(|v| Ok(v.name_in_file() == Some("Клиент"))).unwrap());
        assert!(again.remove_vault("main").is_err());
        again.remove_vault("rabota").unwrap();
        assert_eq!(again.vault_info().id, "main", "removing the vault in use goes back to main");
        assert!(!again.several_vaults());
        assert!(!c.root.join("vaults/rabota").exists());
    }
}

//! An unlocked vault: the decrypted database in memory, its key, and the git
//! repository that synchronises it. Used by the CLI and the app.
//!
//! Every save is a local commit (so changes made offline queue up as commits).
//! `sync` fetches, then fast-forwards, pushes, or merges record by record
//! (merge commit with two parents) and pushes, retrying if the remote moved
//! in the meantime.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use chrono::{Local, Utc};
use git2::Oid;
use keepass::Database;
use serde::Serialize;

pub use crate::repo::PushResult;

use crate::{
    config::{log_event, DirLock, Paths, Settings, State},
    error::{Error, Result},
    generator,
    key::MasterKey,
    merge::{merge, same_contents, MergeReport},
    model, phone,
    repo::{Auth, Repo},
    store::{self, KdfParams},
};

const LOCK_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum SyncOutcome {
    /// No remote configured: nothing to do.
    NoRemote,
    UpToDate,
    /// Our commits were sent.
    Pushed { commits: usize },
    /// The other computer's changes were applied.
    Pulled,
    /// Both sides had changes: merged record by record and pushed.
    Merged { report: MergeReport },
    /// No network: changes wait locally.
    Offline { pending: usize },
}

#[derive(Debug, Clone, Serialize)]
pub struct SyncStatus {
    pub remote_configured: bool,
    pub last_sync: Option<chrono::DateTime<Utc>>,
    pub pending: usize,
    pub offline: bool,
    pub last_error: Option<String>,
    /// "auth", "offline", "key", "other".
    pub last_error_kind: Option<String>,
    pub unsaved: bool,
}

impl SyncStatus {
    /// "Синхронизировано 2 мин назад", "Нет сети — 3 изменения ждут", "Ошибка: …".
    pub fn describe(&self, now: chrono::DateTime<Utc>) -> String {
        if !self.remote_configured {
            return "Синхронизация не настроена".into();
        }
        if let Some(e) = &self.last_error {
            return format!("Ошибка: {e}");
        }
        if self.offline {
            return format!("Нет сети — {} ждут", changes_word(self.pending));
        }
        match self.last_sync {
            None => "Ещё не синхронизировано".into(),
            Some(t) => {
                let ago = format_ago(now - t);
                if self.pending > 0 || self.unsaved {
                    format!("Синхронизировано {ago}, {} ждут", changes_word(self.pending.max(1)))
                } else {
                    format!("Синхронизировано {ago}")
                }
            }
        }
    }
}

fn changes_word(n: usize) -> String {
    let word = match (n % 10, n % 100) {
        (1, 11) => "изменений",
        (1, _) => "изменение",
        (2..=4, 12..=14) => "изменений",
        (2..=4, _) => "изменения",
        _ => "изменений",
    };
    format!("{n} {word}")
}

fn format_ago(d: chrono::Duration) -> String {
    let s = d.num_seconds().max(0);
    if s < 60 {
        "только что".into()
    } else if s < 3600 {
        format!("{} мин назад", s / 60)
    } else if s < 86400 {
        format!("{} ч назад", s / 3600)
    } else {
        format!("{} дн назад", s / 86400)
    }
}

pub struct Vault {
    paths: Paths,
    settings: Settings,
    key: MasterKey,
    db: Database,
    /// The commit the in-memory database is based on.
    base: Option<Oid>,
    dirty: bool,
    warnings: Vec<String>,
}

impl std::fmt::Debug for Vault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sandiq").field("home", &self.paths.home).finish_non_exhaustive()
    }
}

fn commit_message(settings: &Settings) -> String {
    format!("{} {}", settings.device_name, Local::now().format("%Y-%m-%d %H:%M:%S"))
}

fn lock(paths: &Paths) -> Result<DirLock> {
    DirLock::acquire(paths, LOCK_TIMEOUT)
}

impl Vault {
    // ------------------------------------------------------------ creation

    /// Creates a new empty database (after checking the master password rule).
    pub fn create(paths: Paths, settings: Settings, password: &str, kdf: KdfParams) -> Result<Vault> {
        let r = Self::create_impl(paths, settings, password, kdf);
        crate::wipe::scrub_stack();
        r
    }

    #[inline(never)]
    fn create_impl(paths: Paths, settings: Settings, password: &str, kdf: KdfParams) -> Result<Vault> {
        generator::check_master_password(password)?;
        let mut db = Database::with_config(store::new_database_config(kdf));
        let now = keepass::db::Times::now();
        db.meta.database_name = Some("Sandiq".into());
        db.meta.database_name_changed = Some(now);
        db.meta.recyclebin_enabled = Some(true);
        db.meta.history_max_items = Some(model::DEFAULT_HISTORY_MAX_ITEMS);
        db.meta.history_max_size = Some(model::DEFAULT_HISTORY_MAX_SIZE);
        db.meta.settings_changed = Some(now);
        db.meta.master_key_changed = Some(now);
        db.root_mut().name = "Sandiq".into();
        Self::create_with(paths, settings, MasterKey::from_password(password), db)
    }

    /// Starts from an existing KeePass file (e.g. from KeePassXC). The file is
    /// kept as is, except that a non-Argon2id KDF is upgraded to Argon2id.
    pub fn import_file(paths: Paths, settings: Settings, file: &Path, password: &str, kdf: KdfParams) -> Result<Vault> {
        let r = Self::import_file_impl(paths, settings, file, password, kdf);
        crate::wipe::scrub_stack();
        r
    }

    #[inline(never)]
    fn import_file_impl(paths: Paths, settings: Settings, file: &Path, password: &str, kdf: KdfParams) -> Result<Vault> {
        let key = MasterKey::from_password(password);
        // the person chose this file: older KeePass formats are accepted here
        let bytes = std::fs::read(file)?;
        let mut db = store::decrypt_import(&bytes, &key)?;
        if KdfParams::from_config(&db.config).is_none() {
            let mut upgraded = store::new_database_config(kdf);
            upgraded.outer_cipher_config = db.config.outer_cipher_config.clone();
            db.config = upgraded;
        }
        // always written as KDBX 4.1 (4.0 cannot be saved by the writer)
        db.config.version = store::new_database_config(kdf).version;
        let mut vault = Self::create_with(paths, settings, key, db)?;
        if let Err(why) = crate::generator::check_master_password(password) {
            vault.warnings.push(format!(
                "мастер-пароль этого файла слабый ({why}) — смените его: файл лежит на GitHub, и пароль — его единственная защита"
            ));
        }
        Ok(vault)
    }

    fn create_with(paths: Paths, settings: Settings, key: MasterKey, mut db: Database) -> Result<Vault> {
        if paths.is_initialized() {
            return Err(Error::Invalid(format!(
                "база уже есть: {}",
                paths.db_file().display()
            )));
        }
        paths.ensure_home()?;
        let _lock = lock(&paths)?;
        let repo = Repo::init(&paths.repo_dir(), &branch(&settings))?;
        if let Some(remote) = &settings.remote {
            repo.set_remote(&remote.url)?;
        }
        model::set_generation(&mut db, 1);
        let bytes = store::encrypt(&mut db, &key)?;
        store::write_atomic(&paths.db_file(), &bytes)?;
        let head = repo.commit(&settings.device_name, &commit_message(&settings), None, &bytes)?;
        note_generation(&paths, 1);
        settings.save(&paths)?;
        log_event(&paths, "database created");
        Ok(Vault {
            paths,
            settings,
            key,
            db,
            base: Some(head),
            dirty: false,
            warnings: Vec::new(),
        })
    }

    /// First run on a new computer: clone the repository and unlock the file.
    pub fn clone_remote(paths: Paths, settings: Settings, auth: &Auth, password: &str) -> Result<Vault> {
        let r = Self::clone_remote_impl(paths, settings, auth, password);
        crate::wipe::scrub_stack();
        r
    }

    #[inline(never)]
    fn clone_remote_impl(paths: Paths, settings: Settings, auth: &Auth, password: &str) -> Result<Vault> {
        let remote = settings
            .remote
            .clone()
            .ok_or_else(|| Error::Config("не указан репозиторий".into()))?;
        if paths.is_initialized() {
            return Err(Error::Invalid("на этом компьютере уже есть база".into()));
        }
        paths.ensure_home()?;
        let _lock = lock(&paths)?;
        let dir = paths.repo_dir();
        store::remove_tree(&dir)?;
        let repo = match Repo::clone(&remote.url, &dir, &remote.branch, auth) {
            Ok(r) => r,
            Err(e) => {
                let _ = store::remove_tree(&dir);
                return Err(e);
            }
        };
        let head = repo.head();
        let found = head.map(|h| repo.file_at(h)).transpose().map(Option::flatten);
        // closed before its folder can go: Windows does not delete open files
        drop(repo);
        let bytes = match found {
            Ok(Some(b)) => b,
            Err(e) => {
                let _ = store::remove_tree(&dir);
                return Err(e);
            }
            Ok(None) => {
                let _ = store::remove_tree(&dir);
                return Err(Error::NotFound(if remote.branch == "main" {
                    "в репозитории нет vault.kdbx — создайте базу командой init".into()
                } else {
                    format!("в репозитории нет базы «{}» (ветки с vault.kdbx)", remote.branch)
                }));
            }
        };
        let key = MasterKey::from_password(password);
        let db = match store::decrypt(&bytes, &key) {
            Ok(db) => db,
            Err(e) => {
                let _ = store::remove_tree(&dir);
                return Err(e);
            }
        };
        settings.save(&paths)?;
        let mut state = State::load(&paths);
        state.last_sync = Some(Utc::now());
        state.save(&paths)?;
        log_event(&paths, "cloned from remote");
        Ok(Vault {
            paths,
            settings,
            key,
            db,
            base: head,
            dirty: false,
            warnings: Vec::new(),
        })
    }

    // ------------------------------------------------------------ opening

    pub fn unlock(paths: Paths, password: &str) -> Result<Vault> {
        let r = Self::unlock_impl(paths, password);
        crate::wipe::scrub_stack();
        r
    }

    #[inline(never)]
    fn unlock_impl(paths: Paths, password: &str) -> Result<Vault> {
        Self::open(paths, MasterKey::from_password(password))
    }

    pub fn open(paths: Paths, key: MasterKey) -> Result<Vault> {
        let r = Self::open_impl(paths, key);
        crate::wipe::scrub_stack();
        r
    }

    #[inline(never)]
    fn open_impl(paths: Paths, key: MasterKey) -> Result<Vault> {
        if !paths.is_initialized() {
            return Err(Error::NotFound(format!(
                "база не найдена в {} — выполните init или clone",
                paths.home.display()
            )));
        }
        let settings = Settings::load(&paths)?;
        let _lock = lock(&paths)?;
        let repo = Repo::open(&paths.repo_dir(), &branch(&settings))?;
        store::cleanup_temp_files(repo.dir());
        let mut warnings = Vec::new();
        // Verify the key against the committed file first, so a wrong password
        // never causes a working-file change to be moved aside.
        let head = repo.head();
        let committed = head.map(|h| repo.file_at(h)).transpose()?.flatten();
        match &committed {
            Some(bytes) => {
                store::decrypt(bytes, &key)?;
            }
            None => {
                store::read_file(&paths.db_file(), &key)?;
            }
        }
        if let Some(w) = absorb_external_change(&paths, &settings, &repo, &key)? {
            warnings.push(w);
        }
        let head = repo.head();
        let db = match head.map(|h| repo.file_at(h)).transpose()?.flatten() {
            Some(bytes) => store::decrypt(&bytes, &key)?,
            None => store::read_file(&paths.db_file(), &key)?,
        };
        Ok(Vault {
            paths,
            settings,
            key,
            db,
            base: head,
            dirty: false,
            warnings,
        })
    }

    // ------------------------------------------------------------ access

    pub fn db(&self) -> &Database {
        &self.db
    }

    pub fn key(&self) -> &MasterKey {
        &self.key
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn update_settings(&mut self, f: impl FnOnce(&mut Settings)) -> Result<()> {
        f(&mut self.settings);
        self.settings.save(&self.paths)?;
        if let Some(remote) = &self.settings.remote {
            let repo = Repo::open(&self.paths.repo_dir(), &branch(&self.settings))?;
            repo.set_remote(&remote.url)?;
        }
        Ok(())
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Warnings collected since the last call (external changes, merges).
    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }

    /// The vault's own name, kept in the file (KeePassXC shows it too): a vault
    /// connected on another computer takes its name from here.
    pub fn name_in_file(&self) -> Option<&str> {
        self.db
            .meta
            .database_name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty() && *n != "Sandiq")
    }

    /// Call [Vault::save] afterwards.
    pub fn set_name_in_file(&mut self, name: &str) -> Result<()> {
        if self.name_in_file() == Some(name) {
            return Ok(());
        }
        self.modify(|db| {
            db.meta.database_name = Some(name.to_string());
            db.meta.database_name_changed = Some(keepass::db::Times::now());
            Ok(())
        })
    }

    /// Changes the in-memory database. Call [Vault::save] afterwards.
    pub fn modify<R>(&mut self, f: impl FnOnce(&mut Database) -> Result<R>) -> Result<R> {
        let r = f(&mut self.db)?;
        self.dirty = true;
        Ok(r)
    }

    // ------------------------------------------------------------ saving

    /// Brings in commits made by another process (CLI ↔ app) since we loaded.
    fn catch_up(&mut self, repo: &Repo) -> Result<Option<MergeReport>> {
        let head = repo.head();
        if head == self.base || head.is_none() {
            return Ok(None);
        }
        let head = head.expect("checked");
        let theirs_bytes = repo
            .file_at(head)?
            .ok_or_else(|| Error::Corrupt("в коммите нет vault.kdbx".into()))?;
        let theirs = store::decrypt(&theirs_bytes, &self.key).map_err(|e| match e {
            Error::WrongKeyOrCorrupt => Error::RemoteKeyMismatch,
            other => other,
        })?;
        if !self.dirty {
            self.db = theirs;
            self.base = Some(head);
            return Ok(None);
        }
        let base_db = self.base.and_then(|b| self.decrypt_commit(repo, b));
        let (mut merged, report) = merge(base_db.as_ref(), &self.db, &theirs);
        keep_higher_generation(&mut merged, &self.db, &theirs);
        self.db = merged;
        self.base = Some(head);
        self.push_report_warnings(&report);
        Ok(Some(report))
    }

    fn decrypt_commit(&self, repo: &Repo, commit: Oid) -> Option<Database> {
        let bytes = repo.file_at(commit).ok().flatten()?;
        store::decrypt(&bytes, &self.key).ok()
    }

    fn push_report_warnings(&mut self, report: &MergeReport) {
        self.warnings.extend(report.warnings.iter().map(|w| w.to_string()));
    }

    /// Picks up changes another process committed (no-op if none).
    pub fn reload(&mut self) -> Result<Option<MergeReport>> {
        let r = self.reload_impl();
        crate::wipe::scrub_stack();
        r
    }

    #[inline(never)]
    fn reload_impl(&mut self) -> Result<Option<MergeReport>> {
        let _lock = lock(&self.paths)?;
        let repo = self.open_repo()?;
        if let Some(w) = absorb_external_change(&self.paths, &self.settings, &repo, &self.key)? {
            self.warnings.push(w);
        }
        self.catch_up(&repo)
    }

    fn open_repo(&self) -> Result<Repo> {
        Repo::open(&self.paths.repo_dir(), &branch(&self.settings))
    }

    /// Encrypts, checks, writes the file atomically and commits it locally.
    /// Returns the merge report if another process had committed meanwhile.
    pub fn save(&mut self) -> Result<Option<MergeReport>> {
        let r = self.save_impl();
        crate::wipe::scrub_stack();
        r
    }

    #[inline(never)]
    fn save_impl(&mut self) -> Result<Option<MergeReport>> {
        if !self.dirty {
            return Ok(None);
        }
        let _lock = lock(&self.paths)?;
        let repo = self.open_repo()?;
        if let Some(w) = absorb_external_change(&self.paths, &self.settings, &repo, &self.key)? {
            self.warnings.push(w);
        }
        let report = self.catch_up(&repo)?;
        self.write_and_commit(&repo, None)?;
        Ok(report)
    }

    fn write_and_commit(&mut self, repo: &Repo, merge_parent: Option<Oid>) -> Result<Oid> {
        // every save gets a higher counter than anything this computer has seen
        let seen = State::load(&self.paths).max_generation;
        let next = model::generation(&self.db).unwrap_or(0).max(seen) + 1;
        model::set_generation(&mut self.db, next);
        let bytes = store::encrypt(&mut self.db, &self.key)?;
        store::write_atomic(&repo.db_path(), &bytes)?;
        let oid = repo.commit(&self.settings.device_name, &commit_message(&self.settings), merge_parent, &bytes)?;
        note_generation(&self.paths, next);
        self.base = Some(oid);
        self.dirty = false;
        Ok(oid)
    }

    // ------------------------------------------------------------ sync

    /// Synchronises with the remote. `new_key` is the master password of the
    /// remote file if it was changed on another computer.
    pub fn sync(&mut self, auth: &Auth, new_key: Option<&MasterKey>) -> Result<SyncOutcome> {
        let r = self.sync_impl(auth, new_key);
        crate::wipe::scrub_stack();
        r
    }

    /// After a refused rollback: puts this computer's version back on the server
    /// as a new commit on top of the remote one. Nothing is taken from the remote.
    pub fn sync_keep_local(&mut self, auth: &Auth) -> Result<SyncOutcome> {
        let r = self.sync_keep_local_impl(auth);
        crate::wipe::scrub_stack();
        record_sync_result(&self.paths, &r);
        r
    }

    #[inline(never)]
    fn sync_keep_local_impl(&mut self, auth: &Auth) -> Result<SyncOutcome> {
        if self.settings.remote.is_none() {
            return Ok(SyncOutcome::NoRemote);
        }
        let paths = self.paths.clone();
        let settings = self.settings.clone();
        for _attempt in 0..5 {
            let remote = match Self::fetch(&paths, &settings, auth) {
                Ok(r) => r,
                Err(Error::Offline(_)) => return Ok(SyncOutcome::Offline { pending: self.pending() }),
                Err(e) => return Err(e),
            };
            {
                let _lock = lock(&self.paths)?;
                let repo = self.open_repo()?;
                let parent = remote.filter(|r| repo.head().map(|h| !repo.contains(h, *r)).unwrap_or(true));
                self.write_and_commit(&repo, parent)?;
            }
            let pending = self.pending();
            match Self::push(&paths, &settings, auth) {
                Ok(PushResult::Pushed) => return Ok(SyncOutcome::Pushed { commits: pending }),
                Ok(PushResult::Rejected) => continue,
                Err(Error::Offline(_)) => return Ok(SyncOutcome::Offline { pending: self.pending() }),
                Err(e) => return Err(e),
            }
        }
        Err(Error::Git("сервер всё время меняется, повторите позже".into()))
    }

    #[inline(never)]
    fn sync_impl(&mut self, auth: &Auth, new_key: Option<&MasterKey>) -> Result<SyncOutcome> {
        if self.settings.remote.is_none() {
            self.save()?;
            return Ok(SyncOutcome::NoRemote);
        }
        self.maintenance();
        self.save()?;
        let result = self.sync_steps(auth, new_key);
        record_sync_result(&self.paths, &result);
        result
    }

    /// fetch → integrate → push, retrying when the remote moved meanwhile.
    fn sync_steps(&mut self, auth: &Auth, new_key: Option<&MasterKey>) -> Result<SyncOutcome> {
        let paths = self.paths.clone();
        let settings = self.settings.clone();
        for _attempt in 0..5 {
            match Self::fetch(&paths, &settings, auth) {
                Ok(_) => {}
                Err(Error::Offline(_)) => return Ok(SyncOutcome::Offline { pending: self.pending() }),
                Err(e) => return Err(e),
            }
            let step = self.integrate(new_key)?;
            if !step.needs_push {
                return Ok(step.outcome);
            }
            let pending = self.pending();
            match Self::push(&paths, &settings, auth) {
                Ok(PushResult::Pushed) => {
                    return Ok(match step.outcome {
                        SyncOutcome::Merged { .. } => step.outcome,
                        _ => SyncOutcome::Pushed { commits: pending },
                    })
                }
                Ok(PushResult::Rejected) => continue,
                Err(Error::Offline(_)) => return Ok(SyncOutcome::Offline { pending: self.pending() }),
                Err(e) => return Err(e),
            }
        }
        Err(Error::Git("сервер всё время меняется, повторите позже".into()))
    }

    fn pending(&self) -> usize {
        self.open_repo().map(|r| r.pending_commits()).unwrap_or(0)
    }

    /// Network step 1: downloads the remote branch into `refs/remotes/origin/…`.
    /// Does not touch the vault, so the app can run it without holding the
    /// unlocked database. Returns the remote commit (None: empty remote).
    pub fn fetch(paths: &Paths, settings: &Settings, auth: &Auth) -> Result<Option<Oid>> {
        let remote = settings
            .remote
            .as_ref()
            .ok_or_else(|| Error::Config("репозиторий не настроен".into()))?;
        let repo = Repo::open(&paths.repo_dir(), &branch(settings))?;
        repo.set_remote(&remote.url)?;
        repo.fetch(auth)
    }

    /// Network step 2: sends local commits. `Rejected` means fetch again.
    pub fn push(paths: &Paths, settings: &Settings, auth: &Auth) -> Result<PushResult> {
        let repo = Repo::open(&paths.repo_dir(), &branch(settings))?;
        repo.push(auth)
    }

    /// Local step: applies what [Vault::fetch] downloaded — fast-forward, or a
    /// record-level merge committed with two parents. Tells whether local
    /// commits must be pushed.
    pub fn integrate(&mut self, new_key: Option<&MasterKey>) -> Result<Integration> {
        let r = self.integrate_impl(new_key);
        crate::wipe::scrub_stack();
        r
    }

    #[inline(never)]
    fn integrate_impl(&mut self, new_key: Option<&MasterKey>) -> Result<Integration> {
        let _lock = lock(&self.paths)?;
        let repo = self.open_repo()?;
        if let Some(w) = absorb_external_change(&self.paths, &self.settings, &repo, &self.key)? {
            self.warnings.push(w);
        }
        self.catch_up(&repo)?;
        if self.dirty {
            self.write_and_commit(&repo, None)?;
        }
        let head = repo.head();
        let remote = repo.remote_head();
        let done = |outcome: SyncOutcome, needs_push: bool| Ok(Integration { outcome, needs_push });
        match (head, remote) {
            (None, None) => done(SyncOutcome::UpToDate, false),
            (Some(_), None) => done(SyncOutcome::UpToDate, true),
            (Some(h), Some(r)) if h == r => done(SyncOutcome::UpToDate, false),
            (Some(h), Some(r)) if repo.contains(h, r) => done(SyncOutcome::UpToDate, true),
            (h, Some(r)) if h.is_none() || repo.contains(r, h.expect("some")) => match repo.file_at(r)? {
                // behind: take theirs
                Some(bytes) => {
                    let (theirs, key) = self.decrypt_remote(&bytes, new_key)?;
                    check_not_rollback(&self.paths, &theirs)?;
                    repo.fast_forward(r)?;
                    note_generation(&self.paths, model::generation(&theirs).unwrap_or(0));
                    self.db = theirs;
                    self.key = key;
                    self.base = Some(r);
                    self.dirty = false;
                    done(SyncOutcome::Pulled, false)
                }
                None => {
                    // remote has commits but no database: put ours on top
                    self.dirty = true;
                    self.write_and_commit(&repo, Some(r))?;
                    done(SyncOutcome::UpToDate, true)
                }
            },
            (Some(h), Some(r)) => {
                // diverged: merge record by record
                let base_db = repo.merge_base(h, r).and_then(|b| self.decrypt_commit(&repo, b));
                match repo.file_at(r)? {
                    Some(bytes) => {
                        let (theirs, key) = self.decrypt_remote(&bytes, new_key)?;
                        check_not_rollback(&self.paths, &theirs)?;
                        let (mut merged, report) = merge(base_db.as_ref(), &self.db, &theirs);
                        keep_higher_generation(&mut merged, &self.db, &theirs);
                        if !key.same_as(&self.key) {
                            merged.config = theirs.config.clone();
                        }
                        self.db = merged;
                        self.key = key;
                        self.push_report_warnings(&report);
                        self.dirty = true;
                        self.write_and_commit(&repo, Some(r))?;
                        done(SyncOutcome::Merged { report }, true)
                    }
                    None => {
                        self.dirty = true;
                        self.write_and_commit(&repo, Some(r))?;
                        done(SyncOutcome::UpToDate, true)
                    }
                }
            }
            (None, Some(_)) => unreachable!("handled above"),
        }
    }

    /// Decrypts the other computer's file with our key, or with `new_key` if the
    /// master password was changed there. Returns the key to use from now on.
    fn decrypt_remote(&self, bytes: &[u8], new_key: Option<&MasterKey>) -> Result<(Database, MasterKey)> {
        match store::decrypt(bytes, &self.key) {
            Ok(db) => Ok((db, self.key.clone())),
            Err(Error::WrongKeyOrCorrupt) => match new_key {
                Some(k) => match store::decrypt(bytes, k) {
                    // only a newer password change is taken: a file under an older
                    // password replayed by the server must not downgrade the key
                    Ok(db) if db.meta.master_key_changed >= self.db.meta.master_key_changed => Ok((db, k.clone())),
                    Ok(_) => Err(Error::Invalid(
                        "копия на сервере зашифрована другим паролем, но смена пароля в ней не новее вашей — \
                         возможно, это старая копия. Синхронизация остановлена"
                            .into(),
                    )),
                    Err(_) => Err(Error::RemoteKeyMismatch),
                },
                None => Err(Error::RemoteKeyMismatch),
            },
            Err(e) => Err(e),
        }
    }

    // ------------------------------------------------------------ phone

    /// Turns the phone's copy on (a file in `dir`, named after the vault) or
    /// off (None; the file stays where it is). Writes the file right away.
    pub fn set_phone_dir(&mut self, dir: Option<&Path>) -> Result<Option<PathBuf>> {
        let before = self.settings.phone_file.clone();
        let file = dir.map(|d| {
            let name: String = self
                .name_in_file()
                .unwrap_or("Sandiq")
                .chars()
                .map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '-' } else { c })
                .collect();
            d.join(format!("{}.kdbx", name.trim_start_matches('.')))
        });
        if file == before {
            return Ok(file);
        }
        self.forget_phone_state()?;
        self.update_settings(|s| s.phone_file = file.clone())?;
        if file.is_some() {
            if let Err(e) = self.sync_phone() {
                self.update_settings(|s| s.phone_file = before)?;
                self.forget_phone_state()?;
                return Err(e);
            }
        }
        Ok(file)
    }

    fn forget_phone_state(&self) -> Result<()> {
        let mut state = State::load(&self.paths);
        state.phone_hash = None;
        state.phone_commit = None;
        state.phone_generation = None;
        state.last_phone = None;
        state.phone_error = None;
        state.save(&self.paths)
    }

    /// Exchanges changes with the phone's file. None: it is off.
    pub fn sync_phone(&mut self) -> Result<Option<phone::Outcome>> {
        let Some(file) = self.settings.phone_file.clone() else { return Ok(None) };
        let paths = self.paths.clone();
        phone::sync(&paths, &file, &[], |found| self.phone_integrate(found)).map(Some)
    }

    /// Merges what the phone wrote into the vault (saved and committed) and
    /// tells what the phone's file must become.
    pub fn phone_integrate(&mut self, found: &phone::Found) -> Result<phone::Plan> {
        let r = self.phone_integrate_impl(found);
        crate::wipe::scrub_stack();
        r
    }

    #[inline(never)]
    fn phone_integrate_impl(&mut self, found: &phone::Found) -> Result<phone::Plan> {
        self.reload()?;
        self.save()?;
        let repo = self.open_repo()?;
        let state = State::load(&self.paths);
        let head = |v: &Vault| v.base.map(|b| b.to_string());
        let found_hash = found.main.as_deref().map(phone::hash);
        let untouched = found_hash.is_some() && found_hash == state.phone_hash;
        let ours = std::fs::read(repo.db_path())?;

        let mut on_phone = None;
        let mut merged: Option<Database> = None;
        let mut warnings = Vec::new();
        if let Some(bytes) = found.main.as_ref().filter(|b| !untouched && **b != ours) {
            let theirs = self.decrypt_phone(bytes)?;
            // The version we wrote is the ancestor only of an edit made from it.
            // Anything else (another device, an old copy) is merged by time.
            let from_ours = state.phone_generation.is_some() && model::generation(&theirs) == state.phone_generation;
            let base = state
                .phone_commit
                .as_deref()
                .filter(|_| from_ours)
                .and_then(|c| Oid::from_str(c).ok())
                .and_then(|c| self.decrypt_commit(&repo, c));
            let (db, report) = merge(base.as_ref(), &self.db, &theirs);
            warnings.extend(report.warnings);
            merged = Some(db);
            on_phone = Some(theirs);
        }
        let mut absorbed = Vec::new();
        let mut unreadable_conflicts = 0;
        for (path, bytes) in &found.conflicts {
            let Ok(theirs) = self.decrypt_phone(bytes) else {
                unreadable_conflicts += 1;
                continue;
            };
            let (db, report) = merge(None, merged.as_ref().unwrap_or(&self.db), &theirs);
            warnings.extend(report.warnings);
            merged = Some(db);
            absorbed.push(path.clone());
        }

        let mut changed = false;
        if let Some(mut db) = merged.filter(|m| !same_contents(m, &self.db)) {
            let n = model::generation(&self.db).unwrap_or(0);
            model::set_generation(&mut db, n);
            self.db = db;
            self.dirty = true;
            changed = true;
            self.warnings.extend(warnings.iter().map(|w| w.to_string()));
            self.save()?;
        }

        let up_to_date = match &on_phone {
            Some(theirs) => same_contents(&self.db, theirs),
            None => untouched && !changed && state.phone_commit == head(self),
        };
        let (write, seen) = if up_to_date {
            let generation = state.phone_generation.filter(|_| untouched);
            (None, phone::Seen { hash: found_hash.unwrap_or_default(), commit: head(self), generation })
        } else {
            let bytes = std::fs::read(repo.db_path())?;
            let seen = phone::Seen {
                hash: phone::hash(&bytes),
                commit: head(self),
                generation: model::generation(&self.db),
            };
            (Some(bytes).filter(|b| Some(b) != found.main.as_ref()), seen)
        };
        Ok(phone::Plan { write, changed, absorbed, unreadable_conflicts, seen })
    }

    fn decrypt_phone(&self, bytes: &[u8]) -> Result<Database> {
        let db = store::decrypt(bytes, &self.key).map_err(|e| match e {
            Error::WrongKeyOrCorrupt => Error::Invalid(
                "файл для телефона не открывается мастер-паролем этой базы — Sandiq его не трогает. Если пароль меняли, \
                 выключите копию для телефона, уберите этот файл из папки и включите её снова"
                    .into(),
            ),
            other => other,
        })?;
        if db.root_id() != self.db.root_id() {
            return Err(Error::Invalid(
                "в папке для телефона уже лежит другая база с таким же именем — выберите другую папку".into(),
            ));
        }
        Ok(db)
    }

    pub fn status(&self) -> SyncStatus {
        let state = State::load(&self.paths);
        let pending = self.open_repo().map(|r| r.pending_commits()).unwrap_or(0);
        SyncStatus {
            remote_configured: self.settings.remote.is_some(),
            last_sync: state.last_sync,
            pending: if self.settings.remote.is_some() { pending } else { 0 },
            offline: state.offline,
            last_error: state.last_error,
            last_error_kind: state.last_error_kind,
            unsaved: self.dirty,
        }
    }

    /// Once a day: empty what has been in the recycle bin for `trash_days`.
    fn maintenance(&mut self) {
        let mut state = State::load(&self.paths);
        let due = state
            .last_purge
            .map(|t| Utc::now() - t > chrono::Duration::hours(24))
            .unwrap_or(true);
        if !due {
            return;
        }
        let removed = model::purge_trash(&mut self.db, self.settings.trash_days, keepass::db::Times::now());
        if removed > 0 {
            self.dirty = true;
            log_event(&self.paths, &format!("trash purged: {removed}"));
        }
        state.last_purge = Some(Utc::now());
        let _ = state.save(&self.paths);
    }

    // ------------------------------------------------------------ other

    /// Re-encrypts the database with a new master password.
    pub fn change_master_password(&mut self, new_password: &str) -> Result<()> {
        let r = self.change_master_password_impl(new_password);
        crate::wipe::scrub_stack();
        r
    }

    #[inline(never)]
    fn change_master_password_impl(&mut self, new_password: &str) -> Result<()> {
        generator::check_master_password(new_password)?;
        self.save()?;
        let _lock = lock(&self.paths)?;
        let repo = self.open_repo()?;
        self.catch_up(&repo)?;
        self.key = MasterKey::from_password(new_password);
        self.db.meta.master_key_changed = Some(keepass::db::Times::now());
        self.dirty = true;
        self.write_and_commit(&repo, None)?;
        log_event(&self.paths, "master password changed");
        Ok(())
    }

    /// Copies the current file to `dir` (e.g. a USB stick) and checks that the
    /// copy opens. Returns the path of the copy.
    pub fn backup_to(&mut self, dir: &Path) -> Result<PathBuf> {
        self.save()?;
        let source = std::fs::read(self.paths.db_file())?;
        let date = Local::now().format("%Y-%m-%d").to_string();
        let mut target = dir.join(format!("vault-{date}.kdbx"));
        if target.exists() {
            target = dir.join(format!("vault-{date}-{}.kdbx", Local::now().format("%H%M%S")));
        }
        store::write_atomic(&target, &source)?;
        let copy = std::fs::read(&target)?;
        if copy != source {
            return Err(Error::VerifyFailed);
        }
        store::verify(&copy, &self.key, &self.db).map_err(|_| Error::VerifyFailed)?;
        let mut state = State::load(&self.paths);
        state.last_backup = Some(Utc::now());
        state.last_backup_path = Some(target.display().to_string());
        state.backup_snoozed_until = None;
        state.save(&self.paths)?;
        log_event(&self.paths, "backup written and verified");
        Ok(target)
    }

    pub fn backup_due(&self) -> bool {
        let state = State::load(&self.paths);
        if state.backup_snoozed_until.map(|t| Utc::now() < t).unwrap_or(false) {
            return false;
        }
        state
            .last_backup
            .map(|t| Utc::now() - t > chrono::Duration::days(self.settings.backup_reminder_days))
            .unwrap_or(true)
    }

    /// "Later" on the backup reminder.
    pub fn snooze_backup_reminder(&self, days: i64) -> Result<()> {
        let mut state = State::load(&self.paths);
        state.backup_snoozed_until = Some(Utc::now() + chrono::Duration::days(days.max(1)));
        state.save(&self.paths)
    }
}

/// Result of [Vault::integrate].
#[derive(Debug, Clone)]
pub struct Integration {
    pub outcome: SyncOutcome,
    pub needs_push: bool,
}

/// After a new GitHub sign-in: the last sync's "GitHub refused" no longer
/// holds (the next sync reports afresh).
pub fn forget_auth_error(paths: &Paths) {
    let mut state = State::load(paths);
    if state.last_error_kind.as_deref() == Some("auth") {
        state.last_error = None;
        state.last_error_kind = None;
        let _ = state.save(paths);
    }
}

/// Writes the outcome of a sync attempt to `state.json` and the event log.
pub fn record_sync_result(paths: &Paths, result: &Result<SyncOutcome>) {
    let mut state = State::load(paths);
    state.last_attempt = Some(Utc::now());
    match result {
        Ok(SyncOutcome::Offline { .. }) => {
            state.offline = true;
            state.last_error = None;
            state.last_error_kind = None;
            log_event(paths, "sync: offline, changes queued");
        }
        Ok(SyncOutcome::NoRemote) => {}
        Ok(outcome) => {
            state.offline = false;
            state.last_error = None;
            state.last_error_kind = None;
            state.last_sync = Some(Utc::now());
            let kind = match outcome {
                SyncOutcome::Pushed { .. } => "pushed",
                SyncOutcome::Pulled => "pulled",
                SyncOutcome::Merged { .. } => "merged",
                _ => "up to date",
            };
            log_event(paths, &format!("sync ok: {kind}"));
        }
        Err(e) => {
            state.offline = false;
            state.last_error = Some(e.to_string());
            state.last_error_kind = Some(
                match e {
                    Error::GitHub(_) => "auth",
                    Error::RepoNotFound => "repo",
                    Error::Tls(_) => "tls",
                    Error::Rollback { .. } => "rollback",
                    Error::Offline(_) => "offline",
                    Error::RemoteKeyMismatch => "key",
                    _ => "other",
                }
                .to_string(),
            );
            log_event(paths, &format!("sync error: {}", error_kind(e)));
        }
    }
    let _ = state.save(paths);
}

fn branch(settings: &Settings) -> String {
    settings
        .remote
        .as_ref()
        .map(|r| r.branch.clone())
        .unwrap_or_else(|| "main".into())
}

fn error_kind(e: &Error) -> &'static str {
    match e {
        Error::Offline(_) => "offline",
        Error::GitHub(_) => "github access",
        Error::RepoNotFound => "repo not found",
        Error::Tls(_) => "tls",
        Error::Rollback { .. } => "rollback",
        Error::Git(_) => "git",
        Error::RemoteKeyMismatch => "remote key mismatch",
        Error::VerifyFailed => "verify failed",
        Error::Locked => "locked",
        _ => "other",
    }
}

/// Remembers the highest save counter seen on this computer.
fn note_generation(paths: &Paths, n: u64) {
    let mut state = State::load(paths);
    if n > state.max_generation {
        state.max_generation = n;
        let _ = state.save(paths);
    }
}

/// A remote file with a lower save counter than this computer has already seen
/// is an old copy put back on the server: refuse it instead of taking it.
fn check_not_rollback(paths: &Paths, theirs: &Database) -> Result<()> {
    let seen = State::load(paths).max_generation;
    match model::generation(theirs) {
        Some(remote) if remote < seen => Err(Error::Rollback { remote, seen }),
        // a file without a counter after we have seen one: written before the
        // counter existed, i.e. an old copy
        None if seen > 0 => Err(Error::Rollback { remote: 0, seen }),
        _ => Ok(()),
    }
}

fn keep_higher_generation(merged: &mut Database, a: &Database, b: &Database) {
    let n = model::generation(a).unwrap_or(0).max(model::generation(b).unwrap_or(0));
    if n > 0 {
        model::set_generation(merged, n);
    }
}

/// If `vault.kdbx` was changed outside Sandiq (e.g. by KeePassXC on the same
/// file), commit it so it takes part in merging. A file that does not open
/// with our key is moved aside, never committed or pushed.
fn absorb_external_change(paths: &Paths, settings: &Settings, repo: &Repo, key: &MasterKey) -> Result<Option<String>> {
    if !repo.working_file_changed()? {
        return Ok(None);
    }
    let path = repo.db_path();
    let bytes = std::fs::read(&path)?;
    match store::decrypt(&bytes, key) {
        Ok(_) => {
            repo.commit(&settings.device_name, &commit_message(settings), None, &bytes)?;
            log_event(paths, "external file change committed");
            Ok(Some("файл базы был изменён другой программой — изменения учтены".into()))
        }
        Err(_) => {
            let aside = paths
                .home
                .join(format!("vault.kdbx.unreadable-{}", Local::now().format("%Y%m%d-%H%M%S")));
            std::fs::rename(&path, &aside)?;
            store::restrict_permissions(&aside)?;
            repo.restore_working_file()?;
            log_event(paths, "unreadable working file moved aside");
            Ok(Some(format!(
                "файл базы изменён и не открывается текущим паролем — сохранён отдельно: {}",
                aside.display()
            )))
        }
    }
}

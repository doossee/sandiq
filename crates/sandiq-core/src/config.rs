//! Where things live on disk, settings, sync state and the event log.
//!
//! macOS: `~/Library/Application Support/Sandiq/`, Linux: `~/.local/share/Sandiq/`,
//! Windows: `%APPDATA%\Sandiq\`. `SANDIQ_HOME` overrides it (tests, portable use).
//!
//! ```text
//! Sandiq/
//!   repo/            git working copy: vault.kdbx, .gitattributes
//!   config.toml      settings (no secrets)
//!   state.json       last sync time, last error, last backup (no secrets)
//!   sandiq.log        events only: "sync ok", "push error 403"
//!   lock             held while the file / repository is being changed
//! ```

use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    error::{Error, Result},
    store,
};

pub const DB_FILE: &str = "vault.kdbx";

#[derive(Debug, Clone)]
pub struct Paths {
    pub home: PathBuf,
}

impl Paths {
    pub fn new(home: impl Into<PathBuf>) -> Self {
        Paths { home: home.into() }
    }

    /// `SANDIQ_HOME` or the platform data directory.
    pub fn from_env() -> Result<Self> {
        if let Some(h) = std::env::var_os("SANDIQ_HOME").filter(|h| !h.is_empty()) {
            return Ok(Paths::new(h));
        }
        let base = dirs::data_dir().ok_or_else(|| Error::Config("не найдена папка данных".into()))?;
        Ok(Paths::new(base.join("Sandiq")))
    }

    pub fn repo_dir(&self) -> PathBuf {
        self.home.join("repo")
    }
    pub fn db_file(&self) -> PathBuf {
        self.repo_dir().join(DB_FILE)
    }
    pub fn config_file(&self) -> PathBuf {
        self.home.join("config.toml")
    }
    pub fn state_file(&self) -> PathBuf {
        self.home.join("state.json")
    }
    pub fn log_file(&self) -> PathBuf {
        self.home.join("sandiq.log")
    }
    pub fn lock_file(&self) -> PathBuf {
        self.home.join("lock")
    }

    pub fn ensure_home(&self) -> Result<()> {
        fs::create_dir_all(&self.home)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&self.home, fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }

    pub fn is_initialized(&self) -> bool {
        self.db_file().exists()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RemoteConfig {
    /// `owner/repo` on GitHub, or any git URL (`file://`, `https://`).
    pub url: String,
    #[serde(default = "default_branch")]
    pub branch: String,
}

fn default_branch() -> String {
    "main".into()
}

/// A repository on this computer or a network share, not a web address:
/// `/srv/vault.git`, `file:///…`, and on Windows `C:\vault.git` or
/// `\\server\share\vault.git`.
pub fn is_local_path(s: &str) -> bool {
    s.starts_with('/') || s.starts_with("file://") || std::path::Path::new(s).is_absolute()
}

impl RemoteConfig {
    /// What a person may type as the repository: `owner/repo`, or the same as a
    /// `https://github.com/…` address. A local path or `file://` URL is allowed for
    /// tests and offline mirrors (no credentials are ever sent there). Anything
    /// else — other hosts, `http://`, SSH — is refused: the GitHub token must
    /// never be offered to a server that is not github.com.
    pub fn parse(input: &str) -> Result<Self> {
        let s = input.trim();
        if is_local_path(s) {
            return Ok(RemoteConfig {
                url: s.to_string(),
                branch: default_branch(),
            });
        }
        let slug = s
            .strip_prefix("https://github.com/")
            .or_else(|| s.strip_prefix("github.com/"))
            .unwrap_or(s)
            .trim_end_matches('/')
            .trim_end_matches(".git");
        let valid_part = |p: &str| {
            !p.is_empty()
                && p.len() <= 100
                && p != "."
                && p != ".."
                && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        };
        let refuse = || Error::Invalid("укажите репозиторий GitHub в виде «владелец/имя», например you/vault".into());
        if s.contains("://") && !s.starts_with("https://github.com/") {
            return Err(refuse());
        }
        let parts: Vec<&str> = slug.split('/').collect();
        if parts.len() == 2 && parts.iter().all(|p| valid_part(p)) {
            Ok(RemoteConfig::github(slug))
        } else {
            Err(refuse())
        }
    }

    pub fn github(owner_repo: &str) -> Self {
        RemoteConfig {
            url: format!("https://github.com/{}.git", owner_repo.trim().trim_end_matches(".git")),
            branch: default_branch(),
        }
    }

    /// `owner/repo` if this is a github.com remote.
    pub fn github_slug(&self) -> Option<String> {
        let rest = self
            .url
            .strip_prefix("https://github.com/")
            .or_else(|| self.url.strip_prefix("git@github.com:"))?;
        Some(rest.trim_end_matches(".git").trim_end_matches('/').to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Shown in commit messages ("MacBook Pro 2026-11-29 10:15").
    pub device_name: String,
    pub remote: Option<RemoteConfig>,
    /// Client ID of the GitHub App used for "Sign in with GitHub" (device flow).
    pub github_client_id: Option<String>,
    /// Minutes without input before the app locks: without input anywhere on
    /// the computer (on Linux where the desktop tells, GNOME and KDE), else
    /// without using Sandiq. 0: never.
    pub autolock_minutes: u64,
    /// The vault locks when the screen locks (sleep locks it always).
    pub lock_with_screen: bool,
    pub clipboard_seconds: u64,
    pub sync_interval_minutes: u64,
    pub sync_debounce_seconds: u64,
    pub trash_days: i64,
    pub backup_reminder_days: i64,
    /// Touch ID quick unlock expires after this many days (then master password).
    pub quick_unlock_days: i64,
    /// The app looks for a new version on GitHub once a day.
    pub check_updates: bool,
    /// The copy for a KeePass app on the phone, usually in iCloud Drive
    /// ([crate::phone]). None: off.
    pub phone_file: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            device_name: default_device_name(),
            remote: None,
            github_client_id: None,
            autolock_minutes: 10,
            lock_with_screen: true,
            clipboard_seconds: 30,
            sync_interval_minutes: 5,
            sync_debounce_seconds: 3,
            trash_days: 30,
            backup_reminder_days: 7,
            quick_unlock_days: 7,
            check_updates: true,
            phone_file: None,
        }
    }
}

pub fn default_device_name() -> String {
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("scutil").args(["--get", "ComputerName"]).output() {
            let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if out.status.success() && !name.is_empty() {
                return name;
            }
        }
    }
    gethostname::gethostname()
        .to_string_lossy()
        .trim_end_matches(".local")
        .to_string()
}

impl Settings {
    pub fn load(paths: &Paths) -> Result<Self> {
        match fs::read_to_string(paths.config_file()) {
            Ok(s) => toml::from_str(&s).map_err(|e| Error::Config(e.to_string())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        paths.ensure_home()?;
        let s = toml::to_string_pretty(self).map_err(|e| Error::Config(e.to_string()))?;
        store::write_atomic(&paths.config_file(), s.as_bytes())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub last_sync: Option<DateTime<Utc>>,
    pub last_attempt: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    /// "auth", "offline", "key", "other": lets the UI offer the right fix.
    pub last_error_kind: Option<String>,
    pub offline: bool,
    pub last_backup: Option<DateTime<Utc>>,
    /// Where the last verified backup was written.
    pub last_backup_path: Option<String>,
    /// "Later" on the backup reminder: do not remind before this time.
    pub backup_snoozed_until: Option<DateTime<Utc>>,
    pub last_purge: Option<DateTime<Utc>>,
    /// Highest save counter (`Sandiq.Generation` inside the encrypted file) seen
    /// or written on this computer. A remote file below it is a rollback.
    #[serde(default)]
    pub max_generation: u64,
    /// The phone's file as this computer last left or read it ([crate::phone]).
    pub phone_hash: Option<String>,
    pub phone_commit: Option<String>,
    pub phone_generation: Option<u64>,
    pub last_phone: Option<DateTime<Utc>>,
    pub phone_error: Option<String>,
}

impl State {
    pub fn load(paths: &Paths) -> Self {
        fs::read(paths.state_file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        paths.ensure_home()?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| Error::Config(e.to_string()))?;
        store::write_atomic(&paths.state_file(), &bytes)
    }
}

/// Appends an event line to the log. Callers must never pass secrets or entry
/// names; only events like "sync ok" or "push error 403".
pub fn log_event(paths: &Paths, event: &str) {
    let _ = (|| -> std::io::Result<()> {
        fs::create_dir_all(&paths.home)?;
        let path = paths.log_file();
        if fs::metadata(&path).map(|m| m.len() > 512 * 1024).unwrap_or(false) {
            let _ = fs::rename(&path, paths.home.join("sandiq.log.1"));
        }
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut f = options.open(&path)?;
        writeln!(f, "{} {}", Utc::now().format("%Y-%m-%dT%H:%M:%SZ"), event.replace('\n', " "))
    })();
}

/// An exclusive lock on the Sandiq folder, released on drop. Keeps the app and
/// the CLI from writing the file or the repository at the same time.
pub struct DirLock {
    _file: File,
}

impl DirLock {
    pub fn acquire(paths: &Paths, timeout: Duration) -> Result<Self> {
        paths.ensure_home()?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(paths.lock_file())?;
        let start = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(DirLock { _file: file }),
                Err(std::fs::TryLockError::WouldBlock) => {
                    if start.elapsed() > timeout {
                        return Err(Error::Locked);
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
            }
        }
    }
}

pub fn path_display(p: &Path) -> String {
    p.display().to_string()
}

#[cfg(test)]
mod remote_tests {
    use super::RemoteConfig;

    #[test]
    fn only_github_repositories_are_accepted() {
        for ok in ["you/vault", " you/vault ", "https://github.com/you/vault", "https://github.com/you/vault.git", "github.com/you/vault/", "a-b_c.d/x.y"] {
            assert_eq!(RemoteConfig::parse(ok).unwrap().url, format!("https://github.com/{}.git", ok.trim().trim_start_matches("https://github.com/").trim_start_matches("github.com/").trim_end_matches('/').trim_end_matches(".git")), "{ok}");
        }
        for bad in [
            "http://github.com/you/vault",
            "https://github.com.evil.io/you/vault",
            "https://gitlab.com/you/vault",
            "https://user:pw@github.com/you/vault",
            "git@github.com:you/vault.git",
            "you/vault/extra",
            "you",
            "../x",
            "you/..",
            "you/va ult",
            "",
        ] {
            assert!(RemoteConfig::parse(bad).is_err(), "{bad}");
        }
        assert!(RemoteConfig::parse("/tmp/remote.git").is_ok());
        assert!(RemoteConfig::parse("file:///tmp/remote.git").is_ok());
        // a folder on Windows; elsewhere such a name is not a path and not a repository
        for windows in [r"C:\Users\me\remote.git", r"\\nas\backup\vault.git", "D:/vault.git"] {
            assert_eq!(RemoteConfig::parse(windows).is_ok(), cfg!(windows), "{windows}");
        }
    }
}

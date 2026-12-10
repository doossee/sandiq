//! GitHub sign-in and token storage.
//!
//! Three ways to give Sandiq access to the vault repository:
//!
//! 1. **Sign in with GitHub** through the public GitHub App "Sandiq Sync"
//!    (the default): OAuth device flow, then the person installs the app on the
//!    vault repository alone. The app has one permission, "Contents: Read and
//!    write", so the token reaches that repository and nothing else (a classic
//!    OAuth App cannot be limited to one repository). The app's owner could
//!    mint tokens for the repositories it is installed on: the vault file is
//!    encrypted, but whoever does not want that trust uses 2 or 3.
//! 2. The same flow through a GitHub App the person registers themselves
//!    (its Client ID is saved in the settings).
//! 3. A **fine-grained personal access token** with "Contents: Read and write"
//!    on the vault repository only.
//!
//! The token is kept in the OS credential store (macOS Keychain). Only
//! `github.com` and `api.github.com` are ever contacted.

use std::{sync::Mutex, time::Duration};

use serde::Deserialize;
use zeroize::Zeroizing;

use crate::error::{Error, Result};

/// The token's item in the OS credential store.
pub const KEYRING_SERVICE: &str = "Sandiq";
pub const KEYRING_ACCOUNT: &str = "github-token";
const USER_AGENT: &str = "Sandiq-password-manager";

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent(USER_AGENT)
        .build()
        .into()
}

fn net_error(e: ureq::Error) -> Error {
    match e {
        ureq::Error::StatusCode(401) => Error::GitHub("токен не принят (401): войдите заново".into()),
        ureq::Error::StatusCode(403) => Error::GitHub("нет прав (403)".into()),
        ureq::Error::StatusCode(404) => Error::GitHub("репозиторий не найден или нет доступа (404)".into()),
        ureq::Error::StatusCode(code) => Error::GitHub(format!("ответ {code}")),
        ureq::Error::Io(e) => Error::Offline(e.to_string()),
        ureq::Error::Timeout(_) => Error::Offline("нет ответа".into()),
        other => Error::Offline(other.to_string()),
    }
}

/// The public GitHub App behind "Sign in with GitHub".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct App {
    pub client_id: &'static str,
    /// The app's name in `github.com/apps/<slug>`.
    pub slug: &'static str,
}

// The public app registered for Sandiq, github.com/apps/sandiq-sync
// (docs/github-app.md). Empty: a build without one, where sign-in needs the
// person's own app or a token.
const APP_CLIENT_ID: &str = "Iv23lieWcmNDNp8VEJoy";
const APP_SLUG: &str = "sandiq-sync";

/// The app "Sign in with GitHub" uses when the person has not set up their own.
/// A build can bring its own: `SANDIQ_GITHUB_APP_CLIENT_ID` and
/// `SANDIQ_GITHUB_APP_SLUG` at compile time.
pub fn builtin_app() -> Option<App> {
    app_from(
        option_env!("SANDIQ_GITHUB_APP_CLIENT_ID").unwrap_or(APP_CLIENT_ID),
        option_env!("SANDIQ_GITHUB_APP_SLUG").unwrap_or(APP_SLUG),
    )
}

fn app_from(client_id: &'static str, slug: &'static str) -> Option<App> {
    let id_ok = !client_id.is_empty() && client_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '.');
    let slug_ok = !slug.is_empty() && slug.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    (id_ok && slug_ok).then_some(App { client_id, slug })
}

impl App {
    /// The app's name as github.com shows it ("sandiq-sync" → "Sandiq Sync").
    pub fn name(&self) -> String {
        self.slug
            .split('-')
            .filter(|w| !w.is_empty())
            .map(|w| {
                let mut c = w.chars();
                c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Where the person installs the app on the vault repository.
    pub fn install_url(&self) -> String {
        format!("https://github.com/apps/{}/installations/new", self.slug)
    }
}

/// Where the person types the sign-in code.
pub const DEVICE_URL: &str = "https://github.com/login/device";
/// A new fine-grained token.
pub const NEW_TOKEN_URL: &str = "https://github.com/settings/personal-access-tokens/new";
/// The newest Sandiq release (what a new version brings).
pub const RELEASES_URL: &str = "https://github.com/doossee/sandiq/releases/latest";
/// The person's own GitHub Apps (to install theirs on the repository).
pub const APPS_URL: &str = "https://github.com/settings/apps";
/// A new GitHub App with the settings Sandiq needs filled in where GitHub
/// allows it (device flow and token expiry are set by hand, see README).
pub const NEW_APP_URL: &str = "https://github.com/settings/apps/new?url=https%3A%2F%2Fgithub.com%2Fdoossee%2Fsandiq&public=false&webhook_active=false&contents=write";

#[derive(Debug, Clone, Deserialize)]
pub struct DeviceCode {
    pub device_code: String,
    /// What the user types on github.com/login/device.
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Debug)]
pub enum DevicePoll {
    Pending,
    /// Poll less often (seconds).
    SlowDown(u64),
    Token(DeviceToken),
    Denied,
    Expired,
}

/// The token a finished device flow gives.
#[derive(Debug)]
pub struct DeviceToken {
    pub token: Zeroizing<String>,
    /// Seconds until GitHub stops accepting it: the app has "Expire user
    /// authorization tokens" on, and Sandiq does not refresh tokens.
    pub expires_in: Option<u64>,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    error: Option<String>,
    interval: Option<u64>,
    expires_in: Option<u64>,
}

/// Step 1 of "Sign in with GitHub": get a code to show to the user.
pub fn start_device_flow(client_id: &str) -> Result<DeviceCode> {
    let mut resp = agent()
        .post("https://github.com/login/device/code")
        .header("Accept", "application/json")
        .send_form([("client_id", client_id)])
        .map_err(net_error)?;
    resp.body_mut()
        .read_json::<DeviceCode>()
        .map_err(|e| Error::GitHub(format!("неожиданный ответ: {e}")))
}

/// Step 2: ask whether the user has entered the code yet.
pub fn poll_device_flow(client_id: &str, code: &DeviceCode) -> Result<DevicePoll> {
    let mut resp = agent()
        .post("https://github.com/login/oauth/access_token")
        .header("Accept", "application/json")
        .send_form([
            ("client_id", client_id),
            ("device_code", code.device_code.as_str()),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ])
        .map_err(net_error)?;
    let body: TokenResponse = resp
        .body_mut()
        .read_json()
        .map_err(|e| Error::GitHub(format!("неожиданный ответ: {e}")))?;
    if let Some(token) = body.access_token {
        return Ok(DevicePoll::Token(DeviceToken {
            token: Zeroizing::new(token),
            expires_in: body.expires_in,
        }));
    }
    Ok(match body.error.as_deref() {
        Some("authorization_pending") => DevicePoll::Pending,
        Some("slow_down") => DevicePoll::SlowDown(body.interval.unwrap_or(code.interval + 5)),
        Some("access_denied") => DevicePoll::Denied,
        Some("expired_token") => DevicePoll::Expired,
        Some(other) => return Err(Error::GitHub(other.to_string())),
        None => DevicePoll::Pending,
    })
}

/// Polls until the user finishes, the code expires or `cancelled()` says so
/// (checked several times a second). Blocking.
pub fn wait_for_device_token(client_id: &str, code: &DeviceCode, cancelled: &dyn Fn() -> bool) -> Result<DeviceToken> {
    let mut interval = code.interval.max(5);
    let deadline = std::time::Instant::now() + Duration::from_secs(code.expires_in);
    while std::time::Instant::now() < deadline {
        let next = std::time::Instant::now() + Duration::from_secs(interval);
        while std::time::Instant::now() < next {
            if cancelled() {
                return Err(Error::GitHub("вход отменён".into()));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        match poll_device_flow(client_id, code)? {
            DevicePoll::Pending => {}
            DevicePoll::SlowDown(i) => interval = i,
            DevicePoll::Token(t) => return Ok(t),
            DevicePoll::Denied => return Err(Error::GitHub("вход отменён на github.com".into())),
            DevicePoll::Expired => break,
        }
    }
    Err(Error::GitHub("код истёк, попробуйте ещё раз".into()))
}

#[derive(Debug, Clone, Deserialize)]
pub struct RepoInfo {
    pub full_name: String,
    pub private: bool,
    #[serde(default)]
    pub permissions: Option<RepoPermissions>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RepoPermissions {
    #[serde(default)]
    pub push: bool,
    #[serde(default)]
    pub pull: bool,
}

/// Whether a sign-in reaches the vault repository.
#[derive(Debug)]
pub enum Access {
    Ready(RepoInfo),
    /// GitHub does not show the repository to this sign-in: the app is not
    /// installed on it, the token does not include it, or the name is wrong.
    NotVisible,
}

/// Looks the repository up with the token; refuses a public one and one the
/// token cannot write to.
pub fn repo_access(token: &str, slug: &str) -> Result<Access> {
    let resp = agent()
        .get(format!("https://api.github.com/repos/{slug}"))
        .header("Accept", "application/vnd.github+json")
        .header("Authorization", format!("Bearer {token}"))
        .header("X-GitHub-Api-Version", "2022-11-28")
        .call();
    let mut resp = match resp {
        Err(ureq::Error::StatusCode(404)) => return Ok(Access::NotVisible),
        other => other.map_err(net_error)?,
    };
    let info: RepoInfo = resp
        .body_mut()
        .read_json()
        .map_err(|e| Error::GitHub(format!("неожиданный ответ: {e}")))?;
    if !info.private {
        return Err(Error::GitHub(format!(
            "репозиторий {} публичный — для базы нужен приватный",
            info.full_name
        )));
    }
    if info.permissions.as_ref().is_some_and(|p| !p.push) {
        return Err(Error::GitHub(format!("у входа нет права записи в {}", info.full_name)));
    }
    Ok(Access::Ready(info))
}

/// Checks that the token can read and write `owner/repo` and that it is private.
pub fn check_repo(token: &str, slug: &str) -> Result<RepoInfo> {
    match repo_access(token, slug)? {
        Access::Ready(info) => Ok(info),
        Access::NotVisible => Err(Error::GitHub("репозиторий не найден или нет доступа (404)".into())),
    }
}

/// Repositories the token can see (for "choose a repository").
pub fn list_repos(token: &str) -> Result<Vec<RepoInfo>> {
    let mut resp = agent()
        .get("https://api.github.com/user/repos?per_page=100&sort=updated")
        .header("Accept", "application/vnd.github+json")
        .header("Authorization", format!("Bearer {token}"))
        .header("X-GitHub-Api-Version", "2022-11-28")
        .call()
        .map_err(net_error)?;
    resp.body_mut()
        .read_json()
        .map_err(|e| Error::GitHub(format!("неожиданный ответ: {e}")))
}

/// Branch names of `owner/repo`: every vault in a shared repository is a branch
/// (`vaults.rs`).
pub fn list_branches(token: &str, slug: &str) -> Result<Vec<String>> {
    #[derive(Deserialize)]
    struct Branch {
        name: String,
    }
    let resp = agent()
        .get(format!("https://api.github.com/repos/{slug}/branches?per_page=100"))
        .header("Accept", "application/vnd.github+json")
        .header("Authorization", format!("Bearer {token}"))
        .header("X-GitHub-Api-Version", "2022-11-28")
        .call();
    let mut resp = match resp {
        Err(ureq::Error::StatusCode(404)) => return Err(Error::RepoNotFound),
        other => other.map_err(net_error)?,
    };
    let branches: Vec<Branch> = resp
        .body_mut()
        .read_json()
        .map_err(|e| Error::GitHub(format!("неожиданный ответ: {e}")))?;
    Ok(branches.into_iter().map(|b| b.name).collect())
}

// ------------------------------------------------------------------ token store

/// Where the GitHub token is kept: `SANDIQ_GITHUB_TOKEN` if set (CI, tests),
/// otherwise the OS credential store (Keychain on macOS).
///
/// The token is read from the store once per process and then kept in memory.
/// On macOS an item written by another build of Sandiq (every update, as the
/// builds have no Apple certificate) can only be read after the user types the
/// login password into a system dialog, and the app needs the token in several
/// places: reading it every time meant a dialog for each.
pub struct TokenStore;

/// What one read of the credential store found.
enum Stored {
    Token(Zeroizing<String>),
    /// No token: not remembered, so a sign-in from the terminal shows up.
    Missing,
    /// The user denied access, or the store is broken: not asked again.
    Unreadable,
}

/// `None`: not read yet; `Some(None)`: read, nothing usable.
type Cache = Mutex<Option<Option<Zeroizing<String>>>>;

static CACHE: Cache = Mutex::new(None);

/// The cached token, reading the store on the first call. The lock is held
/// while reading, so threads that need the token at the same moment wait for
/// the one dialog instead of each opening their own.
fn remembered(cache: &Cache, read: impl FnOnce() -> Stored) -> Option<Zeroizing<String>> {
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(known) = c.as_ref() {
        return known.clone();
    }
    let found = match read() {
        Stored::Token(t) => Some(t),
        Stored::Missing => return None,
        Stored::Unreadable => None,
    };
    *c = Some(found.clone());
    found
}

fn remember(cache: &Cache, token: Option<&str>) {
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    *c = token.map(|t| Some(Zeroizing::new(t.to_string())));
}

impl TokenStore {
    fn entry() -> Result<keyring::Entry> {
        keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
            .map_err(|e| Error::Config(format!("хранилище ключей недоступно: {e}")))
    }

    pub fn load() -> Option<Zeroizing<String>> {
        if let Ok(t) = std::env::var("SANDIQ_GITHUB_TOKEN") {
            if !t.is_empty() {
                return Some(Zeroizing::new(t));
            }
        }
        remembered(&CACHE, || match Self::entry().map(|e| e.get_password()) {
            Ok(Ok(t)) => Stored::Token(Zeroizing::new(t)),
            Ok(Err(keyring::Error::NoEntry)) => Stored::Missing,
            Ok(Err(_)) | Err(_) => Stored::Unreadable,
        })
    }

    pub fn save(token: &str) -> Result<()> {
        Self::entry()?
            .set_password(token)
            .map_err(|e| Error::Config(format!("не удалось сохранить токен: {e}")))?;
        remember(&CACHE, Some(token));
        Ok(())
    }

    pub fn delete() -> Result<()> {
        remember(&CACHE, None);
        match Self::entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(Error::Config(e.to_string())),
        }
    }

    /// GitHub refused the token: read it from the store again next time, in
    /// case it was replaced (`sandiq login` in the terminal) since.
    pub fn forget() {
        remember(&CACHE, None);
    }
}

/// Credentials for git operations from the token store.
pub fn git_auth() -> crate::repo::Auth {
    crate::repo::Auth {
        token: TokenStore::load(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_read_from_the_store_once() {
        let cache: Cache = Mutex::new(None);
        let t = remembered(&cache, || Stored::Token(Zeroizing::new("gho_1".into())));
        assert_eq!(t.as_deref().map(String::as_str), Some("gho_1"));
        let again = remembered(&cache, || panic!("read the store twice"));
        assert_eq!(again.as_deref().map(String::as_str), Some("gho_1"));

        // denied: not asked again
        let cache: Cache = Mutex::new(None);
        assert!(remembered(&cache, || Stored::Unreadable).is_none());
        assert!(remembered(&cache, || panic!("asked again after a refusal")).is_none());

        // none yet: looked up again, so a sign-in elsewhere shows up
        let cache: Cache = Mutex::new(None);
        assert!(remembered(&cache, || Stored::Missing).is_none());
        let t = remembered(&cache, || Stored::Token(Zeroizing::new("gho_2".into())));
        assert_eq!(t.as_deref().map(String::as_str), Some("gho_2"));

        // saved here: no read needed; forgotten: read afresh
        let cache: Cache = Mutex::new(None);
        remember(&cache, Some("gho_3"));
        let t = remembered(&cache, || panic!("read after save"));
        assert_eq!(t.as_deref().map(String::as_str), Some("gho_3"));
        remember(&cache, None);
        let t = remembered(&cache, || Stored::Token(Zeroizing::new("gho_4".into())));
        assert_eq!(t.as_deref().map(String::as_str), Some("gho_4"));
    }

    #[test]
    fn app_needs_a_plain_client_id_and_slug() {
        assert_eq!(app_from("Iv23liAbc.1", "sandiq"), Some(App { client_id: "Iv23liAbc.1", slug: "sandiq" }));
        assert_eq!(app_from("", "sandiq"), None);
        assert_eq!(app_from("Iv23li", ""), None);
        // the slug goes into a URL: nothing that changes the path or the host
        assert_eq!(app_from("Iv23li", "../evil"), None);
        assert_eq!(app_from("Iv23li", "a/b"), None);
        assert_eq!(app_from("Iv23li?x", "sandiq"), None);
        assert_eq!(
            App { client_id: "x", slug: "sandiq-vault" }.install_url(),
            "https://github.com/apps/sandiq-vault/installations/new"
        );
        assert_eq!(App { client_id: "x", slug: "sandiq-sync" }.name(), "Sandiq Sync");
        assert_eq!(App { client_id: "x", slug: "my-2nd-app" }.name(), "My 2nd App");
    }

    #[test]
    fn this_build_has_the_public_app() {
        let app = builtin_app().expect("built-in app");
        assert!(app.client_id.starts_with("Iv"), "{}", app.client_id);
        assert!(!app.slug.is_empty());
    }

    #[test]
    fn device_wait_stops_when_cancelled_without_contacting_github() {
        let code = DeviceCode {
            device_code: "d".into(),
            user_code: "ABCD-1234".into(),
            verification_uri: DEVICE_URL.into(),
            expires_in: 900,
            interval: 5,
        };
        let started = std::time::Instant::now();
        let err = wait_for_device_token("unused", &code, &|| true).unwrap_err();
        assert!(err.to_string().contains("отменён"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn github_urls_stay_on_github() {
        for url in [DEVICE_URL, NEW_TOKEN_URL, APPS_URL, NEW_APP_URL, RELEASES_URL] {
            assert!(url.starts_with("https://github.com/"), "{url}");
        }
    }
}

//! GitHub sign-in and token storage.
//!
//! Two ways to give Sandiq access to the `sandiq` repository:
//!
//! 1. **Sign in with GitHub** (OAuth device flow): Sandiq shows a code, you type
//!    it on github.com. Uses a *GitHub App* you register once, with the only
//!    permission "Contents: Read and write" and installed on the `sandiq`
//!    repository alone — so the token reaches that repository and nothing else
//!    (a classic OAuth App cannot be limited to one repository).
//! 2. A **fine-grained personal access token** with "Contents: Read and write"
//!    on the `sandiq` repository only.
//!
//! The token is kept in the OS credential store (macOS Keychain). Only
//! `github.com` and `api.github.com` are ever contacted.

use std::time::Duration;

use serde::Deserialize;
use zeroize::Zeroizing;

use crate::error::{Error, Result};

const KEYRING_SERVICE: &str = "Sandiq";
const KEYRING_ACCOUNT: &str = "github-token";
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
    Token(Zeroizing<String>),
    Denied,
    Expired,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    error: Option<String>,
    interval: Option<u64>,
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
        return Ok(DevicePoll::Token(Zeroizing::new(token)));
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

/// Polls until the user finishes (or the code expires). Blocking.
pub fn wait_for_device_token(client_id: &str, code: &DeviceCode) -> Result<Zeroizing<String>> {
    let mut interval = code.interval.max(5);
    let deadline = std::time::Instant::now() + Duration::from_secs(code.expires_in);
    while std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_secs(interval));
        match poll_device_flow(client_id, code)? {
            DevicePoll::Pending => {}
            DevicePoll::SlowDown(i) => interval = i,
            DevicePoll::Token(t) => return Ok(t),
            DevicePoll::Denied => return Err(Error::GitHub("вход отменён".into())),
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

/// Checks that the token can read and write `owner/repo` and that it is private.
pub fn check_repo(token: &str, slug: &str) -> Result<RepoInfo> {
    let mut resp = agent()
        .get(format!("https://api.github.com/repos/{slug}"))
        .header("Accept", "application/vnd.github+json")
        .header("Authorization", format!("Bearer {token}"))
        .header("X-GitHub-Api-Version", "2022-11-28")
        .call()
        .map_err(net_error)?;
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
    Ok(info)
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

// ------------------------------------------------------------------ token store

/// Where the GitHub token is kept: `SANDIQ_GITHUB_TOKEN` if set (CI, tests),
/// otherwise the OS credential store (Keychain on macOS).
pub struct TokenStore;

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
        Self::entry().ok()?.get_password().ok().map(Zeroizing::new)
    }

    pub fn save(token: &str) -> Result<()> {
        Self::entry()?
            .set_password(token)
            .map_err(|e| Error::Config(format!("не удалось сохранить токен: {e}")))
    }

    pub fn delete() -> Result<()> {
        match Self::entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(Error::Config(e.to_string())),
        }
    }
}

/// Credentials for git operations from the token store.
pub fn git_auth() -> crate::repo::Auth {
    crate::repo::Auth {
        token: TokenStore::load(),
    }
}

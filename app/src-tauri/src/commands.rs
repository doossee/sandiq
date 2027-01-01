//! Commands the UI calls (`invoke("…")`). All of them reset the auto-lock timer.

use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{Manager, State};
use sandiq_core::{
    config::Paths,
    generator::{self, PassphraseSpec, PasswordSpec},
    github::{self, TokenStore},
    model::{self, EntryData},
    store::KdfParams,
    totp, Error, MasterKey,
};
use zeroize::{Zeroize, Zeroizing};

use crate::core::{err, parse, remote_from, Core, SyncSignal};

type R<T> = Result<T, String>;
type Ctx<'a> = State<'a, Arc<Core>>;

#[tauri::command]
pub fn app_info(app: tauri::AppHandle, core: Ctx) -> Value {
    let settings = core.settings();
    json!({
        "version": app.package_info().version.to_string(),
        "check_updates": settings.check_updates,
        // null: this copy updates itself; "unsigned" / "package": it cannot
        "updates_unsupported": crate::update::unsupported(&app),
        "initialized": core.paths().is_initialized(),
        "unlocked": core.is_unlocked(),
        "touch_id_available": sandiq_macos::biometry_available(),
        // "Touch ID" or "Windows Hello"
        "biometry_name": sandiq_macos::BIOMETRY,
        // ⇧⌥Space types a login into another app (macOS, Windows)
        "can_type": sandiq_autotype::supported(),
        // false: another program holds the shortcut (null: none here)
        "shortcuts": app.try_state::<crate::Shortcuts>().map(|s| json!({ "quick": s.quick, "type": s.typing })),
        "quick_unlock": core.quick_unlock_state().is_some(),
        "quick_unlock_usable": core.quick_unlock_usable(),
        // "keychain-biometry" (signed build) or "touch-id-gate" (weaker: the
        // key sits in the login keychain, Touch ID is only a check in Sandiq)
        "quick_unlock_mode": core.quick_unlock_state().map(|s| s.mode),
        "device_name": settings.device_name,
        "remote": settings.remote.as_ref().map(|r| r.github_slug().unwrap_or_else(|| r.url.clone())),
        "github_connected": TokenStore::load().is_some(),
        "github_client_id": settings.github_client_id,
        // the built-in app's name on github.com (null: this build has none)
        "github_app": github::builtin_app().map(|a| json!({"slug": a.slug, "name": a.name()})),
        "backup_due": core.backup_due(),
        "last_backup": core.state().last_backup,
        "last_backup_path": core.state().last_backup_path,
        "phone": {
            "file": settings.phone_file,
            "last": core.state().last_phone,
            "error": core.state().phone_error,
            // iCloud Drive is on: the copy can be turned on with one button
            "icloud": icloud_drive().is_some(),
        },
        "lock_reason": core.lock_reason(),
        "trash_days": settings.trash_days,
        "status": core.status_json(),
        "settings": {
            "autolock_minutes": settings.autolock_minutes,
            "lock_with_screen": settings.lock_with_screen,
            "clipboard_seconds": settings.clipboard_seconds,
            "sync_interval_minutes": settings.sync_interval_minutes,
        },
        "db_file": core.paths().db_file(),
        "vault": core.vault_info(),
        "several_vaults": core.several_vaults(),
    })
}

#[tauri::command]
pub fn activity(core: Ctx) {
    core.touch();
}

#[tauri::command]
pub fn check_master_password(password: Zeroizing<String>) -> Option<String> {
    generator::check_master_password(&password).err().map(|e| e.to_string())
}

#[tauri::command]
pub async fn create_vault(core: Ctx<'_>, password: Zeroizing<String>, repo: Option<String>) -> R<()> {
    let kdf = KdfParams::calibrate(std::time::Duration::from_secs(1));
    core.create(&password, repo.as_deref(), kdf)
}

#[tauri::command]
pub async fn clone_vault(core: Ctx<'_>, repo: String, password: Zeroizing<String>) -> R<()> {
    core.clone_remote_vault(&repo, &password)
}

#[tauri::command]
pub async fn import_vault(core: Ctx<'_>, path: String, password: Zeroizing<String>, repo: Option<String>) -> R<()> {
    let mut settings = sandiq_core::config::Settings::load(&core.paths()).unwrap_or_default();
    settings.remote = repo.filter(|r| !r.trim().is_empty()).map(|r| remote_from(&r)).transpose()?;
    let kdf = KdfParams::calibrate(std::time::Duration::from_secs(1));
    let vault = sandiq_core::Vault::import_file(core.paths(), settings, std::path::Path::new(&path), &password, kdf)
        .map_err(err)?;
    *core.vault() = Some(vault);
    core.touch();
    core.signal(SyncSignal::Now);
    Ok(())
}

#[tauri::command]
pub async fn unlock(app: tauri::AppHandle, core: Ctx<'_>, password: Zeroizing<String>) -> R<()> {
    core.unlock(&password)?;
    // ⌥Space / ⇧⌥Space brought the password up: their window opens now
    crate::resume_after_unlock(&app);
    Ok(())
}

#[tauri::command]
pub async fn unlock_touch_id(app: tauri::AppHandle, core: Ctx<'_>) -> R<()> {
    // already open (a second request from the page): no second Touch ID prompt
    if !core.is_unlocked() {
        core.unlock_quick()?;
    }
    crate::resume_after_unlock(&app);
    Ok(())
}

#[tauri::command]
pub fn lock(core: Ctx) {
    core.lock("manual");
}

#[tauri::command]
pub fn set_quick_unlock(core: Ctx, enabled: bool, password: Option<Zeroizing<String>>) -> R<()> {
    core.touch();
    core.set_quick_unlock(enabled, password.as_deref().map(|p| p.as_str()))
}

#[tauri::command]
pub fn entries(core: Ctx, query: Option<String>, trash: Option<bool>) -> R<Value> {
    core.touch();
    let list = core.entries(query.as_deref(), trash.unwrap_or(false))?;
    Ok(json!(list))
}

#[tauri::command]
pub fn recent(core: Ctx) -> Value {
    json!(core.recent())
}

#[tauri::command]
pub fn entry(core: Ctx, id: String) -> R<Value> {
    core.touch();
    core.entry(&id)
}

#[tauri::command]
pub fn entry_for_edit(core: Ctx, id: String) -> R<Value> {
    core.touch();
    core.entry_for_edit(&id)
}

#[tauri::command]
pub fn reveal_field(core: Ctx, id: String, field: String) -> R<Zeroizing<String>> {
    core.touch();
    core.reveal(&id, &field)
}

#[tauri::command]
pub fn save_entry(core: Ctx, id: Option<String>, data: EntryData, group: Option<String>) -> R<String> {
    core.touch();
    let id = core.save_entry(id.as_deref(), &data, group.as_deref())?;
    // an environment with servers: they get the new variables right away
    if core.has_servers(&id) {
        let core = core.inner().clone();
        let id = id.clone();
        std::thread::spawn(move || {
            if let Err(e) = core.push_env(&id) {
                core.emit("servers://pushed", serde_json::json!({ "id": id, "error": e }));
            }
        });
    }
    Ok(id)
}

/// The servers of an environment entry (null: not an environment).
#[tauri::command]
pub fn env_servers(core: Ctx, id: String) -> R<Value> {
    core.env_servers(&id)
}

/// «Отправить сейчас»: the environment to its servers.
#[tauri::command]
pub async fn env_push(core: Ctx<'_>, id: String) -> R<Value> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || core.push_env(&id)).await.map_err(err)?
}

#[tauri::command]
pub fn delete_entry(core: Ctx, id: String) -> R<()> {
    core.touch();
    let id = parse(&id)?;
    core.change(|v| v.modify(|db| model::delete_entry(db, id)))
}

#[tauri::command]
pub fn restore_entry(core: Ctx, id: String) -> R<()> {
    core.touch();
    let id = parse(&id)?;
    core.change(|v| v.modify(|db| model::restore_entry(db, id)))
}

#[tauri::command]
pub fn history(core: Ctx, id: String) -> R<Value> {
    core.touch();
    let id = parse(&id)?;
    core.with(|v| Ok(json!(model::history_of(v.db(), id)?)))
}

#[tauri::command]
pub fn history_version(core: Ctx, id: String, index: usize) -> R<EntryData> {
    core.touch();
    let id = parse(&id)?;
    // the old password only through reveal_history_password
    core.with(|v| {
        let mut data = model::history_version(v.db(), id, index)?;
        data.password.zeroize();
        data.password.clear();
        data.otp.zeroize();
        data.otp.clear();
        Ok(data)
    })
}

#[tauri::command]
pub fn reveal_history_password(core: Ctx, id: String, index: usize) -> R<Zeroizing<String>> {
    core.touch();
    let id = parse(&id)?;
    core.with(|v| Ok(Zeroizing::new(model::history_version(v.db(), id, index)?.password.clone())))
}

#[tauri::command]
pub fn restore_version(core: Ctx, id: String, index: usize) -> R<()> {
    core.touch();
    let id = parse(&id)?;
    core.change(|v| v.modify(|db| model::restore_history_version(db, id, index)))
}

#[tauri::command]
pub fn copy_field(core: Ctx, id: String, field: String) -> R<u64> {
    core.touch();
    core.copy_field(&id, &field)
}

#[tauri::command]
pub fn copy_text(core: Ctx, text: Zeroizing<String>) -> R<u64> {
    core.touch();
    core.copy(&text)
}

#[tauri::command]
pub fn totp_code(core: Ctx, id: String) -> R<Value> {
    let id = parse(&id)?;
    core.with(|v| {
        let e = v.db().entry(id).ok_or_else(|| Error::NotFound("запись".into()))?;
        let c = totp::totp_of(&e)?.code_now();
        Ok(json!({"code": c.code, "remaining": c.remaining, "period": c.period}))
    })
}

#[derive(Deserialize)]
pub struct GenRequest {
    kind: String,
    #[serde(default)]
    password: Option<PasswordSpec>,
    #[serde(default)]
    passphrase: Option<PassphraseSpec>,
}

#[tauri::command]
pub fn generate(req: GenRequest) -> R<Value> {
    if req.kind == "passphrase" {
        let spec = req.passphrase.unwrap_or_default();
        let p = generator::generate_passphrase(&spec).map_err(err)?;
        Ok(json!({"password": p.as_str(), "bits": generator::passphrase_entropy_bits(&spec)}))
    } else {
        let spec = req.password.unwrap_or_default();
        let p = generator::generate_password(&spec).map_err(err)?;
        Ok(json!({"password": p.as_str(), "bits": generator::password_entropy_bits(&spec)}))
    }
}

#[tauri::command]
pub fn add_attachment(core: Ctx, id: String, path: String) -> R<()> {
    core.touch();
    let id = parse(&id)?;
    let path = std::path::PathBuf::from(path);
    // every version of the entry keeps a copy, and GitHub refuses files over 100 MB
    const MAX_ATTACHMENT: u64 = 10 * 1024 * 1024;
    if std::fs::metadata(&path).map_err(err)?.len() > MAX_ATTACHMENT {
        return Err("Файл больше 10 МБ — такие лучше хранить вне базы".into());
    }
    let bytes = std::fs::read(&path).map_err(err)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".into());
    core.change(|v| v.modify(|db| model::add_attachment(db, id, &name, bytes)))
}

#[tauri::command]
pub fn save_attachment(core: Ctx, id: String, name: String, path: String) -> R<()> {
    core.touch();
    let id = parse(&id)?;
    let bytes = Zeroizing::new(core.with(|v| model::attachment_bytes(v.db(), id, &name))?);
    sandiq_core::store::write_atomic(std::path::Path::new(&path), &bytes).map_err(err)
}

#[tauri::command]
pub fn remove_attachment(core: Ctx, id: String, name: String) -> R<()> {
    core.touch();
    let id = parse(&id)?;
    core.change(|v| v.modify(|db| model::remove_attachment(db, id, &name)))
}

#[tauri::command]
pub async fn sync_now(core: Ctx<'_>) -> R<Value> {
    core.touch();
    let outcome = core.sync_now(None)?;
    Ok(json!(outcome))
}

#[tauri::command]
pub async fn sync_with_new_password(core: Ctx<'_>, password: Zeroizing<String>) -> R<Value> {
    let key = MasterKey::from_password(&password);
    let outcome = core.sync_now(Some(&key))?;
    Ok(json!(outcome))
}

#[tauri::command]
pub async fn sync_keep_local(core: Ctx<'_>) -> R<Value> {
    core.touch();
    Ok(json!(core.sync_keep_local()?))
}

#[tauri::command]
pub fn status(core: Ctx) -> Value {
    core.status_json()
}

#[tauri::command]
pub fn set_remote(core: Ctx, repo: String) -> R<()> {
    core.touch();
    let remote = remote_from(&repo)?;
    // refuse a public repository before the first push (offline: checked later)
    if let (Some(slug), Some(token)) = (remote.github_slug(), sandiq_core::github::TokenStore::load()) {
        match sandiq_core::github::check_repo(token.as_str(), &slug) {
            Ok(_) | Err(sandiq_core::Error::Offline(_)) => {}
            Err(e) => return Err(err(e)),
        }
    }
    if core.is_unlocked() {
        core.with(|v| v.update_settings(|s| s.remote = Some(remote.clone())))?;
        core.signal(SyncSignal::Now);
        Ok(())
    } else {
        let mut s = sandiq_core::config::Settings::load(&core.paths()).map_err(err)?;
        s.remote = Some(remote);
        s.save(&core.paths()).map_err(err)
    }
}

/// "Sign in with GitHub", step 1: a code from GitHub, copied to the clipboard,
/// and github.com/login/device opened in the browser. With a Client ID the
/// person's own GitHub App is used (and remembered once sign-in succeeds);
/// without one, the built-in app.
#[tauri::command]
pub async fn github_device_start(core: Ctx<'_>, client_id: Option<String>) -> R<Value> {
    let own = client_id.map(|c| c.trim().to_string()).filter(|c| !c.is_empty());
    let id = match &own {
        Some(c) => c.clone(),
        None => github::builtin_app()
            .map(|a| a.client_id.to_string())
            .ok_or("Нужен Client ID вашего приложения GitHub (см. README)")?,
    };
    let code = github::start_device_flow(&id).map_err(err)?;
    let copied = core.copy(&code.user_code).is_ok();
    // a fixed address, never one from the network
    let opened = open_url(github::DEVICE_URL).is_ok();
    let generation = DEVICE_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    *DEVICE.lock().unwrap() = Some(PendingLogin { client_id: id, own, code: code.clone(), generation });
    Ok(json!({
        "user_code": code.user_code,
        "verification_uri": github::DEVICE_URL,
        "expires_in": code.expires_in,
        "copied": copied,
        "opened": opened,
    }))
}

#[derive(Clone)]
struct PendingLogin {
    client_id: String,
    own: Option<String>,
    code: github::DeviceCode,
    generation: u64,
}

static DEVICE: std::sync::Mutex<Option<PendingLogin>> = std::sync::Mutex::new(None);
/// Bumped by every start and cancel: a wait from an older sign-in stops.
static DEVICE_GEN: AtomicU64 = AtomicU64::new(0);

/// Step 2: waits for the person to confirm on github.com, keeps the token and
/// says whether it reaches the repository ("ready") or the app still has to
/// be installed on it ("install"). `expires_in`: GitHub will drop this sign-in
/// (an own app with expiring tokens).
#[tauri::command]
pub async fn github_device_wait(core: Ctx<'_>) -> R<Value> {
    let pending = DEVICE.lock().unwrap().clone().ok_or("вход не начат")?;
    let p = pending.clone();
    let got = tauri::async_runtime::spawn_blocking(move || {
        github::wait_for_device_token(&p.client_id, &p.code, &|| DEVICE_GEN.load(Ordering::SeqCst) != p.generation)
    })
    .await
    .map_err(err)?
    .map_err(err)?;
    TokenStore::save(&got.token).map_err(err)?;
    signed_in(&core);
    save_client_id(&core, pending.own)?;
    let access = access_of(&core, &got.token)?;
    if access == "ready" {
        core.signal(SyncSignal::Now);
    }
    Ok(json!({"access": access, "expires_in": got.expires_in}))
}

#[tauri::command]
pub fn github_device_cancel() {
    DEVICE_GEN.fetch_add(1, Ordering::SeqCst);
    *DEVICE.lock().unwrap() = None;
}

/// Whether the saved sign-in reaches the repository now ("ready"/"install"):
/// asked again while the person installs the app on github.com.
#[tauri::command]
pub async fn github_access(core: Ctx<'_>) -> R<String> {
    let token = TokenStore::load().ok_or("GitHub не подключён")?;
    let access = access_of(&core, &token)?;
    if access == "ready" {
        core.signal(SyncSignal::Now);
    }
    Ok(access.into())
}

/// With a repository chosen: whether this sign-in sees it. Before that (first
/// run, "download from GitHub"): whether it sees any private repository.
fn access_of(core: &Core, token: &str) -> R<&'static str> {
    match core.settings().remote.as_ref().and_then(|r| r.github_slug()) {
        Some(slug) => Ok(match github::repo_access(token, &slug).map_err(err)? {
            github::Access::Ready(_) => "ready",
            github::Access::NotVisible => "install",
        }),
        None => {
            let repos = github::list_repos(token).map_err(err)?;
            Ok(if repos.iter().any(|r| r.private) { "ready" } else { "install" })
        }
    }
}

fn save_client_id(core: &Core, own: Option<String>) -> R<()> {
    if core.is_unlocked() {
        core.with(|v| v.update_settings(|s| s.github_client_id = own.clone()))
    } else {
        let mut s = sandiq_core::config::Settings::load(&core.paths()).unwrap_or_default();
        s.github_client_id = own;
        s.save(&core.paths()).map_err(err)
    }
}

/// Opens one of a few fixed github.com pages in the browser.
#[tauri::command]
pub fn github_open(page: String) -> R<()> {
    let url = match page.as_str() {
        "device" => github::DEVICE_URL.to_string(),
        "install" => github::builtin_app().ok_or("в этой сборке нет общего приложения GitHub")?.install_url(),
        "apps" => github::APPS_URL.to_string(),
        "new-app" => github::NEW_APP_URL.to_string(),
        "new-token" => github::NEW_TOKEN_URL.to_string(),
        "releases" => github::RELEASES_URL.to_string(),
        _ => return Err("неизвестная страница".into()),
    };
    open_url(&url)
}

fn open_url(url: &str) -> R<()> {
    if !url.starts_with("https://github.com/") {
        return Err("только github.com".into());
    }
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("/usr/bin/open");
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("rundll32.exe");
        c.arg("url.dll,FileProtocolHandler");
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = std::process::Command::new("xdg-open");
    let mut child = cmd
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("не удалось открыть браузер: {e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[tauri::command]
pub async fn github_set_token(core: Ctx<'_>, token: Zeroizing<String>) -> R<()> {
    finish_login(&core, token.trim())
}

fn finish_login(core: &Core, token: &str) -> R<()> {
    if let Some(slug) = core.settings().remote.as_ref().and_then(|r| r.github_slug()) {
        github::check_repo(token, &slug).map_err(err)?;
    }
    TokenStore::save(token).map_err(err)?;
    signed_in(core);
    core.signal(SyncSignal::Now);
    Ok(())
}

/// A new token: the old "sign-in no longer works" goes from the status.
fn signed_in(core: &Core) {
    sandiq_core::vault::forget_auth_error(&core.paths());
    core.emit("vault://status", core.status_json());
}

/// Private repositories the GitHub token can see (for "choose a repository").
#[tauri::command]
pub async fn github_repos() -> R<Vec<String>> {
    let token = TokenStore::load().ok_or("GitHub не подключён")?;
    let repos = github::list_repos(&token).map_err(err)?;
    Ok(repos.into_iter().filter(|r| r.private).map(|r| r.full_name).collect())
}

#[tauri::command]
pub fn github_logout() -> R<()> {
    TokenStore::delete().map_err(err)
}

#[tauri::command]
pub async fn backup(core: Ctx<'_>, dir: String) -> R<String> {
    core.touch();
    let path = core.with(|v| v.backup_to(std::path::Path::new(&dir)))?;
    Ok(path.display().to_string())
}

/// The iCloud Drive folder of this Mac, if iCloud Drive is on.
fn icloud_drive() -> Option<std::path::PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let dir = std::path::PathBuf::from(std::env::var_os("HOME")?).join("Library/Mobile Documents/com~apple~CloudDocs");
    dir.is_dir().then_some(dir)
}

/// The copy for the phone: `dir` as chosen, or none for iCloud Drive/Sandiq.
#[tauri::command]
pub async fn phone_on(core: Ctx<'_>, dir: Option<String>) -> R<()> {
    core.touch();
    let dir = match dir {
        Some(d) => std::path::PathBuf::from(d),
        None => {
            let d = icloud_drive().ok_or("iCloud Drive на этом Mac выключен")?.join("Sandiq");
            std::fs::create_dir_all(&d).map_err(err)?;
            d
        }
    };
    core.set_phone_dir(Some(&dir))?;
    core.signal(SyncSignal::Now);
    Ok(())
}

#[tauri::command]
pub async fn phone_off(core: Ctx<'_>) -> R<()> {
    core.touch();
    core.set_phone_dir(None)
}

// ---------------------------------------------------------------- import

/// The export last imported: the only file `import_remove_file` may delete, so
/// the page cannot ask the app to delete arbitrary files.
static LAST_IMPORT: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);

fn read_export(path: &str) -> R<Zeroizing<Vec<u8>>> {
    use sandiq_core::import::MAX_FILE;
    let path = std::path::Path::new(path);
    if std::fs::metadata(path).map_err(err)?.len() > MAX_FILE {
        return Err("Файл больше 256 МБ".into());
    }
    Ok(Zeroizing::new(std::fs::read(path).map_err(err)?))
}

fn read_parsed(path: &str, password: Option<&str>) -> R<sandiq_core::import::Parsed> {
    sandiq_core::import::read(&read_export(path)?, password).map_err(err)
}

/// What importing the file would do. `{needs_password: true}` for a KeePass
/// file opened without its password.
#[tauri::command]
pub async fn import_preview(core: Ctx<'_>, path: String, password: Option<Zeroizing<String>>, group: Option<String>) -> R<Value> {
    core.touch();
    let bytes = read_export(&path)?;
    if password.is_none() && sandiq_core::import::needs_password(&bytes) {
        return Ok(json!({ "needs_password": true }));
    }
    let parsed = sandiq_core::import::read(&bytes, password.as_deref().map(String::as_str)).map_err(err)?;
    drop(bytes);
    let group = group.as_deref().map(str::trim).filter(|g| !g.is_empty());
    let report = core.with(|v| Ok(sandiq_core::import::preview(v.db(), &parsed, group)))?;
    Ok(json!({ "needs_password": false, "report": report }))
}

#[tauri::command]
pub async fn import_apply(core: Ctx<'_>, path: String, password: Option<Zeroizing<String>>, group: Option<String>) -> R<Value> {
    core.touch();
    let parsed = read_parsed(&path, password.as_deref().map(String::as_str))?;
    let group = group.as_deref().map(str::trim).filter(|g| !g.is_empty());
    let report = core.change(|v| v.modify(|db| sandiq_core::import::apply(db, &parsed, group)))?;
    *LAST_IMPORT.lock().unwrap() = report.plaintext.then(|| std::path::PathBuf::from(&path));
    serde_json::to_value(report).map_err(err)
}

/// Overwrites and deletes the export just imported (it is not encrypted).
#[tauri::command]
pub fn import_remove_file(core: Ctx, path: String) -> R<()> {
    core.touch();
    let mut last = LAST_IMPORT.lock().unwrap();
    if last.as_deref() != Some(std::path::Path::new(&path)) {
        return Err("Удалить можно только файл, из которого только что был импорт".into());
    }
    sandiq_core::import::remove_file(std::path::Path::new(&path)).map_err(err)?;
    *last = None;
    Ok(())
}

#[derive(Deserialize)]
pub struct SettingsPatch {
    autolock_minutes: Option<u64>,
    lock_with_screen: Option<bool>,
    clipboard_seconds: Option<u64>,
    sync_interval_minutes: Option<u64>,
    device_name: Option<String>,
    check_updates: Option<bool>,
}

#[tauri::command]
pub fn update_settings(core: Ctx, patch: SettingsPatch) -> R<()> {
    core.touch();
    core.with(|v| {
        v.update_settings(|s| {
            if let Some(m) = patch.autolock_minutes {
                s.autolock_minutes = m.min(24 * 60);
            }
            if let Some(l) = patch.lock_with_screen {
                s.lock_with_screen = l;
            }
            if let Some(c) = patch.clipboard_seconds {
                s.clipboard_seconds = c.clamp(5, 600);
            }
            if let Some(i) = patch.sync_interval_minutes {
                s.sync_interval_minutes = i.clamp(1, 24 * 60);
            }
            if let Some(c) = patch.check_updates {
                s.check_updates = c;
            }
            if let Some(d) = &patch.device_name {
                if !d.trim().is_empty() {
                    s.device_name = d.trim().to_string();
                }
            }
        })
    })
}

#[tauri::command]
pub async fn change_master_password(core: Ctx<'_>, current: Zeroizing<String>, new: Zeroizing<String>) -> R<()> {
    core.touch();
    let ok = core.with(|v| Ok(v.key().same_as(&MasterKey::from_password(&current))))?;
    if !ok {
        return Err("Текущий мастер-пароль неверный".into());
    }
    core.take_phone_edits();
    core.with(|v| v.change_master_password(&new))?;
    if core.quick_unlock_state().is_some() {
        let _ = core.refresh_quick_unlock();
    }
    core.signal(SyncSignal::Now);
    Ok(())
}

#[tauri::command]
pub fn pairing_answer(core: Ctx, request: u64, accept: bool) {
    core.answer_pairing(request, accept);
}

#[tauri::command]
pub fn pairings(app: tauri::AppHandle) -> Value {
    match app.try_state::<Arc<sandiq_bridge::Bridge>>() {
        Some(b) => json!(b.pairings()),
        None => json!([]),
    }
}

#[tauri::command]
pub fn unpair(app: tauri::AppHandle, client_id: String) -> R<()> {
    let bridge = app.try_state::<Arc<sandiq_bridge::Bridge>>().ok_or("мост не запущен")?;
    bridge.unpair(&client_id).map_err(err)
}

/// Registers the bundled sandiq-native-host with the installed browsers.
/// Returns the browsers' names.
#[tauri::command]
pub fn install_browser_host() -> R<Vec<String>> {
    use sandiq_bridge::install;
    let host = install::find_host_binary().ok_or("sandiq-native-host не найден рядом с приложением")?;
    let written = install::install(&host, install::EXTENSION_IDS).map_err(err)?;
    if written.is_empty() {
        return Err("Не найден ни один браузер, в котором Sandiq умеет регистрироваться (Chrome, Edge, Chromium, Brave, Vivaldi)".into());
    }
    let mut names: Vec<String> = Vec::new();
    for w in &written {
        let name = install::browser_of(w).to_string();
        if !names.contains(&name) {
            names.push(name);
        }
    }
    Ok(names)
}

/// The vaults on this computer (the switcher, Settings).
#[tauri::command]
pub fn vaults_list(core: Ctx) -> Value {
    core.vaults_json()
}

#[tauri::command]
pub async fn vault_switch(core: Ctx<'_>, id: String) -> R<()> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || core.switch_vault(&id)).await.map_err(err)?
}

/// A new vault, which then becomes the one in use.
#[tauri::command]
pub async fn vault_create(
    core: Ctx<'_>,
    name: String,
    password: Zeroizing<String>,
    repo: Option<String>,
    local: bool,
) -> R<Value> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        sandiq_core::generator::check_master_password(&password).map_err(err)?;
        let kdf = KdfParams::calibrate(std::time::Duration::from_secs(1));
        core.create_vault(&name, &password, repo.as_deref(), local, kdf).map(|i| json!(i))
    })
    .await
    .map_err(err)?
}

/// The vaults in a repository (`repo`, or the current vault's).
#[tauri::command]
pub async fn vault_remote_list(core: Ctx<'_>, repo: Option<String>) -> R<Value> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || core.remote_vaults(repo.as_deref())).await.map_err(err)?
}

/// Connects a vault made on another computer, which then becomes the one in use.
#[tauri::command]
pub async fn vault_connect(core: Ctx<'_>, repo: Option<String>, id: String, password: Zeroizing<String>) -> R<Value> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || core.connect_vault(repo.as_deref(), &id, &password).map(|i| json!(i)))
        .await
        .map_err(err)?
}

#[tauri::command]
pub fn vault_rename(core: Ctx, id: String, name: String) -> R<()> {
    core.touch();
    core.rename_vault(&id, &name)
}

#[tauri::command]
pub async fn vault_remove(core: Ctx<'_>, id: String) -> R<()> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || core.remove_vault(&id)).await.map_err(err)?
}

/// Settings → Terminal: the `sandiq` command that comes with the app.
#[tauri::command]
pub fn cli_status() -> Value {
    crate::cli::status()
}

#[tauri::command]
pub async fn cli_install() -> R<Value> {
    tauri::async_runtime::spawn_blocking(crate::cli::install).await.map_err(err)??;
    Ok(crate::cli::status())
}

#[tauri::command]
pub async fn cli_remove() -> R<Value> {
    tauri::async_runtime::spawn_blocking(crate::cli::remove).await.map_err(err)??;
    Ok(crate::cli::status())
}

/// Number of entries in "All" and in the bin.
#[tauri::command]
pub fn counts(core: Ctx) -> Value {
    let (all, trash) = core.counts();
    json!({ "all": all, "trash": trash })
}

/// "Later" on the weekly backup reminder.
#[tauri::command]
pub fn snooze_backup(core: Ctx, days: Option<i64>) -> R<()> {
    core.touch();
    core.with(|v| v.snooze_backup_reminder(days.unwrap_or(7)))
}

/// Quick search → "Открыть в Sandiq": show the main window searching for `query`.
#[tauri::command]
pub fn open_in_main(app: tauri::AppHandle, query: String) {
    if let Some(w) = app.get_webview_window("quick") {
        let _ = w.hide();
    }
    crate::show_main_with(&app, "vault://search", json!({ "query": query }));
}

#[tauri::command]
pub fn hide_quick(app: tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("quick") {
        let _ = w.hide();
    }
}

#[tauri::command]
pub fn show_main(app: tauri::AppHandle) {
    crate::show_main(&app);
}

/// The page of this window has loaded and listens to events.
#[tauri::command]
pub fn page_ready(app: tauri::AppHandle, window: tauri::WebviewWindow) {
    crate::windows::page_ready(&app, window.label());
}

/// The main window has (or no longer has) an entry with unsaved changes.
#[tauri::command]
pub fn main_dirty(app: tauri::AppHandle, dirty: bool) {
    crate::windows::set_main_dirty(&app, dirty);
}

/// Browsers waiting for an answer to pairing: a main window opened after the
/// request still shows it.
#[tauri::command]
pub fn pairing_requests(core: Ctx) -> Value {
    json!(core.pending_pairings())
}

#[tauri::command]
pub fn data_dir() -> R<String> {
    Paths::from_env().map(|p| p.home.display().to_string()).map_err(err)
}

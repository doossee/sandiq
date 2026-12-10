//! Updates from inside the app: `latest.json` of the newest GitHub release
//! lists a signed file for each platform. The file is downloaded, its
//! signature checked against the public key in `tauri.conf.json` (minisign,
//! Ed25519) together with the version it was signed for, and only a newer
//! version is accepted. Then the vault is saved and locked, the update
//! installed and the app restarted. See docs/updates.md.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_updater::{Error as UpdaterError, Update, UpdaterExt};

use crate::core::Core;

/// The update the last check found, kept for «Обновить».
static PENDING: Mutex<Option<Update>> = Mutex::new(None);

/// Why this copy of the app cannot update itself, if it cannot:
/// "source" (built outside the release workflow: an update would replace it
/// with the project's build — and, on a Mac, a build signed with your own
/// Developer ID with an unsigned one), "unsigned" (no update key), "package"
/// (Linux .deb/.rpm: updated by the package, not by the app).
pub(crate) fn unsupported(app: &AppHandle) -> Option<&'static str> {
    // set by .github/workflows/release.yml for the builds it publishes
    if option_env!("SANDIQ_RELEASE_BUILD").is_none() {
        return Some("source");
    }
    let pubkey = app
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|u| u.get("pubkey"))
        .and_then(|k| k.as_str())
        .unwrap_or("");
    if pubkey.trim().is_empty() {
        return Some("unsigned");
    }
    #[cfg(target_os = "linux")]
    if std::env::var_os("APPIMAGE").is_none() {
        return Some("package");
    }
    let _ = app;
    None
}

fn explain(e: UpdaterError) -> String {
    match e {
        UpdaterError::Reqwest(_) | UpdaterError::Network(_) => {
            "не удалось связаться с GitHub — проверьте сеть".into()
        }
        UpdaterError::TargetNotFound(_) | UpdaterError::TargetsNotFound(_) => {
            "для этой системы в новой версии нет файла обновления — скачайте её с GitHub".into()
        }
        UpdaterError::Minisign(_)
        | UpdaterError::Base64(_)
        | UpdaterError::SignatureUtf8(_)
        | UpdaterError::MissingSignedVersion
        | UpdaterError::SignedVersionMismatch { .. } => {
            "подпись обновления не сошлась — оно не установлено. Скачайте версию с GitHub и сообщите автору".into()
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use base64::{engine::general_purpose::STANDARD as BASE64, Engine};

    #[test]
    fn keychain_items_are_handed_over_under_the_tokens_service() {
        assert_eq!(sandiq_core::github::KEYRING_SERVICE, sandiq_macos::SERVICE);
    }

    #[test]
    fn updater_config_is_strict() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let u = &conf["plugins"]["updater"];
        // a signature must name the version it was made for: no downgrade by an edited manifest
        assert_eq!(u["requireSignedVersion"], true);
        for key in ["dangerousInsecureTransportProtocol", "dangerousAcceptInvalidCerts", "dangerousAcceptInvalidHostnames", "allowDowngrades"] {
            assert!(u.get(key).is_none(), "{key}");
        }
        // the project's update key (docs/updates.md): a minisign public key, base64 as written by `tauri signer generate`
        let pubkey = String::from_utf8(BASE64.decode(u["pubkey"].as_str().unwrap()).unwrap()).unwrap();
        let mut lines = pubkey.lines();
        assert_eq!(lines.next(), Some("untrusted comment: minisign public key: 4CC04C0198B39002"));
        let key = BASE64.decode(lines.next().unwrap()).unwrap();
        assert_eq!((&key[..2], key.len()), (&b"Ed"[..], 42));
        let endpoints = u["endpoints"].as_array().unwrap();
        assert!(!endpoints.is_empty());
        for e in endpoints {
            assert!(e.as_str().unwrap().starts_with("https://github.com/doossee/sandiq/releases/"), "{e}");
        }
    }
}

/// The Keychain lets only the build that wrote an item read it without asking
/// for the login password. The new version is on disk now: give it this
/// version's items (the GitHub token, each vault's Touch ID key), so the update
/// brings no Keychain dialogs. Whatever cannot move stays as it was.
#[cfg(target_os = "macos")]
fn hand_keychain_over(core: &Core) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut accounts = vec![sandiq_core::github::KEYRING_ACCOUNT.to_string()];
    accounts.extend(core.vault_ids().iter().map(|id| sandiq_core::vaults::keychain_account(id)));
    match sandiq_macos::hand_over(&exe, &accounts) {
        Ok(n) => sandiq_core::config::log_event(&core.paths(), &format!("update: {n} keychain item(s) handed to the new version")),
        Err(e) => sandiq_core::config::log_event(&core.paths(), &format!("update: keychain items stay with this version: {e}")),
    }
}

/// Looks for a newer version: `{supported, why?, update: {version, date} | null}`.
#[tauri::command]
pub async fn update_check(app: AppHandle) -> Result<Value, String> {
    if let Some(why) = unsupported(&app) {
        return Ok(json!({"supported": false, "why": why, "update": null}));
    }
    let update = match app.updater().map_err(explain)?.check().await {
        Ok(update) => update,
        // the newest release has no latest.json: still building (files come ~20 min
        // after it is published) or released without the update key — nothing to offer
        Err(UpdaterError::ReleaseNotFound) => None,
        Err(e) => return Err(explain(e)),
    };
    let found = update.as_ref().map(|u| json!({"version": u.version, "date": u.date.map(|d| d.to_string())}));
    *PENDING.lock().unwrap() = update;
    Ok(json!({"supported": true, "update": found}))
}

/// Downloads and checks the update found by the last check (progress in
/// `update://progress`, percent), then saves and locks the vault, installs
/// and restarts. Returns only on failure.
#[tauri::command]
pub async fn update_install(app: AppHandle, core: State<'_, Arc<Core>>) -> Result<(), String> {
    let update = PENDING.lock().unwrap().clone().ok_or("сначала проверьте обновления")?;
    let mut got: u64 = 0;
    let mut shown = u64::MAX;
    let bytes = update
        .download(
            |chunk, total| {
                got += chunk as u64;
                if let Some(total) = total.filter(|t| *t > 0) {
                    let percent = (got * 100 / total).min(100);
                    if percent != shown {
                        shown = percent;
                        let _ = app.emit("update://progress", percent);
                    }
                }
            },
            || {},
        )
        .await
        .map_err(explain)?;
    // the file is here and its signature holds: only now touch the app and the vault.
    // macOS and Linux replace the app on disk while it runs, so a failed install
    // leaves the vault open; the Windows installer ends the app, so lock first.
    #[cfg(not(target_os = "windows"))]
    {
        update.install(bytes).map_err(explain)?;
        core.lock("update");
    }
    #[cfg(target_os = "macos")]
    hand_keychain_over(&core);
    #[cfg(target_os = "windows")]
    {
        core.lock("update");
        update.install(bytes).map_err(explain)?;
    }
    app.restart();
}

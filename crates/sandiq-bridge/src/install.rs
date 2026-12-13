//! Registers `sandiq-native-host` with the browsers (Native Messaging host
//! manifests). Without this the extension cannot reach the app.

use std::path::{Path, PathBuf};

pub const HOST_NAME: &str = "app.sandiq.host";

/// ID of the Sandiq extension loaded unpacked or packed by hand, fixed by the
/// public key in `extension/static/manifest.json`.
pub const EXTENSION_ID: &str = "bhlpibdigffbkniamnjlcohffbebnhfo";

/// ID of the Sandiq extension in the Chrome Web Store (assigned by the store:
/// the store package has no `key`).
pub const CHROME_WEB_STORE_ID: &str = "kclejbiihamgljojkfmoghpddhgjkjke";

/// Every Sandiq extension the host answers: the one loaded by hand and the
/// stores' copies. A new store's ID goes here and into `extension/install-host.sh`.
pub const EXTENSION_IDS: &[&str] = &[EXTENSION_ID, CHROME_WEB_STORE_ID];

/// Is `origin` (what Chromium passes the host, `chrome-extension://<id>/`)
/// one of the Sandiq extensions?
pub fn is_sandiq_origin(origin: &str) -> bool {
    origin
        .strip_prefix("chrome-extension://")
        .map(|rest| rest.trim_end_matches('/'))
        .is_some_and(|id| EXTENSION_IDS.contains(&id))
}

/// Directories where Chromium-based browsers look for host manifests.
pub fn manifest_dirs() -> Vec<PathBuf> {
    let Some(home) = dirs_home() else { return Vec::new() };
    let rel: &[&str] = if cfg!(target_os = "macos") {
        &[
            "Library/Application Support/Google/Chrome/NativeMessagingHosts",
            "Library/Application Support/Microsoft Edge/NativeMessagingHosts",
            "Library/Application Support/Chromium/NativeMessagingHosts",
            "Library/Application Support/BraveSoftware/Brave-Browser/NativeMessagingHosts",
        ]
    } else {
        &[
            ".config/google-chrome/NativeMessagingHosts",
            ".config/microsoft-edge/NativeMessagingHosts",
            ".config/chromium/NativeMessagingHosts",
            ".config/BraveSoftware/Brave-Browser/NativeMessagingHosts",
        ]
    };
    rel.iter().map(|r| home.join(r)).collect()
}

fn dirs_home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

pub fn manifest_json(host_path: &Path, extension_ids: &[&str]) -> String {
    let origins: Vec<String> = extension_ids
        .iter()
        .map(|id| format!("chrome-extension://{id}/"))
        .collect();
    serde_json::to_string_pretty(&serde_json::json!({
        "name": HOST_NAME,
        "description": "Sandiq password manager",
        "path": host_path,
        "type": "stdio",
        "allowed_origins": origins,
    }))
    .expect("json")
}

/// Writes the manifest into every browser directory whose browser is installed
/// (its parent folder exists). Returns the written files.
pub fn install(host_path: &Path, extension_ids: &[&str]) -> std::io::Result<Vec<PathBuf>> {
    let json = manifest_json(host_path, extension_ids);
    let mut written = Vec::new();
    for dir in manifest_dirs() {
        let browser_dir = dir.parent().map(Path::to_path_buf).unwrap_or_default();
        if !browser_dir.exists() {
            continue;
        }
        std::fs::create_dir_all(&dir)?;
        let file = dir.join(format!("{HOST_NAME}.json"));
        std::fs::write(&file, &json)?;
        written.push(file);
    }
    Ok(written)
}

/// Rewrites the manifests already registered for `host_path` when they differ
/// (a new version may allow another extension ID). Manifests of another host
/// binary, such as a developer's build, are left alone. Returns the files
/// written.
pub fn refresh(host_path: &Path, extension_ids: &[&str]) -> std::io::Result<Vec<PathBuf>> {
    let json = manifest_json(host_path, extension_ids);
    let mut written = Vec::new();
    for dir in manifest_dirs() {
        let file = dir.join(format!("{HOST_NAME}.json"));
        let Ok(current) = std::fs::read_to_string(&file) else { continue };
        if current == json || !registers(&current, host_path) {
            continue;
        }
        std::fs::write(&file, &json)?;
        written.push(file);
    }
    Ok(written)
}

/// Is it this app's registration: our host name, started from `host_path`?
fn registers(manifest: &str, host_path: &Path) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(manifest) else { return false };
    let Some(path) = v.get("path").and_then(|p| p.as_str()) else { return false };
    let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    };
    v.get("name").and_then(|n| n.as_str()) == Some(HOST_NAME) && same(Path::new(path), host_path)
}

/// Finds the host binary bundled next to the running executable (inside
/// Sandiq.app, the .deb/.rpm/AppImage). Only that one is registered: a binary
/// from a shared folder such as /usr/local/bin could be someone else's.
pub fn find_host_binary() -> Option<PathBuf> {
    let name = if cfg!(windows) { "sandiq-native-host.exe" } else { "sandiq-native-host" };
    let exe = std::env::current_exe().ok()?;
    let candidate = exe.parent()?.join(name);
    candidate.is_file().then_some(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sandiq_origins_are_answered() {
        assert!(is_sandiq_origin("chrome-extension://bhlpibdigffbkniamnjlcohffbebnhfo/"));
        assert!(is_sandiq_origin("chrome-extension://bhlpibdigffbkniamnjlcohffbebnhfo"));
        // the copy from the Chrome Web Store
        assert!(is_sandiq_origin("chrome-extension://kclejbiihamgljojkfmoghpddhgjkjke/"));
        assert!(!is_sandiq_origin("chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/"));
        assert!(!is_sandiq_origin("chrome-extension://bhlpibdigffbkniamnjlcohffbebnhfoX/"));
        assert!(!is_sandiq_origin("https://bhlpibdigffbkniamnjlcohffbebnhfo/"));
        assert!(!is_sandiq_origin(""));
    }

    #[test]
    fn the_manifest_allows_every_sandiq_extension() {
        let json = manifest_json(Path::new("/opt/sandiq-native-host"), EXTENSION_IDS);
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        let origins: Vec<&str> = v["allowed_origins"].as_array().unwrap().iter().map(|o| o.as_str().unwrap()).collect();
        assert_eq!(origins.len(), EXTENSION_IDS.len());
        for id in EXTENSION_IDS {
            assert!(origins.contains(&format!("chrome-extension://{id}/").as_str()));
        }
    }

    #[test]
    fn install_host_script_allows_the_same_extensions() {
        let script = include_str!("../../../extension/install-host.sh");
        let line = script.lines().find(|l| l.starts_with("EXTENSION_IDS=(")).expect("EXTENSION_IDS in install-host.sh");
        let ids: Vec<&str> = line["EXTENSION_IDS=(".len()..].trim_end_matches(')').split_whitespace().collect();
        assert_eq!(ids, EXTENSION_IDS);
    }

    #[test]
    fn refresh_touches_only_this_hosts_manifests() {
        let dir = std::env::temp_dir().join(format!("sandiq-refresh-{}", std::process::id()));
        let host = dir.join("sandiq-native-host");
        let other = dir.join("dev-host");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&host, "").unwrap();
        std::fs::write(&other, "").unwrap();
        let old = manifest_json(&host, &["aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"]);
        assert!(registers(&old, &host));
        assert!(!registers(&old, &other));
        assert!(!registers(&manifest_json(&other, EXTENSION_IDS), &host));
        assert!(!registers("not json", &host));
        assert!(!registers(&old.replace(HOST_NAME, "com.example.other"), &host));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

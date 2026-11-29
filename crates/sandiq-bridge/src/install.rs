//! Registers `sandiq-native-host` with the browsers (Native Messaging host
//! manifests). Without this the extension cannot reach the app.

use std::path::{Path, PathBuf};

pub const HOST_NAME: &str = "app.sandiq.host";

/// ID of the Sandiq extension, fixed by the public key in
/// `extension/static/manifest.json`.
pub const EXTENSION_ID: &str = "bhlpibdigffbkniamnjlcohffbebnhfo";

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

/// Finds the host binary: next to the running executable (inside Sandiq.app it
/// is bundled there), then in the usual install locations.
pub fn find_host_binary() -> Option<PathBuf> {
    let name = if cfg!(windows) { "sandiq-native-host.exe" } else { "sandiq-native-host" };
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(name));
        }
    }
    candidates.push(PathBuf::from("/usr/local/bin").join(name));
    candidates.push(PathBuf::from("/opt/homebrew/bin").join(name));
    if let Some(home) = dirs_home() {
        candidates.push(home.join(".cargo/bin").join(name));
    }
    candidates.into_iter().find(|p| p.is_file())
}

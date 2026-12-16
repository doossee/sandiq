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

/// Directories where Chromium-based browsers look for host manifests (macOS,
/// Linux; Windows uses the registry, see `install`).
#[cfg(not(windows))]
pub fn manifest_dirs() -> Vec<PathBuf> {
    let Some(home) = dirs_home() else { return Vec::new() };
    let rel: &[&str] = if cfg!(target_os = "macos") {
        &[
            "Library/Application Support/Google/Chrome/NativeMessagingHosts",
            "Library/Application Support/Microsoft Edge/NativeMessagingHosts",
            "Library/Application Support/Chromium/NativeMessagingHosts",
            "Library/Application Support/BraveSoftware/Brave-Browser/NativeMessagingHosts",
            "Library/Application Support/Vivaldi/NativeMessagingHosts",
        ]
    } else {
        &[
            ".config/google-chrome/NativeMessagingHosts",
            ".config/microsoft-edge/NativeMessagingHosts",
            ".config/chromium/NativeMessagingHosts",
            ".config/BraveSoftware/Brave-Browser/NativeMessagingHosts",
            ".config/vivaldi/NativeMessagingHosts",
        ]
    };
    rel.iter().map(|r| home.join(r)).collect()
}

#[cfg(not(windows))]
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

/// Windows: Chromium browsers find hosts through the registry, not folders:
/// `HKCU\<key>\app.sandiq.host` holds the path of the manifest file. The
/// browser is there when its profile folder under %LOCALAPPDATA% is.
#[cfg(any(windows, test))]
const WINDOWS_BROWSERS: &[(&str, &str)] = &[
    (r"Software\Google\Chrome\NativeMessagingHosts", r"Google\Chrome\User Data"),
    (r"Software\Microsoft\Edge\NativeMessagingHosts", r"Microsoft\Edge\User Data"),
    (r"Software\Chromium\NativeMessagingHosts", r"Chromium\User Data"),
    (r"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts", r"BraveSoftware\Brave-Browser\User Data"),
    // Vivaldi reads Chrome's key
    (r"Software\Google\Chrome\NativeMessagingHosts", r"Vivaldi\User Data"),
];

/// Windows: the one manifest file every browser's registry key points to.
#[cfg(any(windows, test))]
fn windows_manifest(local_app_data: &Path) -> PathBuf {
    local_app_data.join("Sandiq").join("NativeMessagingHosts").join(format!("{HOST_NAME}.json"))
}

/// Windows registration with the registry write passed in (`set_key(key,
/// value)` sets the key's default value): writes the manifest file, then one
/// key per installed browser. Returns the keys set.
#[cfg(any(windows, test))]
fn install_windows(
    host_path: &Path,
    extension_ids: &[&str],
    local_app_data: &Path,
    set_key: &mut dyn FnMut(&str, &str) -> std::io::Result<()>,
) -> std::io::Result<Vec<PathBuf>> {
    let file = windows_manifest(local_app_data);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&file, manifest_json(host_path, extension_ids))?;
    let mut set = Vec::new();
    for (key, profile) in WINDOWS_BROWSERS {
        if !local_app_data.join(profile).exists() {
            continue;
        }
        let key = format!(r"{key}\{HOST_NAME}");
        if set.contains(&PathBuf::from(format!(r"HKCU\{key}"))) {
            continue;
        }
        set_key(&key, &file.to_string_lossy())?;
        set.push(PathBuf::from(format!(r"HKCU\{key}")));
    }
    Ok(set)
}

#[cfg(windows)]
fn local_app_data() -> std::io::Result<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| std::io::Error::other("нет переменной LOCALAPPDATA"))
}

/// HKCU\`key` = `value` (the default value, a string).
#[cfg(windows)]
fn set_registry_default(key: &str, value: &str) -> std::io::Result<()> {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
    };
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (wkey, wvalue) = (wide(key), wide(value));
    let mut h = std::ptr::null_mut();
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            wkey.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            std::ptr::null(),
            &mut h,
            std::ptr::null_mut(),
        )
    };
    if rc != 0 {
        return Err(std::io::Error::from_raw_os_error(rc as i32));
    }
    let bytes = (wvalue.len() * 2) as u32;
    let rc = unsafe { RegSetValueExW(h, std::ptr::null(), 0, REG_SZ, wvalue.as_ptr().cast(), bytes) };
    unsafe { RegCloseKey(h) };
    if rc != 0 {
        return Err(std::io::Error::from_raw_os_error(rc as i32));
    }
    Ok(())
}

/// Registers the host with every installed browser. Returns what was
/// written: manifest files (macOS, Linux) or registry keys (Windows).
#[cfg(windows)]
pub fn install(host_path: &Path, extension_ids: &[&str]) -> std::io::Result<Vec<PathBuf>> {
    install_windows(host_path, extension_ids, &local_app_data()?, &mut set_registry_default)
}

/// Writes the manifest into every browser directory whose browser is installed
/// (its parent folder exists). Returns the written files.
#[cfg(not(windows))]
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
    #[cfg(windows)]
    let files = vec![windows_manifest(&local_app_data()?)];
    #[cfg(not(windows))]
    let files: Vec<PathBuf> = manifest_dirs().into_iter().map(|dir| dir.join(format!("{HOST_NAME}.json"))).collect();
    for file in files {
        let Ok(current) = std::fs::read_to_string(&file) else { continue };
        if current == json || !registers(&current, host_path) {
            continue;
        }
        std::fs::write(&file, &json)?;
        written.push(file);
    }
    Ok(written)
}

/// The browser a written manifest or registry key is for ("Chrome", "Edge"…),
/// so the app can say where it registered.
pub fn browser_of(written: &Path) -> &'static str {
    let s = written.to_string_lossy().to_lowercase();
    // "chromium" before "chrome" would not matter (it does not contain it), but
    // Edge's and Brave's folders and keys must win over the generic names
    for (needle, name) in [("brave", "Brave"), ("vivaldi", "Vivaldi"), ("edge", "Edge"), ("chromium", "Chromium"), ("chrome", "Chrome")] {
        if s.contains(needle) {
            return name;
        }
    }
    "браузер"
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
    fn windows_registration_points_each_installed_browser_at_one_manifest() {
        let local = tempfile::tempdir().unwrap();
        // Edge and Brave are installed, Chrome and Chromium are not
        std::fs::create_dir_all(local.path().join(r"Microsoft\Edge\User Data")).unwrap();
        std::fs::create_dir_all(local.path().join(r"BraveSoftware\Brave-Browser\User Data")).unwrap();
        let host = Path::new(r"C:\Program Files\Sandiq\sandiq-native-host.exe");
        let mut keys = Vec::new();
        let set = install_windows(host, EXTENSION_IDS, local.path(), &mut |k, v| {
            keys.push((k.to_string(), v.to_string()));
            Ok(())
        })
        .unwrap();
        let file = windows_manifest(local.path());
        assert_eq!(
            keys.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            [
                r"Software\Microsoft\Edge\NativeMessagingHosts\app.sandiq.host",
                r"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts\app.sandiq.host"
            ]
        );
        assert!(keys.iter().all(|(_, v)| Path::new(v) == file));
        assert_eq!(set.len(), 2);
        let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(json["path"], r"C:\Program Files\Sandiq\sandiq-native-host.exe");
        assert_eq!(json["allowed_origins"].as_array().unwrap().len(), EXTENSION_IDS.len());
        // Vivaldi reads Chrome's key: one key for both
        let both = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(both.path().join(r"Google\Chrome\User Data")).unwrap();
        std::fs::create_dir_all(both.path().join(r"Vivaldi\User Data")).unwrap();
        let mut n = 0;
        let set = install_windows(host, EXTENSION_IDS, both.path(), &mut |_, _| {
            n += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!((set.len(), n), (1, 1));
        // no browser at all: the manifest is written, no key is set
        let empty = tempfile::tempdir().unwrap();
        let none = install_windows(host, EXTENSION_IDS, empty.path(), &mut |_, _| panic!("no browser")).unwrap();
        assert!(none.is_empty());
    }

    #[test]
    fn written_places_name_their_browser() {
        for (path, name) in [
            ("/home/a/.config/google-chrome/NativeMessagingHosts/app.sandiq.host.json", "Chrome"),
            ("/Users/a/Library/Application Support/Microsoft Edge/NativeMessagingHosts/x.json", "Edge"),
            ("/home/a/.config/chromium/NativeMessagingHosts/x.json", "Chromium"),
            ("/home/a/.config/BraveSoftware/Brave-Browser/NativeMessagingHosts/x.json", "Brave"),
            ("/Users/a/Library/Application Support/Vivaldi/NativeMessagingHosts/x.json", "Vivaldi"),
            (r"HKCU\Software\Microsoft\Edge\NativeMessagingHosts\app.sandiq.host", "Edge"),
            (r"HKCU\Software\Google\Chrome\NativeMessagingHosts\app.sandiq.host", "Chrome"),
        ] {
            assert_eq!(browser_of(Path::new(path)), name, "{path}");
        }
    }

    #[test]
    fn the_extension_knows_the_same_extensions() {
        // the extension names them when the browser will not let a copy in
        let ts = include_str!("../../../extension/src/lib/ids.ts");
        let ids: Vec<&str> = ts
            .split('\'')
            .filter(|s| s.len() == 32 && s.bytes().all(|b| (b'a'..=b'p').contains(&b)))
            .collect();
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

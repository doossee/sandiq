//! The `sandiq` command for the terminal comes with the app: `sandiq-cli` next
//! to the app's own executable (Sandiq.app/Contents/MacOS, /usr/bin in the
//! .deb/.rpm, inside the AppImage). Settings → Terminal puts a link to it where
//! shells look for commands, so the command updates together with the app:
//!
//! * macOS: `/usr/local/bin/sandiq` (on every shell's PATH via /etc/paths). The
//!   folder belongs to root on a fresh Mac: macOS then asks for an administrator
//!   password (or Touch ID) once.
//! * Linux: `~/.local/bin/sandiq`. The AppImage is mounted at a new place on
//!   every start, so it gets a copy instead of a link, refreshed when the app
//!   is updated.
//! * Windows: a copy in `%LOCALAPPDATA%\Programs\Sandiq\bin\sandiq.exe` (a link
//!   would need administrator rights), that folder added to the user's PATH;
//!   refreshed when the app is updated, like the AppImage's.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde_json::{json, Value};

const BUNDLED: &str = if cfg!(windows) { "sandiq-cli.exe" } else { "sandiq-cli" };

/// The command bundled with this copy of the app.
pub fn bundled() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let candidate = exe.parent()?.join(BUNDLED);
    candidate.is_file().then_some(candidate)
}

/// Where the command goes.
pub fn target() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        Some(PathBuf::from("/usr/local/bin/sandiq"))
    } else if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA")
            .filter(|d| !d.is_empty())
            .map(|d| PathBuf::from(d).join("Programs").join("Sandiq").join("bin").join("sandiq.exe"))
    } else if cfg!(unix) {
        std::env::var_os("HOME").filter(|h| !h.is_empty()).map(|h| PathBuf::from(h).join(".local/bin/sandiq"))
    } else {
        None
    }
}

/// The AppImage cannot be linked to: it is mounted at a new place on every
/// start. On Windows a link needs administrator rights.
fn copies() -> bool {
    cfg!(windows) || (cfg!(target_os = "linux") && std::env::var_os("APPIMAGE").is_some())
}

#[derive(Debug, PartialEq, Eq)]
pub enum Installed {
    No,
    /// Our link (or our copy, identical to the bundled file).
    Yes,
    /// Our copy from an older version of the app.
    Outdated,
    /// Another program with that name (e.g. installed from an archive by hand).
    Other,
}

pub fn installed(src: &Path, dst: &Path, copy: bool) -> Installed {
    let Ok(meta) = fs::symlink_metadata(dst) else { return Installed::No };
    if meta.file_type().is_symlink() {
        let points = fs::read_link(dst).ok();
        let same = points.as_deref() == Some(src)
            || matches!((fs::canonicalize(dst), fs::canonicalize(src)), (Ok(a), Ok(b)) if a == b);
        return if same { Installed::Yes } else { Installed::Other };
    }
    if copy && meta.is_file() {
        return match (fs::read(dst), fs::read(src)) {
            (Ok(a), Ok(b)) if a == b => Installed::Yes,
            _ if marker_says(dst) => Installed::Outdated,
            _ => Installed::Other,
        };
    }
    Installed::Other
}

/// Puts the link (or copy) in place, replacing whatever was at `dst`.
pub fn place(src: &Path, dst: &Path, copy: bool) -> io::Result<()> {
    let dir = dst.parent().ok_or_else(|| io::Error::other("нет папки"))?;
    fs::create_dir_all(dir)?;
    let tmp = dir.join(".sandiq.installing");
    let _ = fs::remove_file(&tmp);
    if copy {
        fs::copy(src, &tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))?;
        }
    } else {
        #[cfg(unix)]
        std::os::unix::fs::symlink(src, &tmp)?;
        #[cfg(not(unix))]
        return Err(io::Error::other("не поддерживается"));
    }
    // a link or file swapped in at once: the old command works until then
    fs::rename(&tmp, dst).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

// A copy (AppImage) is ours if the app wrote it: then it is refreshed on update.
fn marker() -> Option<PathBuf> {
    Some(sandiq_core::config::Paths::from_env().ok()?.home.join("cli-copy"))
}

fn marker_says(dst: &Path) -> bool {
    marker()
        .and_then(|m| fs::read_to_string(m).ok())
        .is_some_and(|s| Path::new(s.trim()) == dst)
}

fn set_marker(dst: &Path, on: bool) {
    if let Some(m) = marker() {
        let _ = if on { fs::write(m, dst.display().to_string()) } else { fs::remove_file(m) };
    }
}

/// Is `dir` on this process's PATH (the shell's may differ, but usually not).
fn on_path(dir: &Path) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d == dir))
}

/// Windows: is `dir` on the user's PATH (the one new terminals get; this
/// process still has the PATH it started with).
fn on_user_path(dir: &Path) -> bool {
    #[cfg(windows)]
    return user_path::has(dir);
    #[cfg(not(windows))]
    {
        let _ = dir;
        false
    }
}

/// One folder of a Windows PATH value (';'-separated, case does not matter,
/// a trailing backslash neither).
#[cfg(any(windows, test))]
fn same_dir(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.trim().trim_end_matches('\\').to_lowercase();
    !a.trim().is_empty() && norm(a) == norm(b)
}

/// `path` with `dir` added at the end; None if it is there already.
#[cfg(any(windows, test))]
fn path_with(path: &str, dir: &str) -> Option<String> {
    if path.split(';').any(|d| same_dir(d, dir)) {
        return None;
    }
    let kept = path.trim_end_matches(';');
    Some(if kept.is_empty() { dir.to_string() } else { format!("{kept};{dir}") })
}

/// `path` without `dir`; None if it was not there.
#[cfg(any(windows, test))]
fn path_without(path: &str, dir: &str) -> Option<String> {
    let parts: Vec<&str> = path.split(';').collect();
    let kept: Vec<&str> = parts.iter().copied().filter(|d| !same_dir(d, dir)).collect();
    (kept.len() != parts.len()).then(|| kept.join(";"))
}

/// The user's PATH in the registry (HKCU\Environment\Path): read, changed, and
/// announced to the running programs, so new terminals see it.
#[cfg(windows)]
mod user_path {
    use std::{io, path::Path, ptr};

    use windows_sys::Win32::{
        Foundation::ERROR_FILE_NOT_FOUND,
        System::Registry::{
            RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_EXPAND_SZ, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
        },
        UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE},
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    /// The value and its type (REG_EXPAND_SZ when there is none yet).
    fn read() -> io::Result<(String, u32)> {
        let (key, name) = (wide("Environment"), wide("Path"));
        let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
        let (mut ty, mut size) = (0u32, 0u32);
        let rc = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), flags, &mut ty, ptr::null_mut(), &mut size) };
        if rc == ERROR_FILE_NOT_FOUND {
            return Ok((String::new(), REG_EXPAND_SZ));
        }
        if rc != 0 {
            return Err(io::Error::from_raw_os_error(rc as i32));
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2) + 1];
        let mut size = (buf.len() * 2) as u32;
        let rc = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), flags, &mut ty, buf.as_mut_ptr().cast(), &mut size)
        };
        if rc != 0 {
            return Err(io::Error::from_raw_os_error(rc as i32));
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Ok((String::from_utf16_lossy(&buf[..len]), ty))
    }

    fn write(value: &str, ty: u32) -> io::Result<()> {
        let (key, name, data) = (wide("Environment"), wide("Path"), wide(value));
        let rc = unsafe {
            RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), ty, data.as_ptr().cast(), (data.len() * 2) as u32)
        };
        if rc != 0 {
            return Err(io::Error::from_raw_os_error(rc as i32));
        }
        // Explorer and new terminals pick the new PATH up
        let what = wide("Environment");
        unsafe {
            SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, what.as_ptr() as isize, SMTO_ABORTIFHUNG, 2000, ptr::null_mut())
        };
        Ok(())
    }

    pub fn has(dir: &Path) -> bool {
        read().is_ok_and(|(p, _)| p.split(';').any(|d| super::same_dir(d, &dir.to_string_lossy())))
    }

    pub fn add(dir: &Path) -> io::Result<()> {
        let (path, ty) = read()?;
        match super::path_with(&path, &dir.to_string_lossy()) {
            Some(new) => write(&new, ty),
            None => Ok(()),
        }
    }

    pub fn remove(dir: &Path) -> io::Result<()> {
        let (path, ty) = read()?;
        match super::path_without(&path, &dir.to_string_lossy()) {
            Some(new) => write(&new, ty),
            None => Ok(()),
        }
    }
}

pub fn status() -> Value {
    let (Some(src), Some(dst)) = (bundled(), target()) else {
        return json!({ "supported": false });
    };
    let state = installed(&src, &dst, copies());
    json!({
        "supported": true,
        "path": dst.display().to_string(),
        "state": match state {
            Installed::No => "no",
            Installed::Yes => "yes",
            Installed::Outdated => "outdated",
            Installed::Other => "other",
        },
        "on_path": dst.parent().is_some_and(|d| on_path(d) || on_user_path(d)),
    })
}

/// "Install": puts the command in place; on macOS asks for an administrator
/// password if /usr/local/bin is not writable.
pub fn install() -> Result<(), String> {
    let src = bundled().ok_or("Команда не входит в эту сборку Sandiq")?;
    let dst = target().ok_or("Здесь команда ставится отдельно")?;
    let s = src.display().to_string();
    if s.contains("/AppTranslocation/") || s.starts_with("/Volumes/") {
        return Err("Сначала перенесите Sandiq в папку «Программы» и откройте его оттуда — иначе команда пропадёт".into());
    }
    let copy = copies();
    match place(&src, &dst, copy) {
        Ok(()) => {
            set_marker(&dst, copy);
            #[cfg(windows)]
            if let Some(dir) = dst.parent() {
                user_path::add(dir).map_err(|e| format!("Команда скопирована, но папку не удалось добавить в PATH: {e}"))?;
            }
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied && cfg!(target_os = "macos") => {
            as_admin(&format!("/bin/mkdir -p {dir} && /bin/ln -sfn {src} {dst}", dir = sh(dst.parent().unwrap()), src = sh(&src), dst = sh(&dst)))
        }
        Err(e) => Err(format!("Не удалось записать {}: {e}", dst.display())),
    }
}

/// "Remove": only our own link or copy.
pub fn remove() -> Result<(), String> {
    let src = bundled().ok_or("Команда не входит в эту сборку Sandiq")?;
    let dst = target().ok_or("Здесь команда ставится отдельно")?;
    let copy = copies();
    if !matches!(installed(&src, &dst, copy), Installed::Yes | Installed::Outdated) {
        return Err(format!("{} — не команда Sandiq, удалите её сами, если она не нужна", dst.display()));
    }
    match fs::remove_file(&dst) {
        Ok(()) => {
            set_marker(&dst, false);
            #[cfg(windows)]
            if let Some(dir) = dst.parent() {
                let _ = user_path::remove(dir);
            }
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied && cfg!(target_os = "macos") => {
            as_admin(&format!("/bin/rm -f {}", sh(&dst)))
        }
        Err(e) => Err(format!("Не удалось удалить {}: {e}", dst.display())),
    }
}

/// After an update of the AppImage: our copy follows the new version.
pub fn refresh() {
    if !copies() {
        return;
    }
    if let (Some(src), Some(dst)) = (bundled(), target()) {
        if installed(&src, &dst, true) == Installed::Outdated {
            let _ = place(&src, &dst, true);
        }
    }
}

/// A path as one shell word.
fn sh(p: &Path) -> String {
    format!("'{}'", p.display().to_string().replace('\'', r"'\''"))
}

/// Runs a shell command as root after macOS asks for an administrator password.
fn as_admin(command: &str) -> Result<(), String> {
    let quoted = command.replace('\\', r"\\").replace('"', "\\\"");
    let script = format!(
        "do shell script \"{quoted}\" with prompt \"Sandiq добавляет команду sandiq для Терминала.\" with administrator privileges"
    );
    let out = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .output()
        .map_err(|e| format!("osascript: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&out.stderr);
    if why.contains("-128") {
        Err("Отменено".into())
    } else {
        Err(format!("Не получилось: {}", why.trim()))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn link_and_copy() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("app/sandiq-cli");
        fs::create_dir_all(src.parent().unwrap()).unwrap();
        fs::write(&src, b"v1").unwrap();
        let dst = dir.path().join("bin/sandiq");

        assert_eq!(installed(&src, &dst, false), Installed::No);
        place(&src, &dst, false).unwrap();
        assert_eq!(installed(&src, &dst, false), Installed::Yes);
        assert_eq!(fs::read(&dst).unwrap(), b"v1");
        // replaces another program, and again our own link
        fs::remove_file(&dst).unwrap();
        fs::write(&dst, b"someone else's").unwrap();
        assert_eq!(installed(&src, &dst, false), Installed::Other);
        place(&src, &dst, false).unwrap();
        place(&src, &dst, false).unwrap();
        assert_eq!(installed(&src, &dst, false), Installed::Yes);
        assert!(!dir.path().join("bin/.sandiq.installing").exists());

        // a link to another file is not ours
        let other = dir.path().join("other");
        fs::write(&other, b"x").unwrap();
        fs::remove_file(&dst).unwrap();
        std::os::unix::fs::symlink(&other, &dst).unwrap();
        assert_eq!(installed(&src, &dst, false), Installed::Other);

        // a copy: identical is ours, different is someone else's (no marker here)
        fs::remove_file(&dst).unwrap();
        place(&src, &dst, true).unwrap();
        assert!(!fs::symlink_metadata(&dst).unwrap().file_type().is_symlink());
        assert_eq!(installed(&src, &dst, true), Installed::Yes);
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&dst).unwrap().permissions().mode() & 0o777, 0o755);
        fs::write(&src, b"v2").unwrap();
        assert_eq!(installed(&src, &dst, true), Installed::Other);
    }

    #[test]
    fn shell_word() {
        assert_eq!(sh(Path::new("/Applications/Sandiq.app/x")), "'/Applications/Sandiq.app/x'");
        assert_eq!(sh(Path::new("/a/it's")), r"'/a/it'\''s'");
    }
}

#[cfg(test)]
mod path_tests {
    #[test]
    fn windows_path_gets_the_folder_once_and_loses_only_it() {
        let dir = r"C:\Users\a\AppData\Local\Programs\Sandiq\bin";
        assert_eq!(super::path_with("", dir).as_deref(), Some(dir));
        let p = r"%USERPROFILE%\.cargo\bin;C:\Tools;";
        let with = super::path_with(p, dir).unwrap();
        assert_eq!(with, format!(r"%USERPROFILE%\.cargo\bin;C:\Tools;{dir}"));
        // already there, in another case or with a trailing backslash
        assert_eq!(super::path_with(&with.to_uppercase(), dir), None);
        assert_eq!(super::path_with(&format!(r"{dir}\"), dir), None);
        assert_eq!(super::path_without(&with, dir).as_deref(), Some(r"%USERPROFILE%\.cargo\bin;C:\Tools"));
        assert_eq!(super::path_without(p, dir), None);
    }
}

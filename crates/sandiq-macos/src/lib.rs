//! macOS integration for the Sandiq app.
//!
//! * **Touch ID quick unlock** (spec 4.1): after the first unlock with the
//!   master password, the database key (SHA-256 of the master password, never
//!   the password itself) is put into the Keychain item `Sandiq / quick-unlock`,
//!   readable only after Touch ID, only on this Mac (`…ThisDeviceOnly`, never
//!   synced to iCloud), and invalidated when the enrolled fingers change
//!   (`biometryCurrentSet`). This needs the data-protection keychain, which
//!   requires the app to be signed with a Team ID. For an unsigned / ad-hoc
//!   build the item goes into the login keychain (readable by this app only,
//!   by its code signature) and every read is gated by a Touch ID check
//!   (LocalAuthentication) — weaker, and reported as such.
//!   The caller enforces "after a restart and every 7 days: master password"
//!   with [`quick_unlock_expired`].
//! * **Sleep / screen lock** notifications so the app can lock itself, and
//!   how long the Mac has had no keyboard or mouse input ([`user_idle`]), so
//!   that auto-lock means "away from the Mac", not "not using Sandiq".
//! * **Handing the keychain items over on an in-app update** ([`hand_over`],
//!   [`adopt`]). A login-keychain item belongs to the build that wrote it:
//!   macOS keeps the writer's code hash in the item (its partition list; with
//!   no Apple Team ID that is the `cdhash`), and any other build may read it
//!   only after the user types the login password into a system dialog -- so
//!   after every update. Before restarting into the new version, the old one
//!   reads its own items, deletes them and runs the new binary with
//!   [`ADOPT_ARG`]; that writes them again, as its own. Checked on a macOS CI
//!   runner: the new build then reads them without a dialog.
//!
//! * **Windows Hello quick unlock** (Windows): the key in the user's Credential
//!   Manager (this computer only), read after a Windows Hello check — a gate in
//!   Sandiq, like `TouchIdGate` on the Mac: another program of the same user
//!   could read the key without the check.
//!
//! Everything else compiles to stubs on other platforms.

/// What the system calls its quick unlock.
pub const BIOMETRY: &str = if cfg!(windows) { "Windows Hello" } else { "Touch ID" };

/// How the quick-unlock key is protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickUnlockMode {
    /// Keychain item with a biometric access control (signed app).
    KeychainBiometry,
    /// Login keychain item, read only after a LocalAuthentication Touch ID check.
    TouchIdGate,
    /// Windows: Credential Manager item, read only after a Windows Hello check.
    HelloGate,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[cfg_attr(windows, error("Windows Hello недоступен на этом компьютере"))]
    #[cfg_attr(not(windows), error("Touch ID недоступен на этом Mac"))]
    Unavailable,
    #[cfg_attr(windows, error("Windows Hello отменён"))]
    #[cfg_attr(not(windows), error("Touch ID отменён"))]
    Cancelled,
    #[error("быстрая разблокировка не настроена")]
    NotSet,
    #[error("Связка ключей: {0}")]
    Keychain(String),
}

/// True when quick unlock must not be used: set before the last restart or
/// more than `max_days` ago.
pub fn quick_unlock_expired(set_at_unix: u64, now_unix: u64, boot_time_unix: Option<u64>, max_days: u64) -> bool {
    if now_unix < set_at_unix || now_unix - set_at_unix > max_days * 86_400 {
        return true;
    }
    match boot_time_unix {
        Some(boot) => set_at_unix < boot,
        // unknown boot time: be strict
        None => true,
    }
}

use zeroize::Zeroizing;

/// The keychain service of every Sandiq item (`github-token`, `quick-unlock…`).
pub const SERVICE: &str = "Sandiq";

/// Run the app binary with this argument to take keychain items over from
/// the build that is updating itself; see [`adopt`].
pub const ADOPT_ARG: &str = "--adopt-keychain-items";

/// One item per line, `account<TAB>secret as hex`.
pub fn encode_items(items: &[(String, Zeroizing<Vec<u8>>)]) -> Zeroizing<Vec<u8>> {
    let mut out = Zeroizing::new(Vec::with_capacity(items.len() * 160));
    for (account, secret) in items {
        out.extend_from_slice(account.as_bytes());
        out.push(b'\t');
        for b in secret.iter() {
            out.push(HEX[(b >> 4) as usize]);
            out.push(HEX[(b & 15) as usize]);
        }
        out.push(b'\n');
    }
    out
}

const HEX: &[u8; 16] = b"0123456789abcdef";

/// The other end of [`encode_items`]; `None` if anything is off.
pub fn decode_items(bytes: &[u8]) -> Option<Vec<(String, Zeroizing<Vec<u8>>)>> {
    fn nibble(c: u8) -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            _ => None,
        }
    }
    let mut items = Vec::new();
    for line in bytes.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
        let tab = line.iter().position(|&b| b == b'\t')?;
        let account = std::str::from_utf8(&line[..tab]).ok()?;
        if !account_ok(account) {
            return None;
        }
        let hex = &line[tab + 1..];
        if hex.len() % 2 != 0 {
            return None;
        }
        let mut secret = Zeroizing::new(Vec::with_capacity(hex.len() / 2));
        for pair in hex.chunks(2) {
            secret.push(nibble(pair[0])? << 4 | nibble(pair[1])?);
        }
        items.push((account.to_string(), secret));
    }
    Some(items)
}

/// Only Sandiq's own item names travel: `github-token`, `quick-unlock`,
/// `quick-unlock:<vault id>`.
fn account_ok(account: &str) -> bool {
    !account.is_empty()
        && account.len() <= 64
        && account.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b':')
}

#[cfg(target_os = "macos")]
mod imp {
    use std::{ptr::NonNull, sync::mpsc, time::Duration};

    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSError, NSFileVersion, NSNotification, NSString, NSURL};
    use objc2_local_authentication::{LAContext, LAPolicy};
    use security_framework::{
        access_control::{ProtectionMode, SecAccessControl},
        passwords::{delete_generic_password_options, generic_password, set_generic_password_options},
        passwords_options::{AccessControlOptions, PasswordOptions},
    };
    use zeroize::Zeroizing;

    use super::{Error, QuickUnlockMode, ADOPT_ARG, SERVICE};

    const ERR_MISSING_ENTITLEMENT: i32 = -34018;
    const ERR_ITEM_NOT_FOUND: i32 = -25300;
    const ERR_USER_CANCELED: i32 = -128;

    // `account`: one keychain item per vault (sandiq_core::vaults::keychain_account)
    fn options(account: &str, protected: bool) -> PasswordOptions {
        let mut o = PasswordOptions::new_generic_password(SERVICE, account);
        o.set_access_synchronized(Some(false));
        if protected {
            o.use_protected_keychain();
        }
        o
    }

    pub fn biometry_available() -> bool {
        unsafe {
            let ctx = LAContext::new();
            ctx.canEvaluatePolicy_error(LAPolicy::DeviceOwnerAuthenticationWithBiometrics)
                .is_ok()
        }
    }

    /// Shows the Touch ID sheet and waits for the result.
    pub fn touch_id(reason: &str) -> Result<(), Error> {
        if !biometry_available() {
            return Err(Error::Unavailable);
        }
        let (tx, rx) = mpsc::channel::<bool>();
        let reply = RcBlock::new(move |ok: Bool, _err: *mut NSError| {
            let _ = tx.send(ok.as_bool());
        });
        unsafe {
            let ctx = LAContext::new();
            ctx.evaluatePolicy_localizedReason_reply(
                LAPolicy::DeviceOwnerAuthenticationWithBiometrics,
                &NSString::from_str(reason),
                &reply,
            );
        }
        match rx.recv_timeout(Duration::from_secs(120)) {
            Ok(true) => Ok(()),
            _ => Err(Error::Cancelled),
        }
    }

    pub fn store(account: &str, key: &[u8]) -> Result<QuickUnlockMode, Error> {
        clear(account);
        // 1) data-protection keychain, Touch ID enforced by the Secure Enclave
        let mut o = options(account, true);
        let ac = SecAccessControl::create_with_protection(
            Some(ProtectionMode::AccessibleWhenPasscodeSetThisDeviceOnly),
            AccessControlOptions::BIOMETRY_CURRENT_SET.bits(),
        )
        .map_err(|e| Error::Keychain(e.to_string()))?;
        o.set_access_control(ac);
        match set_generic_password_options(key, o) {
            Ok(()) => return Ok(QuickUnlockMode::KeychainBiometry),
            Err(e) if e.code() == ERR_MISSING_ENTITLEMENT => {}
            Err(e) => return Err(Error::Keychain(e.to_string())),
        }
        // 2) unsigned build: login keychain + Touch ID check before every read
        security_framework::passwords::set_generic_password(SERVICE, account, key)
            .map_err(|e| Error::Keychain(e.to_string()))?;
        Ok(QuickUnlockMode::TouchIdGate)
    }

    pub fn load(account: &str, mode: QuickUnlockMode, reason: &str) -> Result<Zeroizing<Vec<u8>>, Error> {
        match mode {
            QuickUnlockMode::KeychainBiometry => match generic_password(options(account, true)) {
                Ok(v) => Ok(Zeroizing::new(v)),
                Err(e) if e.code() == ERR_ITEM_NOT_FOUND => Err(Error::NotSet),
                Err(e) if e.code() == ERR_USER_CANCELED => Err(Error::Cancelled),
                Err(e) => Err(Error::Keychain(e.to_string())),
            },
            QuickUnlockMode::TouchIdGate | QuickUnlockMode::HelloGate => {
                touch_id(reason)?;
                match security_framework::passwords::get_generic_password(SERVICE, account) {
                    Ok(v) => Ok(Zeroizing::new(v)),
                    Err(e) if e.code() == ERR_ITEM_NOT_FOUND => Err(Error::NotSet),
                    Err(e) => Err(Error::Keychain(e.to_string())),
                }
            }
        }
    }

    pub fn clear(account: &str) {
        let _ = delete_generic_password_options(options(account, true));
        let _ = security_framework::passwords::delete_generic_password(SERVICE, account);
    }

    // ------------------------------------------------------------ update handoff

    fn kc_err(e: security_framework::base::Error) -> Error {
        Error::Keychain(format!("{} ({})", e, e.code()))
    }

    fn add_item(account: &str, secret: &[u8]) -> Result<(), Error> {
        use security_framework::os::macos::keychain::SecKeychain;
        // add, never update: an item that is already there stays as it is
        SecKeychain::default()
            .and_then(|k| k.add_generic_password(SERVICE, account, secret))
            .map_err(kc_err)
    }

    /// Hands this build's items among `accounts` over to the binary at `exe`
    /// (the new version, just installed in place of this one). Only items this
    /// build can read and delete without a dialog move; if the new binary does
    /// not take them, they are put back. Returns how many moved.
    pub fn hand_over(exe: &std::path::Path, accounts: &[String]) -> Result<usize, Error> {
        use security_framework::os::macos::keychain::SecKeychain;
        use security_framework::passwords::{delete_generic_password, get_generic_password};

        // never a dialog in the middle of an update: an item we cannot read
        // quietly is left where it is
        let _quiet = SecKeychain::disable_user_interaction().map_err(kc_err)?;
        let mut items = Vec::new();
        for account in accounts.iter().filter(|a| super::account_ok(a)) {
            let Ok(secret) = get_generic_password(SERVICE, account) else {
                continue;
            };
            let secret = Zeroizing::new(secret);
            if delete_generic_password(SERVICE, account).is_err() {
                continue;
            }
            items.push((account.clone(), secret));
        }
        if items.is_empty() {
            return Ok(0);
        }
        let payload = super::encode_items(&items);
        match run_adopt(exe, &payload) {
            Ok(()) => Ok(items.len()),
            Err(e) => {
                for (account, secret) in &items {
                    let _ = add_item(account, secret);
                }
                Err(e)
            }
        }
    }

    fn run_adopt(exe: &std::path::Path, payload: &[u8]) -> Result<(), Error> {
        use std::io::{Read, Write};
        use std::process::{Command, Stdio};
        use std::time::Instant;

        let fail = |what: &str| Error::Keychain(format!("новая версия не приняла записи: {what}"));
        let mut child = Command::new(exe)
            .arg(ADOPT_ARG)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| fail(&e.to_string()))?;
        {
            let mut stdin = child.stdin.take().ok_or_else(|| fail("нет stdin"))?;
            stdin.write_all(payload).map_err(|e| fail(&e.to_string()))?;
        } // closed: the child reads to the end
        let deadline = Instant::now() + Duration::from_secs(15);
        let status = loop {
            match child.try_wait().map_err(|e| fail(&e.to_string()))? {
                Some(status) => break status,
                None if Instant::now() > deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(fail("не ответила"));
                }
                None => std::thread::sleep(Duration::from_millis(50)),
            }
        };
        let mut said = String::new();
        if let Some(mut out) = child.stdout.take() {
            let _ = out.read_to_string(&mut said);
        }
        if status.success() && said.trim() == "ok" {
            Ok(())
        } else {
            Err(fail(&format!("код {:?}", status.code())))
        }
    }

    /// The new binary's side, run with [`ADOPT_ARG`]: writes the items read
    /// from stdin as its own. Returns the exit code; prints `ok` when every
    /// item was written.
    pub fn adopt() -> i32 {
        use security_framework::os::macos::keychain::SecKeychain;
        use std::io::Read;

        let Ok(_quiet) = SecKeychain::disable_user_interaction() else {
            return 2;
        };
        let mut buf = Zeroizing::new(Vec::with_capacity(16 * 1024));
        if std::io::stdin().take(1 << 20).read_to_end(&mut buf).is_err() {
            return 2;
        }
        let Some(items) = super::decode_items(&buf) else {
            return 2;
        };
        let mut all = true;
        for (account, secret) in &items {
            all &= add_item(account, secret).is_ok();
        }
        if all {
            println!("ok");
            0
        } else {
            1
        }
    }

    /// Unix time of the last boot (`sysctl kern.boottime`).
    pub fn boot_time() -> Option<u64> {
        let out = std::process::Command::new("/usr/sbin/sysctl")
            .args(["-n", "kern.boottime"])
            .output()
            .ok()?;
        let s = String::from_utf8_lossy(&out.stdout);
        // "{ sec = 1764400000, usec = 123 } Sat Nov 29 ..."
        let sec = s.split("sec =").nth(1)?.split(',').next()?.trim();
        sec.parse().ok()
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
    }

    /// How long ago the last keyboard, mouse or trackpad input on this Mac was
    /// (in any app). Needs no permission (it is what apps use to show you as away).
    pub fn user_idle() -> Option<std::time::Duration> {
        const COMBINED_SESSION_STATE: i32 = 0;
        const ANY_INPUT_EVENT: u32 = !0;
        let s = unsafe { CGEventSourceSecondsSinceLastEventType(COMBINED_SESSION_STATE, ANY_INPUT_EVENT) };
        (s.is_finite() && s >= 0.0).then(|| std::time::Duration::from_secs_f64(s))
    }

    fn conflicts(file: &std::path::Path) -> Vec<(std::path::PathBuf, objc2::rc::Retained<NSFileVersion>)> {
        let Some(path) = file.to_str() else { return Vec::new() };
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        let Some(versions) = NSFileVersion::unresolvedConflictVersionsOfItemAtURL(&url) else { return Vec::new() };
        versions
            .iter()
            .filter_map(|v| Some((std::path::PathBuf::from(v.URL().path()?.to_string()), v)))
            .collect()
    }

    /// Versions of a file in iCloud Drive that iCloud set aside because two
    /// devices changed it at the same time: files with their contents.
    pub fn file_conflicts(file: &std::path::Path) -> Vec<std::path::PathBuf> {
        conflicts(file).into_iter().map(|(p, _)| p).collect()
    }

    /// Tells iCloud that these versions are dealt with.
    pub fn resolve_conflicts(file: &std::path::Path, done: &[std::path::PathBuf]) {
        for (path, version) in conflicts(file) {
            if done.contains(&path) {
                version.setResolved(true);
            }
        }
    }

    pub enum SystemEvent {
        WillSleep,
        DidWake,
        ScreenLocked,
        ScreenUnlocked,
    }

    /// Registers for sleep / wake / screen lock notifications. Must be called
    /// on the main thread (where the app's run loop runs). The observers live
    /// for the rest of the process.
    pub fn observe_system_events(callback: impl Fn(SystemEvent) + Send + Sync + 'static) {
        use std::sync::Arc;
        let callback = Arc::new(callback);
        unsafe {
            let ws_center = objc2_app_kit::NSWorkspace::sharedWorkspace().notificationCenter();
            for (name, event) in [
                (objc2_app_kit::NSWorkspaceWillSleepNotification, 0u8),
                (objc2_app_kit::NSWorkspaceDidWakeNotification, 1u8),
            ] {
                let cb = callback.clone();
                let block = RcBlock::new(move |_n: NonNull<NSNotification>| {
                    cb(if event == 0 { SystemEvent::WillSleep } else { SystemEvent::DidWake });
                });
                let token = ws_center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block);
                std::mem::forget(token);
            }
            let dist = objc2_foundation::NSDistributedNotificationCenter::defaultCenter();
            for (name, event) in [("com.apple.screenIsLocked", 2u8), ("com.apple.screenIsUnlocked", 3u8)] {
                let cb = callback.clone();
                let block = RcBlock::new(move |_n: NonNull<NSNotification>| {
                    cb(if event == 2 { SystemEvent::ScreenLocked } else { SystemEvent::ScreenUnlocked });
                });
                let ns_name = NSString::from_str(name);
                let token = dist.addObserverForName_object_queue_usingBlock(Some(&ns_name), None, None, &block);
                std::mem::forget(token);
            }
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::time::{SystemTime, UNIX_EPOCH};

    use windows::{
        core::{HSTRING, PCWSTR, PWSTR},
        Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability},
        Win32::{
            Security::Credentials::{CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC},
            System::{SystemInformation::GetTickCount64, WinRT::IUserConsentVerifierInterop},
            UI::WindowsAndMessaging::GetForegroundWindow,
        },
    };
    use zeroize::Zeroizing;

    use super::{Error, QuickUnlockMode, SERVICE};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    /// "Sandiq/quick-unlock…": one Credential Manager item per vault.
    fn target(account: &str) -> Vec<u16> {
        wide(&format!("{SERVICE}/{account}"))
    }

    fn os(e: windows::core::Error) -> Error {
        Error::Keychain(e.message().to_string())
    }

    pub fn biometry_available() -> bool {
        UserConsentVerifier::CheckAvailabilityAsync()
            .and_then(|op| op.join())
            .is_ok_and(|a| a == UserConsentVerifierAvailability::Available)
    }

    /// The Windows Hello prompt (face, fingerprint or PIN), over the window in front.
    pub fn touch_id(reason: &str) -> Result<(), Error> {
        let interop = windows::core::factory::<UserConsentVerifier, IUserConsentVerifierInterop>().map_err(os)?;
        let window = unsafe { GetForegroundWindow() };
        let op: windows_future::IAsyncOperation<UserConsentVerificationResult> =
            unsafe { interop.RequestVerificationForWindowAsync(window, &HSTRING::from(reason)) }.map_err(os)?;
        match op.join().map_err(os)? {
            UserConsentVerificationResult::Verified => Ok(()),
            UserConsentVerificationResult::Canceled => Err(Error::Cancelled),
            UserConsentVerificationResult::DeviceNotPresent
            | UserConsentVerificationResult::NotConfiguredForUser
            | UserConsentVerificationResult::DisabledByPolicy => Err(Error::Unavailable),
            // DeviceBusy, RetriesExhausted
            _ => Err(Error::Cancelled),
        }
    }

    pub fn store(account: &str, key: &[u8]) -> Result<QuickUnlockMode, Error> {
        let mut target = target(account);
        let mut user = wide(SERVICE);
        let mut blob = Zeroizing::new(key.to_vec());
        let cred = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target.as_mut_ptr()),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            // this computer only, never roamed with the profile
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            UserName: PWSTR(user.as_mut_ptr()),
            ..Default::default()
        };
        unsafe { CredWriteW(&cred, 0) }.map_err(os)?;
        Ok(QuickUnlockMode::HelloGate)
    }

    pub fn load(account: &str, _mode: QuickUnlockMode, reason: &str) -> Result<Zeroizing<Vec<u8>>, Error> {
        touch_id(reason)?;
        read_item(account)
    }

    /// The stored key, without the Windows Hello check (for `load`, and tests).
    pub(crate) fn read_item(account: &str) -> Result<Zeroizing<Vec<u8>>, Error> {
        let target = target(account);
        let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
        if let Err(e) = unsafe { CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None, &mut cred) } {
            // ERROR_NOT_FOUND
            return Err(if e.code().0 as u32 == 0x8007_0490 { Error::NotSet } else { os(e) });
        }
        let key = unsafe {
            let c = &*cred;
            let bytes = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
            let key = Zeroizing::new(bytes.to_vec());
            std::ptr::write_bytes(c.CredentialBlob, 0, c.CredentialBlobSize as usize);
            CredFree(cred as *const _);
            key
        };
        Ok(key)
    }

    pub fn clear(account: &str) {
        let target = target(account);
        let _ = unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None) };
    }

    // the Credential Manager is not tied to the program that wrote an item:
    // nothing to hand over on an update
    pub fn hand_over(_exe: &std::path::Path, _accounts: &[String]) -> Result<usize, Error> {
        Ok(0)
    }
    pub fn adopt() -> i32 {
        2
    }

    /// The last start of Windows: now minus the time since then.
    pub fn boot_time() -> Option<u64> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        Some(now.saturating_sub(unsafe { GetTickCount64() } / 1000))
    }

    pub fn user_idle() -> Option<std::time::Duration> {
        None
    }
    pub fn file_conflicts(_file: &std::path::Path) -> Vec<std::path::PathBuf> {
        Vec::new()
    }
    pub fn resolve_conflicts(_file: &std::path::Path, _done: &[std::path::PathBuf]) {}
    pub enum SystemEvent {
        WillSleep,
        DidWake,
        ScreenLocked,
        ScreenUnlocked,
    }
    pub fn observe_system_events(_callback: impl Fn(SystemEvent) + Send + Sync + 'static) {}
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    use zeroize::Zeroizing;

    use super::{Error, QuickUnlockMode};

    pub fn biometry_available() -> bool {
        false
    }
    pub fn touch_id(_reason: &str) -> Result<(), Error> {
        Err(Error::Unavailable)
    }
    pub fn store(_account: &str, _key: &[u8]) -> Result<QuickUnlockMode, Error> {
        Err(Error::Unavailable)
    }
    pub fn load(_account: &str, _mode: QuickUnlockMode, _reason: &str) -> Result<Zeroizing<Vec<u8>>, Error> {
        Err(Error::Unavailable)
    }
    pub fn clear(_account: &str) {}
    pub fn hand_over(_exe: &std::path::Path, _accounts: &[String]) -> Result<usize, Error> {
        Ok(0)
    }
    pub fn adopt() -> i32 {
        2
    }
    pub fn boot_time() -> Option<u64> {
        None
    }
    pub fn user_idle() -> Option<std::time::Duration> {
        None
    }
    pub fn file_conflicts(_file: &std::path::Path) -> Vec<std::path::PathBuf> {
        Vec::new()
    }
    pub fn resolve_conflicts(_file: &std::path::Path, _done: &[std::path::PathBuf]) {}
    pub enum SystemEvent {
        WillSleep,
        DidWake,
        ScreenLocked,
        ScreenUnlocked,
    }
    pub fn observe_system_events(_callback: impl Fn(SystemEvent) + Send + Sync + 'static) {}
}

pub use imp::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_travel_intact() {
        let items = vec![
            ("github-token".to_string(), Zeroizing::new(b"ghu_abc123".to_vec())),
            ("quick-unlock".to_string(), Zeroizing::new((0u8..=255).collect::<Vec<u8>>())),
            ("quick-unlock:work".to_string(), Zeroizing::new(Vec::new())),
        ];
        let wire = encode_items(&items);
        let back = decode_items(&wire).unwrap();
        assert_eq!(back.len(), 3);
        for ((a, s), (b, t)) in items.iter().zip(&back) {
            assert_eq!(a, b);
            assert_eq!(s.as_slice(), t.as_slice());
        }
        assert!(decode_items(b"").unwrap().is_empty());
        // anything off: nothing at all
        assert!(decode_items(b"github-token\tabc\n").is_none(), "odd hex");
        assert!(decode_items(b"github-token\tzz\n").is_none(), "not hex");
        assert!(decode_items(b"github-token abcd\n").is_none(), "no tab");
        assert!(decode_items(b"../evil\tab\n").is_none(), "not one of ours");
        assert!(decode_items(b"a b\tab\n").is_none());
    }

    #[test]
    fn quick_unlock_expiry() {
        let day = 86_400;
        let boot = 1_000_000;
        assert!(!quick_unlock_expired(boot + 10, boot + 10 + day, Some(boot), 7));
        assert!(quick_unlock_expired(boot + 10, boot + 10 + 8 * day, Some(boot), 7), "older than 7 days");
        assert!(quick_unlock_expired(boot - 10, boot + 100, Some(boot), 7), "set before the restart");
        assert!(quick_unlock_expired(boot + 10, boot + 20, None, 7), "unknown boot time");
        assert!(quick_unlock_expired(boot + 30, boot + 20, Some(boot), 7), "clock went back");
    }
}

/// Windows: the Credential Manager round trip of the quick-unlock key (the
/// Windows Hello prompt itself needs a person and a device, so not here).
#[cfg(all(test, windows))]
mod windows_tests {
    #[test]
    fn the_key_is_kept_read_and_removed() {
        let account = format!("quick-unlock:test-{}", std::process::id());
        let key = [7u8; 32];
        assert_eq!(super::store(&account, &key).unwrap(), super::QuickUnlockMode::HelloGate);
        assert_eq!(&super::imp::read_item(&account).unwrap()[..], &key);
        // a new key replaces the old one
        super::store(&account, &[9u8; 32]).unwrap();
        assert_eq!(&super::imp::read_item(&account).unwrap()[..], &[9u8; 32]);
        super::clear(&account);
        assert!(matches!(super::imp::read_item(&account), Err(super::Error::NotSet)));
        let b = super::boot_time().unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        assert!(b <= now && b > now - 400 * 86_400, "boot time {b}");
    }
}

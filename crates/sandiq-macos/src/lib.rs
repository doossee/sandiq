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
//! * **Sleep / screen lock** notifications so the app can lock itself.
//!
//! Everything compiles to stubs on other platforms.

/// How the quick-unlock key is protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickUnlockMode {
    /// Keychain item with a biometric access control (signed app).
    KeychainBiometry,
    /// Login keychain item, read only after a LocalAuthentication Touch ID check.
    TouchIdGate,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Touch ID недоступен на этом Mac")]
    Unavailable,
    #[error("Touch ID отменён")]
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

#[cfg(target_os = "macos")]
mod imp {
    use std::{ptr::NonNull, sync::mpsc, time::Duration};

    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSError, NSNotification, NSString};
    use objc2_local_authentication::{LAContext, LAPolicy};
    use security_framework::{
        access_control::{ProtectionMode, SecAccessControl},
        passwords::{delete_generic_password_options, generic_password, set_generic_password_options},
        passwords_options::{AccessControlOptions, PasswordOptions},
    };
    use zeroize::Zeroizing;

    use super::{Error, QuickUnlockMode};

    const SERVICE: &str = "Sandiq";
    const ACCOUNT: &str = "quick-unlock";
    const ERR_MISSING_ENTITLEMENT: i32 = -34018;
    const ERR_ITEM_NOT_FOUND: i32 = -25300;
    const ERR_USER_CANCELED: i32 = -128;

    fn options(protected: bool) -> PasswordOptions {
        let mut o = PasswordOptions::new_generic_password(SERVICE, ACCOUNT);
        o.set_access_synchronized(Some(false));
        if protected {
            o.use_protected_keychain();
        }
        o
    }

    /// System Settings → Accessibility → Display → «Reduce transparency».
    #[allow(unused_unsafe)]
    pub fn reduce_transparency() -> bool {
        unsafe { objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceTransparency() }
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

    pub fn store(key: &[u8]) -> Result<QuickUnlockMode, Error> {
        clear();
        // 1) data-protection keychain, Touch ID enforced by the Secure Enclave
        let mut o = options(true);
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
        security_framework::passwords::set_generic_password(SERVICE, ACCOUNT, key)
            .map_err(|e| Error::Keychain(e.to_string()))?;
        Ok(QuickUnlockMode::TouchIdGate)
    }

    pub fn load(mode: QuickUnlockMode, reason: &str) -> Result<Zeroizing<Vec<u8>>, Error> {
        match mode {
            QuickUnlockMode::KeychainBiometry => match generic_password(options(true)) {
                Ok(v) => Ok(Zeroizing::new(v)),
                Err(e) if e.code() == ERR_ITEM_NOT_FOUND => Err(Error::NotSet),
                Err(e) if e.code() == ERR_USER_CANCELED => Err(Error::Cancelled),
                Err(e) => Err(Error::Keychain(e.to_string())),
            },
            QuickUnlockMode::TouchIdGate => {
                touch_id(reason)?;
                match security_framework::passwords::get_generic_password(SERVICE, ACCOUNT) {
                    Ok(v) => Ok(Zeroizing::new(v)),
                    Err(e) if e.code() == ERR_ITEM_NOT_FOUND => Err(Error::NotSet),
                    Err(e) => Err(Error::Keychain(e.to_string())),
                }
            }
        }
    }

    pub fn clear() {
        let _ = delete_generic_password_options(options(true));
        let _ = security_framework::passwords::delete_generic_password(SERVICE, ACCOUNT);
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

#[cfg(not(target_os = "macos"))]
mod imp {
    use zeroize::Zeroizing;

    use super::{Error, QuickUnlockMode};

    pub fn reduce_transparency() -> bool {
        false
    }
    pub fn biometry_available() -> bool {
        false
    }
    pub fn touch_id(_reason: &str) -> Result<(), Error> {
        Err(Error::Unavailable)
    }
    pub fn store(_key: &[u8]) -> Result<QuickUnlockMode, Error> {
        Err(Error::Unavailable)
    }
    pub fn load(_mode: QuickUnlockMode, _reason: &str) -> Result<Zeroizing<Vec<u8>>, Error> {
        Err(Error::Unavailable)
    }
    pub fn clear() {}
    pub fn boot_time() -> Option<u64> {
        None
    }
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

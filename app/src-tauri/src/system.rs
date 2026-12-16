//! What the computer says about the person at it, for auto-lock: how long ago
//! the last keyboard or mouse input was (in any app), and whether the screen
//! is locked. macOS reports sleep and screen lock with notifications
//! (sandiq-macos); Windows and Linux are asked every second (Linux over D-Bus:
//! GNOME, KDE and other desktops with logind).

use std::time::Duration;

/// Time since the last keyboard, mouse or touchpad input on this computer.
pub fn user_idle() -> Option<Duration> {
    imp::user_idle()
}

/// Windows, Linux: the session is locked (Win+L, the lock screen of GNOME or
/// KDE, or the lock after the screen saver).
pub fn screen_locked() -> bool {
    imp::screen_locked()
}

#[cfg(target_os = "macos")]
mod imp {
    use std::time::Duration;

    pub fn user_idle() -> Option<Duration> {
        sandiq_macos::user_idle()
    }

    // a notification locks the vault (lib.rs)
    pub fn screen_locked() -> bool {
        false
    }
}

#[cfg(windows)]
mod imp {
    use std::time::Duration;

    use windows_sys::Win32::{
        System::{
            RemoteDesktop::{
                WTSFreeMemory, WTSQuerySessionInformationW, WTSSessionInfoEx, WTSINFOEXW, WTS_CURRENT_SERVER_HANDLE,
                WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK,
            },
            SystemInformation::GetTickCount,
        },
        UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
    };

    pub fn user_idle() -> Option<Duration> {
        let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        if unsafe { GetLastInputInfo(&mut info) } == 0 {
            return None;
        }
        // both in milliseconds since boot, wrapping every 49.7 days
        let ms = unsafe { GetTickCount() }.wrapping_sub(info.dwTime);
        Some(Duration::from_millis(ms as u64))
    }

    pub fn screen_locked() -> bool {
        let mut buf = std::ptr::null_mut();
        let mut bytes = 0u32;
        let ok = unsafe {
            WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut buf, &mut bytes)
        };
        if ok == 0 || buf.is_null() {
            return false;
        }
        let locked = if bytes as usize >= std::mem::size_of::<WTSINFOEXW>() {
            let info = unsafe { &*(buf as *const WTSINFOEXW) };
            // level 1 is the only one; its flags tell locked from unlocked
            // (reversed on Windows 7, where WebView2 and so Sandiq no longer run)
            info.Level == 1 && unsafe { info.Data.WTSInfoExLevel1.SessionFlags } == WTS_SESSIONSTATE_LOCK as i32
        } else {
            false
        };
        unsafe { WTSFreeMemory(buf as *mut _) };
        locked
    }
}

/// Linux, over D-Bus. Idle time: GNOME's idle monitor (ms), else the
/// freedesktop screen saver that KDE serves (s). Lock: this session's
/// LockedHint in logind, which the lock screens of GNOME and KDE set. With no
/// bus, or a desktop that has neither, nothing changes (Sandiq's own timer).
#[cfg(target_os = "linux")]
mod imp {
    use std::{sync::OnceLock, time::Duration};

    use zbus::blocking::{Connection, Proxy};

    fn session() -> Option<&'static Connection> {
        static BUS: OnceLock<Option<Connection>> = OnceLock::new();
        BUS.get_or_init(|| Connection::session().ok()).as_ref()
    }

    fn system() -> Option<&'static Connection> {
        static BUS: OnceLock<Option<Connection>> = OnceLock::new();
        BUS.get_or_init(|| Connection::system().ok()).as_ref()
    }

    pub fn user_idle() -> Option<Duration> {
        idle_on(session()?)
    }

    pub fn screen_locked() -> bool {
        system().is_some_and(locked_on)
    }

    pub(super) fn idle_on(bus: &Connection) -> Option<Duration> {
        let gnome = Proxy::new(bus, "org.gnome.Mutter.IdleMonitor", "/org/gnome/Mutter/IdleMonitor/Core", "org.gnome.Mutter.IdleMonitor")
            .and_then(|p| p.call::<_, _, u64>("GetIdletime", &()));
        if let Ok(ms) = gnome {
            return Some(Duration::from_millis(ms));
        }
        Proxy::new(bus, "org.freedesktop.ScreenSaver", "/org/freedesktop/ScreenSaver", "org.freedesktop.ScreenSaver")
            .and_then(|p| p.call::<_, _, u32>("GetSessionIdleTime", &()))
            .ok()
            .map(|s| Duration::from_secs(s.into()))
    }

    /// "auto": logind's name for the caller's own session.
    pub(super) fn locked_on(bus: &Connection) -> bool {
        Proxy::new(bus, "org.freedesktop.login1", "/org/freedesktop/login1/session/auto", "org.freedesktop.login1.Session")
            .and_then(|p| p.get_property::<bool>("LockedHint"))
            .unwrap_or(false)
    }
}

/// Checked against stand-ins for GNOME's and logind's services on a private
/// session bus: `dbus-run-session -- cargo test -p sandiq-app -- --ignored dbus`.
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::time::Duration;

    struct Idle;
    #[zbus::interface(name = "org.gnome.Mutter.IdleMonitor")]
    impl Idle {
        fn get_idletime(&self) -> u64 {
            90_000
        }
    }

    struct Session;
    #[zbus::interface(name = "org.freedesktop.login1.Session")]
    impl Session {
        #[zbus(property)]
        fn locked_hint(&self) -> bool {
            true
        }
    }

    #[test]
    #[ignore = "needs a session bus: dbus-run-session"]
    fn dbus_idle_time_and_lock() {
        let bus = zbus::blocking::Connection::session().expect("a session bus");
        assert_eq!(super::imp::idle_on(&bus), None, "no desktop service yet");
        assert!(!super::imp::locked_on(&bus));
        let _gnome = zbus::blocking::connection::Builder::session()
            .unwrap()
            .name("org.gnome.Mutter.IdleMonitor")
            .unwrap()
            .serve_at("/org/gnome/Mutter/IdleMonitor/Core", Idle)
            .unwrap()
            .build()
            .unwrap();
        let _logind = zbus::blocking::connection::Builder::session()
            .unwrap()
            .name("org.freedesktop.login1")
            .unwrap()
            .serve_at("/org/freedesktop/login1/session/auto", Session)
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(super::imp::idle_on(&bus), Some(Duration::from_secs(90)));
        assert!(super::imp::locked_on(&bus));
    }
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
mod imp {
    use std::time::Duration;

    pub fn user_idle() -> Option<Duration> {
        None
    }

    pub fn screen_locked() -> bool {
        false
    }
}

//! What the computer says about the person at it, for auto-lock: how long ago
//! the last keyboard or mouse input was (in any app), and whether the screen
//! is locked. macOS reports sleep and screen lock with notifications
//! (sandiq-macos); Windows is asked every second; Linux has neither yet.

use std::time::Duration;

/// Time since the last keyboard, mouse or touchpad input on this computer.
pub fn user_idle() -> Option<Duration> {
    imp::user_idle()
}

/// Windows: the session is locked (Win+L, or the lock after the screen saver).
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

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    use std::time::Duration;

    pub fn user_idle() -> Option<Duration> {
        None
    }

    pub fn screen_locked() -> bool {
        false
    }
}

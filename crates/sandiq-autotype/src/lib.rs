//! Typing a login into another app.
//!
//! The app that was in front when the shortcut was pressed (the *target*) gets
//! the keystrokes as if they were typed on the keyboard. Every character goes
//! as text, not as a key of some layout, so a Russian layout, symbols and dead
//! keys make no difference. Before every character Sandiq checks that the
//! target is still in front: if focus moved (a notification, another window),
//! typing stops there, so a password never lands in a chat by accident.
//!
//! * macOS: CGEvent, which needs the Accessibility permission; the page
//!   address and the window title come from the Accessibility API.
//! * Windows: `SendInput` with `KEYEVENTF_UNICODE`; the window title.
//! * Linux under X11: XTest, each character through a spare keycode mapped to
//!   it for the moment (in every group: the active layout does not matter);
//!   the window in front from EWMH (`_NET_ACTIVE_WINDOW`). Wayland lets no
//!   program type into another: there [`supported`] is false.
//! * Elsewhere: not supported.

use std::time::{Duration, Instant};

/// The app that will get the keystrokes.
#[derive(Debug, Clone)]
pub struct Target {
    /// macOS: the process id; Windows: the window handle; X11: the window id.
    #[cfg_attr(not(any(target_os = "macos", windows, target_os = "linux")), allow(dead_code))]
    handle: isize,
    /// Its name, for messages ("Claude", "Safari").
    pub app: String,
}

/// What the target shows: used to suggest entries, never to decide alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Context {
    pub title: Option<String>,
    /// The address of the page with the focused field (macOS, web views).
    pub url: Option<String>,
}

/// One step of what is typed.
#[derive(Debug, Clone, Copy)]
pub enum Key<'a> {
    Text(&'a str),
    Tab,
    Enter,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("на этой системе ввод в другие приложения пока не работает")]
    Unsupported,
    #[error("нет разрешения вводить текст в другие приложения — ничего не введено")]
    NotPermitted,
    #[error("{0} не вышло на передний план — ничего не введено")]
    NotActivated(String),
    #[cfg_attr(target_os = "macos", error("клавиши ⌘, ⌥, ⌃ или ⇧ так и не отпустили — ничего не введено"))]
    #[cfg_attr(windows, error("клавиши Ctrl, Alt, Shift или Win так и не отпустили — ничего не введено"))]
    #[cfg_attr(
        not(any(target_os = "macos", windows)),
        error("клавиши Ctrl, Alt, Shift или Super так и не отпустили — ничего не введено")
    )]
    ModifiersHeld,
    #[error("на переднем плане уже не {0} — ничего не введено")]
    FocusLost(String),
    #[error("на переднем плане уже не {0} — ввод остановлен на полпути, проверьте поле")]
    FocusLostMidway(String),
}

/// Pause between keystrokes: fast enough for a 30-character password (about
/// half a second), slow enough for web pages that react to every key.
const KEY_DELAY: Duration = Duration::from_millis(8);
/// Time for the target to put the caret back into its field after it is
/// brought to the front.
const SETTLE: Duration = Duration::from_millis(200);

/// Whether typing works on this system at all.
pub fn supported() -> bool {
    imp::supported()
}

/// Whether Sandiq may send keystrokes (macOS: the Accessibility permission).
/// With `prompt`, macOS shows its dialog offering to open System Settings and
/// adds Sandiq to the list there (switched off).
pub fn permitted(prompt: bool) -> bool {
    imp::permitted(prompt)
}

/// Opens the system settings page where the permission is given.
pub fn open_permission_settings() {
    imp::open_permission_settings()
}

/// The app in front now, unless it is Sandiq itself.
pub fn front() -> Option<Target> {
    imp::front()
}

/// The title and the page address of the target (best effort, may block for
/// up to half a second if the target is busy: call off the main thread).
pub fn context(t: &Target) -> Context {
    let mut c = imp::context(t);
    c.title = c.title.map(|s| clip(&s)).filter(|s| !s.is_empty());
    c.url = c.url.map(|s| clip(&s)).filter(|s| !s.is_empty());
    c
}

fn clip(s: &str) -> String {
    s.trim().chars().take(500).collect()
}

/// Brings the target to the front and types `keys` into it. Blocks for the
/// time of typing: call off the main thread (the main thread must keep running
/// for macOS to report which app is in front).
pub fn type_keys(t: &Target, keys: &[Key]) -> Result<(), Error> {
    if !imp::supported() {
        return Err(Error::Unsupported);
    }
    if !imp::permitted(false) {
        return Err(Error::NotPermitted);
    }
    imp::activate(t);
    if !wait_until(Duration::from_millis(1500), || imp::is_front(t)) {
        return Err(Error::NotActivated(t.app.clone()));
    }
    // ⌘ still held from ⌘↵ would turn the letters into shortcuts
    if !wait_until(Duration::from_secs(3), || !imp::modifiers_down()) {
        return Err(Error::ModifiersHeld);
    }
    std::thread::sleep(SETTLE);
    let keyboard = imp::Keyboard::new();
    let mut typed = false;
    let check = |typed: bool| {
        if imp::is_front(t) {
            Ok(())
        } else if typed {
            Err(Error::FocusLostMidway(t.app.clone()))
        } else {
            Err(Error::FocusLost(t.app.clone()))
        }
    };
    for key in keys {
        match key {
            Key::Text(text) => {
                for ch in text.chars() {
                    check(typed)?;
                    let mut units = [0u16; 2];
                    keyboard.text(ch.encode_utf16(&mut units));
                    typed = true;
                    std::thread::sleep(KEY_DELAY);
                }
            }
            Key::Tab | Key::Enter => {
                check(typed)?;
                // a page may still be reacting to the last character
                std::thread::sleep(KEY_DELAY * 4);
                keyboard.special(matches!(key, Key::Enter));
                typed = true;
                std::thread::sleep(KEY_DELAY * 4);
            }
        }
    }
    Ok(())
}

fn wait_until(limit: Duration, mut ok: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    loop {
        if ok() {
            return true;
        }
        if start.elapsed() >= limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(target_os = "macos")]
#[allow(unused_unsafe)]
mod imp {
    use super::{Context, Target};
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::string::{CFString, CFStringRef};
    use core_foundation::url::CFURL;
    use core_foundation_sys::base::{CFRelease, CFTypeRef};
    use core_foundation_sys::dictionary::CFDictionaryRef;
    use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};
    use std::ffi::c_void;
    use std::os::raw::c_ulong;

    pub fn supported() -> bool {
        true
    }

    type CGEventRef = *mut c_void;
    type CGEventSourceRef = *mut c_void;
    type AXUIElementRef = *const c_void;

    /// kCGSessionEventTap
    const SESSION_TAP: u32 = 1;
    /// kCGEventSourceStatePrivate: the events carry no modifier state of their own
    const SOURCE_PRIVATE: i32 = -1;
    /// kCGEventSourceStateHIDSystemState: the keys physically held
    const SOURCE_HID: i32 = 1;
    /// Shift, Control, Option, Command
    const MODIFIERS: u64 = 0x0002_0000 | 0x0004_0000 | 0x0008_0000 | 0x0010_0000;
    const KEY_TAB: u16 = 0x30;
    const KEY_RETURN: u16 = 0x24;

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceCreate(state: i32) -> CGEventSourceRef;
        fn CGEventSourceFlagsState(state: i32) -> u64;
        fn CGEventCreateKeyboardEvent(source: CGEventSourceRef, key: u16, down: bool) -> CGEventRef;
        fn CGEventKeyboardSetUnicodeString(event: CGEventRef, len: c_ulong, chars: *const u16);
        fn CGEventSetFlags(event: CGEventRef, flags: u64);
        fn CGEventPost(tap: u32, event: CGEventRef);
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> bool;
        fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
        fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
        fn AXUIElementCopyAttributeValue(element: AXUIElementRef, attribute: CFStringRef, value: *mut CFTypeRef) -> i32;
        fn AXUIElementSetMessagingTimeout(element: AXUIElementRef, seconds: f32) -> i32;
        static kAXTrustedCheckOptionPrompt: CFStringRef;
    }

    pub fn permitted(prompt: bool) -> bool {
        unsafe {
            if !prompt {
                return AXIsProcessTrusted();
            }
            let key = CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt);
            let options = CFDictionary::from_CFType_pairs(&[(key.as_CFType(), CFBoolean::true_value().as_CFType())]);
            AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef())
        }
    }

    pub fn open_permission_settings() {
        let _ = std::process::Command::new("/usr/bin/open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
            .spawn();
    }

    fn front_pid() -> Option<i32> {
        unsafe {
            let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
            Some(app.processIdentifier())
        }
    }

    pub fn front() -> Option<Target> {
        unsafe {
            let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
            let pid = app.processIdentifier();
            if pid <= 0 || pid as u32 == std::process::id() {
                return None;
            }
            let name = app.localizedName().map(|n| n.to_string()).unwrap_or_else(|| "приложение".into());
            Some(Target { handle: pid as isize, app: name })
        }
    }

    pub fn is_front(t: &Target) -> bool {
        front_pid() == Some(t.handle as i32)
    }

    pub fn activate(t: &Target) {
        unsafe {
            if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(t.handle as i32) {
                app.activateWithOptions(NSApplicationActivationOptions::empty());
            }
        }
    }

    pub fn modifiers_down() -> bool {
        unsafe { CGEventSourceFlagsState(SOURCE_HID) & MODIFIERS != 0 }
    }

    /// An attribute of an accessibility element, owned (released on drop).
    fn attr(element: AXUIElementRef, name: &str) -> Option<CFType> {
        let name = CFString::new(name);
        let mut value: CFTypeRef = std::ptr::null();
        let err = unsafe { AXUIElementCopyAttributeValue(element, name.as_concrete_TypeRef(), &mut value) };
        if err != 0 || value.is_null() {
            return None;
        }
        Some(unsafe { CFType::wrap_under_create_rule(value) })
    }

    fn text(value: &CFType) -> Option<String> {
        value.downcast::<CFString>().map(|s| s.to_string())
    }

    pub fn context(t: &Target) -> Context {
        if !unsafe { AXIsProcessTrusted() } {
            return Context::default();
        }
        let raw = unsafe { AXUIElementCreateApplication(t.handle as i32) };
        if raw.is_null() {
            return Context::default();
        }
        let app = unsafe { CFType::wrap_under_create_rule(raw as CFTypeRef) };
        let app_ref = app.as_CFTypeRef() as AXUIElementRef;
        unsafe { AXUIElementSetMessagingTimeout(app_ref, 0.5) };
        let title = attr(app_ref, "AXFocusedWindow")
            .and_then(|w| attr(w.as_CFTypeRef() as AXUIElementRef, "AXTitle"))
            .and_then(|v| text(&v));
        // the web area around the focused field knows the page address
        let mut url = None;
        let mut element = attr(app_ref, "AXFocusedUIElement");
        for _ in 0..40 {
            let Some(e) = element else { break };
            let e_ref = e.as_CFTypeRef() as AXUIElementRef;
            if attr(e_ref, "AXRole").and_then(|v| text(&v)).as_deref() == Some("AXWebArea") {
                url = attr(e_ref, "AXURL").and_then(|v| v.downcast::<CFURL>()).map(|u| u.get_string().to_string());
                break;
            }
            element = attr(e_ref, "AXParent");
        }
        Context { title, url }
    }

    pub struct Keyboard(CGEventSourceRef);

    impl Keyboard {
        pub fn new() -> Self {
            Keyboard(unsafe { CGEventSourceCreate(SOURCE_PRIVATE) })
        }

        fn post(&self, key: u16, units: Option<&[u16]>) {
            for down in [true, false] {
                unsafe {
                    let event = CGEventCreateKeyboardEvent(self.0, key, down);
                    if event.is_null() {
                        continue;
                    }
                    if let Some(u) = units {
                        CGEventKeyboardSetUnicodeString(event, u.len() as c_ulong, u.as_ptr());
                    }
                    CGEventSetFlags(event, 0);
                    CGEventPost(SESSION_TAP, event);
                    CFRelease(event as CFTypeRef);
                }
            }
        }

        /// One character (one or two UTF-16 units).
        pub fn text(&self, units: &[u16]) {
            self.post(0, Some(units));
        }

        pub fn special(&self, enter: bool) {
            self.post(if enter { KEY_RETURN } else { KEY_TAB }, None);
        }
    }

    impl Drop for Keyboard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CFRelease(self.0 as CFTypeRef) };
            }
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::{Context, Target};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
        VK_CONTROL, VK_LWIN, VK_MENU, VK_RETURN, VK_RWIN, VK_SHIFT, VK_TAB,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, SetForegroundWindow,
    };

    pub fn supported() -> bool {
        true
    }

    pub fn permitted(_prompt: bool) -> bool {
        true
    }

    pub fn open_permission_settings() {}

    fn title(hwnd: HWND) -> Option<String> {
        let mut buf = [0u16; 512];
        let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        (n > 0).then(|| String::from_utf16_lossy(&buf[..n as usize]))
    }

    pub fn front() -> Option<Target> {
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.is_null() {
            return None;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == std::process::id() {
            return None;
        }
        // the last part of "Вход — Claude" is usually the app
        let app = title(hwnd)
            .and_then(|t| t.rsplit([' ', '—', '-']).find(|p| !p.trim().is_empty()).map(|p| p.trim().to_string()))
            .unwrap_or_else(|| "окно".into());
        Some(Target { handle: hwnd as isize, app })
    }

    pub fn is_front(t: &Target) -> bool {
        unsafe { GetForegroundWindow() as isize == t.handle }
    }

    pub fn activate(t: &Target) {
        unsafe { SetForegroundWindow(t.handle as HWND) };
    }

    pub fn modifiers_down() -> bool {
        [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
            .iter()
            .any(|&vk| unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000 != 0)
    }

    pub fn context(t: &Target) -> Context {
        Context { title: title(t.handle as HWND), url: None }
    }

    fn input(vk: u16, scan: u16, flags: u32) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 },
            },
        }
    }

    pub struct Keyboard;

    impl Keyboard {
        pub fn new() -> Self {
            Keyboard
        }

        fn send(inputs: &[INPUT]) {
            unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
        }

        pub fn text(&self, units: &[u16]) {
            let mut inputs = Vec::with_capacity(units.len() * 2);
            for &u in units {
                inputs.push(input(0, u, KEYEVENTF_UNICODE));
                inputs.push(input(0, u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
            }
            Self::send(&inputs);
        }

        pub fn special(&self, enter: bool) {
            let vk = if enter { VK_RETURN } else { VK_TAB };
            Self::send(&[input(vk, 0, 0), input(vk, 0, KEYEVENTF_KEYUP)]);
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{Context, Target};
    use std::{cell::RefCell, sync::OnceLock};
    use x11rb::{
        connection::Connection,
        protocol::{
            xproto::{self, AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, Keycode, Keysym, Window},
            xtest::ConnectionExt as _,
        },
        rust_connection::RustConnection,
    };

    const NO_SYMBOL: Keysym = 0;
    const XK_TAB: Keysym = 0xff09;
    const XK_RETURN: Keysym = 0xff0d;

    struct X {
        conn: RustConnection,
        root: Window,
        active: u32,
        pid: u32,
        net_name: u32,
        utf8: u32,
    }

    /// One connection for the app's life; None under Wayland, without a
    /// display or without the XTest extension.
    fn x() -> Option<&'static X> {
        static X11: OnceLock<Option<X>> = OnceLock::new();
        X11.get_or_init(|| {
            let wayland = std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t == "wayland")
                || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty());
            if wayland || std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
                return None;
            }
            let (conn, screen) = x11rb::connect(None).ok()?;
            conn.xtest_get_version(2, 2).ok()?.reply().ok()?;
            let root = conn.setup().roots.get(screen)?.root;
            let atom = |name: &str| -> Option<u32> { Some(conn.intern_atom(false, name.as_bytes()).ok()?.reply().ok()?.atom) };
            let (active, pid, net_name, utf8) = (atom("_NET_ACTIVE_WINDOW")?, atom("_NET_WM_PID")?, atom("_NET_WM_NAME")?, atom("UTF8_STRING")?);
            Some(X { conn, root, active, pid, net_name, utf8 })
        })
        .as_ref()
    }

    pub fn supported() -> bool {
        x().is_some()
    }

    // X11 has no permission for this
    pub fn permitted(_prompt: bool) -> bool {
        true
    }
    pub fn open_permission_settings() {}

    fn property(x: &X, window: Window, name: u32, ty: u32) -> Option<xproto::GetPropertyReply> {
        x.conn.get_property(false, window, name, ty, 0, 1024).ok()?.reply().ok()
    }

    fn active_window(x: &X) -> Option<Window> {
        let w = property(x, x.root, x.active, AtomEnum::WINDOW.into())?.value32()?.next()?;
        (w != 0).then_some(w)
    }

    fn title(x: &X, w: Window) -> Option<String> {
        if let Some(p) = property(x, w, x.net_name, x.utf8) {
            if !p.value.is_empty() {
                return Some(String::from_utf8_lossy(&p.value).into_owned());
            }
        }
        // the old name: STRING (Latin-1), UTF8_STRING or COMPOUND_TEXT, whatever the program set
        let p = property(x, w, AtomEnum::WM_NAME.into(), AtomEnum::ANY.into())?;
        // COMPOUND_TEXT beyond Latin-1 carries escape sequences: no name rather than a wrong one
        if p.value.is_empty() || p.value.contains(&0x1b) {
            return None;
        }
        Some(match std::str::from_utf8(&p.value) {
            Ok(s) => s.to_string(),
            Err(_) => p.value.iter().map(|&b| b as char).collect(),
        })
    }

    pub fn front() -> Option<Target> {
        let x = x()?;
        let w = active_window(x)?;
        let pid = property(x, w, x.pid, AtomEnum::CARDINAL.into()).and_then(|p| p.value32()?.next());
        if pid == Some(std::process::id()) {
            return None;
        }
        // WM_CLASS is "instance\0Class\0": the class names the program ("firefox")
        let class = property(x, w, AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into())
            .and_then(|p| p.value.split(|&b| b == 0).filter(|s| !s.is_empty()).nth(1).map(|s| String::from_utf8_lossy(s).into_owned()));
        let app = class.or_else(|| title(x, w)).unwrap_or_else(|| "окно".into());
        Some(Target { handle: w as isize, app })
    }

    pub fn is_front(t: &Target) -> bool {
        x().and_then(active_window) == Some(t.handle as Window)
    }

    /// Asks the window manager to bring it forward (EWMH, as a pager would).
    pub fn activate(t: &Target) {
        let Some(x) = x() else { return };
        let event = ClientMessageEvent::new(32, t.handle as Window, x.active, [2u32, 0, 0, 0, 0]);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        let _ = x.conn.send_event(false, x.root, mask, event);
        let _ = x.conn.flush();
    }

    /// Shift, Control, Alt (Mod1) or Super (Mod4) held down.
    pub fn modifiers_down() -> bool {
        let Some(x) = x() else { return false };
        let (Some(keys), Some(map)) = (
            x.conn.query_keymap().ok().and_then(|c| c.reply().ok()),
            x.conn.get_modifier_mapping().ok().and_then(|c| c.reply().ok()),
        ) else {
            return false;
        };
        let per = map.keycodes_per_modifier() as usize;
        [0usize, 2, 3, 6].iter().any(|&m| {
            map.keycodes[m * per..(m + 1) * per]
                .iter()
                .any(|&k| k != 0 && keys.keys[k as usize / 8] & (1 << (k % 8)) != 0)
        })
    }

    pub fn context(t: &Target) -> Context {
        Context { title: x().and_then(|x| title(x, t.handle as Window)), url: None }
    }

    /// The keysym of a character: Latin-1 as is, the rest as Unicode keysyms.
    pub(crate) fn keysym(c: char) -> Keysym {
        match c {
            '\n' => XK_RETURN,
            '\t' => XK_TAB,
            ' '..='~' | '\u{a0}'..='\u{ff}' => c as Keysym,
            _ => 0x0100_0000 | c as Keysym,
        }
    }

    /// Types through spare keycodes (ones with no symbols): each character gets
    /// one, mapped to that character in every group and level, so neither the
    /// active layout nor Shift changes it. A character keeps its keycode for the
    /// whole login, so a busy program that rereads the map late still finds it
    /// (one keycode remapped per character would give it the next character).
    /// The keycodes are cleared again after.
    pub struct Keyboard {
        spare: Vec<Keycode>,
        per: u8,
        /// (keysym, keycode) in the order mapped; the oldest is reused first
        mapped: RefCell<Vec<(Keysym, Keycode)>>,
        tab: Option<Keycode>,
        enter: Option<Keycode>,
    }

    impl Keyboard {
        pub fn new() -> Self {
            let mut kb = Keyboard { spare: Vec::new(), per: 0, mapped: RefCell::new(Vec::new()), tab: None, enter: None };
            let Some(x) = x() else { return kb };
            let (min, max) = (x.conn.setup().min_keycode, x.conn.setup().max_keycode);
            let Some(map) = x.conn.get_keyboard_mapping(min, max - min + 1).ok().and_then(|c| c.reply().ok()) else {
                return kb;
            };
            kb.per = map.keysyms_per_keycode;
            for (i, syms) in map.keysyms.chunks(kb.per.max(1) as usize).enumerate() {
                let code = min + i as u8;
                if kb.spare.len() < 32 && syms.iter().all(|&s| s == NO_SYMBOL) {
                    kb.spare.push(code);
                }
                if kb.tab.is_none() && syms.first() == Some(&XK_TAB) {
                    kb.tab = Some(code);
                }
                if kb.enter.is_none() && syms.first() == Some(&XK_RETURN) {
                    kb.enter = Some(code);
                }
            }
            kb
        }

        fn tap(x: &X, code: Keycode) {
            let _ = x.conn.xtest_fake_input(xproto::KEY_PRESS_EVENT, code, x11rb::CURRENT_TIME, x11rb::NONE, 0, 0, 0);
            let _ = x.conn.xtest_fake_input(xproto::KEY_RELEASE_EVENT, code, x11rb::CURRENT_TIME, x11rb::NONE, 0, 0, 0);
            let _ = x.conn.flush();
        }

        fn type_keysym(&self, sym: Keysym) {
            let Some(x) = x() else { return };
            let mut mapped = self.mapped.borrow_mut();
            if let Some(&(_, code)) = mapped.iter().find(|(s, _)| *s == sym) {
                Self::tap(x, code);
                return;
            }
            let code = match self.spare.iter().find(|c| !mapped.iter().any(|(_, m)| m == *c)) {
                Some(&free) => free,
                None if !mapped.is_empty() => mapped.remove(0).1,
                None => return,
            };
            let syms = vec![sym; self.per as usize];
            let done = x.conn.change_keyboard_mapping(1, code, self.per, &syms).ok().and_then(|c| c.check().ok());
            if done.is_none() {
                return;
            }
            mapped.push((sym, code));
            // a round trip: the new mapping is in place (and announced) before the key
            let _ = x.conn.get_input_focus().ok().and_then(|c| c.reply().ok());
            Self::tap(x, code);
            let _ = x.conn.get_input_focus().ok().and_then(|c| c.reply().ok());
        }

        pub fn text(&self, units: &[u16]) {
            for c in char::decode_utf16(units.iter().copied()).flatten() {
                self.type_keysym(keysym(c));
            }
        }

        pub fn special(&self, enter: bool) {
            let Some(x) = x() else { return };
            match if enter { self.enter } else { self.tab } {
                Some(code) => Self::tap(x, code),
                None => self.type_keysym(if enter { XK_RETURN } else { XK_TAB }),
            }
        }
    }

    impl Drop for Keyboard {
        fn drop(&mut self) {
            let Some(x) = x() else { return };
            if self.mapped.borrow().is_empty() {
                return;
            }
            // the program may still be reading the last keys
            std::thread::sleep(std::time::Duration::from_millis(100));
            for &(_, code) in self.mapped.borrow().iter() {
                let _ = x.conn.change_keyboard_mapping(1, code, self.per, &vec![NO_SYMBOL; self.per as usize]);
            }
            let _ = x.conn.flush();
        }
    }
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
mod imp {
    use super::{Context, Target};

    pub fn supported() -> bool {
        false
    }

    pub fn permitted(_prompt: bool) -> bool {
        false
    }
    pub fn open_permission_settings() {}
    pub fn front() -> Option<Target> {
        None
    }
    pub fn is_front(_t: &Target) -> bool {
        false
    }
    pub fn activate(_t: &Target) {}
    pub fn modifiers_down() -> bool {
        false
    }
    pub fn context(_t: &Target) -> Context {
        Context::default()
    }

    pub struct Keyboard;

    impl Keyboard {
        pub fn new() -> Self {
            Keyboard
        }
        pub fn text(&self, _units: &[u16]) {}
        pub fn special(&self, _enter: bool) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipped() {
        assert_eq!(clip("  Вход — Claude  "), "Вход — Claude");
        assert_eq!(clip(&"я".repeat(900)).chars().count(), 500);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn x11_keysyms() {
        assert_eq!(imp::keysym('a'), 0x61);
        assert_eq!(imp::keysym('ä'), 0xe4);
        assert_eq!(imp::keysym('Ё'), 0x0100_0401);
        assert_eq!(imp::keysym('—'), 0x0100_2014);
        assert_eq!(imp::keysym('\t'), 0xff09);
    }

    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    #[test]
    fn elsewhere_says_so() {
        assert!(!supported());
        let t = Target { handle: 1, app: "X".into() };
        assert_eq!(type_keys(&t, &[Key::Text("a")]), Err(Error::Unsupported));
    }
}

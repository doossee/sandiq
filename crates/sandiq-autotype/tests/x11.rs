//! Linux under X11: a login typed into a real program. Needs a display with an
//! EWMH window manager and xterm, so it is ignored by default:
//!
//!   xvfb-run -a sh -c 'openbox & sleep 1; cargo test -p sandiq-autotype -- --ignored'
#![cfg(target_os = "linux")]

use std::{
    process::Command,
    time::{Duration, Instant},
};

use sandiq_autotype::{front, supported, type_keys, Key};

#[test]
#[ignore = "needs X11, a window manager and xterm"]
fn types_text_of_any_layout_into_the_window_in_front() {
    assert!(supported(), "X11 with XTest");
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("typed.txt");
    let mut xterm = Command::new("xterm")
        // a title set from inside, as UTF-8 (_NET_WM_NAME), like the programs people use
        .args(["-u8", "-xrm", "XTerm*utf8Title: true", "-e", "sh", "-c"])
        .arg(format!("printf '\\033]2;Вход — тест\\007'; cat > '{}'", out.display()))
        .env("LANG", "C.UTF-8")
        .spawn()
        .expect("xterm");
    // the window manager makes it the active window
    let start = Instant::now();
    let target = loop {
        if let Some(t) = front() {
            break t;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "no window in front");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(target.app, "XTerm");
    // the title comes a moment after the window
    let start = Instant::now();
    while sandiq_autotype::context(&target).title.as_deref() != Some("Вход — тест") {
        assert!(start.elapsed() < Duration::from_secs(5), "title: {:?}", sandiq_autotype::context(&target).title);
        std::thread::sleep(Duration::from_millis(100));
    }

    let secret = "Пароль-123!@#$% ёЁ \"ä\"";
    type_keys(&target, &[Key::Text("anna"), Key::Tab, Key::Text(secret), Key::Enter]).expect("typed");
    // cat writes the line once Enter reached it
    let start = Instant::now();
    let got = loop {
        let got = std::fs::read_to_string(&out).unwrap_or_default();
        if got.ends_with('\n') || start.elapsed() > Duration::from_secs(5) {
            break got;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let _ = xterm.kill();
    let _ = xterm.wait();
    assert_eq!(got, format!("anna\t{secret}\n"));
}

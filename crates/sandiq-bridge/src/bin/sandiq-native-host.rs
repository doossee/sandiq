//! Started by the browser (Native Messaging). Relays frames between the
//! browser (stdin/stdout) and the running Sandiq app (a Unix socket; a named
//! pipe on Windows). It cannot read the messages: they are encrypted between
//! the extension and the app.

use std::io::{self, Write};

use sandiq_bridge::frame::{read_frame, write_frame};

// Freed memory is zeroed: decrypted data must not outlive its buffers.
#[global_allocator]
static ALLOC: sandiq_core::alloc::WipingAllocator = sandiq_core::alloc::WipingAllocator;

fn not_running(reason: &str) -> ! {
    let msg = format!("{{\"type\":\"app-not-running\",\"message\":\"{reason}\"}}");
    let mut out = io::stdout().lock();
    // answer every request the browser already sent, then exit
    let _ = write_frame(&mut out, msg.as_bytes());
    let _ = out.flush();
    std::process::exit(0);
}

/// Chromium passes the calling extension's origin as the first argument. The
/// host manifest already allows only the Sandiq extensions; this is a second
/// check in case the manifest was edited.
fn caller_allowed() -> bool {
    match std::env::args().nth(1) {
        Some(origin) if origin.starts_with("chrome-extension://") => sandiq_bridge::install::is_sandiq_origin(&origin),
        // other browsers pass other arguments; the manifest decides there
        _ => true,
    }
}

#[cfg(unix)]
fn main() {
    use std::os::unix::{fs::MetadataExt, net::UnixStream};
    extern "C" {
        fn geteuid() -> u32;
    }
    if !caller_allowed() {
        let _ = read_frame(&mut io::stdin().lock());
        not_running("чужое расширение");
    }
    let home = match sandiq_core::config::Paths::from_env() {
        Ok(p) => p.home,
        Err(_) => not_running("no data dir"),
    };
    let socket = sandiq_bridge::socket_path(&home);
    // talk only to a socket of this user (not one planted by someone else)
    let owner_ok = std::fs::symlink_metadata(&socket)
        .map(|m| m.uid() == unsafe { geteuid() } && !m.file_type().is_symlink())
        .unwrap_or(true);
    if !owner_ok {
        let _ = read_frame(&mut io::stdin().lock());
        not_running("сокет принадлежит другому пользователю");
    }
    let stream = match UnixStream::connect(&socket) {
        Ok(s) => s,
        Err(_) => {
            // consume the first request so the browser gets an answer
            let _ = read_frame(&mut io::stdin().lock());
            not_running("Sandiq не запущен");
        }
    };
    let mut to_app = stream.try_clone().expect("clone socket");
    let mut from_app = stream;

    // app → browser
    let pump = std::thread::spawn(move || {
        let mut out = io::stdout().lock();
        while let Ok(Some(frame)) = read_frame(&mut from_app) {
            if write_frame(&mut out, &frame).is_err() {
                break;
            }
        }
        std::process::exit(0);
    });
    // browser → app
    let mut input = io::stdin().lock();
    while let Ok(Some(frame)) = read_frame(&mut input) {
        if write_frame(&mut to_app, &frame).is_err() {
            break;
        }
    }
    let _ = to_app.shutdown(std::net::Shutdown::Both);
    let _ = pump.join();
}

#[cfg(windows)]
fn main() {
    use sandiq_bridge::win::{connect, ConnectError};
    if !caller_allowed() {
        let _ = read_frame(&mut io::stdin().lock());
        not_running("чужое расширение");
    }
    let home = match sandiq_core::config::Paths::from_env() {
        Ok(p) => p.home,
        Err(_) => not_running("no data dir"),
    };
    let mut pipe = match connect(&sandiq_bridge::pipe_name(&home)) {
        Ok(p) => p,
        Err(e) => {
            // consume the first request so the browser gets an answer
            let _ = read_frame(&mut io::stdin().lock());
            not_running(match e {
                ConnectError::NotOurs => "канал Sandiq принадлежит другому пользователю",
                ConnectError::NotRunning | ConnectError::Other(_) => "Sandiq не запущен",
            });
        }
    };
    // One request, one answer, in turn: the app answers every frame with
    // exactly one frame, and a synchronous pipe cannot be read in one thread
    // while written in another (Windows queues the write behind the read).
    let mut input = io::stdin().lock();
    let mut out = io::stdout().lock();
    while let Ok(Some(frame)) = read_frame(&mut input) {
        if write_frame(&mut pipe, &frame).is_err() {
            not_running("Sandiq не запущен");
        }
        match read_frame(&mut pipe) {
            Ok(Some(reply)) => {
                if write_frame(&mut out, &reply).is_err() {
                    break;
                }
            }
            _ => not_running("Sandiq не запущен"),
        }
    }
}

#[cfg(not(any(unix, windows)))]
fn main() {
    let _ = caller_allowed();
    let _ = read_frame(&mut io::stdin().lock());
    not_running("эта система не поддерживается");
}

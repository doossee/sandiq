//! Started by the browser (Native Messaging). Relays frames between the
//! browser (stdin/stdout) and the running Sandiq app (Unix socket). It cannot
//! read the messages: they are encrypted between the extension and the app.

use std::io::{self, Write};

use sandiq_bridge::frame::{read_frame, write_frame};

fn not_running(reason: &str) -> ! {
    let msg = format!("{{\"type\":\"app-not-running\",\"message\":\"{reason}\"}}");
    let mut out = io::stdout().lock();
    // answer every request the browser already sent, then exit
    let _ = write_frame(&mut out, msg.as_bytes());
    let _ = out.flush();
    std::process::exit(0);
}

/// Windows: the app has no named-pipe server yet, so browsers cannot reach it.
#[cfg(not(unix))]
fn main() {
    let _ = read_frame(&mut io::stdin().lock());
    not_running("Sandiq for this OS has no browser integration yet");
}

#[cfg(unix)]
fn main() {
    use std::os::unix::net::UnixStream;
    let home = match sandiq_core::config::Paths::from_env() {
        Ok(p) => p.home,
        Err(_) => not_running("no data dir"),
    };
    let socket = sandiq_bridge::socket_path(&home);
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

#[cfg(not(unix))]
fn main() {
    // Windows: named pipe transport is planned for v0.4.
    let _ = read_frame(&mut io::stdin().lock());
    not_running("Windows пока не поддерживается");
}

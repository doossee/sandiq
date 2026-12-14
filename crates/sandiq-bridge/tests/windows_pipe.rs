//! Windows: the real sandiq-native-host reaches the bridge over its named pipe,
//! the way the browser starts it (frames on stdin and stdout).
#![cfg(windows)]

use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
    sync::Arc,
};

use serde_json::Value;
use sandiq_bridge::{frame, Backend, Bridge};
use sandiq_core::Vault;

/// A locked app: answers "hello" without a vault.
struct Locked;

impl Backend for Locked {
    fn is_locked(&self) -> bool {
        true
    }
    fn request_unlock(&self) {}
    fn confirm_pairing(&self, _name: &str, _code: &str) -> bool {
        false
    }
    fn with_vault(&self, _f: &mut dyn FnMut(&mut Vault)) -> bool {
        false
    }
    fn changed(&self) {}
}

/// Runs the host as the browser does and returns its answers.
fn host(home: &Path, requests: &[&str]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sandiq-native-host"))
        .arg(format!("chrome-extension://{}/", sandiq_bridge::install::EXTENSION_ID))
        .env("SANDIQ_HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        for r in requests {
            frame::write_frame(&mut stdin, r.as_bytes()).unwrap();
        }
        stdin.flush().unwrap();
        // closed: the browser went away, the host ends
    }
    let out = child.wait_with_output().unwrap();
    let mut bytes = &out.stdout[..];
    let mut answers = Vec::new();
    while let Ok(Some(f)) = frame::read_frame(&mut bytes) {
        answers.push(serde_json::from_slice(&f).unwrap());
    }
    answers
}

#[test]
fn the_host_reaches_the_app_over_the_pipe() {
    let home = tempfile::tempdir().unwrap();
    // nobody serves yet: the browser hears that Sandiq is not running
    let r = host(home.path(), &[r#"{"type":"hello"}"#]);
    assert_eq!(r[0]["type"], "app-not-running", "{r:?}");

    let bridge = Arc::new(Bridge::new(&sandiq_bridge::bridge_dir(home.path()), Arc::new(Locked)).unwrap());
    let name = sandiq_bridge::pipe_name(home.path());
    sandiq_bridge::serve_pipe(bridge.clone(), &name).unwrap();

    // requests answered in order, one answer each
    let r = host(home.path(), &[r#"{"type":"hello"}"#, r#"{"type":"nonsense"}"#, r#"{"type":"hello"}"#]);
    assert_eq!(r.len(), 3, "{r:?}");
    assert_eq!(r[0]["type"], "hello");
    assert!(r[0]["app_pub"].is_string());
    assert_eq!(r[1]["type"], "error");
    assert_eq!(r[2]["app_pub"], r[0]["app_pub"]);

    // one browser after another, and two at once
    let a = std::thread::spawn({
        let home = home.path().to_path_buf();
        move || host(&home, &[r#"{"type":"hello"}"#])
    });
    let b = host(home.path(), &[r#"{"type":"hello"}"#]);
    assert_eq!(b[0]["type"], "hello");
    assert_eq!(a.join().unwrap()[0]["type"], "hello");

    // nothing else can take the pipe over while the app serves it
    assert!(sandiq_bridge::serve_pipe(bridge, &name).is_err());
}

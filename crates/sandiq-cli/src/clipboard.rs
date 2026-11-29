//! Clipboard with automatic clearing.
//!
//! `sandiq get -c` hands the secret to a small background copy of itself
//! (`vault __clipboard N`, the secret goes through a pipe, never through
//! arguments), which puts it on the clipboard marked "do not keep in clipboard
//! history", waits N seconds and clears the clipboard — but only if it still
//! holds our secret, so something you copied since is not lost.

use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

pub fn copy_with_timeout(text: &str, seconds: u64) -> Result<()> {
    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(exe);
    cmd.arg("__clipboard")
        .arg(seconds.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // own process group: Ctrl-C in the terminal does not kill the clearer
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().context("не удалось запустить помощника буфера обмена")?;
    {
        let mut stdin = child.stdin.take().expect("piped");
        stdin.write_all(text.as_bytes())?;
    }
    // Give the helper a moment to take the clipboard and report failure.
    std::thread::sleep(Duration::from_millis(300));
    if let Some(status) = child.try_wait()? {
        if !status.success() {
            anyhow::bail!("буфер обмена недоступен");
        }
    }
    Ok(())
}

fn digest(s: &str) -> [u8; 32] {
    Sha256::digest(s.as_bytes()).into()
}

pub fn helper_main(seconds: u64) -> Result<()> {
    let mut text = Zeroizing::new(String::new());
    std::io::stdin().read_to_string(&mut text)?;
    let ours = digest(&text);
    let mut cb = arboard::Clipboard::new()?;
    let deadline = Instant::now() + Duration::from_secs(seconds);

    #[cfg(target_os = "macos")]
    {
        use arboard::SetExtApple;
        cb.set().exclude_from_history().text(text.as_str())?;
        std::thread::sleep(Duration::from_secs(seconds));
    }
    #[cfg(windows)]
    {
        use arboard::SetExtWindows;
        cb.set().exclude_from_history().exclude_from_cloud().text(text.as_str())?;
        std::thread::sleep(Duration::from_secs(seconds));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use arboard::SetExtLinux;
        // X11/Wayland: the owner must stay alive to serve the contents.
        cb.set().exclude_from_history().wait_until(deadline).text(text.as_str())?;
    }
    let _ = deadline;
    drop(text);

    if let Ok(current) = cb.get_text() {
        let current = Zeroizing::new(current);
        if digest(&current) == ours {
            let _ = cb.clear();
        }
    }
    Ok(())
}

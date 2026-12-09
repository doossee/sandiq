//! `sandiq run --watch --file env.kdbx -- команда`: runs the command and, when
//! the sealed file is replaced (a push from `sandiq server`), restarts it with
//! the new variables. Signals go to the command; when it exits by itself,
//! Sandiq exits with its code, so systemd, pm2 and Docker restart policies
//! work as usual. As PID 1 in a container it also reaps orphaned processes.

// on Windows only the stub below is built
#![cfg_attr(not(unix), allow(dead_code))]

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;

/// How long the command has to stop after SIGTERM before it is killed.
const STOP_TIMEOUT_SECS: u64 = 10;
/// How often the file is checked.
const CHECK_EVERY_MS: u64 = 1000;

fn log(text: &str) {
    eprintln!("sandiq: {text}");
}

/// The names that differ between two sets of variables (never the values).
fn diff(old: &BTreeMap<String, String>, new: &BTreeMap<String, String>) -> String {
    let mut parts = Vec::new();
    let added: Vec<&str> = new.keys().filter(|k| !old.contains_key(*k)).map(String::as_str).collect();
    let changed: Vec<&str> = new.iter().filter(|(k, v)| old.get(*k).is_some_and(|o| o != *v)).map(|(k, _)| k.as_str()).collect();
    let removed: Vec<&str> = old.keys().filter(|k| !new.contains_key(*k)).map(String::as_str).collect();
    for (names, verb) in [(added, "добавлены"), (changed, "изменены"), (removed, "удалены")] {
        if !names.is_empty() {
            parts.push(format!("{verb} {}", names.join(", ")));
        }
    }
    parts.join("; ")
}

#[cfg(unix)]
mod imp {
    use super::*;
    use std::os::unix::fs::MetadataExt;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};

    static PENDING: AtomicU32 = AtomicU32::new(0);
    const FORWARDED: [libc::c_int; 6] = [libc::SIGTERM, libc::SIGINT, libc::SIGHUP, libc::SIGQUIT, libc::SIGUSR1, libc::SIGUSR2];

    extern "C" fn on_signal(sig: libc::c_int) {
        PENDING.fetch_or(1 << sig, Ordering::SeqCst);
    }

    /// What changes when the file is replaced or rewritten.
    fn signature(file: &Path) -> Option<(u64, u64, i64, i64)> {
        let m = std::fs::metadata(file).ok()?;
        Some((m.ino(), m.len(), m.mtime(), m.mtime_nsec()))
    }

    fn spawn(program: &str, args: &[String], vars: &BTreeMap<String, String>) -> Result<i32> {
        let child = std::process::Command::new(program)
            .args(args)
            .env_remove("SANDIQ_KEY")
            .env_remove("SANDIQ_KEY_FILE")
            .envs(vars)
            .spawn()
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    anyhow::anyhow!("команда «{program}» не найдена")
                } else {
                    anyhow::anyhow!("не удалось запустить «{program}»: {e}")
                }
            })?;
        // reaped below with waitpid, together with orphans when PID 1
        Ok(child.id() as i32)
    }

    fn exit_code(status: libc::c_int) -> i32 {
        if libc::WIFEXITED(status) {
            libc::WEXITSTATUS(status)
        } else if libc::WIFSIGNALED(status) {
            128 + libc::WTERMSIG(status)
        } else {
            1
        }
    }

    pub fn supervise(file: &Path, program: &str, args: &[String]) -> Result<()> {
        let (names, mut vars) = crate::env::open_file(file)?;
        for sig in FORWARDED {
            // SAFETY: the handler only sets a bit in an atomic
            unsafe { libc::signal(sig, on_signal as *const () as libc::sighandler_t) };
        }
        let mut sig = signature(file);
        let mut pid = spawn(program, args, &vars)?;
        log(&format!(
            "{program} запущен: {}, {}. Слежу за {} — новые переменные перезапустят его",
            names.join(" + "),
            crate::env::vars_ru(vars.len()),
            file.display()
        ));
        // a restart under way: the variables to start with and when to stop waiting
        let mut restart: Option<(BTreeMap<String, String>, Instant, bool)> = None;
        let mut stopping = false;
        let mut last_check = Instant::now();
        let mut missing_said = false;
        loop {
            let pending = PENDING.swap(0, Ordering::SeqCst);
            for s in FORWARDED {
                if pending & (1 << s) != 0 {
                    // SAFETY: plain kill(2) of our own child
                    unsafe { libc::kill(pid, s) };
                    if s != libc::SIGHUP && s != libc::SIGUSR1 && s != libc::SIGUSR2 {
                        stopping = true;
                    }
                }
            }

            loop {
                let mut status: libc::c_int = 0;
                // SAFETY: waitpid with a valid pointer
                let r = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
                if r <= 0 {
                    break;
                }
                if r != pid {
                    continue; // an orphan reparented to us (PID 1)
                }
                match restart.take() {
                    Some((new, ..)) if !stopping => {
                        vars = new;
                        pid = spawn(program, args, &vars)?;
                        log(&format!("{program} перезапущен с новыми переменными"));
                    }
                    _ => {
                        let code = exit_code(status);
                        if !stopping {
                            log(&format!("{program} завершился (код {code})"));
                        }
                        std::process::exit(code);
                    }
                }
            }

            if let Some((_, deadline, killed)) = &mut restart {
                if !*killed && Instant::now() >= *deadline {
                    log(&format!("{program} не остановился за {STOP_TIMEOUT_SECS} с — SIGKILL"));
                    // SAFETY: plain kill(2) of our own child
                    unsafe { libc::kill(pid, libc::SIGKILL) };
                    *killed = true;
                }
            }

            if restart.is_none() && !stopping && last_check.elapsed() >= Duration::from_millis(CHECK_EVERY_MS) {
                last_check = Instant::now();
                let now = signature(file);
                if now.is_none() {
                    if !missing_said {
                        log(&format!("{} пропал — работаю с прежними переменными", file.display()));
                        missing_said = true;
                    }
                } else if now != sig {
                    sig = now;
                    missing_said = false;
                    match crate::env::open_file(file) {
                        Ok((_, new)) if new == vars => log("файл обновлён, переменные те же"),
                        Ok((_, new)) => {
                            log(&format!("переменные изменились ({}) — перезапускаю {program}", diff(&vars, &new)));
                            // SAFETY: plain kill(2) of our own child
                            unsafe { libc::kill(pid, libc::SIGTERM) };
                            restart = Some((new, Instant::now() + Duration::from_secs(STOP_TIMEOUT_SECS), false));
                        }
                        Err(e) => log(&format!("новый файл не открылся ({e:#}) — работаю с прежними переменными")),
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

#[cfg(unix)]
pub use imp::supervise;

#[cfg(not(unix))]
pub fn supervise(_file: &Path, _program: &str, _args: &[String]) -> Result<()> {
    anyhow::bail!("--watch работает на Linux и macOS")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_only() {
        let old: BTreeMap<String, String> = [("A", "1"), ("B", "2"), ("C", "3")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let new: BTreeMap<String, String> = [("A", "1"), ("B", "secret"), ("D", "4")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let d = diff(&old, &new);
        assert_eq!(d, "добавлены D; изменены B; удалены C");
        assert!(!d.contains("secret"));
    }
}

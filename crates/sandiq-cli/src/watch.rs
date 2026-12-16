//! `sandiq run --watch --file env.kdbx -- команда`: runs the command and, when
//! the sealed file is replaced (a push from `sandiq server`), restarts it with
//! the new variables. Signals go to the command; when it exits by itself,
//! Sandiq exits with its code, so systemd, pm2 and Docker restart policies
//! work as usual. As PID 1 in a container it also reaps orphaned processes.

// elsewhere only the stub below is built
#![cfg_attr(not(any(unix, windows)), allow(dead_code))]

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;

/// How long the command has to stop (SIGTERM; Ctrl+Break on Windows) before it is killed.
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

/// Windows has no signals. The command runs in a process group of its own;
/// a Ctrl+C in the terminal reaches it as Ctrl+Break (a new group ignores
/// Ctrl+C), and so does the request to stop before a restart. A command that
/// does not stop within the time is ended.
#[cfg(windows)]
mod win {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant, SystemTime};
    use windows_sys::Win32::System::Console::{GenerateConsoleCtrlEvent, SetConsoleCtrlHandler, CTRL_BREAK_EVENT};

    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    static STOP: AtomicBool = AtomicBool::new(false);

    unsafe extern "system" fn on_ctrl(_kind: u32) -> i32 {
        STOP.store(true, Ordering::SeqCst);
        1 // handled: Sandiq stops after its command
    }

    /// What changes when the file is replaced or rewritten.
    fn signature(file: &Path) -> Option<(u64, SystemTime)> {
        let m = std::fs::metadata(file).ok()?;
        Some((m.len(), m.modified().ok()?))
    }

    fn spawn(program: &str, args: &[String], vars: &BTreeMap<String, String>) -> Result<Child> {
        Command::new(program)
            .args(args)
            .env_remove("SANDIQ_KEY")
            .env_remove("SANDIQ_KEY_FILE")
            .envs(vars)
            .creation_flags(CREATE_NEW_PROCESS_GROUP)
            .spawn()
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    anyhow::anyhow!("команда «{program}» не найдена")
                } else {
                    anyhow::anyhow!("не удалось запустить «{program}»: {e}")
                }
            })
    }

    /// Asks the command to stop (Ctrl+Break to its group).
    fn ask_to_stop(child: &Child) {
        // SAFETY: a console control event to the group the child leads
        unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, child.id()) };
    }

    pub fn supervise(file: &Path, program: &str, args: &[String]) -> Result<()> {
        let (names, mut vars) = crate::env::open_file(file)?;
        // SAFETY: the handler only sets an atomic flag
        unsafe { SetConsoleCtrlHandler(Some(on_ctrl), 1) };
        let mut sig = signature(file);
        let mut child = spawn(program, args, &vars)?;
        log(&format!(
            "{program} запущен: {}, {}. Слежу за {} — новые переменные перезапустят его",
            names.join(" + "),
            crate::env::vars_ru(vars.len()),
            file.display()
        ));
        // a restart under way: the variables to start with and when to stop waiting
        let mut restart: Option<(BTreeMap<String, String>, Instant)> = None;
        let mut stopping: Option<Instant> = None;
        let mut last_check = Instant::now();
        let mut missing_said = false;
        loop {
            if stopping.is_none() && STOP.swap(false, Ordering::SeqCst) {
                ask_to_stop(&child);
                stopping = Some(Instant::now() + Duration::from_secs(STOP_TIMEOUT_SECS));
            }

            if let Some(status) = child.try_wait()? {
                match restart.take() {
                    Some((new, _)) if stopping.is_none() => {
                        vars = new;
                        child = spawn(program, args, &vars)?;
                        log(&format!("{program} перезапущен с новыми переменными"));
                    }
                    _ => {
                        let code = status.code().unwrap_or(1);
                        if stopping.is_none() {
                            log(&format!("{program} завершился (код {code})"));
                        }
                        std::process::exit(code);
                    }
                }
            }

            let deadline = stopping.or(restart.as_ref().map(|(_, d)| *d));
            if deadline.is_some_and(|d| Instant::now() >= d) {
                log(&format!("{program} не остановился за {STOP_TIMEOUT_SECS} с — завершаю его"));
                let _ = child.kill();
                // once: the next round sees it ended
                if let Some(d) = stopping.as_mut() {
                    *d += Duration::from_secs(3600);
                } else if let Some((_, d)) = restart.as_mut() {
                    *d += Duration::from_secs(3600);
                }
            }

            if restart.is_none() && stopping.is_none() && last_check.elapsed() >= Duration::from_millis(CHECK_EVERY_MS) {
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
                            ask_to_stop(&child);
                            restart = Some((new, Instant::now() + Duration::from_secs(STOP_TIMEOUT_SECS)));
                        }
                        Err(e) => log(&format!("новый файл не открылся ({e:#}) — работаю с прежними переменными")),
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

#[cfg(windows)]
pub use win::supervise;

#[cfg(not(any(unix, windows)))]
pub fn supervise(_file: &Path, _program: &str, _args: &[String]) -> Result<()> {
    anyhow::bail!("--watch работает на Linux, macOS и Windows")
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

//! Keeps the vault open for a while after the master password was typed, like
//! `sudo` or `ssh-agent`: `sandiq run` and the other commands then don't ask
//! for the password every time.
//!
//! A small background process (`sandiq __agent`) holds the key — the KDBX
//! password component, never the password itself — and hands it over a Unix
//! socket in the data folder (mode 700) to processes of the same user only.
//! It cannot be debugged or dumped by other processes, and it ends after
//! `autolock_minutes` without use (12 hours at most), on `sandiq lock`, when the
//! master password is changed, or when its socket is removed.
//!
//! Not used with `--password-stdin` or when `SANDIQ_NO_AGENT` is set.
//!
//! Windows: the same agent over a named pipe (sandiq_bridge::win): only this
//! user can open it, the agent checks each client's user and the client the
//! agent's. Windows has no way for a program to keep other programs of the
//! same user from reading its memory, so there the agent is only as private
//! as the user's account.

use std::time::Duration;

#[cfg(not(any(unix, windows)))]
use sandiq_core::{config::Paths, MasterKey};

/// The agent never lives longer than this, however often it is used.
pub const MAX_LIFETIME: Duration = Duration::from_secs(12 * 3600);

/// How long the vault stays open: `autolock_minutes` of idle time ("never"
/// means the 12-hour maximum).
pub fn idle_for(autolock_minutes: u64) -> Duration {
    match autolock_minutes {
        0 => MAX_LIFETIME,
        m => Duration::from_secs(m * 60).min(MAX_LIFETIME),
    }
}

pub fn minutes_ru(d: Duration) -> String {
    let m = d.as_secs().div_ceil(60);
    if m >= 60 && m.is_multiple_of(60) {
        let h = m / 60;
        return format!("{h} ч");
    }
    format!("{m} мин")
}

#[cfg(unix)]
pub use imp::{key, serve, start, status, stop};

#[cfg(not(any(unix, windows)))]
mod none {
    use super::*;
    pub fn key(_: &Paths) -> Option<MasterKey> {
        None
    }
    pub fn start(_: &Paths, _: &MasterKey, _: Duration) -> anyhow::Result<bool> {
        Ok(false)
    }
    pub fn stop(_: &Paths) -> bool {
        false
    }
    pub fn status(_: &Paths) -> Option<Duration> {
        None
    }
    pub fn serve(_: &Paths) -> anyhow::Result<()> {
        anyhow::bail!("на этой системе агент не поддерживается")
    }
}
#[cfg(not(any(unix, windows)))]
pub use none::{key, serve, start, status, stop};

#[cfg(windows)]
pub use win::{key, serve, start, status, stop};

#[cfg(windows)]
mod win {
    use std::{
        fs::File,
        io::{BufRead, BufReader, Read, Write},
        os::windows::process::CommandExt,
        process::{Command, Stdio},
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };

    use anyhow::{bail, Result};
    use sandiq_bridge::win::{connect, Listener};
    use sandiq_core::{config::Paths, MasterKey};
    use zeroize::Zeroizing;

    use super::MAX_LIFETIME;

    /// No console of its own, and not stopped by a Ctrl+C in the terminal it
    /// was started from.
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

    /// One agent per vault folder, like the socket in the folder elsewhere.
    fn pipe(paths: &Paths) -> String {
        use sha2::{Digest, Sha256};
        let hash = Sha256::digest(paths.home.to_string_lossy().to_lowercase().as_bytes());
        format!(r"\\.\pipe\sandiq-agent-{}", hex::encode(&hash[..8]))
    }

    /// Sends one request to an agent of this user.
    fn ask(paths: &Paths, request: &[u8]) -> Option<File> {
        let mut s = connect(&pipe(paths)).ok()?;
        s.write_all(request).ok()?;
        Some(s)
    }

    pub fn key(paths: &Paths) -> Option<MasterKey> {
        let mut s = ask(paths, b"key\n")?;
        let mut buf = Zeroizing::new([0u8; 32]);
        s.read_exact(&mut buf[..]).ok()?;
        MasterKey::from_component(&buf[..])
    }

    pub fn status(paths: &Paths) -> Option<Duration> {
        let s = ask(paths, b"ping\n")?;
        let mut line = String::new();
        BufReader::new(s).take(64).read_line(&mut line).ok()?;
        let secs = line.trim().strip_prefix("ok ")?.parse().ok()?;
        Some(Duration::from_secs(secs))
    }

    pub fn stop(paths: &Paths) -> bool {
        let Some(s) = ask(paths, b"stop\n") else {
            return false;
        };
        let mut line = String::new();
        let _ = BufReader::new(s).take(16).read_line(&mut line);
        true
    }

    /// A child inherits every inheritable handle of its parent, this
    /// command's own stdin, stdout and stderr among them: the agent would keep
    /// the terminal's or the caller's pipe open (a script reading our output
    /// would wait for it until the agent ends). Commands started later still
    /// get them: std hands a child its own duplicates.
    fn keep_own_handles() {
        use windows_sys::Win32::{
            Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT},
            System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
        };
        for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // SAFETY: plain handle flags of this process's own standard handles
            unsafe {
                let h = GetStdHandle(which);
                if !h.is_null() {
                    SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0);
                }
            }
        }
    }

    pub fn start(paths: &Paths, key: &MasterKey, idle: Duration) -> Result<bool> {
        let exe = std::env::current_exe()?;
        keep_own_handles();
        let mut child = Command::new(exe)
            .arg("__agent")
            .env("SANDIQ_HOME", &paths.home)
            .env_remove("SANDIQ_VAULT")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
            .spawn()?;
        let mut message = Zeroizing::new(Vec::with_capacity(40));
        message.extend_from_slice(&key.component_bytes());
        message.extend_from_slice(&idle.as_secs().to_le_bytes());
        let sent = child.stdin.take().map(|mut i| i.write_all(&message));
        let mut line = String::new();
        if let Some(out) = child.stdout.take() {
            let _ = BufReader::new(out).take(16).read_line(&mut line);
        }
        // not waited for: the agent is this child and lives on
        Ok(matches!(sent, Some(Ok(()))) && line.trim() == "ok")
    }

    struct State {
        key: Option<MasterKey>,
        last_used: Instant,
    }

    /// The pipe, taken over from an agent that already serves this vault.
    fn bind(paths: &Paths) -> Result<Listener> {
        for _ in 0..20 {
            match Listener::bind(&pipe(paths)) {
                Ok(l) => return Ok(l),
                Err(_) => {
                    // an agent of ours is running: it is replaced
                    stop(paths);
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
        bail!("канал агента занят")
    }

    /// `sandiq __agent`: reads the key and the idle time from stdin, says
    /// "ok" on stdout once listening, then serves until it expires.
    pub fn serve(paths: &Paths) -> Result<()> {
        let mut message = Zeroizing::new([0u8; 40]);
        std::io::stdin().read_exact(&mut message[..])?;
        let key = MasterKey::from_component(&message[..32]).expect("32 bytes");
        let idle = Duration::from_secs(u64::from_le_bytes(message[32..].try_into().expect("8 bytes")));
        drop(message);

        let mut listener = bind(paths)?;
        let started = Instant::now();
        let state = Arc::new(Mutex::new(State {
            key: Some(key),
            last_used: started,
        }));
        {
            let mut out = std::io::stdout().lock();
            out.write_all(b"ok\n")?;
            out.flush()?;
        }

        let shutdown = {
            let state = state.clone();
            move || -> ! {
                if let Ok(mut s) = state.lock() {
                    s.key.take(); // zeroized on drop
                }
                std::process::exit(0)
            }
        };

        // the timer: idle time and the lifetime cap
        {
            let state = state.clone();
            let shutdown = shutdown.clone();
            std::thread::spawn(move || loop {
                let last = state.lock().map(|s| s.last_used).unwrap_or(started);
                let deadline = (last + idle).min(started + MAX_LIFETIME);
                let now = Instant::now();
                if now >= deadline {
                    shutdown();
                }
                std::thread::sleep((deadline - now).min(Duration::from_secs(5)));
            });
        }

        loop {
            let Ok(mut s) = listener.accept() else { continue };
            let mut line = String::new();
            if BufReader::new(&mut s).take(16).read_line(&mut line).is_err() {
                continue;
            }
            match line.trim() {
                "key" => {
                    let Ok(mut st) = state.lock() else { continue };
                    let Some(bytes) = st.key.as_ref().map(|k| k.component_bytes()) else {
                        continue;
                    };
                    st.last_used = Instant::now();
                    drop(st);
                    let _ = s.write_all(&bytes);
                }
                "ping" => {
                    let last = state.lock().map(|s| s.last_used).unwrap_or(started);
                    let deadline = (last + idle).min(started + MAX_LIFETIME);
                    let left = deadline.saturating_duration_since(Instant::now()).as_secs();
                    let _ = s.write_all(format!("ok {left}\n").as_bytes());
                }
                "stop" => {
                    let _ = s.write_all(b"ok\n");
                    drop(s);
                    drop(listener);
                    shutdown();
                }
                _ => {}
            }
        }
    }
}

#[cfg(unix)]
mod imp {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        os::unix::{
            fs::{MetadataExt, PermissionsExt},
            net::{UnixListener, UnixStream},
            process::CommandExt,
        },
        path::{Path, PathBuf},
        process::{Command, Stdio},
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };

    use anyhow::{bail, Result};
    use sandiq_core::{config::Paths, MasterKey};
    use zeroize::Zeroizing;

    use super::MAX_LIFETIME;

    const IO_TIMEOUT: Duration = Duration::from_secs(2);

    /// The longest path a Unix socket address takes.
    const MAX_SOCKET_PATH: usize = if cfg!(target_os = "linux") { 107 } else { 103 };

    /// `<data folder>/agent.sock`; if that path is too long for a Unix socket,
    /// a per-user runtime folder (or the temporary one) with a name derived
    /// from the data folder. None if even that does not fit.
    fn socket(paths: &Paths) -> Option<PathBuf> {
        use sha2::{Digest, Sha256};
        use std::os::unix::ffi::OsStrExt;
        let fits = |p: &Path| p.as_os_str().len() <= MAX_SOCKET_PATH;
        let p = paths.home.join("agent.sock");
        if fits(&p) {
            return Some(p);
        }
        let dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|d| d.is_absolute() && d.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let hash = Sha256::digest(paths.home.as_os_str().as_bytes());
        let uid = unsafe { libc::geteuid() };
        let p = dir.join(format!("sandiq-{uid}-{}.sock", hex::encode(&hash[..8])));
        fits(&p).then_some(p)
    }

    fn peer_uid(s: &UnixStream) -> Option<u32> {
        use std::os::fd::AsRawFd;
        let fd = s.as_raw_fd();
        #[cfg(target_os = "linux")]
        {
            let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
            let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
            let rc = unsafe {
                libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_PEERCRED, &mut cred as *mut _ as *mut _, &mut len)
            };
            (rc == 0).then_some(cred.uid)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let mut uid: libc::uid_t = 0;
            let mut gid: libc::gid_t = 0;
            let rc = unsafe { libc::getpeereid(fd, &mut uid, &mut gid) };
            (rc == 0).then_some(uid)
        }
    }

    fn same_user(s: &UnixStream) -> bool {
        peer_uid(s) == Some(unsafe { libc::geteuid() })
    }

    /// Sends one request; the connection must be to an agent of this user.
    fn ask(paths: &Paths, request: &[u8]) -> Option<UnixStream> {
        let mut s = UnixStream::connect(socket(paths)?).ok()?;
        if !same_user(&s) {
            return None;
        }
        s.set_read_timeout(Some(IO_TIMEOUT)).ok()?;
        s.set_write_timeout(Some(IO_TIMEOUT)).ok()?;
        s.write_all(request).ok()?;
        Some(s)
    }

    /// The key, if the vault is open.
    pub fn key(paths: &Paths) -> Option<MasterKey> {
        let mut s = ask(paths, b"key\n")?;
        let mut buf = Zeroizing::new([0u8; 32]);
        s.read_exact(&mut buf[..]).ok()?;
        MasterKey::from_component(&buf[..])
    }

    /// How long the vault stays open without use, if it is open.
    pub fn status(paths: &Paths) -> Option<Duration> {
        let s = ask(paths, b"ping\n")?;
        let mut line = String::new();
        BufReader::new(s).take(64).read_line(&mut line).ok()?;
        let secs = line.trim().strip_prefix("ok ")?.parse().ok()?;
        Some(Duration::from_secs(secs))
    }

    /// Closes the vault; true if it was open.
    pub fn stop(paths: &Paths) -> bool {
        let Some(s) = ask(paths, b"stop\n") else {
            return false;
        };
        let mut line = String::new();
        let _ = BufReader::new(s).take(16).read_line(&mut line);
        true
    }

    /// Starts an agent holding `key` (replacing a running one); true when it
    /// is ready.
    pub fn start(paths: &Paths, key: &MasterKey, idle: Duration) -> Result<bool> {
        if socket(paths).is_none() {
            return Ok(false);
        }
        let exe = std::env::current_exe()?;
        let mut cmd = Command::new(exe);
        // the agent serves exactly this vault, whatever folder or vault the
        // command was started with
        cmd.arg("__agent")
            .env("SANDIQ_HOME", &paths.home)
            .env_remove("SANDIQ_VAULT")
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // Detach: a new session, and a second fork so that the agent is not
        // our child (`sandiq run` replaces itself with the command, which
        // would otherwise inherit it).
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                match libc::fork() {
                    -1 => Err(std::io::Error::last_os_error()),
                    0 => Ok(()),
                    _ => libc::_exit(0),
                }
            });
        }
        let mut child = cmd.spawn()?;
        let mut message = Zeroizing::new(Vec::with_capacity(40));
        message.extend_from_slice(&key.component_bytes());
        message.extend_from_slice(&idle.as_secs().to_le_bytes());
        let sent = child.stdin.take().map(|mut i| i.write_all(&message));
        let mut line = String::new();
        if let Some(out) = child.stdout.take() {
            let _ = BufReader::new(out).take(16).read_line(&mut line);
        }
        let _ = child.wait(); // the intermediate process exits at once
        Ok(matches!(sent, Some(Ok(()))) && line.trim() == "ok")
    }

    struct State {
        key: Option<MasterKey>,
        last_used: Instant,
    }

    /// Process-level protection: no core dumps, no debugger attaching (other
    /// processes of the same user could otherwise read the key from memory).
    fn harden() {
        unsafe {
            let zero = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
            libc::setrlimit(libc::RLIMIT_CORE, &zero);
            #[cfg(target_os = "linux")]
            libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
            #[cfg(target_os = "macos")]
            libc::ptrace(libc::PT_DENY_ATTACH, 0, std::ptr::null_mut(), 0);
        }
    }

    fn bind(path: &Path) -> Result<UnixListener> {
        if path.exists() {
            // an agent is already running (then it is replaced) or a stale socket
            if let Ok(mut s) = UnixStream::connect(path) {
                if same_user(&s) {
                    let _ = s.set_read_timeout(Some(IO_TIMEOUT));
                    let _ = s.write_all(b"stop\n");
                    let _ = s.read(&mut [0u8; 8]);
                }
            }
            let _ = std::fs::remove_file(path);
        }
        let listener = UnixListener::bind(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(listener)
    }

    /// `sandiq __agent`: reads the key and the idle time from stdin, says
    /// "ok" on stdout once listening, then serves until it expires.
    pub fn serve(paths: &Paths) -> Result<()> {
        harden();
        let mut message = Zeroizing::new([0u8; 40]);
        std::io::stdin().read_exact(&mut message[..])?;
        let key = MasterKey::from_component(&message[..32]).expect("32 bytes");
        let idle = Duration::from_secs(u64::from_le_bytes(message[32..].try_into().expect("8 bytes")));
        drop(message);
        let _ = std::env::set_current_dir("/");

        let Some(path) = socket(paths) else {
            bail!("слишком длинный путь к папке данных");
        };
        let listener = bind(&path)?;
        let inode = std::fs::metadata(&path)?.ino();
        let started = Instant::now();
        let state = Arc::new(Mutex::new(State {
            key: Some(key),
            last_used: started,
        }));

        {
            let mut out = std::io::stdout().lock();
            out.write_all(b"ok\n")?;
            out.flush()?;
        }
        // nobody reads our output any more
        unsafe {
            let null = libc::open(c"/dev/null".as_ptr(), libc::O_RDWR);
            if null >= 0 {
                libc::dup2(null, 0);
                libc::dup2(null, 1);
                libc::close(null);
            }
        }

        let shutdown = {
            let state = state.clone();
            let path = path.clone();
            move |remove: bool| -> ! {
                if let Ok(mut s) = state.lock() {
                    s.key.take(); // zeroized on drop
                }
                if remove && std::fs::metadata(&path).ok().map(|m| m.ino()) == Some(inode) {
                    let _ = std::fs::remove_file(&path);
                }
                std::process::exit(0)
            }
        };

        // the timer: idle time, the lifetime cap, and the socket still ours
        {
            let state = state.clone();
            let path = path.clone();
            let shutdown = shutdown.clone();
            std::thread::spawn(move || loop {
                let last = state.lock().map(|s| s.last_used).unwrap_or(started);
                let deadline = (last + idle).min(started + MAX_LIFETIME);
                let now = Instant::now();
                if now >= deadline {
                    shutdown(true);
                }
                if std::fs::metadata(&path).ok().map(|m| m.ino()) != Some(inode) {
                    shutdown(false); // replaced by another agent, or the folder is gone
                }
                std::thread::sleep((deadline - now).min(Duration::from_secs(5)));
            });
        }

        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            if !same_user(&s) {
                continue;
            }
            let _ = s.set_read_timeout(Some(IO_TIMEOUT));
            let _ = s.set_write_timeout(Some(IO_TIMEOUT));
            let mut line = String::new();
            if BufReader::new(&s).take(16).read_line(&mut line).is_err() {
                continue;
            }
            match line.trim() {
                "key" => {
                    let Ok(mut st) = state.lock() else { continue };
                    let Some(bytes) = st.key.as_ref().map(|k| k.component_bytes()) else {
                        continue;
                    };
                    st.last_used = Instant::now();
                    drop(st);
                    let _ = s.write_all(&bytes);
                }
                "ping" => {
                    let last = state.lock().map(|s| s.last_used).unwrap_or(started);
                    let deadline = (last + idle).min(started + MAX_LIFETIME);
                    let left = deadline.saturating_duration_since(Instant::now()).as_secs();
                    let _ = s.write_all(format!("ok {left}\n").as_bytes());
                }
                "stop" => {
                    // the socket goes first: whoever asked may bind a new one right after "ok"
                    if std::fs::metadata(&path).ok().map(|m| m.ino()) == Some(inode) {
                        let _ = std::fs::remove_file(&path);
                    }
                    let _ = s.write_all(b"ok\n");
                    shutdown(false);
                }
                _ => {}
            }
        }
        shutdown(true)
    }
}

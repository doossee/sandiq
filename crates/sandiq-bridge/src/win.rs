//! Windows: the extension's host reaches the app over a named pipe instead of
//! the Unix socket of macOS and Linux.
//!
//! The same guarantees as the socket (mode 600, peer uid checked):
//! * the pipe's DACL lets only this user (by SID) open it;
//! * remote clients are refused (`PIPE_REJECT_REMOTE_CLIENTS`);
//! * the app creates it as the first instance, so it cannot be squatted by
//!   a pipe made earlier under the same name, and checks each client's user;
//! * the host checks that the server is a process of the same user, and
//!   connects at the identification level only, so the server cannot act as
//!   the host's user.

use std::{
    ffi::c_void,
    fs::File,
    io,
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle},
    },
    ptr,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};

use windows_sys::Win32::{
    Foundation::{CloseHandle, LocalFree, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE},
    Security::{
        Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        EqualSid, GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    },
    Storage::FileSystem::{FlushFileBuffers, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX},
    System::{
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
            WaitNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
        },
        Threading::{GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION},
    },
};

use crate::{frame, Bridge};

/// `SECURITY_IDENTIFICATION` for `security_qos_flags`: the server may learn
/// who the client is, not act as them.
const SECURITY_IDENTIFICATION: u32 = 1 << 16;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// A handle closed on drop.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// The user (SID bytes) a process runs as; `None` if it cannot be read.
fn user_of(process: HANDLE) -> Option<Vec<u8>> {
    let mut token = ptr::null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    let token = Owned(token);
    let mut len = 0u32;
    unsafe { GetTokenInformation(token.0, TokenUser, ptr::null_mut(), 0, &mut len) };
    if len == 0 {
        return None;
    }
    // u64 words keep the TOKEN_USER that starts the buffer aligned
    let mut buf = vec![0u64; (len as usize).div_ceil(8)];
    if unsafe { GetTokenInformation(token.0, TokenUser, buf.as_mut_ptr().cast(), len, &mut len) } == 0 {
        return None;
    }
    let user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    let sid = user.User.Sid;
    let sid_len = unsafe { windows_sys::Win32::Security::GetLengthSid(sid) } as usize;
    if sid_len == 0 {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(sid as *const u8, sid_len) }.to_vec())
}

fn me() -> Option<Vec<u8>> {
    user_of(unsafe { GetCurrentProcess() })
}

/// Is process `pid` run by the same user as this one?
fn same_user_pid(pid: u32) -> bool {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return false;
    }
    let process = Owned(process);
    match (me(), user_of(process.0)) {
        (Some(mut a), Some(mut b)) => unsafe { EqualSid(a.as_mut_ptr().cast(), b.as_mut_ptr().cast()) != 0 },
        _ => false,
    }
}

/// "S-1-5-21-…" of this user, for the pipe's DACL.
fn my_sid_string() -> io::Result<String> {
    let mut sid = me().ok_or_else(io::Error::last_os_error)?;
    let mut out = ptr::null_mut();
    if unsafe { ConvertSidToStringSidW(sid.as_mut_ptr().cast(), &mut out) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let len = (0..).take_while(|&i| unsafe { *out.add(i) } != 0).count();
    let s = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(out, len) });
    unsafe { LocalFree(out as *mut c_void) };
    Ok(s)
}

/// A security descriptor that lets only this user open the pipe.
struct OnlyMe(PSECURITY_DESCRIPTOR);

// the descriptor is read-only after creation and freed once, on drop
unsafe impl Send for OnlyMe {}

impl OnlyMe {
    fn new() -> io::Result<OnlyMe> {
        // protected DACL (no inherited entries), one entry: generic all for this user
        let sddl = wide(&format!("D:P(A;;GA;;;{})", my_sid_string()?));
        let mut sd = ptr::null_mut();
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut sd, ptr::null_mut()) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(OnlyMe(sd))
    }

    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0,
            bInheritHandle: 0,
        }
    }
}

impl Drop for OnlyMe {
    fn drop(&mut self) {
        unsafe { LocalFree(self.0) };
    }
}

fn create_instance(name: &[u16], security: &OnlyMe, first: bool) -> io::Result<HANDLE> {
    let attrs = security.attributes();
    let open_mode = PIPE_ACCESS_DUPLEX | if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
    let pipe_mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    let h = unsafe {
        CreateNamedPipeW(name.as_ptr(), open_mode, pipe_mode, PIPE_UNLIMITED_INSTANCES, 64 * 1024, 64 * 1024, 0, &attrs)
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    Ok(h)
}

/// A named pipe this process serves: only this user can open it, it was made
/// as the first instance (nobody else's pipe under the name), and every client
/// it hands out runs as this user. Used by the app's bridge and the CLI agent.
pub struct Listener {
    name: Vec<u16>,
    security: OnlyMe,
    /// the instance waiting for the next client (a number: a raw handle is not Send)
    next: usize,
}

impl Listener {
    /// Fails if the pipe already exists: another copy of the program, or
    /// someone else's pipe under our name.
    pub fn bind(name: &str) -> io::Result<Listener> {
        let wname = wide(name);
        let security = OnlyMe::new()?;
        let next = create_instance(&wname, &security, true)? as usize;
        Ok(Listener { name: wname, security, next })
    }

    /// Waits for the next client of this user; others are turned away.
    pub fn accept(&mut self) -> io::Result<ServerStream> {
        loop {
            let pipe = self.next as HANDLE;
            let connected = unsafe { ConnectNamedPipe(pipe, ptr::null_mut()) } != 0
                || io::Error::last_os_error().raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32);
            // the next client waits on a fresh instance while this one is served
            self.next = loop {
                match create_instance(&self.name, &self.security, false) {
                    Ok(h) => break h as usize,
                    Err(_) => std::thread::sleep(Duration::from_millis(200)),
                }
            };
            let stream = ServerStream(unsafe { File::from_raw_handle(pipe) });
            if !connected {
                continue;
            }
            let mut client = 0u32;
            if unsafe { GetNamedPipeClientProcessId(pipe, &mut client) } != 0 && same_user_pid(client) {
                return Ok(stream);
            }
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.next as HANDLE) };
    }
}

/// One client's connection: flushed and disconnected when dropped.
pub struct ServerStream(File);

impl io::Read for ServerStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl io::Write for ServerStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Drop for ServerStream {
    fn drop(&mut self) {
        unsafe {
            FlushFileBuffers(self.0.as_raw_handle());
            DisconnectNamedPipe(self.0.as_raw_handle());
        }
    }
}

/// Serves the bridge on the named pipe `name` in background threads.
pub fn serve_pipe(bridge: Arc<Bridge>, name: &str, max_connections: usize) -> io::Result<std::thread::JoinHandle<()>> {
    let mut listener = Listener::bind(name)?;
    let open = Arc::new(AtomicUsize::new(0));
    Ok(std::thread::spawn(move || loop {
        let Ok(mut stream) = listener.accept() else { continue };
        if open.fetch_add(1, Ordering::SeqCst) >= max_connections {
            open.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let bridge = bridge.clone();
        let open = open.clone();
        std::thread::spawn(move || {
            while let Ok(Some(frame)) = frame::read_frame(&mut stream) {
                let reply = zeroize::Zeroizing::new(bridge.handle_frame(&frame));
                if frame::write_frame(&mut stream, &reply).is_err() {
                    break;
                }
            }
            drop(stream);
            open.fetch_sub(1, Ordering::SeqCst);
        });
    }))
}

/// Why the host could not reach the app.
#[derive(Debug)]
pub enum ConnectError {
    /// No such pipe: the app is not running.
    NotRunning,
    /// The pipe is served by another user's process.
    NotOurs,
    Other(io::Error),
}

/// Opens the app's pipe, waiting a little if every instance is busy, and
/// checks that the app runs as this user.
pub fn connect(name: &str) -> Result<File, ConnectError> {
    let wname = wide(name);
    for _ in 0..20 {
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(name)
        {
            Ok(file) => {
                let mut server = 0u32;
                let ours = unsafe { GetNamedPipeServerProcessId(file.as_raw_handle(), &mut server) } != 0 && same_user_pid(server);
                return if ours { Ok(file) } else { Err(ConnectError::NotOurs) };
            }
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                unsafe { WaitNamedPipeW(wname.as_ptr(), 500) };
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(ConnectError::NotRunning),
            Err(e) => return Err(ConnectError::Other(e)),
        }
    }
    Err(ConnectError::Other(io::Error::new(io::ErrorKind::TimedOut, "pipe busy")))
}

//! The agent's key in a memory page of its own that the system never writes to
//! the swap file. The agent holds the key for hours; swapped out, it would stay
//! on the disk after the agent has ended, readable where the disk and the swap
//! are not encrypted.
//!
//! If the system refuses to lock the page (a limit of 0 on locked memory in
//! some containers), the agent works as before, with the key in ordinary
//! memory: refusing to start would mean the master password on every command.

use std::{
    fs::File,
    io::{self, Read},
    time::Duration,
};

use zeroize::{Zeroize, Zeroizing};

const KEY: usize = 32;
/// What the command that starts the agent sends: the key, then the idle time
/// in seconds (u64, little endian).
const MESSAGE: usize = KEY + 8;

pub struct LockedKey {
    page: *mut u8,
    size: usize,
}

// SAFETY: the page belongs to this value alone
unsafe impl Send for LockedKey {}

impl LockedKey {
    /// Reads the key and the idle time from stdin.
    pub fn from_stdin() -> io::Result<(LockedKey, Duration)> {
        // not io::stdin(): its buffer would keep a copy of the key in ordinary
        // memory for as long as the agent lives
        #[cfg(unix)]
        let stdin = {
            use std::os::fd::AsFd;
            File::from(io::stdin().as_fd().try_clone_to_owned()?)
        };
        #[cfg(windows)]
        let stdin = {
            use std::os::windows::io::AsHandle;
            File::from(io::stdin().as_handle().try_clone_to_owned()?)
        };
        Self::read(stdin)
    }

    /// `from` must not buffer: the key goes straight into the locked page.
    fn read(mut from: File) -> io::Result<(LockedKey, Duration)> {
        let (page, size) = os::page()?;
        let key = LockedKey { page, size };
        // SAFETY: a fresh zeroed page of at least MESSAGE bytes, only ours
        let message = unsafe { std::slice::from_raw_parts_mut(key.page, MESSAGE) };
        from.read_exact(message)?;
        let idle = u64::from_le_bytes(message[KEY..].try_into().expect("8 bytes"));
        Ok((key, Duration::from_secs(idle)))
    }

    /// A copy for one request, wiped when dropped.
    pub fn copy(&self) -> Zeroizing<[u8; KEY]> {
        let mut out = Zeroizing::new([0u8; KEY]);
        // SAFETY: the page lives as long as `self`
        out.copy_from_slice(unsafe { std::slice::from_raw_parts(self.page, KEY) });
        out
    }
}

impl Drop for LockedKey {
    fn drop(&mut self) {
        // SAFETY: the page is ours and is not used after this
        unsafe {
            std::slice::from_raw_parts_mut(self.page, MESSAGE).zeroize();
            os::free(self.page, self.size);
        }
    }
}

#[cfg(unix)]
mod os {
    use std::io;

    pub fn page() -> io::Result<(*mut u8, usize)> {
        // SAFETY: a new private mapping; the calls after it only change how the
        // system treats that mapping
        unsafe {
            let size = usize::try_from(libc::sysconf(libc::_SC_PAGESIZE)).unwrap_or(4096);
            let p = libc::mmap(
                std::ptr::null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANON,
                -1,
                0,
            );
            if p == libc::MAP_FAILED {
                return Err(io::Error::last_os_error());
            }
            libc::mlock(p, size);
            #[cfg(target_os = "linux")]
            libc::madvise(p, size, libc::MADV_DONTDUMP);
            Ok((p.cast(), size))
        }
    }

    /// Unmapping also unlocks.
    pub unsafe fn free(page: *mut u8, size: usize) {
        libc::munmap(page.cast(), size);
    }
}

#[cfg(windows)]
mod os {
    use std::io;

    use windows_sys::Win32::System::Memory::{VirtualAlloc, VirtualFree, VirtualLock, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE};

    pub fn page() -> io::Result<(*mut u8, usize)> {
        let size = 4096;
        // SAFETY: a new allocation of our own, then a lock on exactly it
        unsafe {
            let p = VirtualAlloc(std::ptr::null(), size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
            if p.is_null() {
                return Err(io::Error::last_os_error());
            }
            VirtualLock(p, size);
            Ok((p.cast(), size))
        }
    }

    /// Releasing also unlocks.
    pub unsafe fn free(page: *mut u8, _size: usize) {
        VirtualFree(page.cast(), 0, MEM_RELEASE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn received() -> (LockedKey, Duration) {
        let mut message = vec![7u8; KEY];
        message.extend_from_slice(&600u64.to_le_bytes());
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), &message).unwrap();
        LockedKey::read(File::open(file.path()).unwrap()).unwrap()
    }

    #[test]
    fn the_key_and_the_idle_time_arrive() {
        let (key, idle) = received();
        assert_eq!(*key.copy(), [7u8; KEY]);
        assert_eq!(idle, Duration::from_secs(600));
    }

    #[test]
    fn a_message_cut_short_is_an_error() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), [1u8; KEY]).unwrap();
        assert!(LockedKey::read(File::open(file.path()).unwrap()).is_err());
    }

    /// The system itself says that the page is locked and left out of dumps.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_page_is_locked() {
        let (key, _) = received();
        let smaps = std::fs::read_to_string("/proc/self/smaps").unwrap();
        let start = format!("{:x}-", key.page as usize);
        let flags = smaps
            .lines()
            .skip_while(|l| !l.starts_with(&start))
            .find(|l| l.starts_with("VmFlags:"))
            .expect("the page has a mapping of its own");
        assert!(flags.split_whitespace().any(|f| f == "lo"), "locked: {flags}");
        assert!(flags.split_whitespace().any(|f| f == "dd"), "not dumped: {flags}");
    }
}

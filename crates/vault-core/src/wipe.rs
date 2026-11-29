//! Wiping secrets that Rust leaves behind.
//!
//! Moving a value in Rust copies its bytes and leaves the old copy on the stack;
//! hashing and key derivation leave intermediate keys in stack frames that are
//! no longer used. After working with key material we overwrite the unused
//! part of the stack below the current frame.

/// Overwrites `STACK_WIPE_BYTES` of stack below the caller's frame with zeros.
#[inline(never)]
pub fn scrub_stack() {
    const STACK_WIPE_BYTES: usize = 192 * 1024;
    let mut buf = [0u8; STACK_WIPE_BYTES];
    zeroize::Zeroize::zeroize(&mut buf[..]);
    std::hint::black_box(&buf);
}

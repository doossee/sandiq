//! A global allocator that zeroes memory before giving it back to the system.
//!
//! Decrypted data passes through many short-lived buffers that Sandiq does not
//! own (the KDBX parser's decrypted payload and XML, attachment bytes, TOTP
//! secrets, strings in libraries). Zeroing every allocation when it is freed
//! means none of it survives a lock in freed heap memory — the only general way
//! to keep the README promise "decrypted data is erased from memory".
//!
//! Each binary opts in with
//! `#[global_allocator] static ALLOC: sandiq_core::alloc::WipingAllocator = sandiq_core::alloc::WipingAllocator;`
use std::alloc::{GlobalAlloc, Layout, System};

use zeroize::Zeroize;

pub struct WipingAllocator;

/// Volatile zeroing (via `zeroize`): a plain memset right before `free` may be
/// removed by the optimiser as a dead store.
unsafe fn wipe(ptr: *mut u8, len: usize) {
    if len > 0 {
        std::slice::from_raw_parts_mut(ptr, len).zeroize();
    }
}

unsafe impl GlobalAlloc for WipingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        System.alloc(layout)
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        System.alloc_zeroed(layout)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        wipe(ptr, layout.size());
        System.dealloc(ptr, layout)
    }

    /// Never grows in place: the old block is copied, zeroed and freed, so the
    /// system allocator never frees bytes we have not wiped.
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new_layout = Layout::from_size_align_unchecked(new_size, layout.align());
        let new = System.alloc(new_layout);
        if !new.is_null() {
            std::ptr::copy_nonoverlapping(ptr, new, layout.size().min(new_size));
            wipe(ptr, layout.size());
            System.dealloc(ptr, layout);
        }
        new
    }
}

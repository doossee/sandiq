// No console window next to the app on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// Freed memory is zeroed: decrypted data must not outlive its buffers.
#[global_allocator]
static ALLOC: sandiq_core::alloc::WipingAllocator = sandiq_core::alloc::WipingAllocator;

fn main() {
    sandiq_app_lib::run()
}

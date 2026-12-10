// No console window next to the app on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// Freed memory is zeroed: decrypted data must not outlive its buffers.
#[global_allocator]
static ALLOC: sandiq_core::alloc::WipingAllocator = sandiq_core::alloc::WipingAllocator;

fn main() {
    // the version being replaced by an in-app update hands its keychain items
    // to this binary before restarting into it (sandiq_macos::hand_over)
    #[cfg(target_os = "macos")]
    if std::env::args().nth(1).as_deref() == Some(sandiq_macos::ADOPT_ARG) {
        std::process::exit(sandiq_macos::adopt());
    }
    sandiq_app_lib::run()
}

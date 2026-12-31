#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
mod apple;
mod clipboard;
mod commands;
mod credentials;
mod drag_out;
mod model;
mod mouse;
mod platform;
mod preview;
#[cfg(target_os = "macos")]
mod recorder;
mod selection;
mod share;
mod smart;
mod store;

fn main() {
    commands::run();
}

// glibc may retain large SQLite/FTS and image scratch allocations in worker
// arenas for the rest of the desktop session. Coalesce bursts and return free
// pages after processing, without stalling the clipboard or UI thread.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn trim_after_large_operation() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static SCHEDULED: AtomicBool = AtomicBool::new(false);
    if SCHEDULED.swap(true, Ordering::Relaxed) {
        return;
    }
    tauri::async_runtime::spawn(async {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        SCHEDULED.store(false, Ordering::Relaxed);
        tauri::async_runtime::spawn_blocking(|| {
            unsafe extern "C" {
                fn malloc_trim(pad: usize) -> std::ffi::c_int;
            }
            // SAFETY: glibc's thread-safe trim only visits free pages.
            // The argument is a byte count, not a pointer to Rust storage.
            unsafe { malloc_trim(128 * 1024) };
        });
    });
}

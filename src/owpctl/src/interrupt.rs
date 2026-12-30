//! Ctrl+C, so a signed-in Jellyfin session can be ended before leaving. The C
//! library's `signal` is enough for one flag and adds no dependency.

use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

static INTERRUPTED: AtomicBool = AtomicBool::new(false);
const SIGINT: i32 = 2;

extern "C" {
    fn signal(signum: i32, handler: extern "C" fn(i32)) -> usize;
}

// Only an atomic store: all that is safe inside a signal handler.
extern "C" fn interrupted(_: i32) {
    INTERRUPTED.store(true, Ordering::SeqCst);
}

/// Waits for Ctrl+C, which from here on no longer kills the process.
pub async fn wait() {
    // SAFETY: `signal` is the C library's, and the handler only stores a flag.
    unsafe {
        signal(SIGINT, interrupted);
    }
    while !INTERRUPTED.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

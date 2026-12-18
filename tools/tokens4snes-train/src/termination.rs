//! Cooperative interruption for a standalone Linux training process.
//! The handler does no I/O. The optimizer loop owns the checkpoint.
use std::sync::atomic::{AtomicBool, Ordering};

static REQUESTED: AtomicBool = AtomicBool::new(false);

pub(crate) fn requested() -> bool {
    REQUESTED.load(Ordering::Relaxed)
}

#[cfg(target_os = "linux")]
pub(crate) fn install() -> Result<(), String> {
    extern "C" fn request(_: libc::c_int) {
        REQUESTED.store(true, Ordering::Relaxed);
    }

    // SAFETY: sigaction is a C POD with nullable pointers. Initialize the
    // signal mask via libc and install a process-lifetime C handler. It only
    // stores to a lock-free atomic. No allocation or file access in the handler.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = request as *const () as libc::sighandler_t;
        action.sa_flags = libc::SA_RESTART;
        if libc::sigemptyset(&mut action.sa_mask) != 0
            || libc::sigaction(libc::SIGTERM, &action, std::ptr::null_mut()) != 0
        {
            return Err(format!("install SIGTERM handler: {}", std::io::Error::last_os_error()));
        }
    }
    Ok(())
}

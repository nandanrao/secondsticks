//! Ctrl-C while a drive is being changed: the action under way is given up safely, and the command says
//! where it stopped.

use anyhow::{Context, Result};
use std::sync::atomic::{AtomicBool, Ordering};

static ASKED: AtomicBool = AtomicBool::new(false);

extern "C" fn ask(_signal: libc::c_int) {
    ASKED.store(true, Ordering::Relaxed);
}

/// Becomes true at Ctrl-C, or when the terminal is closed or the program is asked to end. A second time
/// ends the program at once, which is safe too.
pub fn watch() -> Result<&'static AtomicBool> {
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: `sigaction` is plain data, for which all zeroes is a valid value. The handler only sets
        // an atomic, which is allowed at any moment.
        let code = unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = ask as extern "C" fn(libc::c_int) as libc::sighandler_t;
            action.sa_flags = libc::SA_RESETHAND | libc::SA_RESTART;
            libc::sigaction(signal, &action, std::ptr::null_mut())
        };
        if code != 0 {
            return Err(std::io::Error::last_os_error()).context("preparing for Ctrl-C");
        }
    }
    Ok(&ASKED)
}

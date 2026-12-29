//! Signals that ask Lointain to end (`kill`, Ctrl+C, a closed terminal, a stopped dev script) run
//! its own Quit, as ⌘Q does, so Chromium and the window go together and the session is saved.
//!
//! Chromium installs handlers for the same signals as it starts, and they end Chromium's side
//! alone, past Lointain's quit hook: call [`quit_on_signals`] after `engine::start`, so these
//! replace them. The first signal quits. A second one ends the process at once, for a quit that
//! hangs.
#![allow(unsafe_code)]

use std::io::{PipeReader, Read, pipe};
use std::os::fd::IntoRawFd;
use std::sync::atomic::{AtomicI32, Ordering};

const ENDING: [libc::c_int; 3] = [libc::SIGTERM, libc::SIGINT, libc::SIGHUP];

/// The pipe's writing end, open for as long as the process runs.
static TOLD: AtomicI32 = AtomicI32::new(-1);

/// Only async-signal-safe calls here: the thread behind the pipe does the rest.
extern "C" fn on_signal(sig: libc::c_int) {
    // SAFETY: `signal` and `write` are async-signal-safe, and the byte outlives the call.
    unsafe {
        for s in ENDING {
            libc::signal(s, libc::SIG_DFL);
        }
        let byte = sig as u8;
        let _ = libc::write(TOLD.load(Ordering::Relaxed), (&raw const byte).cast(), 1);
    }
}

/// Runs `quit`, on a thread of its own, at the first signal that asks Lointain to end.
pub fn quit_on_signals(quit: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    let (mut heard, told) = pipe()?;
    std::thread::Builder::new().name("signals".into()).spawn(move || {
        if let Some(sig) = first(&mut heard) {
            eprintln!("lointain: signal {sig}: quitting");
            quit();
        }
    })?;
    TOLD.store(told.into_raw_fd(), Ordering::Relaxed);
    // SAFETY: a zeroed `sigaction` with an empty mask is valid, and `on_signal` is
    // async-signal-safe. `SA_RESTART`: calls under way go on, so the quit can still save.
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = on_signal as *const () as usize;
        sa.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut sa.sa_mask);
        for s in ENDING {
            if libc::sigaction(s, &sa, std::ptr::null_mut()) != 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
    }
    Ok(())
}

fn first(heard: &mut PipeReader) -> Option<u8> {
    let mut byte = [0];
    heard.read_exact(&mut byte).ok().map(|()| byte[0])
}

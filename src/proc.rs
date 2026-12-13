//! Processes and the signal that stops the bot: Ctrl+C (or SIGTERM from systemd) is noted by `stopped()`, a wait ends early
//! when it comes (`sleep`), and a process the bot started (the game, `steam`) is held as a [`Proc`].

use std::sync::atomic::{AtomicBool, Ordering};

/// From here on Ctrl+C is ignored, one already noted included: what is being cleared up must be finished, or every wait in it
/// ends at once.
pub fn finish_up() {
    unsafe { libc::signal(libc::SIGINT, libc::SIG_IGN) };
    STOPPED.store(false, Ordering::SeqCst);
}

/// Ctrl+C, or SIGTERM from systemd (the original's KeyboardInterrupt).
#[derive(Clone, Copy, Debug, PartialEq, thiserror::Error)]
#[error("KeyboardInterrupt")]
pub struct KeyboardInterrupt;

/// A process as the supervisor sees it (the original's `subprocess.Popen`; tests put their own in its place).
pub trait Proc {
    /// Its process id.
    fn pid(&self) -> i64;
    /// None while it runs; then its exit code (minus the signal that ended it).
    fn poll(&mut self) -> Option<i64>;
    /// Send it this signal (`libc::SIGINT` ...) if it is still running.
    fn send_signal(&mut self, sig: i32);
    /// SIGKILL.
    fn kill(&mut self);
    /// Wait for it to end: its exit code as `poll` has it (None if it cannot be waited for).
    fn wait(&mut self) -> Option<i64>;
}

fn exit_code(status: std::process::ExitStatus) -> i64 {
    use std::os::unix::process::ExitStatusExt;
    status.code().map(|c| c as i64).unwrap_or_else(|| -(status.signal().unwrap_or(0) as i64))
}

/// A real process.
pub struct Popen {
    /// The process as it was started.
    pub child: std::process::Child,
    /// Its exit code once it has been seen to end (minus the signal that ended it).
    pub returncode: Option<i64>,
}

impl Proc for Popen {
    fn pid(&self) -> i64 {
        self.child.id() as i64
    }

    fn poll(&mut self) -> Option<i64> {
        if self.returncode.is_none() {
            if let Ok(Some(status)) = self.child.try_wait() {
                self.returncode = Some(exit_code(status));
            }
        }
        self.returncode
    }

    fn send_signal(&mut self, sig: i32) {
        if self.poll().is_none() {
            unsafe { libc::kill(self.child.id() as libc::pid_t, sig) };
        }
    }

    fn kill(&mut self) {
        self.send_signal(libc::SIGKILL);
    }

    fn wait(&mut self) -> Option<i64> {
        if self.returncode.is_none() {
            if let Ok(status) = self.child.wait() {
                self.returncode = Some(exit_code(status));
            }
        }
        self.returncode
    }
}

// The signal: one handler for the whole process (a signal is the process's), which only notes that we were told to stop.
static STOPPED: AtomicBool = AtomicBool::new(false);

extern "C" fn stop(_signum: libc::c_int) {
    STOPPED.store(true, Ordering::SeqCst);
}

/// True once Ctrl+C came while a `CtrlC` was held.
pub fn stopped() -> bool {
    STOPPED.load(Ordering::SeqCst)
}

/// Ctrl+C notes that we are to stop (`stopped()`), until dropped: a bot by itself, where the original raised KeyboardInterrupt
/// (SIGTERM ends such a bot at once).
#[must_use = "Ctrl+C is the system's again when this is dropped"]
pub struct CtrlC(libc::sighandler_t);

impl CtrlC {
    /// From now until dropped, Ctrl+C sets `stopped()` instead of ending the program.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        STOPPED.store(false, Ordering::SeqCst);
        CtrlC(unsafe { libc::signal(libc::SIGINT, stop as extern "C" fn(libc::c_int) as libc::sighandler_t) })
    }
}

impl Drop for CtrlC {
    fn drop(&mut self) {
        unsafe { libc::signal(libc::SIGINT, self.0) };
    }
}

/// `time.monotonic()`.
pub fn monotonic() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64()
}

/// `time.sleep(seconds)`, left early (with the interrupt) when we are told to stop.
pub fn sleep(seconds: f64) -> Result<(), KeyboardInterrupt> {
    let until = monotonic() + seconds;
    loop {
        if stopped() {
            return Err(KeyboardInterrupt);
        }
        let left = until - monotonic();
        if left <= 0.0 {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_secs_f64(left.min(0.05)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `sh -c script`, started as the supervisor starts a process.
    fn start(script: &str) -> Popen {
        let child = std::process::Command::new("/bin/sh").args(["-c", script]).stdin(std::process::Stdio::null()).spawn().unwrap();
        Popen { child, returncode: None }
    }

    #[test]
    fn real_processes_are_started_polled_and_stopped() {
        let mut p = start("exit 3");
        assert_eq!(p.wait(), Some(3));
        assert_eq!(p.poll(), Some(3));
        let mut p = start("kill -USR1 $$; sleep 5");
        assert_eq!(p.wait(), Some(-(libc::SIGUSR1 as i64)));
        let mut p = start("exec sleep 30");
        assert_eq!(p.poll(), None);
        assert!(p.pid() > 0);
        p.kill();
        assert_eq!(p.wait(), Some(-9));
    }
}

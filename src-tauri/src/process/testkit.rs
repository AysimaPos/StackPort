//! Test-only guards for a process a test started: whichever assertion fails, nothing is left
//! running. `#[cfg(test)]`, so none of this reaches the application.
//!
//! Six copies of these two types existed — four `ChildGuard`s (`process::supervisor::harness`,
//! `doctor::facts::processes`'s tests, `doctor::fixes`'s tests, `uninstall::run_stop_tests`) and
//! two `DaemonGuard`s (`uninstall::run_stop_tests`, `commands::ssl_lock_tests`) — all
//! byte-identical.

/// Kills **and reaps** a child the test itself spawned. The `wait()` matters as much as the
/// `kill()`: a child whose OS parent is the test process stays a zombie until somebody reaps
/// it, and `kill(pid, 0)` calls a zombie alive.
pub(crate) struct ChildGuard(pub(crate) std::process::Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Kills a daemon the **supervisor** spawned: the test holds no `Child` for it, so the guard
/// signals the pid directly. `None` means there was nothing to guard (the status carried no
/// pid), which is not an error — the assertions say so.
pub(crate) struct DaemonGuard(pub(crate) Option<u32>);

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            let _ =
                crate::process::signals::signal_pid(pid, crate::process::signals::Signal::SIGKILL);
        }
    }
}

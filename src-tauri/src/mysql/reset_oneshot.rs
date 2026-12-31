//! Waiting for the one-shot reset server, and getting rid of it.
//!
//! Split out of `mysql::reset` (which is `#[path]`-attached to it) so that file stays inside
//! the ~300-line rule. Everything here is about the child process: is it up, did it exit, and
//! the two ways it can be asked or made to stop.
use std::path::Path;
use std::process::Child;
use std::time::{Duration, Instant};

use crate::mysql::admin::NO_LOGIN_PATHS;
use crate::process::cmd::CommandRunner;
use crate::process::signals::{signal_group, Signal};

/// How long a graceful `mysqladmin shutdown` gets before escalating to signals.
pub(super) const RESET_EXIT_TIMEOUT: Duration = Duration::from_secs(60);
const RESET_TERM_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) enum ReadyOutcome {
    Ready,
    ChildExited,
    TimedOut,
}

/// Polls `condition` (the real, authenticated readiness check) up to `timeout`, but also
/// `try_wait()`s `child` on every iteration: a server that crashes on startup (a locked or
/// corrupt datadir) is then caught within one `interval`, not after the full `timeout`.
pub(super) fn wait_ready(
    child: &mut Child,
    timeout: Duration,
    interval: Duration,
    mut condition: impl FnMut() -> bool,
) -> ReadyOutcome {
    let deadline = Instant::now() + timeout;
    loop {
        if condition() {
            return ReadyOutcome::Ready;
        }
        match child.try_wait() {
            Ok(Some(_)) => return ReadyOutcome::ChildExited,
            Ok(None) => {}
            Err(_) => return ReadyOutcome::ChildExited,
        }
        if Instant::now() >= deadline {
            return ReadyOutcome::TimedOut;
        }
        std::thread::sleep(interval);
    }
}

pub(super) fn wait_for_exit(child: &mut Child, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => {
                if Instant::now() >= deadline {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(_) => return false,
        }
    }
}

/// Escalates against a still-running one-shot `mysqld`: SIGTERM to its process group, then
/// SIGKILL if it ignores that too. Best-effort — the caller has already decided this is a
/// failure or a teardown, not a request that can itself fail further. Both steps are logged:
/// escalating this far means something didn't go as planned and is worth a look.
pub(super) fn force_stop(child: &mut Child) {
    let pid = child.id();
    log::warn!("mysql::reset: one-shot mysqld (pid {pid}) not responding in time; sending SIGTERM");
    let _ = signal_group(pid, Signal::SIGTERM);
    if !wait_for_exit(child, RESET_TERM_TIMEOUT) {
        log::warn!(
            "mysql::reset: one-shot mysqld (pid {pid}) still alive after SIGTERM; sending SIGKILL"
        );
        let _ = signal_group(pid, Signal::SIGKILL);
        let _ = child.wait();
    }
}

/// Asks the one-shot to shut down, bounded by `timeout`.
///
/// `mysqladmin shutdown` returns only once the server has *finished* shutting down, so a large
/// InnoDB flush, a slow disk or a wedged one-shot can block it for a very long time. This call
/// runs with both `AppState::sites_ops` and the supervisor's `ops` lock held, so an unbounded
/// one wedges the whole application: every start/stop/restart waits on `ops`, every site, DNS,
/// SSL and doctor command waits on `sites_ops`, and the only way out is killing StackPort —
/// which leaves a live `mysqld` on the datadir.
///
/// Best-effort by design: whatever happens here, the caller's `wait_for_exit` / `force_stop`
/// pair is what actually gets rid of the server, so a failure is logged, not returned.
pub(super) fn shutdown_one_shot(
    runner: &dyn CommandRunner,
    mysqladmin: &Path,
    defaults_file: &Path,
    timeout: Duration,
) {
    let args = [
        format!("--defaults-file={}", defaults_file.display()),
        NO_LOGIN_PATHS.to_string(),
        "shutdown".to_string(),
    ];
    match runner.run(&mysqladmin.display().to_string(), &args, None, timeout) {
        Ok(out) if !out.success() => log::warn!(
            "mysql::reset: mysqladmin shutdown exited with {:?}: {}",
            out.code,
            out.stderr.trim()
        ),
        Ok(_) => {}
        Err(e) => log::warn!("mysql::reset: mysqladmin shutdown could not be run: {e}"),
    }
}

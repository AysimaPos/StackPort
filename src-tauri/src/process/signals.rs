use nix::errno::Errno;
use nix::sys::signal::{kill, killpg};
use nix::unistd::Pid;

use crate::core::errors::{AppError, AppResult};
use crate::core::text::msg;
use crate::process::pidfile::is_alive;

pub use nix::sys::signal::Signal;

/// Signals the whole process group whose leader is `pid` (we spawn every daemon as a group leader).
pub fn signal_group(pid: u32, sig: Signal) -> AppResult<()> {
    killpg(Pid::from_raw(pid as i32), sig).map_err(|e| {
        AppError::internal(msg!(
            "Sinyal gönderilemedi ({sig:?} → grup {pid}): {e}",
            "The signal could not be sent ({sig:?} → group {pid}): {e}"
        ))
    })
}

/// [`signal_group`], falling back to the process itself when **no group has that id but the
/// process does** (review Minor 11).
///
/// Every daemon StackPort spawns leads its own group (`process_group(0)` in
/// [`crate::process::child::spawn_daemon`]), so the group form is the right one: it reaches the
/// workers too. An **adopted** process need not be a leader, though — a mysqld started by hand
/// from a shell script is just another member of that script's group — and `killpg` then answers
/// ESRCH at every step of a stop escalation while the process sits there, ending in
/// "Süreç durdurulamadı" over something a plain `kill` would have stopped at once.
///
/// ESRCH from `killpg` with the process still alive is the only case that falls back: any other
/// error (EPERM, EINVAL) is reported as it was, and an ESRCH for a pid that is genuinely gone
/// stays an error too, because that is what it is.
pub fn signal_group_or_pid(pid: u32, sig: Signal) -> AppResult<()> {
    match killpg(Pid::from_raw(pid as i32), sig) {
        Ok(()) => Ok(()),
        Err(Errno::ESRCH) if is_alive(pid) => {
            log::debug!("{pid} leads no process group; signalling {sig:?} to the process itself");
            signal_pid(pid, sig)
        }
        Err(e) => Err(AppError::internal(msg!(
            "Sinyal gönderilemedi ({sig:?} → grup {pid}): {e}",
            "The signal could not be sent ({sig:?} → group {pid}): {e}"
        ))),
    }
}

pub fn signal_pid(pid: u32, sig: Signal) -> AppResult<()> {
    kill(Pid::from_raw(pid as i32), sig).map_err(|e| {
        AppError::internal(msg!(
            "Sinyal gönderilemedi ({sig:?} → {pid}): {e}",
            "The signal could not be sent ({sig:?} → {pid}): {e}"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Review Minor 11: every daemon StackPort spawns leads its own process group, but an **adopted**
    /// one need not — a mysqld started by hand from a shell script is just another member of that
    /// script's group, and `killpg(pid)` then answers ESRCH for every step of the escalation while
    /// the process sits there. The fallback is what turns that into a stop.
    ///
    /// The fixture is a child of this test process that is deliberately *not* a group leader, which
    /// is exactly the shape that case has.
    #[test]
    fn a_group_signal_falls_back_to_the_process_when_it_leads_no_group() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let pid = child.id();

        // No group has this id (its leader would have to be the child itself), so the group call
        // cannot reach it...
        assert!(
            signal_group(pid, Signal::SIGTERM).is_err(),
            "the fixture must not be a group leader, or this proves nothing"
        );
        // ...and this one still does.
        signal_group_or_pid(pid, Signal::SIGTERM).expect("the fallback reaches the process");

        let status = child.wait().unwrap();
        assert!(!status.success(), "{status:?}");
        assert!(
            signal_group_or_pid(pid, Signal::SIGTERM).is_err(),
            "a pid that is really gone is still an error, not a silent success"
        );
    }
}

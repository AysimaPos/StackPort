//! Everything the stop path does to a live process, behind one trait.
//!
//! The seam exists so a test can watch a whole signal escalation — graceful, SIGTERM, SIGKILL,
//! with the waits in between — without spawning a process that ignores signals, and without ever
//! signalling a pid it did not spawn itself. Production behaviour is unchanged: [`RealSignals`]
//! is exactly the two calls the stop path used to make inline.
use std::sync::Arc;

use crate::core::errors::AppResult;
use crate::process::pidfile::is_alive;
use crate::process::signals::{signal_group_or_pid, Signal};

/// `pid` is the process group leader's, as everywhere else in the crate
/// ([`crate::services::runtime::ServiceStatus::pid`]), and the result is the crate's own
/// `AppResult` rather than `std::io::Result` — the production implementation forwards to
/// [`signal_group_or_pid`], whose failures are already `AppError`s with a message for the user.
pub trait Signals: Send + Sync {
    fn send(&self, pid: u32, signal: Signal) -> AppResult<()>;
    fn alive(&self, pid: u32) -> bool;
}

/// The production implementation: the whole process group (every daemon is spawned as its own
/// group leader, so this reaches the workers too — with a fallback to the process itself for an
/// adopted one that leads no group), and `kill(pid, 0)` for liveness.
pub struct RealSignals;

impl Signals for RealSignals {
    fn send(&self, pid: u32, signal: Signal) -> AppResult<()> {
        signal_group_or_pid(pid, signal)
    }
    fn alive(&self, pid: u32) -> bool {
        is_alive(pid)
    }
}

/// What every constructor but the test one installs.
pub fn real() -> Arc<dyn Signals> {
    Arc::new(RealSignals)
}

/// A seam that records instead of signalling, for the stop tests.
///
/// `survives_until` is how many signals the process survives: with `2`, it is still alive after
/// the graceful signal and after SIGTERM, and gone once SIGKILL has been sent — which is the
/// shape of a daemon that ignores everything but SIGKILL.
#[cfg(test)]
pub(super) struct RecordingSignals {
    survives_until: usize,
    /// How long the **first** liveness probe takes. Zero by default; a test that has to prove
    /// something finished *before* a function returned makes it long enough that a detached task
    /// could not have got past it (the boot reset sweep, review I2).
    probe_delay: std::time::Duration,
    probed: std::sync::atomic::AtomicBool,
    sent: std::sync::Mutex<Vec<(u32, Signal, std::time::Instant)>>,
}

#[cfg(test)]
impl RecordingSignals {
    pub(super) fn surviving(survives_until: usize) -> Arc<Self> {
        Self::surviving_slowly(survives_until, std::time::Duration::ZERO)
    }

    /// The same, with a deliberately slow first liveness probe.
    pub(super) fn surviving_slowly(
        survives_until: usize,
        probe_delay: std::time::Duration,
    ) -> Arc<Self> {
        Arc::new(Self {
            survives_until,
            probe_delay,
            probed: std::sync::atomic::AtomicBool::new(false),
            sent: std::sync::Mutex::new(Vec::new()),
        })
    }

    /// Every signal sent so far, in order, with the pid it went to.
    pub(super) fn sent(&self) -> Vec<(u32, Signal)> {
        self.sent
            .lock()
            .map(|sent| sent.iter().map(|(pid, sig, _)| (*pid, *sig)).collect())
            .unwrap_or_default()
    }

    /// Just the signals sent to `pid`, in order.
    pub(super) fn signals_for(&self, pid: u32) -> Vec<Signal> {
        self.sent
            .lock()
            .map(|sent| {
                sent.iter()
                    .filter(|(p, _, _)| *p == pid)
                    .map(|(_, sig, _)| *sig)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// How long after the first signal the `index`-th one was sent.
    pub(super) fn gap_from_first(&self, index: usize) -> std::time::Duration {
        self.sent
            .lock()
            .ok()
            .and_then(|sent| Some(sent.get(index)?.2.duration_since(sent.first()?.2)))
            .unwrap_or_default()
    }
}

#[cfg(test)]
impl Signals for RecordingSignals {
    fn send(&self, pid: u32, signal: Signal) -> AppResult<()> {
        if let Ok(mut sent) = self.sent.lock() {
            sent.push((pid, signal, std::time::Instant::now()));
        }
        Ok(())
    }
    fn alive(&self, pid: u32) -> bool {
        if !self.probed.swap(true, std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(self.probe_delay);
        }
        self.sent
            .lock()
            .map(|sent| sent.iter().filter(|(p, _, _)| *p == pid).count() < self.survives_until)
            .unwrap_or(false)
    }
}

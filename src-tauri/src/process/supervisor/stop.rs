use std::sync::Arc;
use std::time::Duration;

use super::Supervisor;
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::text::msg;
use crate::process::pidfile;
use crate::process::signals::Signal;
use crate::services::runtime::{
    stop_budget, Runtime, ServiceState, ServiceStatus, StopPolicy, SIGKILL_WAIT,
};

/// The signals a stop policy describes, each with the wait that follows it: the graceful signal,
/// then SIGTERM, then SIGKILL and [`SIGKILL_WAIT`]. One table, walked by both the async escalation
/// and the blocking one, so the two can never drift apart.
fn stop_plan(policy: &StopPolicy) -> [(Signal, Duration); 3] {
    [
        (policy.graceful, policy.graceful_timeout),
        (Signal::SIGTERM, policy.term_timeout),
        (Signal::SIGKILL, SIGKILL_WAIT),
    ]
}

impl Supervisor {
    pub async fn stop(self: &Arc<Self>, id: &str) -> AppResult<ServiceStatus> {
        let _guard = self.ops.lock().await;
        self.stop_locked(id).await
    }

    pub(super) async fn stop_locked(self: &Arc<Self>, id: &str) -> AppResult<ServiceStatus> {
        let runtime = self.runtime(id)?;
        let pid = match self.status(id) {
            Some(s) if matches!(s.state, ServiceState::Running | ServiceState::Starting) => s.pid,
            Some(s) if s.state == ServiceState::Failed => {
                // The process behind a Failed slot is already confirmed dead by whoever set
                // that state (the monitor and start_locked both only reach Failed after
                // reaping it) — nothing to signal. But a restart may be scheduled and
                // sleeping out its backoff; the generation bump inside `settle_stopped` is
                // what its re-check (after the sleep, under `ops`, which this call already
                // holds) sees as a cancellation.
                self.mutate(id, |slot| slot.manual_stop = true);
                let _ = pidfile::remove(&self.ctx.paths.service_pid_file(id));
                return self.settle_stopped(id).ok_or_else(|| {
                    AppError::internal(msg!("Servis kaydı kayboldu", "The service record was lost"))
                });
            }
            _ => {
                return Err(AppError::new(
                    ErrorKind::NotRunning,
                    msg!("{} çalışmıyor", "{} is not running", runtime.display_name()),
                ))
            }
        };
        let Some(pid) = pid else {
            return self.settle_stopped(id).ok_or_else(|| {
                AppError::internal(msg!("Servis kaydı kayboldu", "The service record was lost"))
            });
        };
        self.update(id, |slot| {
            slot.manual_stop = true;
            slot.status.state = ServiceState::Stopping;
            slot.status.message = None;
        });
        if !self.escalate_stop(id, pid, &runtime.stop_policy()).await {
            // Even SIGKILL did not land (or the process refuses to die for some other
            // reason). Keep the pid file — it is still really running — and leave
            // `manual_stop` set so a later, genuine exit (the user kills it by hand, or it
            // finally yields) is reconciled to Stopped by the monitor.
            self.update(id, |slot| {
                slot.status.state = ServiceState::Running;
                slot.status.message = Some(msg!(
                    "Süreç durdurulamadı: sinyallere yanıt vermiyor",
                    "The process could not be stopped: it does not react to signals"
                ));
            });
            return Err(AppError::new(
                ErrorKind::Timeout,
                msg!(
                    "{} durdurulamadı: süreç sinyallere yanıt vermiyor",
                    "{} could not be stopped: the process does not react to signals",
                    runtime.display_name()
                ),
            )
            .hint(msg!(
                "Activity Monitor ile süreci sonlandırıp tekrar dene",
                "End the process with Activity Monitor and try again"
            )));
        }
        let _ = pidfile::remove(&self.ctx.paths.service_pid_file(id));
        self.settle_stopped(id).ok_or_else(|| {
            AppError::internal(msg!("Servis kaydı kayboldu", "The service record was lost"))
        })
    }

    /// Walks `policy`'s escalation against `pid` — each signal, then its own wait — and stops the
    /// moment the process is observed gone. `true` when it is.
    ///
    /// Nothing is sent after an observed exit, the closing SIGKILL included: a freed pid can be
    /// handed to an unrelated process immediately, and a signal fired into it on the strength of a
    /// check made seconds ago would land on a stranger. Every signal goes through the
    /// [`crate::process::supervisor::Signals`] seam, which is what lets a test watch a whole
    /// escalation without spawning something that traps signals.
    pub(super) async fn escalate_stop(&self, id: &str, pid: u32, policy: &StopPolicy) -> bool {
        for (sig, wait) in stop_plan(policy) {
            if !self.signals.alive(pid) {
                return true;
            }
            // `alive` just confirmed the process exists, so a failure here (bar an immediate
            // exit racing us) is a genuine anomaly worth knowing about — unlike an ESRCH from
            // signalling something already gone, which would not be.
            if let Err(e) = self.signals.send(pid, sig) {
                log::warn!("{id}: failed to send {sig:?} to process group {pid}: {e}");
            }
            let deadline = tokio::time::Instant::now() + wait;
            while self.signals.alive(pid) && tokio::time::Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        !self.signals.alive(pid)
    }

    /// [`Self::escalate_stop`] for a caller that cannot await: the same plan, the same "stop at the
    /// first observed exit" rule, with the thread parked between polls instead of the task.
    ///
    /// The one caller is the boot's orphaned-reset sweep (`adopt.rs`), which must have **finished**
    /// before `adopt_orphans` returns — the boot starts the supervised mysqld a moment later, and
    /// a reset server still flushing InnoDB means that start dies on the data directory's lock.
    /// Blocking the caller is the point, so the doc of `adopt_orphans` says how long it can take.
    pub(super) fn escalate_stop_blocking(&self, id: &str, pid: u32, policy: &StopPolicy) -> bool {
        for (sig, wait) in stop_plan(policy) {
            if !self.signals.alive(pid) {
                return true;
            }
            if let Err(e) = self.signals.send(pid, sig) {
                log::warn!("{id}: failed to send {sig:?} to process group {pid}: {e}");
            }
            let deadline = std::time::Instant::now() + wait;
            while self.signals.alive(pid) && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        !self.signals.alive(pid)
    }

    /// How long a whole [`Self::stop_all`] may take: [`stop_budget`] summed over **every
    /// registered service**, plus the longest health timeout among them.
    ///
    /// Derived from the registry rather than from the running set (Plan 07). The quit path asks
    /// for this once, before it stops anything — and a service that is mid-`Starting` at that
    /// moment is not "running" yet, while its start holds the very `ops` lock `stop_all` is about
    /// to wait on. The old sum gave that service nothing, so quitting cut it off mid-start; the
    /// health timeout added here is the longest a start can still take before it gives the lock
    /// back. It takes `slots` and never `ops`, because a stop may be running while it is asked.
    pub fn shutdown_budget(&self) -> Duration {
        let runtimes: Vec<Arc<dyn Runtime>> = match self.slots.lock() {
            Ok(slots) => slots.values().map(|slot| slot.runtime.clone()).collect(),
            Err(_) => {
                log::error!("supervisor slot lock poisoned in shutdown_budget");
                return Duration::ZERO;
            }
        };
        let stops: Duration = runtimes
            .iter()
            .map(|runtime| stop_budget(&runtime.stop_policy()))
            .sum();
        let health = runtimes
            .iter()
            .map(|runtime| runtime.health_timeout())
            .max()
            .unwrap_or_default();
        stops + health
    }

    /// Stops every running service, dependents before the services they depend on. Each stop
    /// gets its own budget, [`stop_budget`] of its runtime's stop policy, which leaves room for
    /// the policy's whole signal escalation. A slow shutdown (mysqld's may take its full 60 s
    /// SIGTERM wait) is therefore never cut short and never eats into the time of the services
    /// stopped after it. A stop that overruns even its own budget is forced with SIGKILL.
    pub async fn stop_all(self: &Arc<Self>) {
        let _guard = self.ops.lock().await;
        let mut order = self.order.lock().map(|o| o.clone()).unwrap_or_default();
        order.reverse();
        for id in order {
            // A `Failed` slot is deliberately left alone: `is_running` is Starting/Running/
            // Stopping, so this `continue` skips it, and the auto-restart the policy may already
            // have scheduled for it survives. That restart is cancelled by the slot's generation
            // moving, which is exactly what settling it here would do — and "Tümünü durdur" must
            // not quietly disable a recovery the user never asked to cancel. The quit path does
            // not rely on this being the broader predicate: it stops everything through
            // `stop_locked` per slot.
            if !self.is_running(&id) {
                continue;
            }
            let Ok(runtime) = self.runtime(&id) else {
                continue;
            };
            let budget = stop_budget(&runtime.stop_policy());
            match tokio::time::timeout(budget, self.stop_locked(&id)).await {
                Ok(Ok(_)) => {}
                Ok(Err(e)) => log::warn!("{id}: not stopped during stop_all: {e}"),
                Err(_) => {
                    log::warn!("{id}: stop overran its {budget:?} budget; forcing");
                    self.force_stop_and_reconcile(&id).await;
                }
            }
        }
    }

    /// Last resort when a stop inside `stop_all` overruns its budget before `stop_locked`
    /// finished its own signal plan (which ends in SIGKILL well inside that budget, so only a
    /// stop stuck somewhere unexpected gets here): a bare SIGKILL to the group, then settle the
    /// slot either way. A service must never be abandoned mid-transition just because its
    /// budget ran out.
    async fn force_stop_and_reconcile(&self, id: &str) {
        let Some(pid) = self.status(id).and_then(|s| s.pid) else {
            // No pid on record (already transitioned, or never had one) — just make sure the
            // slot is not left stuck mid-transition.
            self.settle_stopped(id);
            return;
        };
        // Probed first (review Minor 4): this was the one signal left that could land after the
        // process was already gone — a stop overruns its budget most often *because* the process
        // was on its way out — and a freed pid can belong to a stranger by the time it arrives.
        if !self.signals.alive(pid) {
            let _ = pidfile::remove(&self.ctx.paths.service_pid_file(id));
            self.settle_stopped(id);
            return;
        }
        let _ = self.signals.send(pid, Signal::SIGKILL);
        tokio::time::sleep(Duration::from_millis(300)).await;
        if !self.signals.alive(pid) {
            let _ = pidfile::remove(&self.ctx.paths.service_pid_file(id));
            self.settle_stopped(id);
            return;
        }
        log::warn!("{id}: still alive after a forced SIGKILL during shutdown");
        self.update(id, |slot| {
            slot.status.message = Some(msg!(
                "Kapanışta zorla durdurulamadı",
                "It could not be stopped by force while quitting"
            ));
        });
    }
}

#[cfg(test)]
#[path = "stop_tests.rs"]
mod tests;

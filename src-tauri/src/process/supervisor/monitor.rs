use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{FailureLogs, Supervisor};
use crate::core::errors::{AppError, ErrorKind};
use crate::core::text::msg;
use crate::process::child::Managed;
use crate::process::pidfile;
use crate::process::signals::{signal_group, Signal};
use crate::services::runtime::ServiceState;

impl Supervisor {
    /// Watches a running daemon; classifies its exit and applies the restart policy. A crash's
    /// details come from `failure_logs`, marked when the daemon was spawned or adopted.
    pub(super) fn spawn_monitor(
        self: &Arc<Self>,
        id: String,
        mut managed: Managed,
        generation: u64,
        failure_logs: FailureLogs,
    ) {
        let sup = self.clone();
        tauri::async_runtime::spawn(async move {
            let pid = managed.pid;
            let code = managed.wait_exit().await;
            let (current_gen, manual) = sup
                .slots
                .lock()
                .ok()
                .and_then(|s| s.get(&id).map(|slot| (slot.generation, slot.manual_stop)))
                .unwrap_or((0, true));
            if current_gen != generation {
                return; // a newer start owns this slot
            }
            let _ = pidfile::remove(&sup.ctx.paths.service_pid_file(&id));
            if manual {
                // Reconcile: when `stop_locked` settled the slot itself it also retired this
                // generation, so the check above has already returned — this branch is the
                // case where it gave up after the process survived its full signal
                // escalation, and this is the one place that later notices the process
                // actually died. Settling here retires the generation too, so nothing else
                // acts on this slot in the name of a process that is gone.
                //
                // Generation-checked a second time, under the same lock as the mutation: the
                // read above is minutes old by now (this task woke from `wait_exit`), and a
                // start that slipped in between the two would otherwise have its fresh
                // `Running` overwritten with this dead process's `Stopped`.
                sup.settle_stopped_if_generation(&id, generation);
                return;
            }
            // Best-effort: reap any leftover worker the crashed master left behind in its
            // process group (e.g. nginx workers would otherwise keep holding the port).
            let _ = signal_group(pid, Signal::SIGKILL);
            let err = AppError::new(
                ErrorKind::ProcessFailed,
                msg!(
                    "Servis beklenmedik şekilde durdu (çıkış kodu {})",
                    "The service stopped unexpectedly (exit code {})",
                    code.map(|c| c.to_string()).unwrap_or_else(|| "?".into())
                ),
            )
            .details(failure_logs.details());
            sup.set_state(
                &id,
                ServiceState::Failed,
                Some(err.message.clone()),
                Some(err),
            );
            let policy = sup.ctx.config.get().restart_policy;
            if !policy.enabled {
                return;
            }
            let attempt = {
                let Ok(mut slots) = sup.slots.lock() else {
                    log::error!(
                        "supervisor slot lock poisoned while scheduling a restart for {id}"
                    );
                    return;
                };
                let Some(slot) = slots.get_mut(&id) else {
                    return;
                };
                let window = Duration::from_secs(policy.window_seconds as u64);
                let now = Instant::now();
                while slot
                    .restart_times
                    .front()
                    .map(|t| now.duration_since(*t) > window)
                    .unwrap_or(false)
                {
                    slot.restart_times.pop_front();
                }
                if slot.restart_times.len() as u32 >= policy.max_restarts {
                    None
                } else {
                    slot.restart_times.push_back(now);
                    Some(slot.restart_times.len() as u32)
                }
            };
            let Some(attempt) = attempt else {
                log::warn!("{id}: restart limit reached, staying failed");
                return;
            };
            let backoff = Duration::from_secs(1 << (attempt - 1).min(3));
            tokio::time::sleep(backoff).await;
            // The world may have moved on while we slept: a manual stop (or start, or another
            // crash) during the backoff must cancel this scheduled restart. Re-check under
            // `ops` — serialized against `stop`/`start`/`restart` — before acting on it.
            let _guard = sup.ops.lock().await;
            let still_wanted = match sup.slots.lock() {
                Ok(slots) => slots
                    .get(&id)
                    .map(|slot| {
                        slot.generation == generation
                            && !slot.manual_stop
                            && slot.status.state == ServiceState::Failed
                    })
                    .unwrap_or(false),
                Err(_) => {
                    log::error!(
                        "supervisor slot lock poisoned while confirming a scheduled restart for {id}"
                    );
                    false
                }
            };
            if !still_wanted {
                log::debug!(
                    "{id}: scheduled restart no longer applies (stopped, restarted, or state changed)"
                );
                return;
            }
            let note = msg!(
                "Yeniden başlatıldı ({attempt}/{})",
                "Restarted ({attempt}/{})",
                policy.max_restarts
            );
            if let Err(e) = sup.start_locked(&id, Some(note)).await {
                log::warn!("{id}: automatic restart failed: {e}");
            }
        });
    }
}

#[cfg(test)]
#[path = "monitor_tests.rs"]
mod tests;

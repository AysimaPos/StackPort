//! The start path — `start`, `start_locked`, `start_all` — and the two verbs built on it,
//! `restart` (a stop and a start under one `ops` lock) and `reload` (the same lock, a validator
//! and a signal).
//!
//! Split out of `supervisor/mod.rs` (Plan 07): the file was past the size rule, and this is the
//! seam the roadmap names. Nothing here changed in the move — `mod.rs` keeps the struct and the
//! service list, `slots.rs` the slot table, `guards.rs` the two locks taken against the
//! supervisor, and `stop.rs` the way down.
use std::sync::Arc;

use super::{now, FailureLogs, Supervisor};
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::text::{msg, Text};
use crate::process::child::{spawn_daemon, SpawnSpec};
use crate::process::health::{wait_healthy_reaping, HealthCheck, HealthOutcome};
use crate::process::pidfile;
use crate::process::signals::{signal_group, signal_pid, Signal};
use crate::services::runtime::{ServiceState, ServiceStatus};

impl Supervisor {
    pub async fn start(self: &Arc<Self>, id: &str) -> AppResult<ServiceStatus> {
        let _guard = self.ops.lock().await;
        self.start_locked(id, None).await
    }

    pub(super) async fn start_locked(
        self: &Arc<Self>,
        id: &str,
        restart_note: Option<Text>,
    ) -> AppResult<ServiceStatus> {
        let runtime = self.runtime(id)?;
        if self.is_running(id) {
            return Err(AppError::new(
                ErrorKind::AlreadyRunning,
                msg!(
                    "{} zaten çalışıyor",
                    "{} is already running",
                    runtime.display_name()
                ),
            ));
        }
        self.set_state(id, ServiceState::Starting, restart_note.clone(), None);
        let ctx = self.ctx.clone();
        let rt = runtime.clone();
        if let Err(e) = tokio::task::spawn_blocking(move || rt.preflight(&ctx))
            .await
            .map_err(|e| AppError::internal(e.to_string()))?
        {
            self.set_state(
                id,
                ServiceState::Failed,
                Some(e.message.clone()),
                Some(e.clone()),
            );
            return Err(e);
        }
        let spec: SpawnSpec = runtime.spawn_spec(&self.ctx)?;
        // Marked right before the spawn: whatever these logs gain from here on is this attempt's.
        let failure_logs =
            FailureLogs::mark(spec.log_path.clone(), runtime.diagnostics_log(&self.ctx));
        let mut managed = match spawn_daemon(&spec).await {
            Ok(m) => m,
            Err(e) => {
                self.set_state(
                    id,
                    ServiceState::Failed,
                    Some(e.message.clone()),
                    Some(e.clone()),
                );
                return Err(e);
            }
        };
        let pid = managed.pid;
        let pid_file = self.ctx.paths.service_pid_file(id);
        let mut pid_file_warning: Option<Text> = None;
        if let Err(e) = pidfile::write_pid(&pid_file, pid) {
            log::warn!("pid file for {id} not written: {e}");
            pid_file_warning = Some(msg!(
                "pid dosyası yazılamadı: {e}",
                "The pid file could not be written: {e}"
            ));
        }
        // Bookkeeping only: the "starting" transition was already announced above, and the
        // next announcement (running/failed) will already reflect this pid, generation and
        // restart count, so this step must not raise a second event of its own.
        let generation = self
            .mutate(id, |slot| {
                slot.generation += 1;
                slot.manual_stop = false;
                slot.status.pid = Some(pid);
                if restart_note.is_some() {
                    slot.status.restarts += 1;
                }
            })
            .unwrap_or(0);

        // Health: PidAlive(0) is a placeholder meaning "the spawned pid".
        let check = match runtime.health(&self.ctx) {
            HealthCheck::PidAlive(_) => HealthCheck::PidAlive(pid),
            other => other,
        };
        let (outcome, exit_code) =
            wait_healthy_reaping(&check, runtime.health_timeout(), &mut managed).await;
        let status = match outcome {
            HealthOutcome::Healthy => self
                .update(id, |slot| {
                    slot.status.state = ServiceState::Running;
                    slot.status.started_at = Some(now());
                    slot.status.message = restart_note.clone().or_else(|| pid_file_warning.clone());
                    slot.status.error = None;
                })
                .ok_or_else(|| {
                    AppError::internal(msg!("Servis kaydı kayboldu", "The service record was lost"))
                })?,
            HealthOutcome::Exited => {
                // Best-effort: a leftover worker forked before the master exited (e.g. nginx)
                // must not keep holding a port/socket the next start attempt will need. Not
                // through the signal seam — this is a reap of a process that has already been
                // reaped, not a step of the stop escalation.
                let _ = signal_group(pid, Signal::SIGKILL);
                let _ = pidfile::remove(&pid_file);
                let err = AppError::new(
                    ErrorKind::ProcessFailed,
                    msg!(
                        "{} başlatılamadı (çıkış kodu {})",
                        "{} could not start (exit code {})",
                        runtime.display_name(),
                        exit_code
                            .map(|c| c.to_string())
                            .unwrap_or_else(|| "?".into())
                    ),
                )
                .details(failure_logs.details())
                .hint(msg!(
                    "Ayrıntılar servisin log dosyasında",
                    "The log file of the service has the details"
                ));
                self.set_state(
                    id,
                    ServiceState::Failed,
                    Some(err.message.clone()),
                    Some(err.clone()),
                );
                return Err(err);
            }
            HealthOutcome::Timeout => {
                // The service's own escalation, not a flat half second for everybody: mysqld's
                // policy allows 60 s for a clean shutdown, and SIGKILLing it 500 ms in is exactly
                // what leaves an InnoDB data directory to recover at the next start. It also
                // stops at the first observed exit, so nothing fires into a freed pid.
                if !self.escalate_stop(id, pid, &runtime.stop_policy()).await {
                    log::warn!("{id}: still alive after its health timeout escalation");
                }
                let _ = managed.wait_exit().await;
                let _ = pidfile::remove(&pid_file);
                let err = AppError::new(
                    ErrorKind::Timeout,
                    msg!(
                        "{} sağlık kontrolüne yanıt vermedi",
                        "{} did not answer the health check",
                        runtime.display_name()
                    ),
                )
                .details(failure_logs.details());
                self.set_state(
                    id,
                    ServiceState::Failed,
                    Some(err.message.clone()),
                    Some(err.clone()),
                );
                return Err(err);
            }
        };
        self.spawn_monitor(id.to_string(), managed, generation, failure_logs);
        Ok(status)
    }

    pub async fn restart(self: &Arc<Self>, id: &str) -> AppResult<ServiceStatus> {
        let _guard = self.ops.lock().await;
        if self.is_running(id) {
            self.stop_locked(id).await?;
        }
        self.start_locked(id, None).await
    }

    /// Restarts `id` when its process still runs an older version than the next start would — the
    /// last step of an update. `Ok(None)` when there is nothing to replace: the service is stopped
    /// (and stays so), or it already runs the newest version. Decided under the `ops` lock, so a
    /// stop that gets in first is respected. The new version checks the configuration first: one
    /// that refuses it leaves the old process running.
    pub async fn restart_outdated(self: &Arc<Self>, id: &str) -> AppResult<Option<ServiceStatus>> {
        let _guard = self.ops.lock().await;
        if self.status(id).and_then(|s| s.pending_version).is_none() {
            return Ok(None);
        }
        self.validate_config(id).await?;
        self.stop_locked(id).await?;
        self.start_locked(id, None).await.map(Some)
    }

    /// Runs the validator (`nginx -t`, `php-fpm -t`, …) of the version the next start would use.
    async fn validate_config(&self, id: &str) -> AppResult<()> {
        let (ctx, runtime) = (self.ctx.clone(), self.runtime(id)?);
        tokio::task::spawn_blocking(move || runtime.pre_reload(&ctx))
            .await
            .map_err(|e| AppError::internal(e.to_string()))?
    }

    pub async fn reload(self: &Arc<Self>, id: &str) -> AppResult<ServiceStatus> {
        let _guard = self.ops.lock().await;
        let runtime = self.runtime(id)?;
        let status = self.status(id).ok_or_else(|| {
            AppError::internal(msg!("Servis kaydı kayboldu", "The service record was lost"))
        })?;
        let (Some(pid), ServiceState::Running) = (status.pid, status.state) else {
            return Err(AppError::new(
                ErrorKind::NotRunning,
                msg!("{} çalışmıyor", "{} is not running", runtime.display_name()),
            ));
        };
        let sig = runtime.reload_signal().ok_or_else(|| {
            AppError::invalid(msg!(
                "{} yeniden yüklemeyi desteklemiyor",
                "{} does not support a reload",
                runtime.display_name()
            ))
        })?;
        if let Err(e) = self.validate_config(id).await {
            // A failed validator means the reload did not happen — not
            // that the process died — so the state is left exactly as it was and only the message
            // changes. Without this the card showed a running service and no hint of why its new
            // configuration never took effect.
            self.update(id, |slot| slot.status.message = Some(e.message.clone()));
            return Err(e);
        }
        signal_pid(pid, sig)?;
        self.update(id, |slot| {
            slot.status.message = Some(msg!("Yeniden yüklendi", "Reloaded"))
        })
        .ok_or_else(|| {
            AppError::internal(msg!("Servis kaydı kayboldu", "The service record was lost"))
        })
    }

    pub async fn start_all(
        self: &Arc<Self>,
        autostart_only: bool,
    ) -> Vec<(String, AppResult<ServiceStatus>)> {
        let _guard = self.ops.lock().await;
        self.refresh();
        let order = self.order.lock().map(|o| o.clone()).unwrap_or_default();
        let mut results = Vec::new();
        for id in order {
            let Some(status) = self.status(&id) else {
                continue;
            };
            if autostart_only && !status.autostart {
                continue;
            }
            if self.is_running(&id) {
                continue;
            }
            let r = self.start_locked(&id, None).await;
            results.push((id, r));
        }
        results
    }
}

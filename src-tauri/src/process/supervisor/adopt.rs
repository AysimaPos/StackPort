use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::{now, FailureLogs, Supervisor};
use crate::core::paths::php_series;
use crate::core::text::msg;
use crate::process::child::Managed;
use crate::process::pidfile::{self, real_path};
use crate::process::signals::Signal;
use crate::services::runtime::{ServiceState, StopPolicy};

/// How long an orphaned password-reset server gets to shut down cleanly before it is killed. It
/// has no clients — the app that started it is gone — so it does not need mysqld's full 60 s.
const RESET_STOP: StopPolicy = StopPolicy {
    graceful: Signal::SIGTERM,
    graceful_timeout: Duration::from_secs(10),
    term_timeout: Duration::from_secs(5),
};

/// The version `exe` runs from when it is service `id`'s own program out of *another* installed
/// version — `php/8.4.24/sbin/php-fpm` for a php-8.4 whose newest is `php/8.4.28/sbin/php-fpm`.
/// Same package, same file inside the version directory, same series; `None` for anything else.
/// All three paths are in [`real_path`] form.
fn other_version_of(services: &Path, id: &str, program: &Path, exe: &Path) -> Option<String> {
    fn split<'a>(services: &Path, path: &'a Path) -> Option<(&'a OsStr, &'a str, &'a Path)> {
        let mut parts = path.strip_prefix(services).ok()?.components();
        let package = parts.next()?.as_os_str();
        let version = parts.next()?.as_os_str().to_str()?;
        Some((package, version, parts.as_path()))
    }
    let (package, _, file) = split(services, program)?;
    let (exe_package, version, exe_file) = split(services, exe)?;
    let series = id.strip_prefix(package.to_str()?)?;
    let same_series = series.is_empty() || series.strip_prefix('-') == Some(&php_series(version));
    (package == exe_package && file == exe_file && same_series).then(|| version.to_string())
}

impl Supervisor {
    /// Boot: the pid files a previous instance left behind. A live pid running **this runtime's
    /// own program** is adopted and monitored; anything else is a stale file and is removed.
    ///
    /// "Its own program" includes the one of another installed version of the same series: the
    /// app may have died between installing 8.4.28 and restarting the 8.4.24 that was running,
    /// and that process still holds the socket — or the data directory — a new one would need.
    ///
    /// The comparison used to be "does this pid's executable live somewhere under `services/`",
    /// which is true of every daemon StackPort has ever installed — so a pid file for php-8.4 that
    /// happened to name a *running nginx* (a crash mid-write, a pid reused after a hard reset)
    /// adopted nginx as php-fpm, and the first "stop php-8.4" would have stopped the web server.
    /// `Runtime::spawn_spec` already knows the one program this service starts, so that is what
    /// the pid has to be running.
    ///
    /// A pid that is simply gone needs no branch here: `pidfile::alive_pid_in` deletes the file it
    /// could not make sense of before it answers.
    ///
    /// **This blocks** while it stops an orphaned password-reset server (see
    /// `Self::stop_orphan_reset`) — up to the whole escalation of this module's private
    /// `RESET_STOP` policy, ~17 s, and only when
    /// there really is one. That is the point: `boot_services` starts every autostart service a
    /// moment after this returns, and a supervised mysqld spawned over a reset server that is still
    /// flushing InnoDB dies on the data directory's lock (review I2). Nothing else here takes
    /// meaningful time.
    pub fn adopt_orphans(self: &Arc<Self>) {
        let ids: Vec<String> = self
            .slots
            .lock()
            .map(|s| s.keys().cloned().collect())
            .unwrap_or_default();
        for id in ids {
            let pid_file = self.ctx.paths.service_pid_file(&id);
            let Some(pid) = pidfile::alive_pid_in(&pid_file) else {
                continue;
            };
            let Ok(runtime) = self.runtime(&id) else {
                continue;
            };
            // Normalised on both sides: `exe_of` answers with the kernel's own path, so a root
            // reached through a symlinked ancestor (`/var/folders/…` → `/private/var/folders/…`)
            // would otherwise never match the configured one — and a `..` in either would
            // otherwise survive into the comparison.
            let program = match runtime.spawn_spec(&self.ctx) {
                Ok(spec) => real_path(&spec.program),
                Err(e) => {
                    log::warn!("{id}: no spawn spec to check pid {pid} against: {e}");
                    continue;
                }
            };
            let exe = pidfile::exe_of(pid).map(|exe| real_path(&exe));
            let other_version = exe.as_deref().and_then(|exe| {
                let services = real_path(&self.ctx.paths.services());
                other_version_of(&services, &id, &program, exe).filter(|_| exe != program)
            });
            if other_version.is_none() && exe.as_deref() != Some(program.as_path()) {
                log::warn!(
                    "{id}: pid {pid} runs {}, not {}; removing the stale pid file",
                    exe.map(|e| e.display().to_string())
                        .unwrap_or_else(|| "an unreadable executable".into()),
                    program.display()
                );
                let _ = pidfile::remove(&pid_file);
                continue;
            }
            // Marked on adoption: what the logs already hold is the previous session's history.
            let diagnostics = runtime.diagnostics_log(&self.ctx);
            let failure_logs = FailureLogs::mark(self.ctx.paths.service_out_log(&id), diagnostics);
            let generation_cell = std::cell::Cell::new(0u64);
            self.update(&id, |slot| {
                slot.generation += 1;
                slot.manual_stop = false;
                slot.status.state = ServiceState::Running;
                slot.status.pid = Some(pid);
                slot.status.started_at = Some(now());
                slot.status.message = Some(msg!(
                    "Önceki oturumdan devralındı",
                    "Taken over from the previous session"
                ));
                if let Some(running) = other_version {
                    // Some names carry the version ("Nginx 1.30.9"), some do not ("PHP-FPM 8.4").
                    if let Some(installed) = &slot.status.version {
                        slot.status.name = slot.status.name.replace(installed, &running);
                    }
                    slot.status.version = Some(running);
                }
                generation_cell.set(slot.generation);
            });
            let generation = generation_cell.get();
            self.spawn_monitor(id, Managed::adopted(pid), generation, failure_logs);
        }
        self.stop_orphan_reset();
    }

    /// The mysqld binary of the registered MySQL runtime, in comparison form.
    fn mysqld_program(&self) -> Option<PathBuf> {
        let runtime = self
            .slots
            .lock()
            .ok()?
            .values()
            .find(|slot| slot.runtime.kind() == "mysql")
            .map(|slot| slot.runtime.clone())?;
        Some(real_path(&runtime.spawn_spec(&self.ctx).ok()?.program))
    }

    /// The one-shot server MySQL's password reset starts is **stopped**, never adopted.
    ///
    /// It is not a supervised service — it has no slot — and it must never outlive the app that
    /// started it: `mysqld --init-file --skip-networking` is running with the grant tables about
    /// to be rewritten, and nothing else in StackPort knows it is there. `mysql::reset` writes its
    /// pid to `run/mysql-reset.pid` and removes the file when the reset ends, so a file still
    /// there at boot means the app died mid-reset.
    ///
    /// The executable is verified exactly as every other pid file's is, and a pid that cannot be
    /// verified is never signalled — after a reboot that number belongs to somebody else.
    ///
    /// The stop runs **to completion before this returns** (review I2). It used to be a detached
    /// task, which the boot's `start_all` — one `configure_all`, one nginx reload and the DNS start
    /// later — did not wait for.
    fn stop_orphan_reset(self: &Arc<Self>) {
        let pid_file = crate::mysql::reset::reset_pid_file(&self.ctx.paths);
        let Some(pid) = pidfile::alive_pid_in(&pid_file) else {
            return;
        };
        let Some(program) = self.mysqld_program() else {
            log::warn!(
                "a reset pid file ({pid}) with no MySQL runtime to check it against; \
                 removing the file and leaving the process alone"
            );
            let _ = pidfile::remove(&pid_file);
            return;
        };
        let exe = pidfile::exe_of(pid).map(|exe| real_path(&exe));
        if exe.as_deref() != Some(program.as_path()) {
            log::warn!(
                "reset pid {pid} runs {}, not {}; removing the stale pid file",
                exe.map(|e| e.display().to_string())
                    .unwrap_or_else(|| "an unreadable executable".into()),
                program.display()
            );
            let _ = pidfile::remove(&pid_file);
            return;
        }
        log::warn!("a password-reset mysqld survived the last session (pid {pid}); stopping it");
        if !self.escalate_stop_blocking("mysql-reset", pid, &RESET_STOP) {
            log::error!("the orphaned reset mysqld (pid {pid}) did not stop; its pid file stays");
            return;
        }
        let _ = pidfile::remove(&pid_file);
    }
}

#[cfg(test)]
#[path = "adopt_tests.rs"]
mod tests;

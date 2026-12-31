//! The two locks the rest of the app takes **against** the supervisor.
//!
//! Both hold the `ops` lock the lifecycle verbs serialise on, and both release it through a `Drop`
//! type — so an early `?`, an error inside the closure and a panic all put it back. Split out of
//! `supervisor/mod.rs` (Plan 07) with the file over the size rule; nothing changed in the move.
use super::{live, Supervisor};
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::text::msg;

/// Held for the whole of an uninstall: while it lives the `ops` lock is taken, so no start,
/// stop, restart or reload can run. It releases on `Drop` — including on an early `?` and on a
/// panic — and it is only ever handed out by [`Supervisor::uninstall_guard`].
#[derive(Debug)]
pub struct UninstallGuard {
    _ops: tokio::sync::OwnedMutexGuard<()>,
}

impl Supervisor {
    /// The `ops` lock, or a `Conflict` saying a service operation is already in flight.
    ///
    /// `try_lock_owned` rather than an await, for the two synchronous callers below: a one-shot
    /// that queued on this lock would end up waiting for the very start it exists to exclude,
    /// and `blocking_lock` panics when it is called from a runtime thread (CLAUDE.md §4.3).
    fn ops_now(&self) -> AppResult<tokio::sync::OwnedMutexGuard<()>> {
        self.ops.clone().try_lock_owned().map_err(|_| {
            AppError::new(
                ErrorKind::Conflict,
                msg!(
                    "Şu anda başka bir servis işlemi sürüyor",
                    "Another service operation is running right now"
                ),
            )
            .hint(msg!(
                "İşlem bitince tekrar dene",
                "Try again when it is finished"
            ))
        })
    }

    /// Refuses while a process runs this version of the package, and otherwise hands back a guard
    /// that keeps it that way for as long as it is held.
    ///
    /// The process decides, not the series: the version an update left behind can go while its
    /// successor serves. A live runtime that cannot say which version it runs counts as this one.
    ///
    /// `id` is the **package** id (`php`, `nginx`, `mysql`) and `series` the version's series, so
    /// the pair names the runtime the way `services::runtime::running_runtime_for` does. Task 2's
    /// `uninstall_package` holds this across `pkg.uninstall`: its own check-then-act guard could
    /// only prove the service was stopped *before* the deletion began, and an autostart or a
    /// tray click during the delete would then execute binaries that are disappearing.
    pub fn uninstall_guard(
        &self,
        id: &str,
        series: Option<&str>,
        version: &str,
    ) -> AppResult<UninstallGuard> {
        let ops = self.ops_now()?;
        // Normalised once, at the top: an empty series is "no series", and both rules below have
        // to agree about that. They did not, so `Some("")` matched neither `php` nor `php-8.4` and
        // handed out a guard while php-8.4 was running (review Minor 5).
        let series = series.filter(|s| !s.is_empty());
        let target = match series {
            Some(series) => format!("{id}-{series}"),
            None => id.to_string(),
        };
        // Any instance of it: the runtime the pair names and — when the version carries no series
        // to name it with — every runtime of the same package, because the uninstall deletes
        // binaries any of them may still be executing.
        let sibling = format!("{id}-");
        let running = match self.slots.lock() {
            Ok(slots) => slots
                .values()
                .find(|slot| {
                    live(slot.status.state)
                        && slot.status.version.as_deref().is_none_or(|v| v == version)
                        && (slot.status.id == target
                            || (series.is_none() && slot.status.id.starts_with(&sibling)))
                })
                .map(|slot| {
                    (
                        slot.status.id.clone(),
                        slot.status.pending_version.is_some(),
                    )
                }),
            Err(_) => {
                log::error!("supervisor slot lock poisoned in uninstall_guard({id})");
                return Err(AppError::internal(msg!(
                    "Servis durumu okunamadı",
                    "The state of the service could not be read"
                )));
            }
        };
        match running {
            // A newer version is installed and only a restart away: stopping is not needed.
            Some((rt, true)) => Err(AppError::new(
                ErrorKind::Conflict,
                msg!(
                    "{rt} hâlâ {version} sürümüyle çalışıyor",
                    "{rt} is still running version {version}"
                ),
            )
            .hint(msg!(
                "Servisler ekranından yeniden başlat; yeni sürüme geçince bunu kaldırabilirsin",
                "Restart it on the Services page; once it uses the new version you can remove \
                 this one"
            ))),
            Some((rt, false)) => Err(AppError::new(
                ErrorKind::Conflict,
                msg!("Önce {rt} servisini durdur", "Stop the {rt} service first"),
            )
            .hint(msg!(
                "Servisler ekranından durdurup tekrar dene",
                "Stop it on the Services page and try again"
            ))),
            None => Ok(UninstallGuard { _ops: ops }),
        }
    }

    /// Runs `f` with the `ops` lock held and `id` verified not to be running, so a one-shot
    /// server the app starts behind the supervisor's back (MySQL's password reset runs its own
    /// `mysqld --init-file`) cannot race the supervisor's own start of the same daemon — two
    /// servers on one data directory is how an InnoDB data dir is corrupted.
    ///
    /// The lock is released by the guard's `Drop`, so it survives an early `?` inside `f` and a
    /// panic in `f` alike. A live slot (`Starting`, `Running`, `Stopping`) is refused with
    /// `ErrorKind::Conflict`; `Stopped` and `Failed` both pass, because a service that died is
    /// exactly when the repair this guards is needed (controller ruling).
    pub fn run_while_stopped<T>(&self, id: &str, f: impl FnOnce() -> AppResult<T>) -> AppResult<T> {
        let _ops = self.ops_now()?;
        let runtime = self.runtime(id)?;
        // `Failed` counts as stopped (controller ruling): a mysqld that died is exactly when a
        // password reset is needed, and the process behind a `Failed` slot has already been
        // reaped by whoever set that state. Only a live one is a reason to refuse.
        if self.status(id).map(|s| s.state).is_some_and(live) {
            return Err(AppError::new(
                ErrorKind::Conflict,
                msg!(
                    "Önce {} servisini durdur",
                    "Stop the {} service first",
                    runtime.display_name()
                ),
            )
            .hint(msg!(
                "Servisler ekranından durdurup tekrar dene",
                "Stop it on the Services page and try again"
            )));
        }
        f()
    }
}

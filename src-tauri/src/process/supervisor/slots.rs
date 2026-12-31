//! The slot table: how one service's status changes, and how that change is announced.
//!
//! Split out of `supervisor/mod.rs` (Plan 07) along its own seam — every mutation of a `Slot` goes
//! through one of these, and each says exactly when it may emit a `service:status` event. Nothing
//! here changed in the move.
use std::sync::Arc;

use super::{settle_version, visible, Slot, Supervisor};
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::events::SERVICE_STATUS;
use crate::core::text::{msg, Text};
use crate::services::runtime::{Runtime, ServiceState, ServiceStatus};

impl Supervisor {
    pub(super) fn runtime(&self, id: &str) -> AppResult<Arc<dyn Runtime>> {
        self.slots
            .lock()
            .ok()
            .and_then(|s| s.get(id).map(|slot| slot.runtime.clone()))
            .ok_or_else(|| {
                AppError::new(
                    ErrorKind::NotInstalled,
                    msg!("Servis kurulu değil: {id}", "Service not installed: {id}"),
                )
            })
    }

    /// Applies `f` to the slot and emits the resulting status, unless the user-visible part
    /// of it (state/pid/message) comes out unchanged — in that case whoever last announced
    /// this transition already covered it (or `f` was itself a reconcile that found nothing
    /// new), and emitting again would just duplicate the `service:status` event. Never called
    /// with the lock held across an await.
    pub(super) fn update(&self, id: &str, f: impl FnOnce(&mut Slot)) -> Option<ServiceStatus> {
        let (status, changed) = {
            let mut slots = match self.slots.lock() {
                Ok(s) => s,
                Err(_) => {
                    log::error!("supervisor slot lock poisoned in update({id})");
                    return None;
                }
            };
            let slot = slots.get_mut(id)?;
            let before = visible(&slot.status);
            f(slot);
            settle_version(slot);
            (slot.status.clone(), before != visible(&slot.status))
        };
        self.announce(&status, changed);
        Some(status)
    }

    /// Emits `service:status` when the user-visible part of a status really moved.
    fn announce(&self, status: &ServiceStatus, changed: bool) {
        if changed {
            self.sink.emit(
                SERVICE_STATUS,
                serde_json::to_value(status).unwrap_or_default(),
            );
        }
    }

    /// Like [`Self::update`], but never emits a `service:status` event — for internal
    /// bookkeeping (pid, generation, manual_stop, restart counters) that piggybacks on a
    /// transition a surrounding `update`/`set_state` call already announced (or is about to),
    /// so a second event here would just be a duplicate of the same transition.
    pub(super) fn mutate(&self, id: &str, f: impl FnOnce(&mut Slot)) -> Option<u64> {
        let mut slots = match self.slots.lock() {
            Ok(s) => s,
            Err(_) => {
                log::error!("supervisor slot lock poisoned in mutate({id})");
                return None;
            }
        };
        let slot = slots.get_mut(id)?;
        f(slot);
        Some(slot.generation)
    }

    pub(super) fn set_state(
        &self,
        id: &str,
        state: ServiceState,
        message: Option<Text>,
        error: Option<AppError>,
    ) -> Option<ServiceStatus> {
        self.update(id, |slot| {
            slot.status.state = state;
            slot.status.message = message;
            slot.status.error = error;
            if matches!(state, ServiceState::Stopped | ServiceState::Failed) {
                slot.status.pid = None;
                slot.status.started_at = None;
            }
        })
    }

    /// Settles a slot into `Stopped` and retires its generation in the same breath.
    ///
    /// A monitor may only act on the slot while it still holds the current generation. Without
    /// the bump, the monitor of the process that just died stays "current" until the *next*
    /// `start_locked` increments it — and in that window it can delete the pid file the new
    /// process just wrote and announce a `stopped` that never happened.
    pub(super) fn settle_stopped(&self, id: &str) -> Option<ServiceStatus> {
        self.mutate(id, |slot| slot.generation += 1);
        self.set_state(id, ServiceState::Stopped, None, None)
    }

    /// [`Self::settle_stopped`] for a caller that only owns the slot while its generation still
    /// holds — the monitor. `None` when it has moved on, and nothing is changed then.
    ///
    /// The comparison and the mutation share one `slots` lock, which is the whole point: as two
    /// steps, a start that landed between them had its brand-new `Running` (and its pid) replaced
    /// by the previous process's `Stopped`, and the UI showed a service that was really running as
    /// stopped until something else happened to it. `settle_stopped` stays for the callers that
    /// have no generation to check — a stop that settles the slot it is holding the `ops` lock for.
    pub(super) fn settle_stopped_if_generation(
        &self,
        id: &str,
        generation: u64,
    ) -> Option<ServiceStatus> {
        let (status, changed) = {
            let mut slots = match self.slots.lock() {
                Ok(s) => s,
                Err(_) => {
                    log::error!(
                        "supervisor slot lock poisoned in settle_stopped_if_generation({id})"
                    );
                    return None;
                }
            };
            let slot = slots.get_mut(id)?;
            if slot.generation != generation {
                log::debug!(
                    "{id}: monitor settle skipped, generation moved {generation} -> {}",
                    slot.generation
                );
                return None;
            }
            let before = visible(&slot.status);
            slot.generation += 1;
            slot.status.state = ServiceState::Stopped;
            slot.status.message = None;
            slot.status.error = None;
            slot.status.pid = None;
            slot.status.started_at = None;
            settle_version(slot);
            (slot.status.clone(), before != visible(&slot.status))
        };
        self.announce(&status, changed);
        Some(status)
    }
}

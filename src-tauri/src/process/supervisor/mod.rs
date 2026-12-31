//! The supervisor: one slot per installed service, and everything that changes one.
//!
//! This file holds the struct, the slot table it owns and the service list that table is built
//! from. The verbs live next door (Plan 07's split): `start.rs` the way up, `stop.rs` the way
//! down, `monitor.rs` what happens when a process exits on its own, `adopt.rs` what is already
//! running at boot, `slots.rs` how one slot's status changes and when that is announced,
//! `guards.rs` the two locks the rest of the app takes against the supervisor, and
//! `signalseam.rs` everything the stop path does to a live process.
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::core::events::EventSink;
use crate::core::state::RuntimeCtx;
use crate::core::text::Text;
use crate::services::runtime::{
    order_by_dependencies, runtime_instances_for, Runtime, ServiceState, ServiceStatus,
};

mod adopt;
mod failure_logs;
mod guards;
#[cfg(test)]
mod harness;
mod monitor;
#[cfg(test)]
mod policy_tests;
pub mod signalseam;
mod slots;
mod start;
#[cfg(test)]
mod start_tests;
mod stop;
#[cfg(test)]
mod tests;

use failure_logs::FailureLogs;
pub use guards::UninstallGuard;
pub use signalseam::{RealSignals, Signals};

struct Slot {
    runtime: Arc<dyn Runtime>,
    status: ServiceStatus,
    manual_stop: bool,
    generation: u64,
    restart_times: VecDeque<Instant>,
}

pub struct Supervisor {
    ctx: Arc<RuntimeCtx>,
    sink: Arc<dyn EventSink>,
    slots: Mutex<HashMap<String, Slot>>,
    order: Mutex<Vec<String>>,
    /// Serialises every start/stop/restart/reload, and — through [`Supervisor::uninstall_guard`]
    /// and [`Supervisor::run_while_stopped`] — everything that must not race one. Behind an `Arc`
    /// so those two can hand out an owned guard whose lifetime is not tied to a borrow of `self`.
    ops: Arc<tokio::sync::Mutex<()>>,
    fixed_instances: Option<Vec<Arc<dyn Runtime>>>,
    /// Everything the stop path does to a live process. [`RealSignals`] in production; a test
    /// installs a recording one to watch an escalation without spawning anything that could
    /// ignore a signal.
    signals: Arc<dyn Signals>,
}

fn now() -> String {
    chrono::Local::now().to_rfc3339()
}

/// The user-visible part of a status — what decides whether a change is worth a
/// `service:status` event of its own.
fn visible(status: &ServiceStatus) -> (ServiceState, Option<u32>, Option<Text>) {
    (status.state, status.pid, status.message.clone())
}

/// Settles which version the slot names. A live process keeps the one it was started with — an
/// install next to it changes only what the next start runs, which is then the pending version;
/// a slot without a process follows its runtime.
fn settle_version(slot: &mut Slot) {
    let installed = slot.runtime.version();
    if live(slot.status.state) {
        slot.status.pending_version = installed.filter(|v| slot.status.version.as_ref() != Some(v));
    } else {
        slot.status.name = slot.runtime.display_name();
        slot.status.version = installed;
        slot.status.pending_version = None;
    }
}

/// Whether a slot in this state has a process the supervisor is responsible for right now.
fn live(state: ServiceState) -> bool {
    matches!(
        state,
        ServiceState::Starting | ServiceState::Running | ServiceState::Stopping
    )
}

impl Supervisor {
    pub fn new(ctx: Arc<RuntimeCtx>, sink: Arc<dyn EventSink>) -> Arc<Self> {
        Self::build(ctx, sink, None, signalseam::real())
    }

    /// Test constructor: the given runtimes instead of the installed packages.
    pub fn with_instances(
        ctx: Arc<RuntimeCtx>,
        sink: Arc<dyn EventSink>,
        instances: Vec<Arc<dyn Runtime>>,
    ) -> Arc<Self> {
        Self::build(ctx, sink, Some(instances), signalseam::real())
    }

    /// The installed packages, with a signal seam of the caller's choosing.
    pub fn with_signals(
        ctx: Arc<RuntimeCtx>,
        sink: Arc<dyn EventSink>,
        signals: Arc<dyn Signals>,
    ) -> Arc<Self> {
        Self::build(ctx, sink, None, signals)
    }

    /// Both seams at once — the shape the stop tests need: fake runtimes *and* a seam that
    /// records rather than signals.
    #[cfg(test)]
    pub(super) fn with_instances_and_signals(
        ctx: Arc<RuntimeCtx>,
        sink: Arc<dyn EventSink>,
        instances: Vec<Arc<dyn Runtime>>,
        signals: Arc<dyn Signals>,
    ) -> Arc<Self> {
        Self::build(ctx, sink, Some(instances), signals)
    }

    fn build(
        ctx: Arc<RuntimeCtx>,
        sink: Arc<dyn EventSink>,
        fixed_instances: Option<Vec<Arc<dyn Runtime>>>,
        signals: Arc<dyn Signals>,
    ) -> Arc<Self> {
        let sup = Arc::new(Self {
            ctx,
            sink,
            slots: Mutex::new(HashMap::new()),
            order: Mutex::new(Vec::new()),
            ops: Arc::new(tokio::sync::Mutex::new(())),
            fixed_instances,
            signals,
        });
        sup.refresh();
        sup
    }

    pub fn ctx(&self) -> &Arc<RuntimeCtx> {
        &self.ctx
    }

    fn instances(&self) -> Vec<Arc<dyn Runtime>> {
        match &self.fixed_instances {
            Some(list) => list.clone(),
            // With the configured MySQL series: the shims, phpMyAdmin and every site point at
            // the server `config.mysql.active_version` names, so the supervisor has to manage
            // that one rather than whichever happens to be newest.
            None => runtime_instances_for(
                &self.ctx.paths,
                self.ctx.config.get().mysql.active_version.as_deref(),
            ),
        }
    }

    /// Re-discovers instances: new ones appear as Stopped, running ones keep their slot,
    /// uninstalled-and-stopped ones disappear.
    pub fn refresh(&self) {
        let instances = self.instances();
        let config = self.ctx.config.get();
        let ids: Vec<String> = instances.iter().map(|r| r.id()).collect();
        let ordered = order_by_dependencies(&ids, |id| {
            instances
                .iter()
                .find(|r| r.id() == id)
                .map(|r| r.dependencies())
                .unwrap_or_default()
        });
        if let Ok(mut slots) = self.slots.lock() {
            for rt in &instances {
                let id = rt.id();
                let autostart = config
                    .services
                    .get(&id)
                    .map(|s| s.autostart)
                    .unwrap_or(false);
                match slots.get_mut(&id) {
                    Some(slot) => {
                        slot.runtime = rt.clone();
                        slot.status.autostart = autostart;
                        settle_version(slot);
                        slot.status.endpoint = rt.endpoint(&self.ctx);
                        slot.status.supports_reload = rt.reload_signal().is_some();
                    }
                    None => {
                        slots.insert(
                            id.clone(),
                            Slot {
                                status: ServiceStatus {
                                    id: id.clone(),
                                    name: rt.display_name(),
                                    kind: rt.kind().to_string(),
                                    version: rt.version(),
                                    pending_version: None,
                                    state: ServiceState::Stopped,
                                    pid: None,
                                    started_at: None,
                                    message: None,
                                    error: None,
                                    autostart,
                                    endpoint: rt.endpoint(&self.ctx),
                                    restarts: 0,
                                    supports_reload: rt.reload_signal().is_some(),
                                },
                                runtime: rt.clone(),
                                manual_stop: false,
                                generation: 0,
                                restart_times: VecDeque::new(),
                            },
                        );
                    }
                }
            }
            // A slot whose runtime is no longer installed is kept only while a live process
            // still belongs to it (so the user can still stop it). A `Failed` or `Stopped`
            // one has nothing left to manage — and nothing that could ever start it again —
            // so it would otherwise sit on the services list forever.
            slots.retain(|id, slot| ids.contains(id) || live(slot.status.state));
        }
        if let Ok(mut order) = self.order.lock() {
            *order = ordered;
        }
    }

    pub fn list(&self) -> Vec<ServiceStatus> {
        let order = match self.order.lock() {
            Ok(o) => o.clone(),
            Err(_) => {
                log::error!("supervisor order lock poisoned in list()");
                Vec::new()
            }
        };
        let slots = match self.slots.lock() {
            Ok(s) => s,
            Err(_) => {
                log::error!("supervisor slot lock poisoned in list()");
                return Vec::new();
            }
        };
        let mut out: Vec<ServiceStatus> = order
            .iter()
            .filter_map(|id| slots.get(id).map(|s| s.status.clone()))
            .collect();
        for (id, slot) in slots.iter() {
            if !order.contains(id) {
                out.push(slot.status.clone());
            }
        }
        out
    }

    pub fn status(&self, id: &str) -> Option<ServiceStatus> {
        self.slots
            .lock()
            .ok()
            .and_then(|s| s.get(id).map(|slot| slot.status.clone()))
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.status(id).map(|s| s.state).is_some_and(live)
    }
}

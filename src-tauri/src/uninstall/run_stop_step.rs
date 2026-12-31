//! The uninstall's stop step: everything supervised, the in-process DNS server, and anything of
//! ours the supervisor never adopted. A pure split out of `run_steps.rs` (addendum A7).
use std::time::Duration;

use super::{done, unstopped, StepOutcome};
use crate::core::errors::{AppError, ErrorKind};
use crate::core::paths::Paths;
use crate::core::state::AppState;
use crate::core::text::{msg, Text};
use crate::doctor::facts::processes::orphan_processes;
use crate::doctor::fixes::stop_process;
use crate::process::cmd::CommandRunner;
use crate::services::runtime::{runtime_instances, stop_budget, ServiceState};

/// How often the kernel is asked again while a straggler is on its way out.
const STRAGGLER_POLL: Duration = Duration::from_millis(250);
/// The budget when there is no installed runtime to take one from — a straggler can outlive the
/// package it came from, and ten seconds is longer than any of them except mysqld.
const STRAGGLER_FLOOR: Duration = Duration::from_secs(10);

/// How long a straggler may take to go, taken from the runtimes themselves rather than from a
/// number kept by hand here: mysqld asks for SIGTERM + 60 s because an InnoDB flush is slow
/// (`services/mysqld.rs`), and `stop_budget` is the same arithmetic the supervisor's own stop
/// uses. A straggler is one of these daemons, so it gets the same room.
fn straggler_budget(paths: &Paths) -> Duration {
    runtime_instances(paths)
        .iter()
        .map(|rt| stop_budget(&rt.stop_policy()))
        .max()
        .unwrap_or(STRAGGLER_FLOOR)
}

/// Every supervised daemon still running out of `<root>/services/` that the supervisor is *not*
/// managing, sent one SIGTERM each. Returns the ones that were still there when the budget ran
/// out.
///
/// Triage row 77: a daemon the supervisor never adopted — a leftover from a session that
/// crashed, one started by a build that is gone — is in no `sup.list()`, so the uninstall used
/// to delete its binaries, its sockets and its data directory out from under a live process
/// holding 80/443/3306.
///
/// **`known` is not optional** (review fix round 1, C1). A *supervised* daemon signalled out of
/// band reads as a crash to `supervisor::monitor`, which marks the slot `Failed` and schedules a
/// restart; `stop_all` then skips `Failed` slots by design, so the daemon comes back a second
/// later — into the root this run is about to empty. The caller runs this **after**
/// `stop_all`, which makes everything still standing unadopted by definition, and passes the
/// supervisor's pids as a second guard in case one is mid-stop. [`stop_process`] re-proves
/// ownership per pid before it signals.
pub(crate) fn stop_stragglers(
    paths: &Paths,
    runner: &dyn CommandRunner,
    known: &[u32],
) -> Vec<String> {
    let mut left = orphan_processes(paths, runner, known);
    if left.is_empty() {
        return Vec::new();
    }
    for orphan in &left {
        log::warn!(
            "uninstall: {} (pid {}) is running but was never adopted; stopping it",
            orphan.exe,
            orphan.pid
        );
        if let Err(e) = stop_process(paths, orphan.pid) {
            log::warn!("uninstall: orphan {} could not be stopped: {e}", orphan.pid);
        }
    }
    // SIGTERM is a request, so the kernel gets the last word rather than this function
    // assuming — and it gets the same budget the supervisor would have given it, not a token
    // two seconds (review fix round 1, I1). A plain sleep is fine: this runs on a blocking
    // thread, inside `commands::blocking`.
    let deadline = std::time::Instant::now() + straggler_budget(paths);
    while std::time::Instant::now() < deadline {
        std::thread::sleep(STRAGGLER_POLL);
        left = orphan_processes(paths, runner, known);
        if left.is_empty() {
            return Vec::new();
        }
    }
    left.iter()
        .map(|orphan| format!("{} (pid {})", orphan.exe, orphan.pid))
        .collect()
}

/// Stops every supervised service, the in-process DNS server and anything of ours the
/// supervisor never adopted, then **checks** rather than assuming: `Supervisor::stop_all`
/// returns `()` and only logs a service it could not kill, so the supervisor is re-listed
/// afterwards and anything still in flight makes this step red.
pub(crate) async fn stop_everything(state: &AppState, log: &(dyn Fn(Text) + Sync)) -> StepOutcome {
    let mut problems: Vec<Text> = Vec::new();
    let mut supervised: Vec<u32> = Vec::new();
    match state.supervisor() {
        Ok(sup) => {
            sup.stop_all().await;
            // Addendum A10, the last sliver of the C1 hole: `stop_all` **skips** a `Failed` slot
            // on purpose, so the auto-restart its policy already scheduled survives — the right
            // choice for "Tümünü durdur", the wrong one here, where that restart would land in
            // the root this run is about to empty. `Supervisor::stop` on a `Failed` slot signals
            // nothing (the process is already reaped); it settles the slot, and the generation
            // bump is what the sleeping restart re-checks and gives up on.
            for id in sup
                .list()
                .into_iter()
                .filter(|s| s.state == ServiceState::Failed)
                .map(|s| s.id)
            {
                if let Err(e) = sup.stop(&id).await {
                    log::warn!("uninstall: failed slot {id} was not settled: {e}");
                }
            }
            let statuses = sup.list();
            let still = unstopped(&statuses);
            if !still.is_empty() {
                problems.push(msg!(
                    "Durdurulamadı: {}",
                    "Could not be stopped: {}",
                    still.join(", ")
                ));
            }
            // Whatever the supervisor still has a pid for — a slot mid-stop, one that failed —
            // is its business, not the sweep's.
            supervised = statuses.iter().filter_map(|s| s.pid).collect();
        }
        // Not a stop failure: there is nothing to stop. Logged rather than swallowed, because a
        // poisoned lock would otherwise look exactly like a clean machine.
        Err(e) => log::warn!("uninstall: no supervisor to stop services with: {e}"),
    }
    match state.dns() {
        Ok(dns) => match dns.stop().await {
            Ok(_) => {}
            Err(e) if e.kind == ErrorKind::NotRunning => {}
            Err(e) => problems.push(msg!(
                "DNS durdurulamadı: {}",
                "DNS could not be stopped: {}",
                e.message
            )),
        },
        Err(e) => log::warn!("uninstall: no DNS service to stop: {e}"),
    }
    // **Last**, and through `commands::blocking`: it runs `pgrep` and may wait a daemon out.
    // After `stop_all` anything still running out of `<root>/services/` is unadopted by
    // definition — which is both what triage row 77 asks for and what keeps this from
    // signalling a service the supervisor is in the middle of stopping (review C1).
    // A machine with no runtime has no `<root>/services/` to sweep.
    match state.runtime() {
        Ok(rt) => {
            // Addendum A10: the sweep runs `pgrep` and then waits a straggler out for as long as
            // the supervisor's own stop budget — up to a minute of a drawer that looks frozen.
            // One line so the user knows what it is waiting for.
            log(msg!(
                "Kalan süreçler denetleniyor…",
                "Checking the remaining processes…"
            ));
            let runner = state.runner.clone();
            match crate::commands::blocking(move || {
                Ok(stop_stragglers(&rt.paths, runner.as_ref(), &supervised))
            })
            .await
            {
                Ok(left) if !left.is_empty() => problems.push(msg!(
                    "Durdurulamadı: {}",
                    "Could not be stopped: {}",
                    left.join(", ")
                )),
                Ok(_) => {}
                Err(e) => problems.push(msg!(
                    "Yetim süreçler taranamadı: {}",
                    "Orphaned processes could not be scanned: {}",
                    e.message
                )),
            }
        }
        Err(e) => log::warn!("uninstall: no runtime to sweep for orphan processes: {e}"),
    }
    match problems.is_empty() {
        true => done(msg!("Servisler durduruldu", "The services were stopped")),
        false => Err(AppError::new(
            ErrorKind::ProcessFailed,
            Text::join(&problems, "; "),
        )),
    }
}

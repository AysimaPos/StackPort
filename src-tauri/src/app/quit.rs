//! The single quit path: hide, announce, stop everything, exit.
//!
//! The tray's "Çık", the app menu's Quit, Cmd-Q, the UI's own quit button and
//! `RunEvent::ExitRequested` all funnel into [`request_quit`]. It is idempotent, it hands the
//! stopping to a spawned task so the main thread keeps pumping the event loop (the tray's
//! "Durduruluyor…" menu is drawn from there), and the `app.exit(0)` at the end comes back
//! through `ExitRequested` with the flag already set, so the app really exits.
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Manager};

use crate::core::errors::ErrorKind;
use crate::core::state::AppState;

/// The DNS phase of a shutdown. `DnsService::shutdown` already spends up to 3 s of its own
/// (stop timeout + abort wait), and the port has to be free for the next launch.
pub const DNS_STOP_BUDGET: Duration = Duration::from_secs(5);
/// Slack for the bookkeeping between the stops (pid files, status events, the ops lock a
/// start in flight may still hold).
pub const SLACK: Duration = Duration::from_secs(5);
/// The floor under the services' phase: even when the total is somehow no larger than the DNS
/// phase, `stop_all` still gets this long before it is given up on.
pub const STOP_ALL_FLOOR: Duration = Duration::from_secs(5);

/// Set by the first quit request, read by everything that has to behave differently while the
/// app is going down (the tray's menu, the failure notifier, the `ExitRequested` arm).
#[derive(Default)]
pub struct QuitFlag {
    quitting: AtomicBool,
    stopped: AtomicBool,
}

impl QuitFlag {
    pub fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }
    /// `true` for the first caller only.
    pub fn begin(&self) -> bool {
        !self.quitting.swap(true, Ordering::SeqCst)
    }
    /// The stop sequence ran to completion — success **or** timeout (review M9). Both phases of
    /// [`stop_services_then_dns`] are bounded, so "it did not finish in time" still means the
    /// whole budget was spent, and spending it again would only cost the same time twice.
    pub fn mark_stopped(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }
    pub fn has_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }
}

/// What `RunEvent::Exit` does: raise the flag whatever brought us here, then say whether the
/// stop sequence still has to run (review M9).
///
/// The flag goes up first on purpose (fix round 1, I1): the pass below blocks the main thread,
/// and while it runs neither the failure notifier nor the tray may reach the event loop. The
/// answer is `false` only after a clean [`stop_everything`] that ran to completion — otherwise
/// a first pass that timed out would be followed by a second with a *fresh full budget*, and at
/// logout macOS's own watchdog is what ends that.
pub fn exit_needs_stop(flag: &QuitFlag) -> bool {
    flag.begin();
    !flag.has_stopped()
}

/// Whether the quit path has already started. An unmanaged flag reads as "not quitting": the
/// answer only ever gates extra work, and `try_state` is what keeps a menu event that arrived
/// before `setup()` from panicking (CLAUDE.md §4.3).
pub fn is_quitting(app: &AppHandle) -> bool {
    app.try_state::<QuitFlag>()
        .map(|flag| flag.is_quitting())
        .unwrap_or(false)
}

/// The **total** a clean shutdown may take (controller ruling Q2): every running service's own
/// escalation (mysqld's alone is 73 s), the DNS phase, and slack for the bookkeeping in
/// between. [`stop_all_budget`] splits it; the two phases together never exceed it.
pub fn shutdown_budget(state: &AppState) -> Duration {
    let services = state
        .supervisor()
        .map(|sup| sup.shutdown_budget())
        .unwrap_or_default();
    services + DNS_STOP_BUDGET + SLACK
}

/// The share of [`shutdown_budget`] the supervisor's `stop_all` may spend: the total minus the
/// DNS phase, and never below [`STOP_ALL_FLOOR`].
pub fn stop_all_budget(total: Duration) -> Duration {
    total.saturating_sub(DNS_STOP_BUDGET).max(STOP_ALL_FLOOR)
}

/// The one quit path. Idempotent: the second call returns immediately, so the tray, the menu,
/// Cmd-Q and `ExitRequested` cannot stop the services twice.
pub fn request_quit(app: &AppHandle) {
    let Some(flag) = app.try_state::<QuitFlag>() else {
        // Managed in `setup()`. `on_menu_event` and the `RunEvent` arms are registered on the
        // builder, i.e. before anything is managed, so a menu event that somehow arrived that
        // early is ignored rather than allowed to panic (CLAUDE.md §4.3).
        log::error!("quit flag is not managed; ignoring the quit request");
        return;
    };
    if !flag.begin() {
        log::debug!("a quit is already in progress");
        return;
    }
    log::info!("quit requested");
    crate::app::window::hide(app);
    // Synchronously, on the held tray handle and past the debounce (controller ruling Q3): the
    // menu has to say "Durduruluyor…" before the first service starts going down, and the main
    // thread is still free right here — `stop_everything` is what moves off it.
    crate::tray::paint_quitting(app);
    tauri::async_runtime::spawn(stop_everything(app.clone()));
}

/// **The** stop sequence: the supervisor's services first, the DNS server last, each bounded
/// (fix round 1, I3).
///
/// Both exits run this one function — [`stop_everything`] awaits it on a spawned task, and the
/// `RunEvent::Exit` safety net `block_on`s it on the main thread — so the order, the budget split
/// and the `NotRunning` rule exist in exactly one place. `total` is a [`shutdown_budget`]; the
/// services get [`stop_all_budget`] of it and DNS gets [`DNS_STOP_BUDGET`], which is why the two
/// phases together never exceed it.
///
/// Both phases are bounded because a start or restart in flight holds the same `ops` lock
/// `stop_all` waits on, and quitting must never hang on it forever.
pub(crate) async fn stop_services_then_dns(state: &AppState, total: Duration) {
    if let Ok(sup) = state.supervisor() {
        let services = stop_all_budget(total);
        log::info!("stopping services before exit (budget {services:?} of {total:?})");
        if tokio::time::timeout(services, sup.stop_all())
            .await
            .is_err()
        {
            log::warn!("stop_all did not finish within {services:?}; quitting anyway");
        }
    }
    if let Ok(dns) = state.dns() {
        // After the daemons: the DNS task holds a bound port and the next launch needs it back.
        // `DnsService::shutdown` already spends up to STOP_TIMEOUT + ABORT_WAIT (3 s) of its own.
        match tokio::time::timeout(DNS_STOP_BUDGET, dns.stop()).await {
            Ok(Ok(_)) => {}
            // Not running is the normal case, not a failure.
            Ok(Err(e)) if e.kind == ErrorKind::NotRunning => {}
            Ok(Err(e)) => log::warn!("dns not stopped at exit: {e}"),
            Err(_) => {
                log::warn!("dns did not stop within {DNS_STOP_BUDGET:?}; quitting anyway")
            }
        }
    }
}

/// Stops everything StackPort started and exits.
///
/// It runs in a spawned task on purpose: `TrayIcon::set_menu` and every `menu::*` call hop to
/// the main thread and block on the answer, so the "Durduruluyor…" menu can only be drawn while
/// the main thread is free.
pub async fn stop_everything(app: AppHandle) {
    match app.try_state::<AppState>() {
        Some(state) => {
            let total = shutdown_budget(&state);
            stop_services_then_dns(&state, total).await;
        }
        None => log::warn!("no application state at quit; exiting straight away"),
    }
    // Recorded before the exit: `RunEvent::Exit` fires straight after and would otherwise run
    // the whole sequence again (review M9).
    match app.try_state::<QuitFlag>() {
        Some(flag) => flag.mark_stopped(),
        None => log::warn!("quit flag is not managed; the exit path will stop everything again"),
    }
    // Comes back through `ExitRequested` with the flag set, so it passes straight through to
    // `RunEvent::Exit` — which is also when the window-state plugin writes the geometry.
    app.exit(0);
}

#[cfg(test)]
#[path = "quit_tests.rs"]
mod tests;

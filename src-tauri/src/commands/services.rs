use std::sync::Arc;

use tauri::State;

use crate::core::config::AppConfig;
use crate::core::errors::AppError as BootError;
use crate::core::errors::AppResult;
use crate::core::events::{EventSink, APP_ERROR, SETTINGS_CHANGED};
use crate::core::scratch::sweep_validate_dirs_off_runtime;
use crate::core::state::{AppState, SitesLock};
use crate::core::text::msg;
use crate::dns::service::{DnsService, DNS_ID};
use crate::installer::steps::InstallCtx;
use crate::process::supervisor::Supervisor;
use crate::services::configure::{apply_nginx_if_running, configure_all};
use crate::services::runtime::ServiceStatus;

/// The service verbs themselves. They live next door so this file stays the thin IPC layer
/// CLAUDE.md §4.1 asks for, and so the tray can run the very same sequence (ruling Q5).
#[path = "services_verbs.rs"]
mod verbs;
pub(crate) use verbs::{
    reload_checked, restart_checked, start_all_checked, start_checked, stop_all_checked,
    stop_checked,
};

pub fn apply_autostart(config: &mut AppConfig, id: &str, enabled: bool) {
    config.services.entry(id.to_string()).or_default().autostart = enabled;
}

/// Every service in one list: the DNS server first — it is started before everything else
/// (spec §4.4) — then the supervisor's slots in dependency order.
pub fn all_statuses(state: &AppState) -> AppResult<Vec<ServiceStatus>> {
    let dns = state.dns()?;
    let sup = state.supervisor()?;
    let mut out = vec![dns.refresh()];
    out.extend(sup.list());
    Ok(out)
}

/// Boot sequence after the root is known: sweep scratch dirs, adopt leftovers, regenerate
/// configs, autostart (DNS first).
///
/// `sites_ops` is a parameter rather than something read off `AppState` because this runs as a
/// detached task: the boot re-render prunes site-owned files, so it goes through the same door
/// as every other re-render (review I1). Nothing else can hold the lock this early, so this
/// never actually waits — it only guarantees a `sites_add` that arrives mid-boot cannot have
/// its vhost deleted by the pass that is still running.
///
/// `sink` is a parameter for the same reason (Plan 02 backlog): there is no command behind this
/// sequence, so a failure has nowhere to be returned to. Each one is logged **and** announced as
/// `app:error`, which the frontend shows as a toast — otherwise the app comes up looking fine
/// with half its services down.
pub async fn boot_services(
    sup: Arc<Supervisor>,
    ctx: InstallCtx,
    dns: Arc<DnsService>,
    sites_ops: SitesLock,
    sink: Arc<dyn EventSink>,
) {
    // Candidate configs the editors render while validating are removed as soon as the
    // validation is done — unless the app died in between. Nothing else collects them, so a
    // crash-loop would grow tmp/ forever; clear the leftovers before anything writes new ones.
    // It is a `read_dir` plus four `remove_dir_all` walks, so it goes to the blocking pool
    // rather than stalling the runtime the rest of the boot is waiting on (addendum A6).
    sweep_validate_dirs_off_runtime(&ctx.paths).await;
    sup.refresh();
    // Adoption first, on the blocking pool (addendum A5) and **outside** the sites guard (fix
    // round 1, M6). It blocks for up to ~17 s when it finds an orphaned password-reset mysqld to
    // stop — `std::thread::sleep` inside `escalate_stop_blocking` — which has no business
    // happening on a runtime worker thread; and it renders nothing, so holding `sites_ops`
    // across it would only make an "Add site" click in that window wait with no feedback.
    // Ordering matters as much as the thread: everything below, and `start_all` in particular,
    // must see a tree where the previous session's leftovers are already either adopted or gone,
    // or a supervised mysqld spawns over a reset server still flushing InnoDB and dies on the
    // data directory's lock (review I2).
    let adopting = sup.clone();
    if let Err(e) = crate::commands::blocking(move || {
        adopting.adopt_orphans();
        Ok(())
    })
    .await
    {
        log::warn!("orphan adoption did not finish: {e}");
    }
    match crate::commands::blocking_under_sites_lock(&sites_ops, move || configure_all(&ctx)).await
    {
        Ok(_) => {}
        Err(e) => {
            log::error!("configure_all at boot failed: {e}");
            report(sink.as_ref(), &e);
        }
    }
    // A nginx adopted from a previous session is still serving that session's configuration,
    // not the one just rendered above; one that is not running picks it up when it starts.
    if let Err(e) = apply_nginx_if_running(&sup).await {
        log::warn!("adopted nginx not reloaded at boot: {e}");
    }
    // Before the daemons: nginx vhosts and phpMyAdmin are reached by name, and the names only
    // resolve while this is up. A DNS that will not start (a busy port) must not hold the rest
    // of the boot hostage — the failure is on its card, and everything else still comes up.
    if dns.refresh().autostart {
        if let Err(e) = dns.start().await {
            log::warn!("autostart of dns failed: {e}");
            report(sink.as_ref(), &e);
        }
    }
    for (id, result) in sup.start_all(true).await {
        if let Err(e) = result {
            log::warn!("autostart of {id} failed: {e}");
            report(sink.as_ref(), &e);
        }
    }
}

/// One `app:error` per failure, carrying the serialized `AppError` the frontend already knows
/// how to render. A payload that cannot be serialised is dropped rather than allowed to abort
/// the boot — the log line above it is the record either way.
fn report(sink: &dyn EventSink, error: &BootError) {
    match serde_json::to_value(error) {
        Ok(payload) => sink.emit(APP_ERROR, payload),
        Err(e) => log::warn!("boot failure could not be serialised: {e}"),
    }
}

/// Spawns `boot_services` when a runtime (and therefore a supervisor) is configured; a no-op
/// otherwise. Called once at app startup (`lib.rs`, right after the pointer file is read) and
/// again right after first-run setup finishes (`commands::setup::setup_create_root`) — nothing
/// else adopts orphaned pidfiles, regenerates configs or autostarts mid-session.
pub fn spawn_boot_if_configured(state: &AppState) {
    if let (Ok(sup), Ok(ctx), Ok(dns)) = (state.supervisor(), state.install_ctx(), state.dns()) {
        tauri::async_runtime::spawn(boot_services(
            sup,
            ctx,
            dns,
            state.sites_ops.clone(),
            state.sink.clone(),
        ));
    }
}

#[tauri::command]
pub async fn services_list(state: State<'_, AppState>) -> AppResult<Vec<ServiceStatus>> {
    state.supervisor()?.refresh();
    all_statuses(&state)
}

// Every verb below is a two-line wrapper over `services_verbs`: the sequence itself lives there
// so the tray's menu item and this command cannot drift apart (ruling Q5).

#[tauri::command]
pub async fn services_start(state: State<'_, AppState>, id: String) -> AppResult<ServiceStatus> {
    start_checked(&state, &id).await
}

#[tauri::command]
pub async fn services_stop(state: State<'_, AppState>, id: String) -> AppResult<ServiceStatus> {
    stop_checked(&state, &id).await
}

#[tauri::command]
pub async fn services_restart(state: State<'_, AppState>, id: String) -> AppResult<ServiceStatus> {
    restart_checked(&state, &id).await
}

#[tauri::command]
pub async fn services_reload(state: State<'_, AppState>, id: String) -> AppResult<ServiceStatus> {
    reload_checked(&state, &id).await
}

#[tauri::command]
pub async fn services_start_all(state: State<'_, AppState>) -> AppResult<Vec<ServiceStatus>> {
    start_all_checked(&state).await
}

#[tauri::command]
pub async fn services_stop_all(state: State<'_, AppState>) -> AppResult<Vec<ServiceStatus>> {
    stop_all_checked(&state).await
}

/// Backs `services_set_autostart`: takes `&AppState` directly (not the Tauri `State<'_, T>`
/// wrapper) so it is callable — and unit-testable — without a running app. Confirms `id`
/// names an actual, currently discoverable service *before* touching the config store, so an
/// unknown id never leaves a junk `services.<id>` entry behind.
async fn set_autostart_checked(
    state: &AppState,
    id: &str,
    enabled: bool,
) -> AppResult<ServiceStatus> {
    let rt = state.runtime()?;
    if id == DNS_ID {
        let dns = state.dns()?;
        rt.config.update(|c| apply_autostart(c, id, enabled))?;
        state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
        return Ok(dns.refresh());
    }
    let sup = state.supervisor()?;
    sup.refresh();
    if sup.status(id).is_none() {
        return Err(crate::core::errors::AppError::not_found(msg!(
            "Servis bulunamadı: {id}",
            "Service not found: {id}"
        )));
    }
    rt.config.update(|c| apply_autostart(c, id, enabled))?;
    state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
    sup.refresh();
    sup.status(id).ok_or_else(|| {
        crate::core::errors::AppError::not_found(msg!(
            "Servis bulunamadı: {id}",
            "Service not found: {id}"
        ))
    })
}

#[tauri::command]
pub async fn services_set_autostart(
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> AppResult<ServiceStatus> {
    set_autostart_checked(&state, &id, enabled).await
}

#[cfg(test)]
#[path = "services_boot_tests.rs"]
mod boot_tests;
#[cfg(test)]
#[path = "services_tests.rs"]
pub(crate) mod tests;

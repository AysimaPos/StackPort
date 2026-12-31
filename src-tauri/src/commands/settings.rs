//! The Settings page's IPC layer: read the configuration, preview what a change would do,
//! save it and carry the consequences out, and drive the guided uninstall.
use std::path::{Path, PathBuf};

use serde_json::Value;
use tauri::{AppHandle, State};

use super::blocking;
use super::setup::{setup_info, SetupInfo};
use crate::autostart::LoginItemState;
use crate::core::config::{AppConfig, StepState};
use crate::core::errors::AppResult;
use crate::core::events::{SETTINGS_CHANGED, SITES_CHANGED};
use crate::core::state::AppState;
use crate::dns::resolver::RESOLVER_DIR;
use crate::settings::apply;
use crate::settings::consequences::{plan as plan_consequences, Consequence};
use crate::uninstall::plan::{UninstallOptions, UninstallStep};

/// The save rules, the read model and the guided uninstall's controller half live next door, so
/// no file crosses the size limit; all three are re-exported here, so `commands::settings::…`
/// stays the one path to them.
#[path = "settings_save.rs"]
mod save;
pub(crate) use save::*;

#[path = "settings_view.rs"]
mod view;
pub(crate) use view::*;

#[path = "settings_uninstall.rs"]
mod removal;
pub(crate) use removal::*;

/// The uninstall's run — the job, the step sink and the runtime handles it drops at the end —
/// lives beside its door for the same reason (CLAUDE.md §4.1), and is re-exported here too.
#[path = "settings_run.rs"]
mod uninstall_run;
pub(crate) use uninstall_run::*;

/// The testable body of `settings_update` — a bare `&AppState` can be constructed in a unit
/// test, unlike a `tauri::State`. The four extra parameters are the `$HOME` / `/etc/resolver` /
/// `AppHandle`-derived values every `…_blocking` body here takes, so a test can point them at
/// temp directories.
///
/// **Save first, then carry out the consequences.** The stored configuration is the single
/// truth by the time [`apply`] runs, so anything that could not be done comes back in `pending`
/// rather than being rolled back — a cancelled password dialog then leaves the DNS server on
/// the saved port with `/etc/resolver` merely `stale`, which the DNS page already repairs.
///
/// One `sites_ops` acquisition spans the whole command (review I1): the TLD guard reads
/// `sites.json` and the re-render inside `apply` writes **and prunes** the files derived from
/// it, so a site mutation must not slip between them. Taken here rather than through
/// [`super::blocking_under_sites_lock`] because it has to survive two blocking steps and the
/// events in between — and taken exactly **once**, or `apply`'s `configure_all` would deadlock
/// on it in silence.
pub(crate) async fn update_checked(
    state: &AppState,
    patch: Value,
    app_version: &str,
    home: &Path,
    resolver_dir: &Path,
    login: LoginItemState,
) -> AppResult<SettingsSaveResult> {
    let rt = state.runtime()?;
    let config = rt.config.clone();
    let _ops = state.sites_ops.lock().await;
    // Under the guard (review M1): read outside it, a `dns_add_tld` that wins the lock first
    // would make this save plan a certificate reissue and an nginx re-render for a change it did
    // not make — and tell the user so.
    let before = rt.config.get();
    let (saved, reconfigure) = blocking(move || update_blocking(&config, &patch)).await?;
    state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
    // Addendum A8: `facts` walks `services/` twice and reads one resolver file per TLD, so the
    // filesystem half goes to the blocking pool. Only the in-memory sources are read here.
    let sources = apply::FactsSources::of(state);
    let dir = resolver_dir.to_path_buf();
    let facts = blocking(move || Ok(apply::facts_of(sources, &dir))).await?;
    let consequences = plan_consequences(&before, &saved, &facts);
    let outcome = apply::apply(state, resolver_dir, &consequences).await;
    if before.language != saved.language {
        apply::reword(state).await;
    }
    if reconfigure {
        // Ports changed → sites changed: every site's `url`/`httpUrl`/`httpsUrl` is derived
        // from `config.ports`, and a TLD change moves the `_default` certificate's SANs under
        // them. `settings:changed` alone leaves an open Sites surface (and Plan 06's tray,
        // which holds site URLs across navigation) showing addresses that no longer work.
        state.sink.emit(SITES_CHANGED, serde_json::json!({}));
    }
    let src = ViewSources::of(state)?;
    let (version, home) = (app_version.to_string(), home.to_path_buf());
    let view = blocking(move || view_blocking(&src, &version, &home, login)).await?;
    Ok(SettingsSaveResult {
        view,
        consequences,
        applied: outcome.applied,
        pending: outcome.pending,
    })
}

/// The login item the page shows: the plugin's own answer when it can give one, otherwise the
/// configuration's mirror of it (controller ruling Q2) — a debug build has no plugin to ask, so
/// the toggle would otherwise always read "off".
fn login_item_state(app: &AppHandle, state: &AppState) -> LoginItemState {
    let mut item = crate::autostart::state(app);
    if !item.supported {
        item.enabled = state
            .runtime()
            .map(|rt| rt.config.get().login_item)
            .unwrap_or(false);
    }
    item
}

async fn current_view(app: &AppHandle, state: &AppState) -> AppResult<SettingsView> {
    let login = login_item_state(app, state);
    let version = app.package_info().version.to_string();
    let home = crate::core::paths::home();
    let src = ViewSources::of(state)?;
    blocking(move || view_blocking(&src, &version, &home, login)).await
}

#[tauri::command]
pub async fn settings_get(state: State<'_, AppState>) -> AppResult<AppConfig> {
    Ok(redact(state.runtime()?.config.get()))
}

#[tauri::command]
pub async fn settings_view(app: AppHandle, state: State<'_, AppState>) -> AppResult<SettingsView> {
    current_view(&app, &state).await
}

/// What saving this patch would do to the machine — the list the confirm modal shows. Nothing
/// is written, and the answer may differ from the list `settings_update` then carries out if
/// something changed in between (see [`SettingsSaveResult::consequences`]).
#[tauri::command]
pub async fn settings_preview(
    state: State<'_, AppState>,
    patch: Value,
) -> AppResult<Vec<Consequence>> {
    guard_tld_patch(&patch)?;
    let before = state.runtime()?.config.get();
    let next = merged_config(&before, &patch)?;
    // Addendum A8, same reason as in `update_checked` above.
    let sources = apply::FactsSources::of(&state);
    let facts = blocking(move || Ok(apply::facts_of(sources, Path::new(RESOLVER_DIR)))).await?;
    Ok(plan_consequences(&before, &next, &facts))
}

#[tauri::command]
pub async fn settings_update(
    app: AppHandle,
    state: State<'_, AppState>,
    patch: Value,
) -> AppResult<SettingsSaveResult> {
    let login = login_item_state(&app, &state);
    let version = app.package_info().version.to_string();
    update_checked(
        &state,
        patch,
        &version,
        &crate::core::paths::home(),
        Path::new(RESOLVER_DIR),
        login,
    )
    .await
}

/// The plist is the truth; `AppConfig.login_item` mirrors it so a view rendered before the
/// plugin answers shows the right toggle (controller ruling Q2). Either choice — on or off —
/// finishes the wizard's autostart step, because both are explicit.
#[tauri::command]
pub async fn settings_set_login_item(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> AppResult<SettingsView> {
    let rt = state.runtime()?;
    let handle = app.clone();
    blocking(move || crate::autostart::set(&handle, enabled)).await?;
    rt.config.update(|c| {
        c.login_item = enabled;
        c.setup.autostart = StepState::Done;
    })?;
    state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
    current_view(&app, &state).await
}

#[tauri::command]
pub async fn settings_set_path_integration(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> AppResult<SettingsView> {
    let rt = state.runtime()?;
    let home = crate::core::paths::home();
    blocking(move || set_path_integration_blocking(&rt, &home, enabled)).await?;
    state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
    current_view(&app, &state).await
}

/// Reopens the wizard (spec §3.2's "Sistem kurulumunu yeniden çalıştır") and changes nothing
/// else: every finished step keeps its `Done`. One `ConfigStore::update` — no `configure_all`,
/// no re-render, no `sites_ops`.
/// Reopening the wizard writes the configuration, so it is refused while a removal is in
/// flight — into a root that may be halfway deleted (final fix wave). The frontend disables the
/// button; this is the backend saying the same thing.
pub(crate) async fn rerun_setup_checked(state: &AppState) -> AppResult<()> {
    guard_uninstall_can_start(&state.jobs, RERUN_SETUP_ACTION)?;
    let rt = state.runtime()?;
    blocking(move || rerun_setup_blocking(&rt)).await?;
    state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
    Ok(())
}

#[tauri::command]
pub async fn settings_rerun_setup(state: State<'_, AppState>) -> AppResult<SetupInfo> {
    rerun_setup_checked(&state).await?;
    Ok(setup_info(&state))
}

#[tauri::command]
pub async fn settings_uninstall_plan(
    app: AppHandle,
    state: State<'_, AppState>,
    options: UninstallOptions,
) -> AppResult<Vec<UninstallStep>> {
    // Before the dialog is even built: "bir iş çalışıyor" is something the user should read
    // instead of the checklist, not after typing the confirmation phrase.
    guard_uninstall_can_start(&state.jobs, UNINSTALL_ACTION)?;
    let input = UninstallInputs::of(
        &state,
        crate::core::paths::home(),
        PathBuf::from(RESOLVER_DIR),
        login_item_state(&app, &state),
    )?;
    blocking(move || {
        Ok(crate::uninstall::plan::plan(
            &uninstall_facts_blocking(&input)?,
            &options,
        ))
    })
    .await
}

/// Validates, gathers the facts, plans, and hands the plan to the jobs drawer. The job id comes
/// back immediately; every step then arrives as an `uninstall:step` event.
#[tauri::command]
pub async fn settings_uninstall(
    app: AppHandle,
    state: State<'_, AppState>,
    options: UninstallOptions,
) -> AppResult<String> {
    // Early, so the dialog can refuse before anything runs — `remove_root_in` enforces it again
    // on the executor path, because the one irreversible step does not delegate its own gate.
    crate::uninstall::plan::validate_options(&options)?;
    let home = crate::core::paths::home();
    let resolver_dir = PathBuf::from(RESOLVER_DIR);
    let input = UninstallInputs::of(
        &state,
        home.clone(),
        resolver_dir.clone(),
        login_item_state(&app, &state),
    )?;
    let planned = options.clone();
    let (facts, steps) = blocking(move || {
        let facts = uninstall_facts_blocking(&input)?;
        let steps = crate::uninstall::plan::plan(&facts, &planned);
        Ok((facts, steps))
    })
    .await?;
    spawn_uninstall_job(app, &state, home, resolver_dir, facts, steps, options)
}

#[cfg(test)]
#[path = "settings_patch_tests.rs"]
mod patch_tests;
#[cfg(test)]
#[path = "settings_save_tests.rs"]
mod save_tests;
#[cfg(test)]
#[path = "settings_testkit.rs"]
mod testkit;
#[cfg(test)]
#[path = "settings_tld_tests.rs"]
mod tld_tests;
#[cfg(test)]
#[path = "settings_uninstall_guard_tests.rs"]
mod uninstall_guard_tests;
#[cfg(test)]
#[path = "settings_uninstall_tests.rs"]
mod uninstall_tests;
#[cfg(test)]
#[path = "settings_view_tests.rs"]
mod view_tests;

//! The guided uninstall's **run**: the job the plan is carried out in, the step sink the
//! checklist listens to, what the user is told at the end, and the runtime handles that are
//! dropped once the root really is gone.
//!
//! Split out of [`super`] so both files stay under the size limit (CLAUDE.md §4.1) and
//! re-exported by it — `commands::settings::spawn_uninstall_job` stays the path the command
//! layer uses. The cut is the command door ([`super::removal`], which gathers the facts and
//! guards the start) versus the run itself, which is everything below.
use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager};

use super::{guard_uninstall_can_start, UNINSTALL_ACTION, UNINSTALL_JOB_KIND};
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::events::{SETTINGS_CHANGED, UNINSTALL_STEP};
use crate::core::paths::APP_IDENTIFIER;
use crate::core::state::AppState;
use crate::core::text::{msg, Pair, Text};
use crate::uninstall::plan::{UninstallFacts, UninstallOptions, UninstallStep};
use crate::uninstall::run::{
    final_note, run_all_under_sites_lock, StepResult, StepStatus, UninstallCtx,
};

const JOB_TITLE: Pair = Pair("StackPort kaldırılıyor", "Uninstalling StackPort");

/// Sweeps first and asks the plugin second, so a debug build still cleans up: `autostart::set`
/// is always an error there, and the plist a previous release build wrote would otherwise stay.
pub(crate) fn disable_login_item(app: &AppHandle, home: &Path) -> AppResult<()> {
    let removed =
        crate::autostart::remove_agents(home, APP_IDENTIFIER, crate::autostart::EXE_MARKER)
            .unwrap_or_else(|e| {
                log::warn!("uninstall: LaunchAgent sweep failed: {e}");
                Vec::new()
            });
    match crate::autostart::set(app, false) {
        Ok(_) => Ok(()),
        // The plist is gone either way; a debug build has no plugin to ask.
        Err(_) if !removed.is_empty() => Ok(()),
        Err(e) => Err(e),
    }
}

/// How the checklist's outcome reads once every step has reported (controller ruling Q6):
/// `Done` and `Skipped` both count as success — a step that was skipped because there was
/// nothing to do, or because the user closed the password dialog, did not fail.
pub(crate) fn summary(results: &[StepResult]) -> Text {
    let failed = results
        .iter()
        .filter(|r| r.status == StepStatus::Failed)
        .count();
    let done = results.len() - failed;
    match failed {
        0 => msg!("{done} adım tamamlandı", "Steps finished: {done}"),
        n => msg!(
            "{done} adım tamamlandı, {n} adım tamamlanamadı",
            "Steps finished: {done}, steps that could not finish: {n}"
        ),
    }
}

/// What the run does once every step has reported: if the root really went, nothing may keep a
/// handle on it (review I3). Called by [`crate::uninstall::run::run_all_under_sites_lock`] while
/// it still holds the sites guard (re-review Minor 3).
///
/// The `RemoveRoot` **step result** decides it, not [`summary`] — which counts a `Skipped` step
/// as a success and would clear the runtime for a run that deleted nothing. A run that did not
/// get the root deleted keeps everything, so the user can read the checklist, fix whatever
/// blocked it and try again.
pub(crate) fn finish_uninstall(state: &AppState, results: &[StepResult]) {
    if !crate::uninstall::run::root_removed(results) {
        return;
    }
    log::info!("uninstall: the root is gone; dropping the runtime");
    state.clear_runtime();
}

/// Claims the uninstall slot and spawns the job body, atomically (review M6).
///
/// [`guard_uninstall_can_start`] reads the jobs drawer and `JobManager::spawn` writes to it;
/// between the two, a second `settings_uninstall` could pass the same guard. Both happen under
/// `AppState::uninstall_gate`, so the answer the guard gave is still true when the job is
/// registered. Nothing in here awaits, which is what makes a `std::sync::Mutex` the right lock
/// (CLAUDE.md §4.3).
pub(crate) fn spawn_guarded<F, Fut>(state: &AppState, f: F) -> AppResult<String>
where
    F: FnOnce(crate::core::jobs::JobHandle) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = AppResult<()>> + Send + 'static,
{
    // A poisoned gate would mean a panic between the check and the spawn, which this function
    // has no way to produce; recovering is still better than refusing every future uninstall.
    let _gate = state
        .uninstall_gate
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard_uninstall_can_start(&state.jobs, UNINSTALL_ACTION)?;
    Ok(state.jobs.spawn(UNINSTALL_JOB_KIND, JOB_TITLE, f))
}

/// Runs the plan in the jobs drawer, emitting `uninstall:step` per step. Returns the job id, or
/// `Conflict` when an uninstall is already in flight.
///
/// The job owns everything it needs: the `AppHandle` it recovers `AppState` from, the facts the
/// plan was built from (`run_all` compares them against the live root before anything runs), and
/// the home directory the login-item sweep and the root guard are measured against.
pub(crate) fn spawn_uninstall_job(
    app: AppHandle,
    state: &AppState,
    home: PathBuf,
    resolver_dir: PathBuf,
    facts: UninstallFacts,
    steps: Vec<UninstallStep>,
    options: UninstallOptions,
) -> AppResult<String> {
    let sink = state.sink.clone();
    // Claimed here rather than only in the command, so every door to the executor goes through
    // the same atomic check-then-act.
    spawn_guarded(state, move |job| async move {
        let (login_app, login_home) = (app.clone(), home.clone());
        let disable = move || disable_login_item(&login_app, &login_home);
        // `try_state`, not `state`: the latter panics when nothing managed the type, and
        // CLAUDE.md §4.3 forbids a panic path in production. It cannot happen — the command
        // that spawned this job was handed a `State<'_, AppState>` — so this arm only ever
        // documents the impossible.
        let managed = app.try_state::<AppState>().ok_or_else(|| {
            AppError::new(
                ErrorKind::Internal,
                msg!(
                    "Uygulama durumu okunamadı; kaldırma başlatılamadı",
                    "The state of the app could not be read; the uninstall did not start"
                ),
            )
        })?;
        let ctx = UninstallCtx {
            state: managed.inner(),
            app_support: facts.app_support.clone(),
            app_logs: facts.app_logs.clone(),
            facts: &facts,
            home,
            resolver_dir,
            disable_login_item: &disable,
            log: &|line| job.log(line),
        };
        let on_result = |r: &StepResult| {
            job.log(Text::both(|| format!("{}: {}", r.title, r.message)));
            // The closure returns `()`, so `?` is not available here: a payload that cannot be
            // serialised is logged and skipped, never allowed to abort the uninstall.
            match serde_json::to_value(r) {
                Ok(payload) => sink.emit(UNINSTALL_STEP, payload),
                Err(e) => log::warn!("uninstall step could not be serialised: {e}"),
            }
        };
        let results = run_all_under_sites_lock(&ctx, &steps, &options, &on_result).await;
        job.log(summary(&results));
        // Names the folder when `RemoveRoot` did not finish (review M5): the root and the
        // pointer file are both still there, so "trash the .app" alone would be a half truth.
        job.log(final_note(&results, &facts.root));
        // `run_all_under_sites_lock` has already dropped the runtime if the root really went —
        // under the sites guard, so nothing could slip in between (re-review Minor 3). The
        // event comes after it, so a surface that re-reads on `settings:changed` sees the truth.
        sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
        // A failed optional step is not a failed job: the per-step results are the report, and
        // the drawer would otherwise hide them behind a red banner with no detail.
        Ok(())
    })
}

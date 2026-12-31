//! Executor: runs the planned steps, reporting each result; an optional failure never aborts.
use std::path::PathBuf;

use serde::Serialize;

use crate::core::errors::AppResult;
use crate::core::state::AppState;
use crate::core::text::{msg, Text};
use crate::uninstall::plan::{
    stop_services_step, StepId, UninstallFacts, UninstallOptions, UninstallStep,
};

#[path = "run_steps.rs"]
mod steps;
pub(crate) use steps::*;

/// The reporting half — how an outcome becomes a `StepResult`, and what the run says about
/// itself afterwards — lives next door and is re-exported here, so every caller keeps naming
/// `uninstall::run::…`.
#[path = "run_report.rs"]
mod report;
pub(crate) use report::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StepStatus {
    Done,
    Skipped,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepResult {
    pub id: StepId,
    pub title: Text,
    pub status: StepStatus,
    pub message: Text,
}

pub struct UninstallCtx<'a> {
    pub state: &'a AppState,
    /// The facts the plan was built from — what the confirm dialog showed. The executor reads
    /// the resolver TLDs and the planned root back out of them so that what runs is what was
    /// approved, not whatever the configuration happens to say by now.
    pub facts: &'a UninstallFacts,
    /// The user's home directory, always a parameter: nothing in `uninstall/` reads `$HOME`.
    pub home: PathBuf,
    /// `/etc/resolver` in production; a scratch directory in tests.
    pub resolver_dir: PathBuf,
    pub app_support: PathBuf,
    pub app_logs: PathBuf,
    /// Disables the login item. A seam: the executor must be testable without a Tauri app.
    pub disable_login_item: &'a (dyn Fn() -> AppResult<()> + Sync),
    /// Writes one line into the uninstall job's log, for the steps that can keep the user
    /// waiting with nothing on screen. A seam for the same reason `disable_login_item` is one.
    pub log: &'a (dyn Fn(Text) + Sync),
}

/// Runs one step. Never returns `Err`: the caller always gets exactly one result per step.
pub async fn run_step(
    ctx: &UninstallCtx<'_>,
    step: &UninstallStep,
    options: &UninstallOptions,
) -> StepResult {
    let outcome: StepOutcome = match step.id {
        StepId::StopServices => stop_everything(ctx.state, ctx.log).await,
        StepId::RemoveResolvers => {
            let state = ctx.state;
            let dir = ctx.resolver_dir.clone();
            let runner = state.runner.clone();
            let rt = state.runtime();
            // The TLDs the dialog listed, not whatever `config.tlds` says now: one prompt, for
            // exactly the files the user approved.
            let tlds = ctx.facts.resolver_tlds.clone();
            crate::commands::blocking(move || {
                let rt = rt?;
                crate::dns::resolver::uninstall_in(
                    runner.as_ref(),
                    &rt.paths,
                    &dir,
                    rt.config.get().ports.dns,
                    &tlds,
                )?;
                done(msg!(
                    "Çözümleyici dosyaları silindi",
                    "The resolver files were deleted"
                ))
            })
            .await
        }
        StepId::UntrustCa => {
            let runner = ctx.state.runner.clone();
            crate::commands::blocking(move || untrust_every_anchor(runner.as_ref())).await
        }
        StepId::RemoveFirefoxPolicy => {
            let install_ctx = ctx.state.install_ctx();
            let runner = ctx.state.runner.clone();
            crate::commands::blocking(move || {
                crate::commands::ssl::remove_firefox_policy_blocking(
                    &install_ctx?,
                    runner.as_ref(),
                )?;
                done(msg!(
                    "Firefox policy'si geri alındı",
                    "The Firefox policy was undone"
                ))
            })
            .await
        }
        StepId::DisableLoginItem => (ctx.disable_login_item)().and_then(|_| {
            done(msg!(
                "Oturum açılışı kapatıldı",
                "Starting at login was turned off"
            ))
        }),
        StepId::RemovePathBlock => {
            let (home, rt) = (ctx.home.clone(), ctx.state.runtime());
            crate::commands::blocking(move || {
                let rt = rt?;
                crate::shell::path::disable(&home, rt.paths.root(), &rt.paths.shell_backups())?;
                done(msg!("PATH bloğu silindi", "The PATH block was deleted"))
            })
            .await
        }
        StepId::RemoveAppSupport => {
            let dir = ctx.app_support.clone();
            crate::commands::blocking(move || {
                remove_app_dir(
                    &dir,
                    "Application Support",
                    msg!("Ayar dosyası silindi", "The settings file was deleted"),
                )
            })
            .await
        }
        StepId::RemoveAppLogs => {
            let dir = ctx.app_logs.clone();
            crate::commands::blocking(move || {
                remove_app_dir(
                    &dir,
                    "Logs",
                    msg!("Loglar silindi", "The logs were deleted"),
                )
            })
            .await
        }
        StepId::RemoveRoot => {
            let state_options = options.clone();
            // `AppResult<Paths>`, not `Result<Paths, &AppError>`: `?` inside the closure needs
            // an owned error, and there is no `From<&AppError> for AppError`.
            let paths = ctx.state.runtime().map(|rt| rt.paths.clone());
            let home = ctx.home.clone();
            crate::commands::blocking(move || remove_root_in(&paths?, &home, &state_options)).await
        }
    };
    result_of(step, outcome)
}

/// Is the directory about to be emptied the one the confirm dialog named? They come from two
/// places — the plan's facts and `RuntimeCtx.paths` — and if they ever disagree the user
/// approved the deletion of some other folder, so nothing runs at all (review m3).
fn plan_matches_machine(ctx: &UninstallCtx<'_>) -> Result<(), Text> {
    let Ok(rt) = ctx.state.runtime() else {
        return Err(msg!(
            "StackPort kökü okunamadı; hiçbir şey yapılmadı",
            "The StackPort root could not be read; nothing was done"
        ));
    };
    match rt.paths.root() == ctx.facts.root {
        true => Ok(()),
        false => Err(msg!(
            "Onay ekranındaki klasör ({}) silinecek klasörle ({}) aynı değil; hiçbir şey yapılmadı",
            "The folder on the confirmation screen ({}) is not the one that would be deleted \
             ({}); nothing was done",
            ctx.facts.root.display(),
            rt.paths.root().display()
        )),
    }
}

/// [`run_all`] with `AppState::sites_ops` held for the **whole** run — what the guided
/// uninstall's job calls (review I2).
///
/// While the root is being emptied no renderer may write into it. `RemoveRoot` deletes every
/// site-owned file — `config/sites.json`, the per-site vhosts and their `custom/` folders, the
/// certificates, both backup trees — and `sites::service::commit` →
/// `services::configure::configure_all` re-creates exactly those. Task 12 gave the dialog a
/// "Gizle" control, so the user really can reach the Sites page mid-run: an `sites_add` that
/// slips in either makes the final `remove_dir` fail with `ENOTEMPTY` for files the user never
/// touched, or wins the race and leaves `config/` on disk under a checklist that says the folder
/// was deleted. An uninstall is terminal, so blocking every site mutation for its duration is
/// the right semantics, not a compromise.
///
/// Not re-entrant and it does not have to be: nothing under `uninstall/` takes this lock, every
/// step body goes through the plain `commands::blocking`, and `stop_everything` only touches
/// the supervisor and the DNS service.
pub async fn run_all_under_sites_lock(
    ctx: &UninstallCtx<'_>,
    steps: &[UninstallStep],
    options: &UninstallOptions,
    on_result: &(dyn Fn(&StepResult) + Sync),
) -> Vec<StepResult> {
    let _ops = ctx.state.sites_ops.lock().await;
    let results = run_all(ctx, steps, options, on_result).await;
    // Under the **same** guard (re-review Minor 3): dropping the runtime after the lock was
    // released left a window in which a `sites_add` queued on it could win, and re-create
    // `config/` in the folder the executor had just emptied — through a `ConfigStore` still
    // pointing into it.
    crate::commands::settings::finish_uninstall(ctx.state, &results);
    results
}

/// Runs every step in order, announcing each result through `on_result` as it lands.
///
/// **`+ Sync` on `on_result` (and on `UninstallCtx`'s two closure seams) is load-bearing, not
/// decoration** (item 23): this future is held across `.await`s and handed to
/// `tauri::async_runtime::spawn`, which needs it `Send` — and a `&T` is `Send` only when `T` is
/// `Sync`. Dropping the bound compiles here and fails at the spawn, a long way from the cause.
/// `run_tests.rs::the_whole_run_is_send_so_a_command_can_spawn_it` is what holds it.
pub async fn run_all(
    ctx: &UninstallCtx<'_>,
    steps: &[UninstallStep],
    options: &UninstallOptions,
    on_result: &(dyn Fn(&StepResult) + Sync),
) -> Vec<StepResult> {
    let root_step = || {
        steps
            .iter()
            .find(|s| s.id == StepId::RemoveRoot)
            .cloned()
            .unwrap_or_else(|| stop_services_step(&[]))
    };
    if let Err(message) = plan_matches_machine(ctx) {
        let result = refused(&root_step(), message);
        on_result(&result);
        return vec![result];
    }

    let mut out = Vec::new();
    // The stop sweep runs first whatever the caller handed over: a service that started between
    // the confirm dialog and this moment is not in that list, and deleting the root underneath
    // it is worse than a failed uninstall.
    let stop = steps
        .iter()
        .find(|s| s.id == StepId::StopServices)
        .cloned()
        .unwrap_or_else(|| stop_services_step(&ctx.facts.running_services));
    let stop_result = run_step(ctx, &stop, options).await;
    let root_allowed = remove_root_allowed(&stop_result);
    on_result(&stop_result);
    out.push(stop_result);

    // StackPort's own two directories are planned **after** the root and skipped when it did not
    // go (review M5): `RemoveAppSupport` holds `app.json`, the pointer the app needs to find the
    // root again, so a failed removal must stay retryable. Steps run in the order the planner
    // put them in, which is what makes the flag below arrive in time. A `Skipped` root is a root
    // that was already gone, so these two still run — there is nothing left to come back to.
    let mut root_failed = false;
    for step in steps.iter().filter(|s| s.id != StepId::StopServices) {
        let result = match (step.id, &root_allowed) {
            (StepId::RemoveRoot, Err(why)) => refused(step, why.clone()),
            (StepId::RemoveAppSupport | StepId::RemoveAppLogs, _) if root_failed => {
                skipped_because(step, ROOT_FAILED_SKIP)
            }
            _ => run_step(ctx, step, options).await,
        };
        if step.id == StepId::RemoveRoot {
            root_failed = result.status == StepStatus::Failed;
        }
        on_result(&result);
        out.push(result);
    }
    out
}

#[cfg(test)]
#[path = "run_remove_tests.rs"]
mod remove_tests;
#[cfg(test)]
#[path = "run_root_tests.rs"]
mod root_tests;
#[cfg(test)]
#[path = "run_steps_tests.rs"]
mod steps_tests;
#[cfg(test)]
#[path = "run_stop_tests.rs"]
mod stop_tests;
#[cfg(test)]
#[path = "run_testkit.rs"]
mod testkit;
#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;

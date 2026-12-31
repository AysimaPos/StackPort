//! The guided uninstall's **door**: the facts the confirm dialog is built from, and the guard
//! that decides whether a run may start at all. The run itself is [`super::uninstall_run`].
//!
//! Split out of [`super`] so both files stay under the size limit (CLAUDE.md §4.1). Nothing in
//! here reads `$HOME` or `/etc/resolver`: both arrive as parameters from the command layer, so a
//! unit test drives the whole gather against temp directories.
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::autostart::LoginItemState;
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::jobs::{JobInfo, JobManager};
use crate::core::paths::APP_IDENTIFIER;
use crate::core::state::{AppState, RuntimeCtx};
use crate::core::text::{msg, Pair};
use crate::dns::resolver::{resolver_state, ResolverState, BUILTIN_TLD};
use crate::process::cmd::CommandRunner;
use crate::services::runtime::ServiceStatus;
use crate::shell::path::BlockState;
use crate::uninstall::plan::UninstallFacts;
use crate::uninstall::run::unstopped;

/// The jobs drawer's kind for the guided uninstall. One named constant, used by the spawn **and**
/// by the single-flight guard below, so the two can never disagree about what counts as "an
/// uninstall is already running".
pub(crate) const UNINSTALL_JOB_KIND: &str = "uninstall";
/// Everything the fact gather reads, owned — `&AppState` cannot be moved into a
/// `spawn_blocking` closure and the gather touches the filesystem and `defaults`/`security`.
/// `statuses` is taken in async context, where it is a cheap in-memory read.
pub(crate) struct UninstallInputs {
    pub rt: Arc<RuntimeCtx>,
    pub runner: Arc<dyn CommandRunner>,
    pub statuses: Vec<ServiceStatus>,
    /// The user's home directory — always a parameter (Global Constraints).
    pub home: PathBuf,
    /// `/etc/resolver` in production; a scratch directory in tests.
    pub resolver_dir: PathBuf,
    pub login: LoginItemState,
}

/// StackPort's own two directories outside the root, derived from the `home` the caller passed
/// in rather than from `$HOME` (audit X15). The shapes match what `uninstall::run`'s
/// `remove_app_dir` insists on: `<home>/Library/<Application Support|Logs>/<identifier>`.
pub(crate) fn app_support_in(home: &Path) -> PathBuf {
    home.join("Library")
        .join("Application Support")
        .join(APP_IDENTIFIER)
}

pub(crate) fn app_logs_in(home: &Path) -> PathBuf {
    home.join("Library").join("Logs").join(APP_IDENTIFIER)
}

impl UninstallInputs {
    pub(crate) fn of(
        state: &AppState,
        home: PathBuf,
        resolver_dir: PathBuf,
        login: LoginItemState,
    ) -> AppResult<Self> {
        Ok(Self {
            rt: state.runtime()?,
            runner: state.runner.clone(),
            // A machine with no supervisor yet has nothing running to stop; that is a fact, not
            // a reason to refuse the dialog.
            statuses: crate::commands::services::all_statuses(state).unwrap_or_default(),
            home,
            resolver_dir,
            login,
        })
    }
}

/// What the confirm dialog shows, and what the executor is then held to: `run_all` refuses
/// everything when the root in here is not the root the app is actually running on.
pub(crate) fn uninstall_facts_blocking(input: &UninstallInputs) -> AppResult<UninstallFacts> {
    let paths = &input.rt.paths;
    let config = input.rt.config.get();
    // Only the TLDs whose file is provably ours (`Ok` or `Stale`) — a `Foreign` one belongs to
    // some other tool and StackPort never removes it.
    let resolver_tlds = config
        .tlds
        .iter()
        .filter(|tld| *tld != BUILTIN_TLD)
        .filter(|tld| {
            matches!(
                resolver_state(&input.resolver_dir, tld, config.ports.dns),
                ResolverState::Ok | ResolverState::Stale { .. }
            )
        })
        .cloned()
        .collect();
    let ca_path = paths.ssl_ca_cert();
    // A Firefox policy that cannot be read is not a reason to refuse the uninstall: the step is
    // simply not planned, and the log says why.
    let firefox_policy = crate::ssl::firefox::read_policy(
        input.runner.as_ref(),
        &ca_path,
        crate::ssl::firefox::firefox_installed(),
    )
    .map(|policy| policy.ca_installed)
    .unwrap_or_else(|e| {
        log::warn!("uninstall: the Firefox policy could not be read: {e}");
        false
    });
    let path_files = crate::shell::path::status(&input.home, paths.root())
        .into_iter()
        .filter(|file| matches!(file.state, BlockState::Ok | BlockState::Stale { .. }))
        .map(|file| file.path)
        .collect();
    Ok(UninstallFacts {
        root: paths.root().to_path_buf(),
        running_services: unstopped(&input.statuses),
        resolver_tlds,
        ca_present: ca_path.is_file(),
        firefox_policy,
        login_item_enabled: input.login.enabled,
        path_files,
        app_support: app_support_in(&input.home),
        app_logs: app_logs_in(&input.home),
        www_entries: std::fs::read_dir(paths.www())
            .map(|entries| entries.flatten().count())
            .unwrap_or(0),
    })
}

/// What the user has to do about any of the refusals below.
const WAIT_HINT: Pair = Pair(
    "İşler panelinden bitmesini bekle",
    "Wait for it to finish in the Jobs panel",
);

/// The action names [`guard_uninstall_can_start`] puts into "Bir iş çalışırken {what} yapılamaz"
/// (re-review Minor 1). The guard protects more than the uninstall now, and a user who clicked
/// "Sistem kurulumunu yeniden çalıştır" while a package was installing must not be told about an
/// uninstall they never asked for.
pub(crate) const UNINSTALL_ACTION: Pair = Pair("kaldırma", "Uninstalling");
pub(crate) const RERUN_SETUP_ACTION: Pair =
    Pair("kurulumu yeniden çalıştırma", "Running the setup again");

/// May an uninstall start right now? Only when the jobs drawer is idle.
///
/// Two races, one rule (Task 12 review, fix rounds 2 and 3). The confirm dialog can be dismissed
/// and reopened while the first run is still deleting the tree, and `JobManager` has no
/// single-flight of its own — two `run_all`s racing over the same root would each report failures
/// for files the other already took. And an **install** job is worse: it downloads and extracts
/// *into* the root the uninstall is emptying, and the uninstall's own `StopServices` step stops
/// daemons, not jobs, so nothing else would stop it.
///
/// The uninstall's own kind is checked first, so the message names what is actually in the way
/// rather than the generic "a job is running" — that branch's wording is the same whoever
/// called. On the other branch `what` names the action the **user** took
/// ([`UNINSTALL_ACTION`], [`RERUN_SETUP_ACTION`]). The ids travel in `details`
/// (English/technical, CLAUDE.md §4.3) so the jobs drawer can point at them; `message` and
/// `hint` are the toast.
pub(crate) fn guard_uninstall_can_start(jobs: &JobManager, what: Pair) -> AppResult<()> {
    let unfinished: Vec<JobInfo> = jobs
        .list()
        .into_iter()
        .filter(|job| !job.status.is_finished())
        .collect();
    if unfinished.is_empty() {
        return Ok(());
    }
    if let Some(mine) = unfinished.iter().find(|job| job.kind == UNINSTALL_JOB_KIND) {
        return Err(AppError::new(
            ErrorKind::Conflict,
            msg!(
                "Kaldırma zaten çalışıyor",
                "The uninstall is already running"
            ),
        )
        .hint(WAIT_HINT)
        .details(format!("uninstall job {} is still running", mine.id)));
    }
    let ids: Vec<&str> = unfinished.iter().map(|job| job.id.as_str()).collect();
    Err(AppError::new(
        ErrorKind::Conflict,
        msg!(
            "Bir iş çalışırken {what} yapılamaz",
            "{what} is not possible while a job is running"
        ),
    )
    .hint(WAIT_HINT)
    .details(format!("running jobs: {}", ids.join(", "))))
}

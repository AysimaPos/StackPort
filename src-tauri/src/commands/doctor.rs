//! The System Doctor page's IPC layer: one read-only pass over the machine, and the nine
//! one-click fixes — every one of which calls code that already exists.
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use tauri::State;

use super::{blocking, blocking_under_sites_lock};
use crate::core::config::AppConfig;
use crate::core::errors::AppResult;
use crate::core::paths::Paths;
use crate::core::state::AppState;
use crate::core::text::Text;
use crate::dns::resolver::RESOLVER_DIR;
use crate::doctor::{self, DoctorCtx, Finding, FixId, SeverityCounts};
use crate::process::cmd::CommandRunner;
use crate::services::runtime::ServiceStatus;
use crate::ssl::leaf::DEFAULT_CERT;

/// The system doctor's wire type. Named apart from `commands::sites_doctor::DoctorReport`, which
/// already owns that name on both sides of the IPC boundary (controller ruling Q1).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemDoctorReport {
    pub findings: Vec<Finding>,
    pub counts: SeverityCounts,
    /// RFC 3339, local time — the page shows when it last looked.
    pub checked_at: String,
}

/// What the doctor needs that is cheap to read: taken in async context and then **moved** into
/// the blocking closure, because `DoctorCtx` is entirely borrows and cannot be built outside it
/// (audit X12). The three directories are parameters so a test never reaches the real `$HOME`,
/// `/etc/resolver` or `/`.
pub(crate) struct DoctorSeed {
    pub paths: Paths,
    pub config: AppConfig,
    pub runner: Arc<dyn CommandRunner>,
    pub statuses: Vec<ServiceStatus>,
    pub resolver_dir: PathBuf,
    pub home: PathBuf,
    pub system_root: PathBuf,
    /// Where `brew` might live, and where Firefox would be. Fields rather than constants
    /// (review I5), derived from `system_root` so the running app gets `/opt/homebrew/bin/brew`
    /// and `/Applications/Firefox.app` while a test gets paths under its own temp root that do
    /// not exist. `Path::join` throws an absolute base away, which is why both constants
    /// underneath are relative.
    pub brew: Vec<PathBuf>,
    pub firefox_app: PathBuf,
}

/// The seed plus the four values that cost a filesystem read to work out. Built by
/// [`DoctorSeed::gather`], which therefore has to run on `spawn_blocking` too.
pub(crate) struct DoctorInputs {
    seed: DoctorSeed,
    cert_names: Vec<String>,
    sites_error: Option<Text>,
    site_paths: Vec<PathBuf>,
    disk_free_bytes: u64,
    https_rendered: bool,
}

impl DoctorSeed {
    pub(crate) fn of(
        state: &AppState,
        resolver_dir: PathBuf,
        home: PathBuf,
        system_root: PathBuf,
    ) -> AppResult<Self> {
        let rt = state.runtime()?;
        Ok(Self {
            config: rt.config.get(),
            paths: rt.paths.clone(),
            runner: state.runner.clone(),
            // In-memory, and taken here rather than inside the closure so the report describes
            // the services as the rest of the app sees them.
            statuses: super::services::all_statuses(state)?,
            resolver_dir,
            home,
            brew: crate::doctor::brew_candidates(&system_root),
            firefox_app: crate::doctor::firefox_app_in(&system_root),
            system_root,
        })
    }

    /// Reads `sites.json`, asks `df` and looks at the rendered nginx layout — blocking work, so
    /// this is called inside the `spawn_blocking` closure the seed was moved into.
    pub(crate) fn gather(self) -> DoctorInputs {
        // `_default` plus the domains of sites that really came out of `store::load` (already
        // validated on load): `cert_names` feeds `paths.ssl_site_leaf(name)` unvalidated, so
        // nothing else may ever be put in it (addendum A8).
        let mut cert_names = vec![DEFAULT_CERT.to_string()];
        // The same single load also yields the project folders the stale-temp fact looks in, so
        // `sites.json` is parsed once per pass and the two cannot describe different site sets
        // (fix round 1, M7).
        let mut site_paths: Vec<PathBuf> = Vec::new();
        let sites_error = match crate::sites::store::load(&self.paths) {
            Ok(sites) => {
                for site in sites {
                    cert_names.push(site.domain);
                    site_paths.push(site.path);
                }
                None
            }
            Err(e) => Some(e.message),
        };
        DoctorInputs {
            disk_free_bytes: super::system::disk_free_bytes(self.paths.root()),
            https_rendered: crate::nginx::conf::https_layout(&self.paths, self.config.ports.https)
                .is_some(),
            cert_names,
            sites_error,
            site_paths,
            seed: self,
        }
    }
}

impl DoctorInputs {
    pub(crate) fn ctx(&self) -> DoctorCtx<'_> {
        DoctorCtx {
            paths: &self.seed.paths,
            config: &self.seed.config,
            runner: self.seed.runner.as_ref(),
            statuses: &self.seed.statuses,
            resolver_dir: &self.seed.resolver_dir,
            home: &self.seed.home,
            system_root: &self.seed.system_root,
            brew: &self.seed.brew,
            firefox_app: &self.seed.firefox_app,
            cert_names: self.cert_names.clone(),
            sites_error: self.sites_error.clone(),
            site_paths: self.site_paths.clone(),
            disk_free_bytes: self.disk_free_bytes,
            https_rendered: self.https_rendered,
        }
    }
}

/// The eight one-click fixes live next door, so this file stays under the size limit
/// (CLAUDE.md §4.1); `run_fix` is private to the pair and reached only through [`fix_checked`].
#[path = "doctor_fix.rs"]
mod fixes_dispatch;
use fixes_dispatch::run_fix;

/// Gather → judge → count. Never fails and never panics: the doctor must not be the reason the
/// app looks broken.
pub(crate) fn report_blocking(inputs: &DoctorInputs) -> SystemDoctorReport {
    let findings = doctor::run(&doctor::gather(&inputs.ctx()));
    SystemDoctorReport {
        counts: doctor::counts(&findings),
        findings,
        checked_at: chrono::Local::now().to_rfc3339(),
    }
}

/// One read-only pass. Takes **no** lock: `doctor::gather` writes nothing.
pub(crate) async fn report_checked(
    state: &AppState,
    home: &Path,
    resolver_dir: &Path,
    system_root: &Path,
) -> AppResult<SystemDoctorReport> {
    let seed = DoctorSeed::of(
        state,
        resolver_dir.to_path_buf(),
        home.to_path_buf(),
        system_root.to_path_buf(),
    )?;
    blocking(move || Ok(report_blocking(&seed.gather()))).await
}

/// One fix, then a fresh report — the re-gather is read-only and runs **after** the guard a
/// locked arm took has been dropped, so the lock is never held twice on one call.
pub(crate) async fn fix_checked(
    state: &AppState,
    fix: FixId,
    key: Option<String>,
    home: &Path,
    resolver_dir: &Path,
    system_root: &Path,
) -> AppResult<SystemDoctorReport> {
    run_fix(state, fix, key, home, resolver_dir, system_root).await?;
    report_checked(state, home, resolver_dir, system_root).await
}

#[tauri::command]
pub async fn doctor_run(state: State<'_, AppState>) -> AppResult<SystemDoctorReport> {
    report_checked(
        &state,
        &crate::core::paths::home(),
        Path::new(RESOLVER_DIR),
        Path::new("/"),
    )
    .await
}

#[tauri::command]
pub async fn doctor_fix(
    state: State<'_, AppState>,
    fix: FixId,
    key: Option<String>,
) -> AppResult<SystemDoctorReport> {
    fix_checked(
        &state,
        fix,
        key,
        &crate::core::paths::home(),
        Path::new(RESOLVER_DIR),
        Path::new("/"),
    )
    .await
}

#[cfg(test)]
#[path = "doctor_fix_tests.rs"]
mod fix_tests;
#[cfg(test)]
#[path = "doctor_run_tests.rs"]
mod run_tests;

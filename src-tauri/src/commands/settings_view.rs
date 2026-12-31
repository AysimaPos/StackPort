//! The Settings page's read model: what one view carries, and how it is assembled.
//!
//! Split out of [`super`] so both files stay under the size limit (CLAUDE.md §4.1), and
//! re-exported by it — `commands::settings::SettingsView` stays the path everything else uses.
use std::path::Path;
use std::sync::Arc;

use serde::Serialize;

use crate::autostart::LoginItemState;
use crate::core::config::AppConfig;
use crate::core::errors::AppResult;
use crate::core::restartflag::config_newer_than_start;
use crate::core::state::{AppState, RuntimeCtx};
use crate::installer::manifest::Manifest;
use crate::process::supervisor::Supervisor;
use crate::services::configure::installed_php_series;
use crate::services::mysql::installed_mysql_for;
use crate::services::registry::Registry;
use crate::services::series_of;
use crate::settings::apply::PendingConsequence;
use crate::settings::consequences::{Consequence, ConsequenceKind};
use crate::shell::path::FileStatus;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageSummary {
    pub id: String,
    pub name: String,
    /// Every version of this package that is installed right now.
    pub installed: Vec<String>,
    /// The manifest's default version — what "kurulu en yeni sürüm" is measured against.
    pub latest: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    /// Always redacted: `mysql.rootPassword` is `""` on the wire, whatever is stored.
    pub config: AppConfig,
    pub root_path: String,
    pub www_path: String,
    pub app_version: String,
    /// Whether a MySQL root password is set at all — the only thing the page learns about it.
    pub has_root_password: bool,
    pub login_item: LoginItemState,
    pub path_integration: Vec<FileStatus>,
    pub php_series: Vec<String>,
    pub packages: Vec<PackageSummary>,
    /// The live `my.cnf` is newer than the running mysqld, so the server is serving an older
    /// configuration than the one on disk. Survives a page reload, unlike a React banner.
    pub restart_required: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSaveResult {
    pub view: SettingsView,
    /// The consequences that were actually **executed** — planned against the facts as they were
    /// *after* the save (controller ruling Q4). The list `settings_preview` returns is for the
    /// confirm modal only and may differ if the machine moved in between.
    pub consequences: Vec<Consequence>,
    pub applied: Vec<ConsequenceKind>,
    /// What did not happen, and why. A cancelled password dialog lands here with
    /// `cancelled: true`; so does anything the executor deliberately left to the user.
    pub pending: Vec<PendingConsequence>,
}

/// The MySQL root password never leaves the backend (Plan 03 backlog): every `AppConfig` that
/// crosses the IPC boundary goes through here first.
pub(crate) fn redact(mut config: AppConfig) -> AppConfig {
    config.mysql.root_password = String::new();
    config
}

/// Everything a view is assembled from, owned — `&AppState` cannot be moved into a
/// `spawn_blocking` closure, and the assembly reads the filesystem (the package catalog and the
/// user's shell files), so it must not run on the async runtime (CLAUDE.md §4.3).
pub(crate) struct ViewSources {
    pub rt: Arc<RuntimeCtx>,
    pub registry: Arc<Registry>,
    pub manifest: Arc<Manifest>,
    /// `None` only before the root is known; the restart flag is then simply `false`.
    pub supervisor: Option<Arc<Supervisor>>,
}

impl ViewSources {
    pub(crate) fn of(state: &AppState) -> AppResult<Self> {
        Ok(Self {
            rt: state.runtime()?,
            registry: state.registry.clone(),
            manifest: state.manifest(),
            supervisor: state.supervisor().ok(),
        })
    }
}

/// True when the live `my.cnf` of the active series was modified after the mysqld that is
/// running started. Every unknown answers `false` — `config_newer_than_start` already treats a
/// missing `started_at` (nothing running) that way.
fn mysql_restart_required(src: &ViewSources, config: &AppConfig) -> bool {
    let Some(installed) =
        installed_mysql_for(&src.rt.paths, config.mysql.active_version.as_deref())
    else {
        return false;
    };
    let series = series_of(&installed.version, installed.series.as_deref());
    let started_at = src
        .supervisor
        .as_ref()
        .and_then(|sup| sup.status(&format!("mysql-{series}")))
        .and_then(|status| status.started_at);
    config_newer_than_start(&src.rt.paths.mysql_cnf(&series), started_at.as_deref())
}

/// `login` and `app_version` are parameters because both come from the `AppHandle`, which a
/// `…_blocking` body must not hold; `home` is one so a test never reaches the real home
/// directory (Global Constraints).
pub(crate) fn view_blocking(
    src: &ViewSources,
    app_version: &str,
    home: &Path,
    login: LoginItemState,
) -> AppResult<SettingsView> {
    let config = src.rt.config.get();
    let packages = src
        .registry
        .catalog(&src.manifest, &src.rt.paths, None)
        .into_iter()
        .map(|entry| PackageSummary {
            id: entry.id,
            name: entry.name,
            installed: entry
                .versions
                .iter()
                .filter(|v| v.installed)
                .map(|v| v.version.clone())
                .collect(),
            latest: entry
                .versions
                .iter()
                .find(|v| v.is_default)
                .map(|v| v.version.clone()),
        })
        .collect();
    Ok(SettingsView {
        root_path: src.rt.paths.root().display().to_string(),
        www_path: src.rt.paths.www().display().to_string(),
        app_version: app_version.to_string(),
        has_root_password: !config.mysql.root_password.is_empty(),
        login_item: login,
        path_integration: crate::shell::path::status(home, src.rt.paths.root()),
        php_series: installed_php_series(&src.rt.paths),
        packages,
        restart_required: mysql_restart_required(src, &config),
        // Last, so everything above still sees the real password.
        config: redact(config),
    })
}

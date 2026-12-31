//! The MySQL page's IPC surface: the DTOs it returns, the `#[tauri::command]` wrappers
//! `generate_handler!` registers, and the few facts every family of commands needs (which
//! series is active, whether its supervisor slot is running, how to get onto a blocking
//! thread). The work itself lives one file per command family:
//!
//! - [`view`] — everything the page shows
//! - [`saves`] — the form and the raw my.cnf editor
//! - [`passwords`] — the root password change and reset
//! - [`databases`] — the list/create/drop trio
//!
//! The split only moved code: every `commands::mysql::…` path callers and `lib.rs` use is
//! unchanged, because the `#[tauri::command]` wrappers and the DTOs stayed here.
mod databases;
mod passwords;
mod saves;
mod view;

use databases::{
    create_database_blocking, databases_blocking, drop_database_blocking, ensure_running,
};
use passwords::{change_root_password_checked, reset_root_password_checked};
use saves::{finish, save_cnf_blocking, save_settings_blocking};
use view::view_blocking;

use serde::Serialize;
use tauri::State;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::events::SETTINGS_CHANGED;
use crate::core::paths::Paths;
use crate::core::state::AppState;
use crate::core::text::{msg, Text};
use crate::installer::steps::InstallCtx;
use crate::mysql::admin::{
    bins_for, change_root_password, create_database, databases, datadir_size, drop_database,
    env_snippet, reset_root_password, DatabaseInfo,
};
use crate::mysql::cnf::{read_port_in, read_settings, MysqlSettings};
use crate::mysql::editing::{read_cnf, save_cnf, save_settings};
use crate::services::configure::configure_all;
use crate::services::mysql::installed_mysql_for;
use crate::services::runtime::ServiceState;
use crate::services::series_of;
use crate::services::traits::InstalledVersion;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MysqlConnection {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password_set: bool,
    pub socket: String,
    pub env_snippet: String,
}

/// A running server's database listing failed for a reason the user should see, instead of the
/// page silently telling them to "start MySQL" right under a status card that already says it's
/// running (review I4). Never carries `AppError::details` — that can hold raw client/server
/// output.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewError {
    pub message: Text,
    pub hint: Option<Text>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MysqlView {
    pub installed: bool,
    pub series: Option<String>,
    pub version: Option<String>,
    pub running: bool,
    pub port: u16,
    pub data_dir_size: u64,
    pub connection: MysqlConnection,
    pub cnf_path: String,
    pub cnf: String,
    pub settings: MysqlSettings,
    /// `Some` only when `running` and the admin client could actually reach the server.
    pub databases: Option<Vec<DatabaseInfo>>,
    /// `Some` only when `running` and the listing failed (`databases` is then `None`); `None`
    /// otherwise, including whenever `databases` succeeded or the server wasn't running.
    pub databases_error: Option<ViewError>,
    pub phpmyadmin_url: Option<String>,
    /// The live `my.cnf` is newer than the mysqld that is running, so the server is still using
    /// the previous configuration. Derived from the file's mtime and the supervisor's
    /// `started_at`, which is what makes it survive a page reload — unlike
    /// [`MysqlSaveResult::restart_required`], which only means "this save needs a restart".
    pub restart_required: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MysqlSaveResult {
    pub view: MysqlView,
    pub output: String,
    pub restart_required: bool,
}

fn service_id(series: &str) -> String {
    format!("mysql-{series}")
}

/// The active series' supervisor slot is actually `Running` — not still starting or stopping.
/// This is the "running" the view and the database commands' not-running gate agree on; the
/// broader Starting|Running|Stopping notion (`Supervisor::is_running`) is used only for the
/// reset-password conflict check, where anything short of fully `Stopped` is unsafe to reuse
/// the socket for.
fn is_running(state: &AppState, series: &str) -> bool {
    state
        .supervisor()
        .map(|s| {
            s.status(&service_id(series))
                .map(|st| st.state == ServiceState::Running)
                .unwrap_or(false)
        })
        .unwrap_or(false)
}

/// `config.mysql.active_version` as a series a path may be built from, or `None`.
///
/// `config.json` is a file the user can edit, so the stored value is checked before it is used
/// for anything: a `../`, a slash or a stray newline in there would otherwise travel straight
/// into `config/mysql/<series>/my.cnf`. An invalid value is dropped (and logged) rather than
/// refused, so a poisoned setting degrades to "no preference" — `installed_mysql_for` then
/// picks the newest installed series and the page still works.
fn configured_series(ctx: &InstallCtx) -> Option<String> {
    let configured = ctx.config.get().mysql.active_version?;
    if configured.is_empty() {
        return None;
    }
    match crate::mysql::validate::validate_series(&configured) {
        Ok(()) => Some(configured),
        Err(e) => {
            log::warn!("mysql: ignoring config.mysql.active_version {configured:?}: {e}");
            None
        }
    }
}

/// The active series (per `config.mysql.active_version`, else the newest installed one), or
/// `None` when no MySQL is installed at all.
fn active_series(ctx: &InstallCtx) -> Option<String> {
    installed_mysql_for(&ctx.paths, configured_series(ctx).as_deref())
        .map(|i| series_of(&i.version, i.series.as_deref()))
}

/// The active installed version together with its series — `NotInstalled` otherwise.
fn active(ctx: &InstallCtx) -> AppResult<(InstalledVersion, String)> {
    let installed =
        installed_mysql_for(&ctx.paths, configured_series(ctx).as_deref()).ok_or_else(|| {
            AppError::new(
                ErrorKind::NotInstalled,
                msg!("MySQL kurulu değil", "MySQL is not installed"),
            )
        })?;
    let series = series_of(&installed.version, installed.series.as_deref());
    // A series read off the filesystem, not off the config — but it still ends up in a path, so
    // it is checked here too rather than trusted because of where it came from.
    crate::mysql::validate::validate_series(&series)?;
    Ok((installed, series))
}

fn connection(port: u16, password: &str, paths: &Paths) -> MysqlConnection {
    MysqlConnection {
        host: "127.0.0.1".to_string(),
        port,
        user: "root".to_string(),
        password_set: !password.is_empty(),
        socket: paths.mysql_sock().display().to_string(),
        env_snippet: env_snippet(port, password),
    }
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

async fn current_view(state: &AppState) -> AppResult<MysqlView> {
    let ctx = state.install_ctx()?;
    let series = active_series(&ctx);
    let running = series
        .as_deref()
        .map(|s| is_running(state, s))
        .unwrap_or(false);
    // The slot's own start time, for the standing "restart required" flag. Read here because
    // `view_blocking` runs on `spawn_blocking` and cannot hold the supervisor.
    let started_at = series
        .as_deref()
        .and_then(|s| state.supervisor().ok()?.status(&service_id(s)))
        .and_then(|status| status.started_at);
    blocking(move || view_blocking(&ctx, running, started_at.as_deref())).await
}

#[tauri::command]
pub async fn mysql_get_view(state: State<'_, AppState>) -> AppResult<MysqlView> {
    current_view(&state).await
}

#[tauri::command]
pub async fn mysql_save_settings(
    state: State<'_, AppState>,
    settings: MysqlSettings,
) -> AppResult<MysqlSaveResult> {
    let ctx = state.install_ctx()?;
    let output = blocking(move || save_settings_blocking(&ctx, &settings)).await?;
    finish(&state, output).await
}

#[tauri::command]
pub async fn mysql_save_cnf(
    state: State<'_, AppState>,
    text: String,
) -> AppResult<MysqlSaveResult> {
    let ctx = state.install_ctx()?;
    let output = blocking(move || save_cnf_blocking(&ctx, &text)).await?;
    finish(&state, output).await
}

#[tauri::command]
pub async fn mysql_change_root_password(
    state: State<'_, AppState>,
    current: String,
    new: String,
) -> AppResult<MysqlView> {
    change_root_password_checked(&state, current, new).await
}

#[tauri::command]
pub async fn mysql_reset_root_password(
    state: State<'_, AppState>,
    new: String,
) -> AppResult<MysqlView> {
    reset_root_password_checked(&state, new).await
}

#[tauri::command]
pub async fn mysql_databases(state: State<'_, AppState>) -> AppResult<Vec<DatabaseInfo>> {
    let ctx = state.install_ctx()?;
    ensure_running(&state, &ctx)?;
    blocking(move || databases_blocking(&ctx)).await
}

#[tauri::command]
pub async fn mysql_create_database(
    state: State<'_, AppState>,
    name: String,
) -> AppResult<Vec<DatabaseInfo>> {
    let ctx = state.install_ctx()?;
    ensure_running(&state, &ctx)?;
    blocking(move || create_database_blocking(&ctx, &name)).await
}

#[tauri::command]
pub async fn mysql_drop_database(
    state: State<'_, AppState>,
    name: String,
) -> AppResult<Vec<DatabaseInfo>> {
    let ctx = state.install_ctx()?;
    ensure_running(&state, &ctx)?;
    blocking(move || drop_database_blocking(&ctx, &name)).await
}

#[cfg(test)]
#[path = "../mysql_password_tests.rs"]
mod password_tests;
#[cfg(test)]
#[path = "../mysql_settings_tests.rs"]
mod settings_tests;
#[cfg(test)]
#[path = "../mysql_view_tests.rs"]
mod view_tests;

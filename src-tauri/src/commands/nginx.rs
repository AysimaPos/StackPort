use std::path::PathBuf;

use serde::Serialize;
use tauri::State;

use super::{blocking, blocking_under_sites_lock, reload_nginx_and_log};
use crate::core::config::NginxSettings;
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::events::SETTINGS_CHANGED;
use crate::core::paths::Paths;
use crate::core::state::AppState;
use crate::core::text::msg;
use crate::installer::steps::InstallCtx;
use crate::nginx::editing::{
    custom_http_path, generated_files, read_custom_http, save_custom_http, GeneratedFile,
};
use crate::nginx::validate::nginx_test;
use crate::services::configure::save_nginx_settings;
use crate::services::nginx::{installed_nginx, NGINX_BIN, NGINX_ID};

/// `nginx -t` against the generated configuration. The install lookup walks `services/nginx/`
/// and reads a marker per version, so it runs on the blocking pool with the `nginx -t` it feeds
/// rather than on a runtime worker thread (CLAUDE.md §4.3).
pub(crate) async fn test_config(state: &AppState) -> AppResult<String> {
    let paths = state.runtime()?.paths.clone();
    blocking(move || {
        let nginx = installed_nginx(&paths).ok_or_else(|| {
            AppError::new(
                ErrorKind::NotInstalled,
                msg!("Nginx kurulu değil", "Nginx is not installed"),
            )
        })?;
        nginx_test(&paths, &nginx.path.join(NGINX_BIN))
    })
    .await
}

#[tauri::command]
pub async fn nginx_test_config(state: State<'_, AppState>) -> AppResult<String> {
    test_config(&state).await
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NginxConfigView {
    pub settings: NginxSettings,
    pub http_port: u16,
    pub installed: bool,
    pub running: bool,
    pub custom_path: String,
    pub custom_http: String,
    pub generated: Vec<GeneratedFile>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NginxSaveResult {
    pub view: NginxConfigView,
    pub output: String,
    /// "`nginx -t` passed and SIGHUP was delivered", not "nginx is now serving this": nginx
    /// applies a reload asynchronously (~250 ms), so a probe right after this comes back `true`
    /// can still reach the old workers. `false` simply means nothing was running to reload.
    pub reloaded: bool,
    pub reload_error: Option<AppError>,
}

fn nginx_bin(paths: &Paths) -> Option<PathBuf> {
    installed_nginx(paths).map(|n| n.path.join(NGINX_BIN))
}

/// Blocking body of `nginx_get_config`.
pub(crate) fn view_blocking(
    ctx: &InstallCtx,
    installed: bool,
    running: bool,
) -> AppResult<NginxConfigView> {
    let config = ctx.config.get();
    Ok(NginxConfigView {
        settings: config.nginx,
        http_port: config.ports.http,
        installed,
        running,
        custom_path: custom_http_path(&ctx.paths).display().to_string(),
        custom_http: read_custom_http(&ctx.paths)?,
        generated: if installed {
            generated_files(&ctx.paths)?
        } else {
            Vec::new()
        },
    })
}

/// The `(reloaded, reload_error)` pair one save reports, from the two things that can go wrong
/// after the settings are already on disk (ruling A2-1: `reload_error` is the single signal, and
/// the error travels with its own `kind` and message — nothing is normalised here).
///
/// A render that failed answers on its own: nothing new reached `config/nginx/`, so there is
/// nothing for a reload to pick up, and reloading would only hand nginx the half-written tree.
/// Its `kind` is `configInvalid` when the candidate itself was rejected; a reload failure carries
/// whatever the supervisor raised. That difference is how the frontend tells the two apart.
fn save_signal(
    render_error: Option<AppError>,
    reload: AppResult<bool>,
) -> (bool, Option<AppError>) {
    match (render_error, reload) {
        (Some(e), _) => (false, Some(e)),
        (None, Ok(reloaded)) => (reloaded, None),
        (None, Err(e)) => (false, Some(e)),
    }
}

async fn finish(
    state: &AppState,
    output: String,
    render_error: Option<AppError>,
) -> AppResult<NginxSaveResult> {
    // A render that failed is the answer on its own; only a rendered tree is worth a reload.
    let reload = match render_error {
        Some(_) => Ok(false),
        None => reload_nginx_and_log(state, "the nginx settings save").await,
    };
    let (reloaded, reload_error) = save_signal(render_error, reload);
    let ctx = state.install_ctx()?;
    let running = state
        .supervisor()
        .map(|s| s.is_running(NGINX_ID))
        .unwrap_or(false);
    // `installed_nginx` reads `services/nginx/`; it belongs on the blocking pool with the view
    // it feeds, not on the async runtime (CLAUDE.md §4.3).
    let view = blocking(move || {
        let installed = installed_nginx(&ctx.paths).is_some();
        view_blocking(&ctx, installed, running)
    })
    .await?;
    Ok(NginxSaveResult {
        view,
        output,
        reloaded,
        reload_error,
    })
}

#[tauri::command]
pub async fn nginx_get_config(state: State<'_, AppState>) -> AppResult<NginxConfigView> {
    let ctx = state.install_ctx()?;
    let running = state
        .supervisor()
        .map(|s| s.is_running(NGINX_ID))
        .unwrap_or(false);
    blocking(move || {
        let installed = installed_nginx(&ctx.paths).is_some();
        view_blocking(&ctx, installed, running)
    })
    .await
}

/// `save_nginx_settings` ends in `configure_all`, which prunes site-owned files — so the save
/// runs under `sites_ops` (review I1). The reload in `finish` afterwards needs no lock.
pub(crate) async fn save_settings(
    state: &AppState,
    settings: NginxSettings,
) -> AppResult<NginxSaveResult> {
    let ctx = state.install_ctx()?;
    let outcome = blocking_under_sites_lock(&state.sites_ops, move || {
        let bin = nginx_bin(&ctx.paths);
        save_nginx_settings(&ctx, bin.as_deref(), &settings)
    })
    .await?;
    state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
    finish(state, outcome.output, outcome.render_error).await
}

#[tauri::command]
pub async fn nginx_save_settings(
    state: State<'_, AppState>,
    settings: NginxSettings,
) -> AppResult<NginxSaveResult> {
    save_settings(&state, settings).await
}

#[tauri::command]
pub async fn nginx_save_custom_http(
    state: State<'_, AppState>,
    text: String,
) -> AppResult<NginxSaveResult> {
    let ctx = state.install_ctx()?;
    let output = tokio::task::spawn_blocking(move || {
        let bin = nginx_bin(&ctx.paths).ok_or_else(|| {
            AppError::new(
                ErrorKind::NotInstalled,
                msg!("Nginx kurulu değil", "Nginx is not installed"),
            )
        })?;
        let settings = ctx.config.get().nginx;
        save_custom_http(&ctx.paths, &bin, &settings, &text)
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))??;
    // `save_custom_http` validates before it writes and renders nothing afterwards, so there is
    // no persist/render split here to report — the reload is the only thing that can still fail.
    finish(&state, output, None).await
}

#[cfg(test)]
#[path = "nginx_tests.rs"]
mod tests;

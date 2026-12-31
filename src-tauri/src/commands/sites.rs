//! The Sites IPC commands (Plan 05, Task 8): the add/update/remove pipeline and every
//! `#[tauri::command]` the page calls. A thin controller — the rules live in `sites::{service,
//! store, validate, detect, model}`, the DTOs and the facts behind them in
//! [`super::sites_view`], the doctor in [`super::sites_doctor`] and the `.env` helper in
//! [`super::sites_env`]; this layer only sequences them and talks to the supervisor.
use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

use super::blocking;
use super::sites_doctor::{report_for, DoctorReport};
use super::sites_view::{
    detect_blocking, fallback_php, is_running, mysql_running_blocking, site_view, view_blocking,
    SiteView, SitesView,
};
use crate::core::errors::{AppError, AppResult};
use crate::core::events::SITES_CHANGED;
use crate::core::paths::Paths;
use crate::core::state::AppState;
use crate::core::text::msg;
use crate::installer::steps::InstallCtx;
use crate::services::configure::installed_php_series;
use crate::services::nginx::NGINX_ID;
use crate::services::runtime::ServiceState;
use crate::sites::detect::Detection;
use crate::sites::model::{effective_series, Site, SiteForm};
use crate::sites::service;

/// What a save returned: the stored site, a fresh doctor pass over it, and `nginx_reloaded` —
/// which means "`nginx -t` passed and SIGHUP was delivered to a running nginx", NOT "nginx is
/// already serving the new configuration": the graceful reload is asynchronous (~250 ms), so
/// anything that asserts post-reload behaviour has to poll. A failed reload is reported here
/// rather than as a failed save — the site is already on disk either way (spec §3.4 step 4).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveResult {
    pub site: SiteView,
    pub report: DoctorReport,
    pub nginx_reloaded: bool,
}

/// The supervisor ids a freshly added site needs, php-fpm before nginx (spec §3.4 step 4).
fn services_for(ctx: &InstallCtx, site: &Site) -> Vec<String> {
    let config = ctx.config.get();
    let php_series = installed_php_series(&ctx.paths);
    let mut ids = Vec::new();
    if let Some(series) = effective_series(
        site,
        &php_series,
        fallback_php(&config, &php_series).as_deref(),
    ) {
        ids.push(format!("php-{series}"));
    }
    ids.push(NGINX_ID.to_string());
    ids
}

/// Starts what the new site needs, but only what is installed and currently `Stopped`. Every
/// failure is a log line: the site is already saved, and the service card carries the reason.
async fn start_services(state: &AppState, ids: &[String]) {
    let Ok(sup) = state.supervisor() else {
        return;
    };
    for id in ids {
        let Some(status) = sup.status(id) else {
            // Not installed (or no slot yet): nothing to start, but worth saying so — it is the
            // difference between "the first add did nothing" and "nginx is not installed".
            log::info!("sites: {id} has no supervisor slot, not starting it");
            continue;
        };
        if status.state != ServiceState::Stopped {
            continue;
        }
        if let Err(e) = sup.start(id).await {
            log::error!("sites: {id} could not be started after the add: {e}");
        }
    }
}

/// Hands the freshly rendered configuration to a running nginx. `false` when there is nothing
/// running to reload, and also when the reload failed — which the UI shows as a warning next to
/// a site that is otherwise saved.
///
/// The render itself stays in `sites::service::commit`, under the `sites_ops` guard this
/// command holds across the whole save; the shared helper only reloads and logs (addendum A1).
async fn reload_nginx(state: &AppState) -> bool {
    super::reload_nginx_and_log(state, "the site change")
        .await
        .unwrap_or(false)
}

async fn save_result(
    state: &AppState,
    ctx: &InstallCtx,
    site: Site,
    nginx_reloaded: bool,
) -> AppResult<SaveResult> {
    let sup = state.supervisor().ok();
    let ctx = ctx.clone();
    let (site, report) = blocking(move || {
        let mysql = mysql_running_blocking(&ctx, sup.as_ref());
        let config = ctx.config.get();
        let php_series = installed_php_series(&ctx.paths);
        let report = report_for(&ctx, &config, &php_series, &site, mysql);
        Ok((site_view(&ctx.paths, &config, &php_series, &site), report))
    })
    .await?;
    Ok(SaveResult {
        site,
        report,
        nginx_reloaded,
    })
}

/// Runs a `sites.json` mutation and lets **the file itself** decide whether the frontend has to
/// refresh.
///
/// `sites::service`'s pipeline can fail *after* the save — the render that follows it — and then
/// returns an error whose hint already says the site was saved. Deciding the event on the call's
/// success would leave that site invisible until the user reloaded the page by hand, so the
/// comparison is on `sites.json`'s bytes instead: changed means announced, whatever the call
/// returned. The error travels on exactly as it came, hint included.
async fn mutate<T: Send + 'static>(
    state: &AppState,
    paths: Paths,
    f: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    let (outcome, changed) = blocking(move || {
        let before = std::fs::read(paths.sites_file()).ok();
        let outcome = f();
        Ok((outcome, std::fs::read(paths.sites_file()).ok() != before))
    })
    .await?;
    match outcome {
        // Saved, then not applied: the success path emits this itself, further down.
        Err(e) if changed => {
            state.sink.emit(SITES_CHANGED, serde_json::json!({}));
            Err(e)
        }
        other => other,
    }
}

pub(crate) async fn list(state: &AppState) -> AppResult<SitesView> {
    let ctx = state.install_ctx()?;
    let nginx = is_running(state, NGINX_ID);
    let sup = state.supervisor().ok();
    blocking(move || {
        let mysql = mysql_running_blocking(&ctx, sup.as_ref());
        view_blocking(&ctx, nginx, mysql)
    })
    .await
}

pub(crate) async fn detect_folder(state: &AppState, path: String) -> AppResult<Detection> {
    let ctx = state.install_ctx()?;
    blocking(move || detect_blocking(&ctx, &path)).await
}

pub(crate) async fn add(state: &AppState, form: SiteForm) -> AppResult<SaveResult> {
    let _ops = state.sites_ops.lock().await;
    let ctx = state.install_ctx()?;
    let (site, services) = {
        let ctx = ctx.clone();
        mutate(state, ctx.paths.clone(), move || {
            let site = service::add_blocking(&ctx, &form)?;
            let services = services_for(&ctx, &site);
            Ok((site, services))
        })
        .await?
    };
    start_services(state, &services).await;
    let reloaded = reload_nginx(state).await;
    state.sink.emit(SITES_CHANGED, serde_json::json!({}));
    save_result(state, &ctx, site, reloaded).await
}

pub(crate) async fn update(state: &AppState, id: String, form: SiteForm) -> AppResult<SaveResult> {
    let _ops = state.sites_ops.lock().await;
    let ctx = state.install_ctx()?;
    let site = {
        let ctx = ctx.clone();
        mutate(state, ctx.paths.clone(), move || {
            service::update_blocking(&ctx, &id, &form)
        })
        .await?
    };
    let reloaded = reload_nginx(state).await;
    state.sink.emit(SITES_CHANGED, serde_json::json!({}));
    save_result(state, &ctx, site, reloaded).await
}

pub(crate) async fn remove(state: &AppState, id: String) -> AppResult<SitesView> {
    let _ops = state.sites_ops.lock().await;
    let ctx = state.install_ctx()?;
    {
        let ctx = ctx.clone();
        mutate(state, ctx.paths.clone(), move || {
            service::remove_blocking(&ctx, &id).map(|_| ())
        })
        .await?;
    }
    reload_nginx(state).await;
    state.sink.emit(SITES_CHANGED, serde_json::json!({}));
    // `list` deliberately does NOT take `sites_ops`: it is a pure read, and `tokio::sync::Mutex`
    // is not reentrant, so calling anything that locks from here would deadlock instead of
    // returning the fresh view.
    list(state).await
}

#[tauri::command]
pub async fn sites_list(state: State<'_, AppState>) -> AppResult<SitesView> {
    list(&state).await
}

/// The same shape as `setup::setup_choose_root`: a native folder picker, `Ok(None)` when the
/// user dismissed it. Starts in `www/`, which is where a site folder usually belongs.
#[tauri::command]
pub async fn sites_pick_folder(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<Option<String>> {
    let www = state.runtime()?.paths.www();
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title(msg!("Site klasörünü seç", "Choose the site folder").to_string())
        .set_directory(www)
        .pick_folder(move |picked| {
            let _ = tx.send(picked);
        });
    let picked = rx.await.map_err(|_| {
        AppError::internal(msg!(
            "Klasör seçici beklenmedik şekilde kapandı",
            "The folder picker closed unexpectedly"
        ))
    })?;
    match picked {
        Some(file) => {
            let path = file.into_path().map_err(|e| {
                AppError::invalid(msg!(
                    "Geçersiz klasör seçildi",
                    "An invalid folder was chosen"
                ))
                .details(e.to_string())
            })?;
            Ok(Some(path.display().to_string()))
        }
        None => Ok(None),
    }
}

#[tauri::command]
pub async fn sites_detect(state: State<'_, AppState>, path: String) -> AppResult<Detection> {
    detect_folder(&state, path).await
}

#[tauri::command]
pub async fn sites_add(state: State<'_, AppState>, form: SiteForm) -> AppResult<SaveResult> {
    add(&state, form).await
}

#[tauri::command]
pub async fn sites_update(
    state: State<'_, AppState>,
    id: String,
    form: SiteForm,
) -> AppResult<SaveResult> {
    update(&state, id, form).await
}

#[tauri::command]
pub async fn sites_remove(state: State<'_, AppState>, id: String) -> AppResult<SitesView> {
    remove(&state, id).await
}

#[cfg(test)]
#[path = "sites_crud_tests.rs"]
mod crud_tests;
#[cfg(test)]
#[path = "sites_doctor_tests.rs"]
mod doctor_tests;
#[cfg(test)]
#[path = "sites_env_tests.rs"]
mod env_tests;
#[cfg(test)]
#[path = "sites_fix_job_tests.rs"]
mod fix_job_tests;
#[cfg(test)]
#[path = "sites_testkit.rs"]
mod testkit;
#[cfg(test)]
#[path = "sites_view_tests.rs"]
mod view_tests;

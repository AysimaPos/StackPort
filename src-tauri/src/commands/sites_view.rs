//! What the Sites page **reads** (Plan 05, Task 8): the two DTOs it renders, the facts they are
//! built from, and folder detection. No mutation lives here — the add/update/remove pipeline and
//! the `#[tauri::command]` wrappers are in [`super::sites`], the doctor in
//! [`super::sites_doctor`], the `.env` helper in [`super::sites_env`].
use std::sync::Arc;

use serde::Serialize;

use crate::core::config::AppConfig;
use crate::core::errors::AppResult;
use crate::core::paths::Paths;
use crate::core::state::AppState;
use crate::installer::steps::InstallCtx;
use crate::process::supervisor::Supervisor;
use crate::services::composer::installed_composer;
use crate::services::configure::{installed_php_series, phpmyadmin_series};
use crate::services::logsources::{site_source_id, SITE_ACCESS, SITE_ERROR, SITE_LARAVEL};
use crate::services::mysql::installed_mysql_for;
use crate::services::nginx::installed_nginx;
use crate::services::runtime::ServiceState;
use crate::services::series_of;
use crate::sites::detect::Detection;
use crate::sites::model::{effective_series, Site, SiteKind};
use crate::sites::{service, store};
use crate::ssl::ca::read_cert_info;

/// One row of the Sites page: the stored record plus everything the UI would otherwise have to
/// derive itself (and could get wrong) — the addresses, whether the folder is still there, the
/// PHP series actually in use, the certificate's remaining days and the ids of its three logs.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteView {
    pub site: Site,
    /// What the "open" button uses: HTTPS when the certificate is on disk, HTTP otherwise.
    pub url: String,
    pub http_url: String,
    pub https_url: Option<String>,
    pub folder_exists: bool,
    /// The site's own PHP series is installed (always true for a static site).
    pub php_installed: bool,
    /// The series it really runs on after the fallbacks; `None` for a static site.
    pub php_effective: Option<String>,
    pub cert_days_left: Option<i64>,
    pub conf_path: String,
    pub custom_dir: String,
    pub access_log_id: String,
    pub error_log_id: String,
    /// Only a Laravel site has one.
    pub laravel_log_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SitesView {
    pub sites: Vec<SiteView>,
    pub tlds: Vec<String>,
    pub php_series: Vec<String>,
    pub default_php: Option<String>,
    pub www_dir: String,
    pub nginx_installed: bool,
    pub nginx_running: bool,
    pub composer_installed: bool,
    pub mysql_running: bool,
}

/// A supervisor slot that is fully `Running` — not still starting or stopping. In-memory only
/// (an `RwLock` read and a map lookup), so it is safe to call from an async context. Without a
/// supervisor (before setup) nothing is running, which is exactly what `false` says.
pub(crate) fn is_running(state: &AppState, id: &str) -> bool {
    state
        .supervisor()
        .ok()
        .and_then(|sup| sup.status(id))
        .map(|status| status.state == ServiceState::Running)
        .unwrap_or(false)
}

/// Whether the active MySQL series' slot is `Running`; `false` when no MySQL is installed.
///
/// **Blocking**, and deliberately not taking `&AppState`: finding the active series goes through
/// `installed_mysql_for`, which is a `read_dir` of the service root, so this belongs inside a
/// `spawn_blocking` body (CLAUDE.md §4.3). Callers grab `state.supervisor().ok()` — cheap and
/// in-memory — on the async side and hand the `Arc` in.
pub(crate) fn mysql_running_blocking(ctx: &InstallCtx, sup: Option<&Arc<Supervisor>>) -> bool {
    let config = ctx.config.get();
    let Some(installed) = installed_mysql_for(&ctx.paths, config.mysql.active_version.as_deref())
    else {
        return false;
    };
    let series = series_of(&installed.version, installed.series.as_deref());
    sup.and_then(|sup| sup.status(&format!("mysql-{series}")))
        .map(|status| status.state == ServiceState::Running)
        .unwrap_or(false)
}

/// The PHP series the doctor and the view both fall back to when a site's own one is gone.
pub(crate) fn fallback_php(config: &AppConfig, php_series: &[String]) -> Option<String> {
    phpmyadmin_series(config, php_series)
}

pub(crate) fn site_view(
    paths: &Paths,
    config: &AppConfig,
    php_series: &[String],
    site: &Site,
) -> SiteView {
    let php_installed = if site.kind == SiteKind::Static {
        true
    } else {
        site.php
            .as_deref()
            .is_some_and(|series| php_series.iter().any(|s| s == series))
    };
    SiteView {
        url: service::site_url(paths, config, site),
        http_url: service::site_http_url(config, site),
        https_url: service::site_https_url(paths, config, site),
        folder_exists: site.path.is_dir(),
        php_installed,
        php_effective: effective_series(
            site,
            php_series,
            fallback_php(config, php_series).as_deref(),
        ),
        cert_days_left: read_cert_info(&paths.ssl_site_leaf(&site.domain))
            .ok()
            .map(|info| info.days_left),
        conf_path: paths.nginx_site_conf(&site.id).display().to_string(),
        custom_dir: paths.nginx_site_custom_dir(&site.id).display().to_string(),
        access_log_id: site_source_id(&site.id, SITE_ACCESS),
        error_log_id: site_source_id(&site.id, SITE_ERROR),
        laravel_log_id: (site.kind == SiteKind::Laravel)
            .then(|| site_source_id(&site.id, SITE_LARAVEL)),
        site: site.clone(),
    }
}

/// Everything the Sites page shows. A `sites.json` that cannot be parsed is an error here, never
/// an empty list: the page renders the load error instead of pretending the sites are gone
/// (controller ruling of 2026-09-17).
pub(crate) fn view_blocking(
    ctx: &InstallCtx,
    nginx_running: bool,
    mysql_running: bool,
) -> AppResult<SitesView> {
    let config = ctx.config.get();
    let php_series = installed_php_series(&ctx.paths);
    let sites = store::load(&ctx.paths)?
        .iter()
        .map(|site| site_view(&ctx.paths, &config, &php_series, site))
        .collect();
    Ok(SitesView {
        sites,
        tlds: config.tlds.clone(),
        default_php: config.default_php.clone(),
        www_dir: ctx.paths.www().display().to_string(),
        nginx_installed: installed_nginx(&ctx.paths).is_some(),
        nginx_running,
        composer_installed: installed_composer(&ctx.paths).is_some(),
        mysql_running,
        php_series,
    })
}

pub(crate) fn detect_blocking(ctx: &InstallCtx, path: &str) -> AppResult<Detection> {
    let config = ctx.config.get();
    crate::sites::detect::detect(
        &ctx.paths,
        std::path::Path::new(path),
        &config,
        &installed_php_series(&ctx.paths),
        &store::load(&ctx.paths)?,
    )
}

use std::path::Path;
use std::sync::Arc;

use crate::core::config::{AppConfig, NginxSettings};
use crate::core::errors::{AppError, AppResult};
use crate::core::paths::Paths;
use crate::installer::steps::InstallCtx;
use crate::nginx::conf::{
    copy_factory_files, https_layout, render_all, NginxLayout, PhpMyAdminSite,
};
use crate::nginx::editing::validate_settings;
use crate::process::supervisor::Supervisor;
use crate::services::cacert::{installed_bundle, write_dropin};
use crate::services::nginx::{installed_nginx, NGINX_ID};
use crate::services::php::PhpPackage;
use crate::services::runtime::ServiceState;
use crate::services::traits::Package;

/// Installed PHP series, newest first, without duplicates.
pub fn installed_php_series(paths: &Paths) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for v in PhpPackage.installed(paths) {
        if let Some(s) = v.series {
            if !out.contains(&s) {
                out.push(s);
            }
        }
    }
    out
}

/// The PHP series phpMyAdmin runs on: the default one when installed, else the newest.
pub fn phpmyadmin_series(config: &AppConfig, series: &[String]) -> Option<String> {
    config
        .default_php
        .clone()
        .filter(|d| series.contains(d))
        .or_else(|| series.first().cloned())
}

/// What one [`configure_all`] pass did beyond writing the files it always writes.
///
/// Returned rather than logged because the caller is the only one that can act on it: a nginx
/// that is already running holds the certificate files it read at start, so a pass that
/// reissued one has to be followed by a reload — see [`apply_nginx_if_running`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ConfigureOutcome {
    /// At least one site certificate was issued or renewed in this pass (spec §4.8's boot-time
    /// renewal runs here). `false` also when there was no list to renew from — an unreadable
    /// `sites.json` leaves every generated site file, and every certificate, untouched.
    pub site_certs_issued: bool,
}

/// Re-renders every artefact that depends on more than one package. Idempotent; safe to run
/// after any install/uninstall and at boot.
///
/// **Holds no lock of its own.** It reads `sites.json` and then writes *and prunes* every
/// site-owned file under `config/nginx/sites/`, so every caller must already hold
/// `AppState::sites_ops` — `commands::blocking_under_sites_lock` is the door they go through
/// (`sites::service::commit` is inside it already). A pass that ran unlocked can delete the
/// vhost a concurrent add has just written, or re-create the one a concurrent removal took
/// away (review I1).
pub fn configure_all(ctx: &InstallCtx) -> AppResult<ConfigureOutcome> {
    let mut outcome = ConfigureOutcome::default();
    let series = installed_php_series(&ctx.paths);
    if let Some(bundle) = installed_bundle(&ctx.paths) {
        for s in &series {
            write_dropin(&ctx.paths, s, &bundle)?;
        }
    }
    // The two MySQL socket keys are StackPort-owned paths inside the user's php.ini (spec §4.7).
    // `ensure_php_config` only runs when a PHP version is installed, so a PHP that predates the
    // keys would never get them: sync them on every pass instead — idempotent, and a php.ini we
    // cannot rewrite must not stop nginx and the sites from being configured.
    for s in &series {
        if let Err(e) = crate::php::ini::sync_managed_sockets(&ctx.paths, s) {
            log::error!("php {s}: the managed MySQL socket keys could not be synced: {e}");
        }
    }
    crate::services::wording::refresh(&ctx.paths);
    // A broken phpMyAdmin config must not abort nginx/php-fpm regeneration for everything
    // else (this runs at boot, and inside every install/uninstall job) — log it and simply
    // leave phpMyAdmin out of this pass's nginx site instead.
    let mut phpmyadmin_broken = false;
    if let Some(pma) = crate::services::phpmyadmin::installed_phpmyadmin(&ctx.paths) {
        if let Err(e) = crate::services::phpmyadmin::write_config(ctx, &pma) {
            log::error!("phpMyAdmin config.inc.php could not be written: {e}");
            phpmyadmin_broken = true;
        }
    }
    if let Some(nginx) = installed_nginx(&ctx.paths) {
        let conf = ctx.paths.nginx_config_dir();
        if !conf.join("mime.types").exists() || !conf.join("fastcgi_params").exists() {
            copy_factory_files(&ctx.paths, &nginx.path)?;
        }
        // A sites.json we cannot parse must neither stop nginx from being configured nor make
        // StackPort act on a file it did not understand (controller ruling of 2026-09-17).
        // `None` therefore means "site list unknown": the core files are re-rendered, and every
        // `20-*.conf` and `<id>.custom/` already on disk is left exactly as it is, so a running
        // nginx keeps serving the sites it was serving. Site certificates are skipped too —
        // there is no list to renew from. Boot never fails because of this file.
        let sites = match crate::sites::store::load(&ctx.paths) {
            Ok(list) => {
                // Also the boot-time renewal of spec §4.8: anything under 30 days is reissued.
                outcome.site_certs_issued =
                    crate::sites::service::ensure_site_certificates(&ctx.paths, &list);
                Some(list)
            }
            Err(e) => {
                log::error!(
                    "sites.json unusable ({e}); leaving the generated site files untouched"
                );
                None
            }
        };
        render_all(&ctx.paths, &nginx_layout(ctx, sites, !phpmyadmin_broken))?;
    }
    Ok(outcome)
}

/// The nginx layout for `sites`. Shared by [`configure_all`] (the list on disk) and by the
/// sites pipeline, which needs the very same layout for a *candidate* list so `nginx -t` can
/// judge it before anything is persisted. `include_phpmyadmin` is false only when writing
/// phpMyAdmin's own config failed in this pass. `sites: None` means the list could not be
/// parsed — see `NginxLayout::sites`.
pub fn nginx_layout(
    ctx: &InstallCtx,
    sites: Option<Vec<crate::sites::model::Site>>,
    include_phpmyadmin: bool,
) -> NginxLayout {
    let config = ctx.config.get();
    let series = installed_php_series(&ctx.paths);
    let phpmyadmin = include_phpmyadmin
        .then(|| phpmyadmin_site(ctx, &config, &series))
        .flatten();
    // HTTPS needs the CA and the built-in certificate on disk before nginx reads its config.
    // Failing here must not take HTTP down with it.
    let https = match crate::ssl::leaf::ensure_default(&ctx.paths, &config.tlds) {
        Ok(_) => https_layout(&ctx.paths, config.ports.https),
        Err(e) => {
            log::error!("ssl: default certificate not ready, nginx stays on HTTP only: {e}");
            None
        }
    };
    NginxLayout {
        http_port: config.ports.http,
        // `php_series: series` moves `series`, so the fallback is computed first.
        fallback_php: phpmyadmin_series(&config, &series),
        php_series: series,
        phpmyadmin,
        nginx: config.nginx.clone(),
        https,
        tlds: config.tlds.clone(),
        sites,
    }
}

/// Hands the configuration [`configure_all`] just rendered to a nginx that is already running.
///
/// Without this, a running nginx keeps serving the configuration it was started with: a PHP
/// series installed or removed mid-session would not appear until someone restarted it by
/// hand. `NginxRuntime::pre_reload` runs `nginx -t` first, so a broken render is rejected here
/// rather than applied. Callers treat a failure as a warning: the install/uninstall itself has
/// already succeeded, and the service card carries the reload error.
///
/// **What `Ok(true)` guarantees**, and what every `reloaded` / `nginxReloaded` bool derived
/// from it means on the wire: *`nginx -t` passed and SIGHUP was delivered* — not "nginx is now
/// serving this". nginx applies a reload asynchronously (it spawns new workers and retires the
/// old ones over roughly 250 ms), so a request made immediately after this returns can still be
/// answered by a worker holding the previous configuration.
///
/// `Ok(false)` when nginx is not `Running` — not installed, stopped, or mid start/stop, all of
/// which have nothing to hand a reload to yet (a `Starting`/`Stopping` nginx settles into
/// `Running`/`Stopped` on its own and either picks up the new render at start or has nothing
/// running to reload). `Ok(true)` once the reload itself has gone through. `Err` only when a
/// nginx that *was* running failed to reload.
pub async fn apply_nginx_if_running(sup: &Arc<Supervisor>) -> AppResult<bool> {
    if sup.status(NGINX_ID).map(|s| s.state) != Some(ServiceState::Running) {
        return Ok(false);
    }
    sup.reload(NGINX_ID).await.map(|_| true)
}

/// What one [`save_nginx_settings`] pass did, split at the moment the settings reached disk.
///
/// Everything before the persist is reported as an `Err` — nothing changed, and the user may
/// safely try again. Everything after it is reported *here*, because the file really is the new
/// one: an `Err` would say the opposite and invite a second save over a good file (ruling
/// Q4/A2-1). On the wire that failure becomes `NginxSaveResult::reload_error`, the single signal
/// for "saved, not applied" — told apart from a failed reload only by the error's own `kind`.
#[derive(Debug, Clone, Default)]
pub struct NginxSaveOutcome {
    /// The validator's output ("" when nginx is not installed).
    pub output: String,
    /// The re-render failed after the settings were already stored.
    pub render_error: Option<AppError>,
}

/// The Nginx form: range rules → `nginx -t` on a rendered candidate (when nginx is installed)
/// → persist → re-render through `configure_all`.
///
/// **Holds no lock of its own**, and it ends in `configure_all` — so every caller has to be
/// inside `AppState::sites_ops` already (`commands::blocking_under_sites_lock`).
pub fn save_nginx_settings(
    ctx: &InstallCtx,
    bin: Option<&Path>,
    settings: &NginxSettings,
) -> AppResult<NginxSaveOutcome> {
    settings.validate()?;
    let output = match bin {
        Some(bin) => validate_settings(&ctx.paths, bin, settings)?,
        None => String::new(),
    };
    ctx.config.update(|c| c.nginx = settings.clone())?;
    // Past the persist: the settings are stored, so a render that fails is "saved but not
    // applied" and travels back as a value, not as an error.
    let render_error = match bin {
        Some(_) => configure_all(ctx).err(),
        None => None,
    };
    if let Some(e) = &render_error {
        log::error!("nginx settings were saved but could not be rendered: {e}");
    }
    Ok(NginxSaveOutcome {
        output,
        render_error,
    })
}

/// SIGUSR2 to a running php-fpm so a saved php.ini / php-fpm.conf takes effect. `Ok(false)`
/// when the series is not running (nothing to do); the next start picks the files up anyway.
///
/// **The same strict single read as [`apply_nginx_if_running`], deliberately.** `is_running`
/// counts `Starting` and `Stopping` as running, so a pool halfway through its start used to be
/// sent a reload it cannot serve — `Supervisor::reload` needs a pid and the `Running` state, so
/// it came back as an error on a save that had in fact succeeded. A pool that is still starting
/// reads the freshly saved files at the end of that start anyway. The two gates have to agree,
/// because a user who saves php.ini and nginx.conf in the same minute would otherwise get two
/// different stories about the same kind of moment.
pub async fn reload_php_if_running(sup: &Arc<Supervisor>, series: &str) -> AppResult<bool> {
    let id = format!("php-{series}");
    if sup.status(&id).map(|s| s.state) != Some(ServiceState::Running) {
        return Ok(false);
    }
    sup.reload(&id).await.map(|_| true)
}

fn phpmyadmin_site(
    ctx: &InstallCtx,
    config: &AppConfig,
    series: &[String],
) -> Option<PhpMyAdminSite> {
    let installed = crate::services::phpmyadmin::installed_phpmyadmin(&ctx.paths)?;
    let php_series = phpmyadmin_series(config, series)?;
    Some(PhpMyAdminSite {
        root: installed.path,
        php_series,
        max_body_size: config.nginx.php_my_admin_client_max_body_size.clone(),
    })
}

#[cfg(test)]
#[path = "configure_apply_tests.rs"]
mod apply_tests;
#[cfg(test)]
#[path = "configure_ssl_tests.rs"]
mod ssl_tests;
#[cfg(test)]
#[path = "configure_tests.rs"]
mod tests;

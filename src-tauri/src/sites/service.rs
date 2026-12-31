//! Adding, updating and removing a site (spec §3.4): validate, issue the certificate, let
//! `nginx -t` judge the whole candidate set, persist, re-render. Nothing here talks to the
//! supervisor — starting nginx and php-fpm after an add is the command layer's job.
use std::path::PathBuf;

use crate::core::config::AppConfig;
use crate::core::errors::{AppError, AppResult};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::core::text::{msg, Pair};
use crate::installer::steps::InstallCtx;
use crate::nginx::sites::{remove_site_files, validate_candidate};
use crate::services::configure::{configure_all, installed_php_series, nginx_layout};
use crate::services::nginx::{installed_nginx, NGINX_BIN};
use crate::sites::model::{Site, SiteForm, SiteKind};
use crate::sites::store;
use crate::sites::validate::{validate_form, FormContext};

/// The read-only half of the model lives next door and is re-exported here, so every
/// `sites::service::{site_url, guard_php_uninstall, …}` path in the tree keeps resolving.
pub use crate::sites::queries::{
    guard_php_uninstall, site_http_url, site_https_url, site_url, sites_using_series,
    sites_using_tld,
};

/// Said when `sites.json` already holds the new list but the render that follows it failed.
/// The distinction matters to the user: the site exists and will be served after the next
/// successful pass, so "ekleme başarısız" would be a lie they discover on the next refresh.
const SAVED_NOT_APPLIED: Pair = Pair(
    "Site kaydedildi ama yapılandırma uygulanamadı — Servisler ekranından nginx'i yeniden başlat",
    "The site was saved but the configuration could not be applied; restart nginx on the Services \
     page",
);
/// An id that is not in the list any more — most often because another window removed it.
const NOT_FOUND_HINT: Pair = Pair("Site listesini yenile", "Refresh the site list");

pub fn list(paths: &Paths) -> AppResult<Vec<Site>> {
    store::load(paths)
}

/// The domains that are in `sites.json` right now, taken before the caller mutates its copy.
/// [`commit`] needs them to tell a certificate that belongs to a saved site apart from one this
/// attempt minted.
fn saved_domains(sites: &[Site]) -> Vec<String> {
    sites.iter().map(|s| s.domain.clone()).collect()
}

fn not_found(id: &str) -> AppError {
    AppError::not_found(msg!("Site bulunamadı: {id}", "Site not found: {id}")).hint(NOT_FOUND_HINT)
}

fn nginx_bin(paths: &Paths) -> Option<PathBuf> {
    installed_nginx(paths).map(|n| n.path.join(NGINX_BIN))
}

/// Issues or renews the certificate of every site that wants SSL. `true` when at least one was
/// written, which is the caller's cue that a running nginx needs a reload. A failure is logged
/// and leaves that site on HTTP — never fatal (spec §6: the site keeps working).
///
/// The CA comes first: `ssl::leaf::ensure` only *signs*, it never creates the CA (it reads
/// `ssl/ca/*.pem` and fails when they are not there). Both callers of this function run before
/// anything else touches the CA — `commit` runs it before `nginx_layout`, and `configure_all`
/// runs it before its own `ensure_default` — so on a fresh root the very first site would
/// otherwise get no certificate at all and come up HTTP-only. `ensure_ca` is idempotent and
/// cheap; a failure here is logged and simply means the loop below issues nothing.
pub fn ensure_site_certificates(paths: &Paths, sites: &[Site]) -> bool {
    if sites.iter().any(|s| s.ssl) {
        if let Err(e) = crate::ssl::ca::ensure_ca(paths) {
            log::error!("ssl: CA not ready, site certificates are skipped this pass: {e}");
            return false;
        }
    }
    let mut changed = false;
    for site in sites.iter().filter(|s| s.ssl) {
        match crate::ssl::leaf::ensure(paths, &site.domain, &site.certificate_sans()) {
            Ok(issued) => changed |= issued,
            Err(e) => log::error!("ssl: certificate for {} not ready: {e}", site.domain),
        }
    }
    changed
}

/// Deletes a site's certificate directory. The built-in `_default` certificate is never a
/// site's, and an implausible name is left alone rather than turned into a path.
pub fn remove_site_certificate(paths: &Paths, domain: &str) -> AppResult<()> {
    if domain == crate::ssl::leaf::DEFAULT_CERT || !crate::ssl::leaf::valid_cert_name(domain) {
        return Ok(());
    }
    fsx::remove_dir_if_exists(&paths.ssl_site_dir(domain))
}

/// Deletes the certificates this attempt minted for domains that no *saved* site claims. Called
/// only when the candidate was rejected, and always before `store::save`, so a certificate can
/// never be taken away from a site that is already in `sites.json`.
///
/// It has to happen here: the certificate must exist before `nginx -t`, because
/// `nginx::sites::site_https` only renders `listen 443 ssl` once `cert.pem`/`key.pem` are on
/// disk — validating first would validate an HTTP-only vhost and then write an HTTPS one. So a
/// rejection is the one moment a certificate exists for a site that will never be saved, and
/// nothing else in the tree ever collects one.
fn retire_unsaved_certificates(paths: &Paths, candidate: &[Site], saved: &[String]) {
    for site in candidate
        .iter()
        .filter(|s| s.ssl && !saved.contains(&s.domain))
    {
        if let Err(e) = remove_site_certificate(paths, &site.domain) {
            log::warn!(
                "certificate for {} not retired after a rejected candidate: {e}",
                site.domain
            );
        }
    }
}

/// What [`commit`] got as far as. `saved` says whether `sites.json` already holds the new list:
/// a save that went through but could not be *applied* still counts as saved, and the caller's
/// own post-save cleanups (a certificate whose domain left the file, a removed site's files)
/// have to run before its error is returned — nothing else in the tree ever collects them.
struct Commit {
    saved: bool,
    result: AppResult<()>,
}

/// Certificates → `nginx -t` on the candidate set → persist → re-render. A candidate that is
/// rejected — or that cannot be written — leaves `sites.json` and `config/nginx/sites/` exactly
/// as they were, and takes the certificates this attempt minted with it. `saved` is
/// [`saved_domains`] from before the caller touched its copy of the list.
fn commit(ctx: &InstallCtx, sites: Vec<Site>, saved: &[String]) -> Commit {
    let not_saved = |e| Commit {
        saved: false,
        result: Err(e),
    };
    ensure_site_certificates(&ctx.paths, &sites);
    if let Some(bin) = nginx_bin(&ctx.paths) {
        // Always a known list here: every caller reached this point through `store::load`.
        // `include_phpmyadmin: true` is not a judgement about phpMyAdmin's health — the
        // candidate tree *copies* the live `10-phpmyadmin.conf` instead of rendering it from the
        // layout, so the flag never reaches the file `nginx -t` reads.
        let layout = nginx_layout(ctx, Some(sites.clone()), true);
        if let Err(e) = validate_candidate(&ctx.paths, &bin, &layout) {
            retire_unsaved_certificates(&ctx.paths, &sites, saved);
            return not_saved(e);
        }
    }
    if let Err(e) = store::save(&ctx.paths, &sites) {
        // The same window as a rejected candidate, one step later (a full disk, a read-only
        // root): the list will never be on disk, so the certificates this attempt minted belong
        // to nobody.
        retire_unsaved_certificates(&ctx.paths, &sites, saved);
        return not_saved(e);
    }
    // Past this line `sites.json` already holds the new list, so a failure is "saved but not
    // applied" and never "nothing happened". Saying which of the two it is, is the difference
    // between a user retrying and a user finding a site they thought had failed to be added.
    // `configure_all`'s outcome belongs to the caller that asked for a reconfigure, not to a
    // site save: every mutation here reloads or starts nginx through the command layer.
    Commit {
        saved: true,
        result: configure_all(ctx).map(|_| ()).map_err(|e| {
            log::error!("site list saved but configure_all failed: {e}");
            e.hint(SAVED_NOT_APPLIED)
        }),
    }
}

fn context<'a>(
    ctx: &'a InstallCtx,
    config: &'a AppConfig,
    installed: &'a [String],
    existing: &'a [Site],
    editing: Option<&'a str>,
) -> FormContext<'a> {
    FormContext {
        paths: &ctx.paths,
        config,
        installed_php: installed,
        existing,
        editing,
    }
}

pub fn add_blocking(ctx: &InstallCtx, form: &SiteForm) -> AppResult<Site> {
    let mut sites = store::load(&ctx.paths)?;
    let saved = saved_domains(&sites);
    let config = ctx.config.get();
    let installed = installed_php_series(&ctx.paths);
    let site = validate_form(&context(ctx, &config, &installed, &sites, None), form)?;
    sites.push(site.clone());
    commit(ctx, sites, &saved).result?;
    // Requirement 12: a Laravel site works in the browser straight after it is added, so its
    // writable directories are sorted out without the user having to click anything. A failure
    // is the doctor's to report, not this call's to fail on.
    if site.kind == SiteKind::Laravel {
        if let Err(e) = crate::sites::fixes::fix_permissions(&site.path) {
            log::warn!("site {}: permissions not fixed on add: {e}", site.id);
        }
    }
    Ok(site)
}

pub fn update_blocking(ctx: &InstallCtx, id: &str, form: &SiteForm) -> AppResult<Site> {
    let mut sites = store::load(&ctx.paths)?;
    let saved = saved_domains(&sites);
    let index = sites
        .iter()
        .position(|s| s.id == id)
        .ok_or_else(|| not_found(id))?;
    let previous_domain = sites[index].domain.clone();
    let config = ctx.config.get();
    let installed = installed_php_series(&ctx.paths);
    let site = validate_form(&context(ctx, &config, &installed, &sites, Some(id)), form)?;
    sites[index] = site.clone();
    let done = commit(ctx, sites, &saved);
    // The old domain left `sites.json` the moment the save went through, so its certificate is
    // retired even when the render pass that followed failed — otherwise a key for a name this
    // site no longer answers to stays in a directory nothing will ever look at again.
    if done.saved && previous_domain != site.domain {
        if let Err(e) = remove_site_certificate(&ctx.paths, &previous_domain) {
            log::warn!("old certificate for {previous_domain} not removed: {e}");
        }
    }
    done.result?;
    Ok(site)
}

/// The per-site files in the StackPort root that nothing else ever collects: the `.env` backups
/// — verbatim copies of the project's credentials — and the site's two nginx logs. Ids are
/// re-used ([`crate::sites::naming::site_id`] only numbers against the ids currently in the
/// list), so leaving them behind would hand the next `shop.test` the previous project's
/// passwords and its traffic. Each failure is a warning, like the cleanups next to it: the
/// record is already gone, and a failed removal the user would retry is worse than residue.
fn remove_site_residue(paths: &Paths, id: &str) {
    if let Err(e) = fsx::remove_dir_if_exists(&paths.env_backups_dir(id)) {
        log::warn!("env backups of {id} not removed: {e}");
    }
    for log_file in [paths.site_access_log(id), paths.site_error_log(id)] {
        if let Err(e) = fsx::remove_if_exists(&log_file) {
            log::warn!("log file {} not removed: {e}", log_file.display());
        }
    }
}

/// Removes the record, the vhost, the (pristine) include directory, the certificate, the `.env`
/// backups and the site's logs. The project folder is never touched (spec §3.4 step 5).
pub fn remove_blocking(ctx: &InstallCtx, id: &str) -> AppResult<Site> {
    let mut sites = store::load(&ctx.paths)?;
    let saved = saved_domains(&sites);
    let index = sites
        .iter()
        .position(|s| s.id == id)
        .ok_or_else(|| not_found(id))?;
    let removed = sites.remove(index);
    let done = commit(ctx, sites, &saved);
    // Once the save is through the entry is out of `sites.json` — even when the render pass that
    // followed it failed — so its files are collected now: nothing looks for them again, and the
    // `.env` backups are plaintext credentials. The next `configure_all` prunes whatever is left
    // here, so a cleanup that fails is reported, not turned into a failed removal the user would
    // retry on a site that no longer exists.
    if done.saved {
        if let Err(e) = remove_site_files(&ctx.paths, &removed.id) {
            log::warn!("generated files of {} not removed: {e}", removed.id);
        }
        if let Err(e) = remove_site_certificate(&ctx.paths, &removed.domain) {
            log::warn!("certificate for {} not removed: {e}", removed.domain);
        }
        remove_site_residue(&ctx.paths, &removed.id);
    }
    done.result?;
    Ok(removed)
}

/// The fixture both halves of this module's tests build on — and `queries`' tests too, which is
/// why it is `pub(crate)` rather than private to `tests`.
#[cfg(test)]
#[path = "service_testkit.rs"]
pub(crate) mod testkit;

/// Adding and updating a site: what a save writes, what a rejected candidate takes back with it.
#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;

/// Removing a site — what goes with it, what is never touched — and the passes that run without
/// a form behind them (`configure_all` on a list it may or may not be able to read).
#[cfg(test)]
#[path = "service_removal_tests.rs"]
mod removal_tests;

//! The per-site half of the SSL page (Plan 05, Task 8): the certificate rows it lists, and the
//! "renew" button behind them. The CA, the built-in certificate, keychain trust and the Firefox
//! policy stay in [`super::ssl`], which owns the view this contributes to.
use tauri::State;

use super::blocking;
use super::ssl::{cert_info, current_view, reload_nginx, render, SslView};
use crate::core::errors::{AppError, AppResult};
use crate::core::paths::Paths;
use crate::core::state::AppState;
use crate::core::text::msg;
use crate::installer::steps::InstallCtx;
use crate::ssl::ca::ensure_ca;
use crate::ssl::leaf::ensure;
use serde::Serialize;

/// A site's own certificate, as the SSL page lists it. Derived from `leaf.pem`, so a site whose
/// certificate could not be issued simply has no row (and the doctor's `certificate` check says
/// why) rather than an empty one.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteCert {
    pub site_id: String,
    pub domain: String,
    pub sans: Vec<String>,
    /// RFC 3339, UTC.
    pub not_after: String,
    pub days_left: i64,
}

/// One row per site whose `ssl/sites/<domain>/leaf.pem` can be read, in `sites.json` order.
///
/// A site list that cannot be parsed contributes an empty vector and one log line: the CA, the
/// built-in certificate and the Firefox cards have nothing to do with `sites.json`, and a
/// broken file there must not take this whole page down with it (controller ruling of
/// 2026-09-17).
pub(super) fn site_certs(paths: &Paths) -> Vec<SiteCert> {
    crate::sites::store::load_or_log(paths)
        .iter()
        .filter_map(|site| {
            let info = cert_info(&paths.ssl_site_leaf(&site.domain))?;
            Some(SiteCert {
                site_id: site.id.clone(),
                domain: site.domain.clone(),
                sans: info.sans,
                not_after: info.not_after,
                days_left: info.days_left,
            })
        })
        .collect()
}

/// Genuinely reissues one site's certificate: its directory goes first, so `ssl::leaf::ensure`
/// cannot decide the certificate already on disk is still good enough. The CA is ensured in
/// between — `ensure` only ever *signs*, it never creates the CA.
///
/// **nginx is re-rendered either way.** Between the delete and a successful reissue the vhost on
/// disk still names a `cert.pem` that is gone; if the reissue fails (full disk, permissions, an
/// unusable CA) and nothing re-rendered, that vhost would stay behind and the next `nginx -t` —
/// a reload for a completely unrelated change — would fail on it. Re-rendering on the error path
/// drops the site back to HTTP, which is the documented behaviour for a site whose certificate
/// could not be issued (spec §6), and the error is still returned to the caller.
pub(crate) fn renew_site_blocking(ctx: &InstallCtx, id: &str) -> AppResult<()> {
    let sites = crate::sites::store::load(&ctx.paths)?;
    let site = crate::sites::store::find(&sites, id).ok_or_else(|| {
        AppError::not_found(msg!("Site bulunamadı: {id}", "Site not found: {id}"))
    })?;
    crate::sites::service::remove_site_certificate(&ctx.paths, &site.domain)?;
    let issued = ensure_ca(&ctx.paths)
        .and_then(|_| ensure(&ctx.paths, &site.domain, &site.certificate_sans()));
    render(ctx);
    issued.map(|_| ())
}

/// Takes `sites_ops` for the whole operation: this is a read-modify-write of site-derived state
/// (it reads `sites.json`, deletes and rewrites `ssl/sites/<domain>/` and re-renders every
/// vhost), so it must not interleave with an add or a remove — which could otherwise leave the
/// certificate directory of a site that no longer exists behind.
pub(crate) async fn renew_site(state: &AppState, id: String) -> AppResult<SslView> {
    let _ops = state.sites_ops.lock().await;
    let ctx = state.install_ctx()?;
    blocking(move || renew_site_blocking(&ctx, &id)).await?;
    reload_nginx(state).await;
    current_view(state).await
}

#[tauri::command]
pub async fn ssl_renew_site(state: State<'_, AppState>, id: String) -> AppResult<SslView> {
    renew_site(&state, id).await
}

#[cfg(test)]
#[path = "ssl_renew_tests.rs"]
mod renew_tests;
#[cfg(test)]
#[path = "ssl_sites_tests.rs"]
mod tests;

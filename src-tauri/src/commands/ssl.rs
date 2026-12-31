//! The SSL page's IPC layer: the local CA, the built-in certificate, keychain trust and the
//! Firefox policy (Plan 04, Task 8). A thin controller — the rules live in `ssl::{ca, leaf,
//! keychain, firefox}` and `services::configure`.
use tauri::State;

use super::{blocking, blocking_under_sites_lock, reload_nginx_and_log};
use crate::core::config::StepState;
use crate::core::errors::{AppError, AppResult};
use crate::core::events::SETTINGS_CHANGED;
use crate::core::state::AppState;
use crate::core::text::msg;
use crate::installer::steps::InstallCtx;
use crate::process::cmd::CommandRunner;
use crate::services::configure::configure_all;
use crate::ssl::ca::{generate_ca, read_cert_info};
use crate::ssl::firefox::{apply_policy, remove_policy};
use crate::ssl::keychain::{keychain_fingerprints, trust, untrust};
use crate::ssl::leaf::ensure_default;

/// The page's read model lives next door so both files stay under the size limit
/// (CLAUDE.md §4.1) and is re-exported here: `commands::ssl::SslView` — and `cert_info`,
/// which [`super::ssl_sites`] uses — stay the paths everything else names.
#[path = "ssl_view.rs"]
mod view;
pub(crate) use view::*;

/// Re-renders nginx for a certificate that was just written. It is already on disk by the time
/// this runs, so a failure here is a warning in the log, not a failed command.
///
/// The caller holds `AppState::sites_ops` — `configure_all` prunes site-owned files (review
/// I1). Its [`ConfigureOutcome::site_certs_issued`] needs no separate wiring on this page:
/// every path that reaches this function reloads a running nginx afterwards anyway (the two
/// `…_blocking` bodies below only render when the built-in certificate really changed, which
/// is already their reload signal, and `ssl_sites::renew_site` reloads unconditionally).
///
/// [`ConfigureOutcome::site_certs_issued`]: crate::services::configure::ConfigureOutcome
pub(super) fn render(ctx: &InstallCtx) {
    if let Err(e) = configure_all(ctx) {
        log::error!("ssl: nginx could not be re-rendered for the new certificate: {e}");
    }
}

/// `true` when a CA or certificate was written just now and nginx has to be reloaded.
pub(crate) fn trust_ca_blocking(ctx: &InstallCtx, runner: &dyn CommandRunner) -> AppResult<bool> {
    let config = ctx.config.get();
    // Before the keychain dialog: a machine without nginx still needs the CA the dialog is
    // about, and a certificate to prove the trust against afterwards.
    let outcome = ensure_default(&ctx.paths, &config.tlds)?;
    if outcome.changed() {
        render(ctx);
    }
    // A cancelled dialog surfaces as `Cancelled`; the CA stays on disk, untrusted.
    trust(runner, &ctx.paths.ssl_ca_cert())?;
    if config.setup.ssl != StepState::Done {
        ctx.config.update(|c| c.setup.ssl = StepState::Done)?;
    }
    Ok(outcome.changed())
}

pub(crate) fn untrust_ca_blocking(ctx: &InstallCtx, runner: &dyn CommandRunner) -> AppResult<()> {
    let ca_path = ctx.paths.ssl_ca_cert();
    if !ca_path.is_file() {
        return Err(
            AppError::not_found(msg!("Yerel CA bulunamadı", "Local CA not found")).hint(msg!(
                "Kaldırılacak bir sertifika yok; önce CA'yı oluştur",
                "There is no certificate to remove; create the CA first"
            )),
        );
    }
    // `untrust` matches the fingerprint against the keychain's own listing and does nothing
    // when it is not there, so this never opens a dialog for an untrusted CA.
    untrust(runner, &read_cert_info(&ca_path)?.fingerprint)
}

/// `true` when nginx has to be reloaded (see [`trust_ca_blocking`]): applying the policy on a
/// fresh machine is also the first thing that creates the CA.
pub(crate) fn apply_firefox_policy_blocking(
    ctx: &InstallCtx,
    runner: &dyn CommandRunner,
) -> AppResult<bool> {
    let outcome = ensure_default(&ctx.paths, &ctx.config.get().tlds)?;
    if outcome.changed() {
        render(ctx);
    }
    // `apply_policy` returns `true` only when it switched `EnterprisePoliciesEnabled` on
    // itself — remembered so removing the policy later only turns off what StackPort turned on.
    if apply_policy(runner, &ctx.paths.ssl_ca_cert())? {
        ctx.config
            .update(|c| c.ssl.firefox_enterprise_enabled_by_us = true)?;
    }
    Ok(outcome.changed())
}

/// `remove_policy`'s bool (whether anything was actually removed) is not surfaced any further
/// yet — the view returned to the frontend is unchanged.
pub(crate) fn remove_firefox_policy_blocking(
    ctx: &InstallCtx,
    runner: &dyn CommandRunner,
) -> AppResult<()> {
    let enabled_by_us = ctx.config.get().ssl.firefox_enterprise_enabled_by_us;
    remove_policy(runner, &ctx.paths.ssl_ca_cert(), enabled_by_us)?;
    if enabled_by_us {
        ctx.config
            .update(|c| c.ssl.firefox_enterprise_enabled_by_us = false)?;
    }
    Ok(())
}

/// A brand new CA, and a `_default` certificate signed by it. The Firefox policy needs no
/// change: it points at the same file, which Firefox re-reads at its next start.
pub(crate) fn regenerate_ca_blocking(
    ctx: &InstallCtx,
    runner: &dyn CommandRunner,
) -> AppResult<bool> {
    let ca_path = ctx.paths.ssl_ca_cert();
    // The old CA leaves the keychain first: its private key is about to be thrown away, and
    // leaving a root the user cannot check behind would be worse than the failed rotation. A
    // cancelled dialog for the CURRENT trusted CA aborts everything — the old CA stays in
    // place, and trusted. An old CA that cannot even be read back (hand-edited, truncated, a
    // stray file) must not abort the repair: there is no fingerprint to untrust it by, so this
    // is logged and skipped — the stale-anchor sweep below still finds and removes it from the
    // keychain by listing, not by trusting whatever happens to be on disk.
    if ca_path.is_file() {
        match read_cert_info(&ca_path) {
            Ok(info) => untrust(runner, &info.fingerprint)?,
            Err(e) => log::warn!(
                "ssl: old CA at {} could not be read, skipping its targeted untrust: {e}",
                ca_path.display()
            ),
        }
    }
    generate_ca(&ctx.paths)?;
    // The `_default` certificate was signed by the CA that just went away; `ensure_default`
    // re-issues it because the recorded CA fingerprint no longer matches.
    ensure_default(&ctx.paths, &ctx.config.get().tlds)?;
    render(ctx);

    // Stale anchors: earlier silent regenerations (`ssl::ca::ensure_ca`, e.g. at boot, when the
    // on-disk pair turned out unusable) never untrusted the CA they replaced, so the keychain
    // can hold more than one StackPort CA. Sweep every one of them that is not the CA just
    // generated — `keychain_fingerprints` has already thrown away everything the keychain's
    // substring match dragged in that is not really ours, so this list is only ever StackPort's
    // own roots. Best-effort: the new CA already exists and is already
    // (or not) trusted independently of this cleanup, so a failure here — including a cancelled
    // keychain dialog — is logged and never returned.
    match read_cert_info(&ca_path) {
        Ok(new_ca) => match keychain_fingerprints(runner) {
            Ok(fingerprints) => {
                for fp in fingerprints
                    .into_iter()
                    .filter(|fp| !fp.eq_ignore_ascii_case(&new_ca.fingerprint))
                {
                    if let Err(e) = untrust(runner, &fp) {
                        log::warn!("ssl: stale CA anchor {fp} could not be untrusted: {e}");
                    }
                }
            }
            Err(e) => log::error!("ssl: could not list keychain anchors to sweep stale ones: {e}"),
        },
        Err(e) => log::error!(
            "ssl: freshly generated CA could not be read back for the stale-anchor sweep: {e}"
        ),
    }

    Ok(true)
}

/// Hands the configuration the blocking body just rendered to a running nginx, through the one
/// shared helper ([`super::reload_nginx_and_log`]). A reload failure belongs on the service
/// card, not on this command: the certificate is already on disk, and the next start picks it
/// up anyway — so this swallows what the helper has already logged.
///
/// Still a function of its own because [`super::ssl_sites`] calls it too; the reason (English:
/// it only reaches the log) is spelled once, here.
pub(super) async fn reload_nginx(state: &AppState) {
    let _ = reload_nginx_and_log(state, "the certificate change").await;
}

#[tauri::command]
pub async fn ssl_status(state: State<'_, AppState>) -> AppResult<SslView> {
    current_view(&state).await
}

/// The testable body of `ssl_trust_ca` — a bare `&AppState` can be constructed in a unit test,
/// unlike a `tauri::State`. Every command on this page that can re-render takes `sites_ops` the
/// same way (review I1); the guard is released before the reload and the view, neither of which
/// reads the site list to write it back.
pub(crate) async fn trust_ca(state: &AppState) -> AppResult<SslView> {
    let ctx = state.install_ctx()?;
    let runner = state.runner.clone();
    let reload = blocking_under_sites_lock(&state.sites_ops, move || {
        trust_ca_blocking(&ctx, runner.as_ref())
    })
    .await?;
    state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
    if reload {
        reload_nginx(state).await;
    }
    current_view(state).await
}

#[tauri::command]
pub async fn ssl_trust_ca(state: State<'_, AppState>) -> AppResult<SslView> {
    trust_ca(&state).await
}

#[tauri::command]
pub async fn ssl_untrust_ca(state: State<'_, AppState>) -> AppResult<SslView> {
    let ctx = state.install_ctx()?;
    let runner = state.runner.clone();
    blocking(move || untrust_ca_blocking(&ctx, runner.as_ref())).await?;
    current_view(&state).await
}

#[tauri::command]
pub async fn ssl_apply_firefox_policy(state: State<'_, AppState>) -> AppResult<SslView> {
    let ctx = state.install_ctx()?;
    let runner = state.runner.clone();
    let reload = blocking_under_sites_lock(&state.sites_ops, move || {
        apply_firefox_policy_blocking(&ctx, runner.as_ref())
    })
    .await?;
    state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
    if reload {
        reload_nginx(&state).await;
    }
    current_view(&state).await
}

#[tauri::command]
pub async fn ssl_remove_firefox_policy(state: State<'_, AppState>) -> AppResult<SslView> {
    let ctx = state.install_ctx()?;
    let runner = state.runner.clone();
    blocking(move || remove_firefox_policy_blocking(&ctx, runner.as_ref())).await?;
    state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
    current_view(&state).await
}

#[tauri::command]
pub async fn ssl_regenerate_ca(state: State<'_, AppState>) -> AppResult<SslView> {
    let ctx = state.install_ctx()?;
    let runner = state.runner.clone();
    let reload = blocking_under_sites_lock(&state.sites_ops, move || {
        regenerate_ca_blocking(&ctx, runner.as_ref())
    })
    .await?;
    if reload {
        reload_nginx(&state).await;
    }
    current_view(&state).await
}

#[cfg(test)]
#[path = "ssl_lock_tests.rs"]
mod lock_tests;
#[cfg(test)]
#[path = "ssl_regenerate_tests.rs"]
mod regenerate_tests;
#[cfg(test)]
#[path = "ssl_tests.rs"]
mod tests;

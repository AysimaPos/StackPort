//! The DNS page's IPC layer: what `/etc/resolver` holds, the configured TLD list and a name
//! lookup test (Plan 04, Task 8). A thin controller — every rule lives in `dns::resolver`,
//! `dns::service` and `services::configure`.
use std::path::Path;

use tauri::State;

use super::settings::validate_config;
use super::{blocking, blocking_under_sites_lock, reload_nginx_and_log};
use crate::core::config::StepState;
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::events::SETTINGS_CHANGED;
use crate::core::state::AppState;
use crate::core::text::{msg, Pair};
use crate::dns::resolver::{
    install, resolver_state, uninstall_in, valid_tld, ResolverState, BUILTIN_TLD, RESOLVER_DIR,
};
use crate::installer::steps::InstallCtx;
use crate::process::cmd::CommandRunner;
use crate::services::configure::configure_all;

/// The page's read model lives next door so both files stay under the size limit
/// (CLAUDE.md §4.1) and is re-exported here: `commands::dns::DnsView` stays the path
/// `generate_handler!`, the frontend types and the tests all use.
#[path = "dns_view.rs"]
mod view;
pub(crate) use view::*;

/// The same wording `settings::validate_config` and `dns::resolver` use for a refused TLD.
const TLD_HINT: Pair = Pair(
    "Küçük harf, rakam ve tire kullan; 'local' mDNS için ayrılmıştır",
    "Use lower-case letters, digits and hyphens; 'local' is reserved for mDNS",
);
/// What to do about a resolver file that was written just before the configuration failed to
/// save: adding the suffix again succeeds once the store works, and removing it then takes the
/// file with it.
const ORPHAN_HINT: Pair = Pair(
    "Çözümleyici dosyası yazıldı ama ayar kaydedilemedi; uzantıyı yeniden ekleyip kaldırarak \
     temizleyebilirsin",
    "The resolver file was written but the setting could not be saved; add the suffix again and \
     remove it to clean up",
);
/// The one wording for "this suffix is already in the list", used by both the snapshot check
/// and the in-lock re-check in [`add_tld_blocking`].
const DUPLICATE_TLD: Pair = Pair("Bu uzantı zaten ekli", "This suffix is already in the list");

/// A suffix that is already there is not a broken input and not a failed save: it has a kind of
/// its own, which is how [`add_tld_blocking`]'s orphan rule tells the duplicate race apart from
/// a configuration that really could not be stored — the message used to carry that, and a copy
/// edit would have silently turned the race into an orphan report. The DNS page shows
/// [`ErrorKind::DuplicateTld`] as a warning rather than as a failed command.
fn duplicate_tld() -> AppError {
    AppError::new(ErrorKind::DuplicateTld, DUPLICATE_TLD)
}

/// `" .LocalDev "` → `localdev`: what the user typed, in the shape it would be stored in.
fn normalize_tld(tld: &str) -> String {
    let lowered = tld.trim().to_ascii_lowercase();
    lowered.strip_prefix('.').unwrap_or(&lowered).to_string()
}

/// Re-renders everything that follows the TLD list (the `_default` certificate's SANs,
/// phpMyAdmin's `server_name`, the vhosts). The TLD is already stored by the time this runs,
/// so a failure here is a warning in the log, not a failed command.
///
/// The caller holds `AppState::sites_ops` — `configure_all` prunes site-owned files (review
/// I1). Its `site_certs_issued` needs no wiring here: both commands below reload a running
/// nginx unconditionally afterwards.
fn render(ctx: &InstallCtx) {
    if let Err(e) = configure_all(ctx) {
        log::error!("dns: configure_all after a tld change failed: {e}");
    }
}

/// One password prompt for every configured TLD whose resolver file is not already ours at the
/// current port: `Missing` (never installed), `Stale` (ours, written for an older `ports.dns`)
/// and `Foreign` (a Herd/Valet leftover). The foreign one is overwritten only here, where the
/// user asked for it after seeing its content on the page.
pub(crate) fn install_resolvers_blocking(
    ctx: &InstallCtx,
    runner: &dyn CommandRunner,
    dir: &Path,
) -> AppResult<()> {
    let config = ctx.config.get();
    let port = config.ports.dns;
    let needed: Vec<String> = config
        .tlds
        .iter()
        .filter(|tld| {
            matches!(
                resolver_state(dir, tld, port),
                ResolverState::Missing
                    | ResolverState::Stale { .. }
                    | ResolverState::Foreign { .. }
            )
        })
        .cloned()
        .collect();
    // An empty list asks for nothing at all (`install` runs no script), and still counts as a
    // finished setup step: every configured TLD already resolves.
    install(runner, &ctx.paths, port, &needed)?;
    if config.setup.dns != StepState::Done {
        ctx.config.update(|c| c.setup.dns = StepState::Done)?;
    }
    Ok(())
}

pub(crate) fn add_tld_blocking(
    ctx: &InstallCtx,
    runner: &dyn CommandRunner,
    tld: &str,
) -> AppResult<()> {
    let tld = normalize_tld(tld);
    if !valid_tld(&tld) {
        return Err(
            AppError::invalid(msg!("Geçersiz TLD: {tld}", "Invalid TLD: {tld}")).hint(TLD_HINT),
        );
    }
    let config = ctx.config.get();
    if config.tlds.contains(&tld) {
        return Err(duplicate_tld());
    }
    // The privileged step first: a cancelled password dialog must not leave a configured TLD
    // behind that nothing resolves. `install` skips `localhost` on its own — macOS resolves
    // `*.localhost` without a file — so that one never prompts.
    install(
        runner,
        &ctx.paths,
        config.ports.dns,
        std::slice::from_ref(&tld),
    )?;
    let saved = ctx.config.try_update(|c| {
        // Checked again under the store's write lock: the snapshot above is from before the
        // password dialog, and nothing else may have added the same TLD in the meantime.
        if c.tlds.contains(&tld) {
            return Err(duplicate_tld());
        }
        c.tlds.push(tld.clone());
        validate_config(c)
    });
    if let Err(e) = saved {
        // The privileged step is done and the file is on disk, but the configuration that
        // would have listed it is not — say where the orphan is instead of leaving a resolver
        // file nothing in StackPort accounts for. Two failures are NOT orphans: `localhost`
        // never got a file, and the in-lock duplicate race means a concurrent caller saved the
        // very same TLD, so the file this call wrote is exactly the one that TLD needs.
        if tld != BUILTIN_TLD && e.kind != ErrorKind::DuplicateTld {
            log::error!(
                "dns: {RESOLVER_DIR}/{tld} was written but the tld could not be saved: {e}"
            );
            return Err(e.hint(ORPHAN_HINT));
        }
        return Err(e);
    }
    render(ctx);
    Ok(())
}

/// Spec §6 / review I3: a suffix a site still answers on cannot leave `config.tlds`.
/// `dns::server::answer` only answers names under the configured TLDs, so dropping one would
/// make every `*.<tld>` name return REFUSED while `/etc/resolver/<tld>` is still installed —
/// the site would simply stop resolving, with no message anywhere — and `sites::validate`
/// would refuse to edit it afterwards ("Bilinmeyen uzantı").
///
/// The single wording for both doors that can drop a TLD: [`remove_tld_blocking`] (the DNS
/// page) and `settings::update_blocking` (the arbitrary patch `settings_update` accepts).
/// `sites` is the list as [`crate::sites::store::load`] returned it, so a file that could not
/// be parsed has already stopped the caller with its own `ConfigInvalid`.
pub(crate) fn guard_tld_removal(sites: &[crate::sites::model::Site], tld: &str) -> AppResult<()> {
    let blockers = crate::sites::service::sites_using_tld(sites, tld);
    if blockers.is_empty() {
        return Ok(());
    }
    Err(AppError::new(
        ErrorKind::Conflict,
        msg!(
            "Bu uzantıyı kullanan siteler var: {}",
            "Some sites use this suffix: {}",
            blockers.join(", ")
        ),
    )
    .hint(msg!(
        "Önce bu siteleri kaldır ya da başka bir uzantıya taşı",
        "Remove these sites first or move them to another suffix"
    )))
}

pub(crate) fn remove_tld_blocking(
    ctx: &InstallCtx,
    runner: &dyn CommandRunner,
    dir: &Path,
    tld: &str,
) -> AppResult<()> {
    let tld = normalize_tld(tld);
    let config = ctx.config.get();
    if !config.tlds.contains(&tld) {
        return Err(AppError::not_found(msg!(
            "Uzantı bulunamadı: {tld}",
            "Suffix not found: {tld}"
        )));
    }
    // Before the privileged step, deliberately: a removal that is going to be refused must
    // never open the administrator dialog first. A `sites.json` that cannot be read stops this
    // too — we cannot prove nothing uses the suffix, so we do not touch `/etc/resolver`.
    guard_tld_removal(&crate::sites::store::load(&ctx.paths)?, &tld)?;
    // Removes the file only when it is exactly StackPort's own: a foreign
    // `/etc/resolver/<tld>` is left alone, and then there is nothing to ask a password for.
    // A cancelled prompt aborts before the config is touched.
    uninstall_in(
        runner,
        &ctx.paths,
        dir,
        config.ports.dns,
        std::slice::from_ref(&tld),
    )?;
    ctx.config.try_update(|c| {
        c.tlds.retain(|t| t != &tld);
        validate_config(c)
    })?;
    render(ctx);
    Ok(())
}

/// What the shared reload helper is told this page's reload was for (English: it only ever
/// reaches the log). The `_default` certificate's SANs and phpMyAdmin's `server_name` follow
/// the TLD list, so a running server would otherwise keep serving the old ones.
const RELOAD_REASON: &str = "the tld change";

#[tauri::command]
pub async fn dns_status(state: State<'_, AppState>) -> AppResult<DnsView> {
    current_view(&state).await
}

#[tauri::command]
pub async fn dns_install_resolvers(state: State<'_, AppState>) -> AppResult<DnsView> {
    let ctx = state.install_ctx()?;
    let runner = state.runner.clone();
    blocking(move || install_resolvers_blocking(&ctx, runner.as_ref(), Path::new(RESOLVER_DIR)))
        .await?;
    state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
    current_view(&state).await
}

/// The testable body of `dns_add_tld` — a bare `&AppState` can be constructed in a unit test,
/// unlike a `tauri::State`. Takes `sites_ops` for the blocking half, which re-renders
/// (review I1); the reload and the view afterwards do not need it.
pub(crate) async fn add_tld(state: &AppState, tld: String) -> AppResult<DnsView> {
    let ctx = state.install_ctx()?;
    let runner = state.runner.clone();
    blocking_under_sites_lock(&state.sites_ops, move || {
        add_tld_blocking(&ctx, runner.as_ref(), &tld)
    })
    .await?;
    state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
    // A failed reload belongs on the service card, not on this command: the TLD itself is
    // already added, and the helper has logged the reason.
    let _ = reload_nginx_and_log(state, RELOAD_REASON).await;
    current_view(state).await
}

#[tauri::command]
pub async fn dns_add_tld(state: State<'_, AppState>, tld: String) -> AppResult<DnsView> {
    add_tld(&state, tld).await
}

/// Takes `sites_ops` for the same reason as [`add_tld`].
#[tauri::command]
pub async fn dns_remove_tld(state: State<'_, AppState>, tld: String) -> AppResult<DnsView> {
    let ctx = state.install_ctx()?;
    let runner = state.runner.clone();
    blocking_under_sites_lock(&state.sites_ops, move || {
        remove_tld_blocking(&ctx, runner.as_ref(), Path::new(RESOLVER_DIR), &tld)
    })
    .await?;
    state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
    let _ = reload_nginx_and_log(&state, RELOAD_REASON).await;
    current_view(&state).await
}

#[tauri::command]
pub async fn dns_test(state: State<'_, AppState>, host: String) -> AppResult<DnsTestResult> {
    let ctx = state.install_ctx()?;
    let runner = state.runner.clone();
    blocking(move || test_blocking(&ctx, runner.as_ref(), &host)).await
}

#[cfg(test)]
#[path = "dns_lock_tests.rs"]
mod lock_tests;
#[cfg(test)]
#[path = "dns_tld_tests.rs"]
mod tld_tests;
#[cfg(test)]
#[path = "dns_view_tests.rs"]
mod view_tests;

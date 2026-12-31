//! Removing one installed version of a package.

use super::install::{reload_dependents, InFlight};
use super::ops::PackageOps;
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::events::{PACKAGES_CHANGED, SETTINGS_CHANGED};
use crate::core::jobs::JobHandle;
use crate::core::state::AppState;
use crate::core::text::msg;
use crate::services::php::PHP_ID;
use crate::services::updates::{replaced_by, shares_data};

/// Removes `version` of package `id`. Refused while a process runs exactly this version.
pub async fn uninstall_package(
    state: &AppState,
    id: &str,
    version: &str,
    purge_data: bool,
) -> AppResult<()> {
    let ops = PackageOps::of(state, id)?;
    // An install planned its steps from what is on disk now — for MySQL, from the data directory
    // `purge_data` deletes — so nothing of the package goes while one runs, nor starts meanwhile.
    let _in_flight = InFlight::claim(&state.installing, id)?;
    remove_version(&ops, version, purge_data).await
}

/// Removes every installed version a newer one took the place of; their data and settings belong
/// to the newer one and stay. One that cannot go does not keep the others: the first error is
/// reported after all of them were tried.
pub async fn remove_replaced(state: &AppState) -> AppResult<()> {
    let mut first_error = None;
    for pkg in state.registry.all() {
        let ops = PackageOps::of(state, pkg.id())?;
        for version in replaced_versions(&ops) {
            if let Err(e) = uninstall_package(state, pkg.id(), &version, false).await {
                log::warn!("{} {version} was not removed: {e}", pkg.id());
                first_error.get_or_insert(e);
            }
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// The installed versions nothing uses any more, newest first.
fn replaced_versions(ops: &PackageOps) -> Vec<String> {
    let installed = ops.installed();
    installed
        .iter()
        .filter(|v| replaced_by(ops.pkg.as_ref(), &v.version, &installed).is_some())
        .map(|v| v.version.clone())
        .collect()
}

/// The end of a successful update to `version`: `way_back`, the version that was in use, stays and
/// the others it replaced in its series go. Tidying up is not what the user asked for, so another
/// series, a version with files of theirs in it and one that cannot go now are left alone.
pub(super) async fn keep_one_way_back(
    ops: &PackageOps,
    version: &str,
    way_back: &str,
    job: &JobHandle,
) {
    let installed = ops.installed();
    let line = ops.pkg.line(version);
    let spare = installed
        .iter()
        .filter(|v| replaced_by(ops.pkg.as_ref(), &v.version, &installed) == Some(version))
        .filter(|v| v.version != way_back)
        .filter(|v| ops.pkg.line(&v.version) == line && !ops.pkg.holds_user_files(v));
    for old in spare.map(|v| v.version.as_str()) {
        match remove_version(ops, old, false).await {
            Ok(()) => job.log(msg!(
                "Eski {old} sürümü silindi",
                "The old version {old} was deleted"
            )),
            Err(e) => log::warn!("{} {old} was not removed: {e}", ops.pkg.id()),
        }
    }
}

/// The removal itself, for a caller that holds the package's claim.
///
/// Async because its filesystem half runs on a blocking thread: removing a version directory,
/// re-rendering every dependent config and swapping the phpMyAdmin symlink are all blocking
/// work that must not sit on the async runtime (the cheap eligibility checks above it are not).
async fn remove_version(ops: &PackageOps, version: &str, purge_data: bool) -> AppResult<()> {
    let PackageOps { pkg, ctx, .. } = ops;
    let id = pkg.id();
    let versions = ops.installed();
    let purge_data = purge_data && !shares_data(pkg.as_ref(), version, &versions);
    let installed = versions
        .into_iter()
        .find(|v| v.version == version)
        .ok_or_else(|| {
            AppError::new(
                ErrorKind::NotInstalled,
                msg!(
                    "{} {} kurulu değil",
                    "{} {} is not installed",
                    pkg.display_name(),
                    version
                ),
            )
        })?;
    // One critical section for the whole decision *and* the removal (review I1): the PHP guard
    // reads `sites.json`, `configure_all` re-reads it and prunes every site-owned file whose id
    // is not in the list. A site added between the guard's read and the render would be missed
    // by the guard and pruned by the render, so both happen under one acquisition — taken here
    // and held through `blocking`, which is what `blocking_under_sites_lock` documents for a
    // caller that already holds the guard.
    //
    // It is taken **before** the supervisor's `ops` lock, because that is the order the rest of
    // the app uses: `commands::sites` holds this one across `sup.start` and the nginx reload, and
    // the guided uninstall holds it across `sup.stop_all`. Taking `ops` first here would let an
    // ordinary site save and an ordinary package uninstall block on each other forever. The
    // supervisor guard below is a `try_lock`, so in this order nothing ever waits on two locks.
    let sites_guard = ops.sites_ops.lock().await;
    // Held for the removal, not merely consulted before it: a check that only proves the service
    // was stopped *before* the deletion began leaves an autostart, a tray click or a queued start
    // free to execute binaries that are disappearing.
    let service_guard = match &ops.sup {
        Some(sup) => Some(sup.uninstall_guard(id, installed.series.as_deref(), version)?),
        None => None,
    };
    // Spec §6: a PHP version some site runs on is only removable once another installed
    // version of the same series can take over. Checked before the package is touched, so a
    // refused uninstall leaves the installation exactly as it was.
    if pkg.id() == PHP_ID {
        if let Some(series) = installed.series.as_deref() {
            let another_version_remains = pkg
                .installed(&ctx.paths)
                .into_iter()
                .any(|v| v.version != installed.version && v.series.as_deref() == Some(series));
            // `sites::store::load_or_log`'s tolerance, with the one thing the shared helper
            // cannot say: not merely that the file was unusable, but that *this guard* then let
            // an uninstall through without checking it. One read, one line, and never an error —
            // a `sites.json` nobody can parse must not wedge the installer.
            let sites = crate::sites::store::load(&ctx.paths).unwrap_or_else(|e| {
                log::warn!(
                    "sites.json unusable ({e}); the PHP uninstall guard allowed {id} {version} without checking it"
                );
                Vec::new()
            });
            crate::sites::service::guard_php_uninstall(&sites, series, another_version_remains)?;
        }
    }
    let (pkg2, ctx2) = (pkg.clone(), ctx.clone());
    crate::commands::blocking(move || -> AppResult<()> {
        pkg2.uninstall(&installed, &ctx2, purge_data)?;
        crate::services::configure::configure_all(&ctx2)?;
        Ok(())
    })
    .await?;
    // The binaries are gone, which is all this guard was ever protecting — and it has to go
    // before the reload below, because `Supervisor::reload` takes the very same `ops` mutex and
    // `tokio::sync::Mutex` is not re-entrant: holding it here would hang the command forever and
    // leave the lock held for the life of the process.
    drop(service_guard);
    drop(sites_guard);
    if let Some(sup) = &ops.sup {
        sup.refresh();
        reload_dependents(sup, &ctx.paths, id).await;
    }
    ops.sink
        .emit(PACKAGES_CHANGED, serde_json::json!({ "id": id }));
    if pkg.id() == PHP_ID {
        ops.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
    }
    Ok(())
}

#[cfg(test)]
#[path = "remove_guard_tests.rs"]
mod guard_tests;
#[cfg(test)]
#[path = "remove_tests.rs"]
mod tests;

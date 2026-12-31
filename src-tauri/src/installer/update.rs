//! Updating a package: the newer version is installed next to the one in use, and only then does
//! the service that still runs the old one restart into it.
//!
//! The version that was in use stays installed: it is what the user goes back to if the new one
//! misbehaves. Once the new one runs, the other old ones have served their purpose and are removed.

use std::sync::Arc;

use super::install::plan_install;
use super::remove::keep_one_way_back;
use crate::core::errors::{AppError, AppResult};
use crate::core::state::AppState;
use crate::core::text::{msg, Text};
use crate::process::supervisor::Supervisor;
use crate::services::runtime::ServiceStatus;
use crate::services::updates::{available_updates, PackageUpdate};

/// Starts the job that updates package `id` to `version`; returns the job's id.
pub fn update_package(state: &AppState, id: &str, version: &str) -> AppResult<String> {
    let update = offered_update(state, id, version)?;
    let plan = plan_install(state, id, version)?;
    let title = msg!("{} sürümüne güncelleniyor", "Updating to {}", plan.label());
    let id = id.to_string();
    Ok(state.jobs.spawn("update", &title, move |job| async move {
        plan.run(&job).await?;
        let way_back = match &plan.ops.sup {
            Some(sup) if sup.list().iter().any(|s| serves(s, &id)) => {
                job.log(msg!(
                    "Çalışan servis yeni sürüme geçiriliyor…",
                    "Moving the running service to the new version…"
                ));
                restart_updated(sup, &id, &update, &plan.label()).await?
            }
            // A tool: its newest installed version was the one in use.
            _ => Some(update.from.clone()),
        };
        if let Some(way_back) = way_back {
            keep_one_way_back(&plan.ops, &update.to, &way_back, &job).await;
        }
        job.log(msg!("Güncelleme tamamlandı", "The update is complete"));
        Ok(())
    }))
}

/// The update to `version` the catalog offers right now, which also names the version it replaces.
fn offered_update(state: &AppState, id: &str, version: &str) -> AppResult<PackageUpdate> {
    let ctx = state.install_ctx()?;
    let pkg = state.registry.get(id).ok_or_else(|| {
        AppError::not_found(msg!("Paket bulunamadı: {id}", "Package not found: {id}"))
    })?;
    available_updates(pkg.as_ref(), &state.manifest(), &pkg.installed(&ctx.paths))
        .into_iter()
        .find(|u| u.to == version)
        .ok_or_else(|| {
            AppError::not_found(msg!(
                "{} için {version} güncellemesi yok",
                "There is no update to {version} for {}",
                pkg.display_name()
            ))
            .hint(msg!(
                "Sürüm listesi az önce değişmiş olabilir; Servisler sayfasındaki güncel listeye \
                 bak",
                "The version list may just have changed; look at the current list on the Services \
                 page"
            ))
        })
}

/// Whether `service` runs package `id`: `nginx`, or one series of it like `php-8.4`.
fn serves(service: &ServiceStatus, id: &str) -> bool {
    service
        .id
        .strip_prefix(id)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
}

/// Restarts the package's service that was waiting for exactly this version, and returns the
/// version it ran until then — the one known to work, which an update that was refused earlier can
/// have made older than `update.from`. `None` when nothing was switched, so nothing is proven yet.
/// A service that waits for another version — installed earlier without a restart — is not this
/// update's business.
async fn restart_updated(
    sup: &Arc<Supervisor>,
    id: &str,
    update: &PackageUpdate,
    label: &Text,
) -> AppResult<Option<String>> {
    let mut ran = None;
    for service in sup.list() {
        if serves(&service, id) && service.pending_version.as_deref() == Some(update.to.as_str()) {
            let switched = sup
                .restart_outdated(&service.id)
                .await
                .map_err(|e| not_switched(label, update, e, sup.is_running(&service.id)))?;
            if switched.is_some() {
                ran = service.version;
            }
        }
    }
    Ok(ran)
}

/// The version is installed but its service does not run it: say both, and what to do. The old
/// process is still there when the new version refused the configuration before the switch.
fn not_switched(
    label: &Text,
    update: &PackageUpdate,
    cause: AppError,
    old_still_runs: bool,
) -> AppError {
    let (from, to) = (&update.from, &update.to);
    let details = match &cause.details {
        Some(more) => Text::both(|| format!("{}\n{more}", cause.message)),
        None => cause.message.clone(),
    };
    let (what, hint) = if old_still_runs {
        (
            msg!(
                "servis yeni sürüme geçirilemedi",
                "the service could not be moved to the new version"
            ),
            msg!(
                "{from} çalışmaya devam ediyor. Ayrıntıdaki sorunu düzeltip servisi yeniden \
                 başlat ya da {to} sürümünü kaldır",
                "{from} keeps running. Fix the problem in the details and restart the service, or \
                 uninstall {to}"
            ),
        )
    } else {
        (
            msg!(
                "servis yeni sürümle başlatılamadı",
                "the service could not start with the new version"
            ),
            msg!(
                "Eski sürüme dönmek için Servisler sayfasından {to} sürümünü kaldırıp servisi \
                 başlat; {from} hâlâ kurulu",
                "To go back, uninstall {to} on the Services page and start the service; {from} is \
                 still installed"
            ),
        )
    };
    AppError::new(
        cause.kind,
        msg!(
            "{label} kuruldu ama {what}",
            "{label} was installed but {what}"
        ),
    )
    .hint(hint)
    .details(details)
}

#[cfg(test)]
#[path = "update_tests.rs"]
mod tests;

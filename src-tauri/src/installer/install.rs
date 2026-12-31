use std::path::Path;
use std::sync::Arc;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::events::{PACKAGES_CHANGED, SETTINGS_CHANGED};
use crate::core::fsx;
use crate::core::jobs::JobHandle;
use crate::core::paths::Paths;
use crate::core::state::{AppState, InFlightInstalls};
use crate::core::text::{msg, Text};
use crate::installer::disk::{largest_asset_size, preflight_disk, required_free_bytes};
use crate::installer::manifest::VersionManifest;
use crate::installer::news::see_installed;
use crate::installer::ops::PackageOps;
use crate::installer::steps::{run_install_steps, InstallStep};
use crate::process::supervisor::Supervisor;
use crate::services::cacert::CACERT_ID;
use crate::services::configure::{
    apply_nginx_if_running, installed_php_series, reload_php_if_running,
};
use crate::services::php::PHP_ID;
use crate::services::traits::{mark_installed, InstalledVersion, INSTALLED_MARKER};
use crate::services::updates::replaced_by;

/// Holds the per-package claim for one install or removal and releases it on drop, so a finished,
/// failed, cancelled or panicking job never leaves the package blocked. The claim is the package
/// id alone — see [`crate::core::state::InFlightInstalls`] for why a version is not part of it.
pub(super) struct InFlight {
    set: InFlightInstalls,
    key: String,
}

impl InFlight {
    pub(super) fn claim(set: &InFlightInstalls, id: &str) -> AppResult<Self> {
        let key = id.to_string();
        let mut guard = set.lock().map_err(|_| {
            AppError::internal(msg!(
                "Kurulum kilidi bozuldu (poisoned)",
                "The install lock is broken (poisoned)"
            ))
        })?;
        if !guard.insert(key.clone()) {
            return Err(AppError::new(
                ErrorKind::Conflict,
                msg!(
                    "Bu paketin bir sürümü zaten kuruluyor",
                    "A version of this package is already being installed"
                ),
            )
            .hint(msg!(
                "İlerlemeyi İşler panelinden izleyebilirsin",
                "You can follow its progress in the Jobs panel"
            ))
            .details("installs serialize per package: versions share config and shims"));
        }
        drop(guard);
        Ok(Self {
            set: set.clone(),
            key,
        })
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        match self.set.lock() {
            Ok(mut set) => {
                set.remove(&self.key);
            }
            Err(_) => log::error!("in-flight install set is poisoned"),
        }
    }
}

/// Everything one install needs, gathered and checked before its job starts, so that a refusal is
/// an answer to the click and not a failed job. Holds the package's claim for as long as it lives.
pub(super) struct InstallPlan {
    pub(super) ops: PackageOps,
    entry: VersionManifest,
    steps: Vec<InstallStep>,
    _in_flight: InFlight,
}

pub(super) fn plan_install(state: &AppState, id: &str, version: &str) -> AppResult<InstallPlan> {
    let ops = PackageOps::of(state, id)?;
    let entry = state
        .manifest()
        .version(id, version)
        .ok_or_else(|| {
            AppError::not_found(msg!(
                "Sürüm bulunamadı: {id} {version}",
                "Version not found: {id} {version}"
            ))
            .hint(msg!(
                "Sürüm listesi az önce yenilenmiş olabilir; listeden güncel sürümü seç",
                "The version list may just have been refreshed; pick a current version from it"
            ))
        })?
        .clone();
    let (name, installed) = (ops.pkg.display_name(), ops.installed());
    if installed.iter().any(|v| v.version == version) {
        return Err(AppError::new(
            ErrorKind::AlreadyInstalled,
            msg!(
                "{name} {version} zaten kurulu",
                "{name} {version} is already installed"
            ),
        ));
    }
    if let Some(newer) = replaced_by(ops.pkg.as_ref(), version, &installed) {
        return Err(AppError::new(
            ErrorKind::Conflict,
            msg!(
                "{name} {newer} kuruluyken {version} kullanılmaz",
                "{version} is not used while {name} {newer} is installed"
            ),
        )
        .hint(msg!(
            "{version} sürümüne geçmek için önce {newer} sürümünü kaldır",
            "To go to {version}, uninstall {newer} first"
        )));
    }
    Ok(InstallPlan {
        steps: ops.pkg.install_steps(&entry, &ops.ctx.paths)?,
        _in_flight: InFlight::claim(&state.installing, id)?,
        ops,
        entry,
    })
}

pub fn install_package(state: &AppState, id: &str, version: &str) -> AppResult<String> {
    let plan = plan_install(state, id, version)?;
    let title = msg!("{} kuruluyor", "Installing {}", plan.label());
    Ok(state.jobs.spawn("install", &title, move |job| async move {
        plan.run(&job).await?;
        job.log(msg!("Kurulum tamamlandı", "The install is complete"));
        Ok(())
    }))
}

impl InstallPlan {
    /// "PHP 8.4.29".
    pub(super) fn label(&self) -> Text {
        Text::both(|| format!("{} {}", self.ops.pkg.display_name(), self.entry.version))
    }

    /// Installs the version and hands its configuration to whatever is running.
    pub(super) async fn run(&self, job: &JobHandle) -> AppResult<()> {
        let (id, version) = (self.ops.pkg.id(), self.entry.version.as_str());
        let service_dir = self.ops.ctx.paths.service_dir(id, version);
        // A *marked* installation that was already there is not ours to delete if this install
        // fails. A directory without the marker is the leftover of a killed or failed run: it is
        // already invisible to `Package::installed`, and it is cleared first so it cannot
        // half-shadow the new tree with files no step overwrites.
        let existed_before = service_dir.join(INSTALLED_MARKER).exists();
        // A failure up to and including the completion marker leaves no trustworthy version
        // directory behind, so an install that did not pre-exist is cleaned up.
        if let Err(e) = self.unpack(job, &service_dir, existed_before).await {
            if !existed_before {
                log::warn!(
                    "install of {id} {version} failed ({e}); removing {}",
                    service_dir.display()
                );
                if let Err(cleanup) = fsx::remove_dir_if_exists(&service_dir) {
                    log::warn!("could not remove {}: {cleanup}", service_dir.display());
                }
            }
            return Err(e);
        }

        // The version is installed and marked at this point, so a cross-package configuration
        // failure must not remove it — it is returned as-is, with no cleanup.
        let ctx = self.ops.ctx.clone();
        job.log(msg!(
            "Bağlı servisler yapılandırılıyor…",
            "Configuring the services that depend on it…"
        ));
        // The job body is async, so the guard is taken with `.await` here and held while the
        // render runs on a blocking thread — never `blocking_lock()`, which panics on a runtime
        // worker thread. Taken only now: holding it across a download would block every site
        // mutation for the whole install.
        crate::commands::blocking_under_sites_lock(&self.ops.sites_ops, move || {
            crate::services::configure::configure_all(&ctx)
        })
        .await?;
        if let Some(sup) = &self.ops.sup {
            sup.refresh();
            reload_dependents(sup, &self.ops.ctx.paths, id).await;
        }
        see_installed(&self.ops.ctx.config, self.ops.pkg.as_ref(), version);

        self.ops
            .sink
            .emit(PACKAGES_CHANGED, serde_json::json!({ "id": id }));
        if id == PHP_ID {
            self.ops.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
        }
        Ok(())
    }

    /// Disk check, the package's own steps, its `post_install` and the completion marker.
    async fn unpack(
        &self,
        job: &JobHandle,
        service_dir: &Path,
        existed_before: bool,
    ) -> AppResult<()> {
        // Spec §3.2, inside the job: `df` is a shell-out and belongs on a blocking thread,
        // and a refusal here is a failed job the user can read, not a silent half-install.
        if let Some(need) = largest_asset_size(&self.entry).map(required_free_bytes) {
            let root = self.ops.ctx.paths.root().to_path_buf();
            let probe = root.clone();
            let free = tokio::task::spawn_blocking(move || {
                crate::commands::system::disk_free_bytes(&probe)
            })
            .await
            .map_err(|e| AppError::internal(e.to_string()))?;
            preflight_disk(&root, need, free)?;
        }
        if !existed_before && service_dir.exists() {
            log::warn!(
                "removing an unmarked leftover at {} before installing {}",
                service_dir.display(),
                self.label()
            );
            let stale = service_dir.to_path_buf();
            tokio::task::spawn_blocking(move || fsx::remove_dir_if_exists(&stale))
                .await
                .map_err(|e| AppError::internal(e.to_string()))??;
        }
        run_install_steps(&self.steps, &self.ops.ctx, job).await?;
        let installed = InstalledVersion {
            id: self.ops.pkg.id().to_string(),
            version: self.entry.version.clone(),
            series: self.entry.series.clone(),
            path: service_dir.to_path_buf(),
        };
        job.log(msg!("Yapılandırılıyor…", "Configuring…"));
        let (pkg, ctx) = (self.ops.pkg.clone(), self.ops.ctx.clone());
        tokio::task::spawn_blocking(move || pkg.post_install(&installed, &ctx))
            .await
            .map_err(|e| AppError::internal(e.to_string()))??;
        // Written last: only a directory carrying this marker counts as installed.
        mark_installed(service_dir)
    }
}

/// Hands the daemons that are already serving the configuration that package `id`'s install or
/// removal has just rendered: nginx always, and after a CA bundle change every php-fpm too — it
/// reads the bundle's path when it loads its ini files, so it would go on using the old one.
///
/// A reload that fails is logged and nothing more: it must not undo a completed install, nor
/// report a removal that did happen as failed. Deliberately **not**
/// `commands::reload_nginx_and_log` (ruling A2-2): that helper lives in the command layer and
/// takes `&AppState`; this sits below it, so calling it would invert the layering.
pub(super) async fn reload_dependents(sup: &Arc<Supervisor>, paths: &Paths, id: &str) {
    if let Err(e) = apply_nginx_if_running(sup).await {
        log::warn!("nginx not reloaded after a change to {id}: {e}");
    }
    if id != CACERT_ID {
        return;
    }
    for series in installed_php_series(paths) {
        if let Err(e) = reload_php_if_running(sup, &series).await {
            log::warn!("php-{series} not reloaded after a change to {id}: {e}");
        }
    }
}

#[cfg(test)]
#[path = "install_disk_tests.rs"]
mod disk_tests;
#[cfg(test)]
#[path = "install_testkit.rs"]
pub(super) mod testkit;
#[cfg(test)]
#[path = "install_tests.rs"]
mod tests;

//! Composer as a package: one `composer.phar` per version under `services/composer/<version>/`,
//! the `bin/composer` shim, and the `COMPOSER_HOME` rule of spec §4.9. The Laravel doctor's
//! `composer install` fix is what needs it.
use std::path::{Path, PathBuf};

use super::traits::{
    installed_versions_with_marker, InstalledVersion, ManifestNeeds, Package, PackageKind,
    INSTALLED_MARKER,
};
use crate::core::errors::{AppError, AppResult};
use crate::core::fsx;
use crate::core::paths::{home, Paths};
use crate::core::text::{msg, Text};
use crate::installer::manifest::VersionManifest;
use crate::installer::steps::{InstallCtx, InstallStep};
use crate::process::cmd::SYSTEM_PATH;
use crate::shell::shims::{remove_composer_shim, render_composer_shim};

pub const COMPOSER_ID: &str = "composer";
pub const PHAR: &str = "composer.phar";

pub struct ComposerPackage;

pub fn installed_composer(paths: &Paths) -> Option<InstalledVersion> {
    ComposerPackage.installed(paths).into_iter().next()
}

/// Testable core of [`composer_home`]: the user's own Composer directory when they already have
/// one (so a global setup keeps working), else StackPort's `config/composer/`.
pub fn composer_home_in(home: &Path, paths: &Paths) -> PathBuf {
    for candidate in [home.join(".composer"), home.join(".config/composer")] {
        if candidate.is_dir() {
            return candidate;
        }
    }
    paths.composer_home_dir()
}

pub fn composer_home(paths: &Paths) -> PathBuf {
    composer_home_in(&home(), paths)
}

/// The environment every `php artisan` / `composer` run gets: nothing inherited, StackPort's
/// own `php.ini` and `conf.d`, and a `HOME` — Composer wants one even when `COMPOSER_HOME` is
/// set (verified against composer 2.10.3 with `env -i`).
pub fn php_env(paths: &Paths, series: &str) -> Vec<(String, String)> {
    vec![
        ("PATH".to_string(), SYSTEM_PATH.to_string()),
        ("HOME".to_string(), home().display().to_string()),
        (
            "PHPRC".to_string(),
            paths
                .php_config_dir(series)
                .join("php.ini")
                .display()
                .to_string(),
        ),
        (
            "PHP_INI_SCAN_DIR".to_string(),
            paths
                .php_config_dir(series)
                .join("conf.d")
                .display()
                .to_string(),
        ),
        (
            "COMPOSER_HOME".to_string(),
            composer_home(paths).display().to_string(),
        ),
        ("COMPOSER_NO_INTERACTION".to_string(), "1".to_string()),
    ]
}

impl Package for ComposerPackage {
    fn id(&self) -> &'static str {
        COMPOSER_ID
    }
    fn display_name(&self) -> Text {
        "Composer".into()
    }
    fn kind(&self) -> PackageKind {
        PackageKind::Tool
    }
    fn manifest_needs(&self) -> ManifestNeeds {
        ManifestNeeds {
            assets: &["phar"],
            ..ManifestNeeds::default()
        }
    }
    fn installed(&self, paths: &Paths) -> Vec<InstalledVersion> {
        installed_versions_with_marker(&paths.composer_root(), &[PHAR, INSTALLED_MARKER])
            .into_iter()
            .map(|(version, path)| InstalledVersion {
                id: COMPOSER_ID.into(),
                version,
                series: None,
                path,
            })
            .collect()
    }
    fn install_steps(
        &self,
        version: &VersionManifest,
        paths: &Paths,
    ) -> AppResult<Vec<InstallStep>> {
        let phar = version.assets.get("phar").ok_or_else(|| {
            AppError::internal(msg!(
                "Manifest'te bu sürüm için dosya yok",
                "The manifest has no file for this version"
            ))
            .details("manifest: composer phar asset missing")
        })?;
        let dir = paths.service_dir(COMPOSER_ID, &version.version);
        // The upstream file is always called composer.phar, so the cache entry carries the
        // version — two versions must not share one cached download.
        let cached = paths
            .cache_downloads()
            .join(format!("composer-{}.phar", version.version));
        Ok(vec![
            InstallStep::CreateDirs { dirs: vec![dir] },
            InstallStep::Download {
                label: format!("Composer {}", version.version).into(),
                url: phar.url.clone(),
                sha256: phar.sha256.clone(),
                dest: cached.clone(),
            },
            InstallStep::CopyFile {
                src: cached,
                dest: paths.composer_phar(&version.version),
                mode: 0o644,
            },
        ])
    }
    fn post_install(&self, installed: &InstalledVersion, ctx: &InstallCtx) -> AppResult<()> {
        let chosen = composer_home(&ctx.paths);
        if chosen == ctx.paths.composer_home_dir() {
            std::fs::create_dir_all(&chosen).map_err(|e| {
                AppError::io(
                    msg!(
                        "COMPOSER_HOME klasörü oluşturulamadı",
                        "The COMPOSER_HOME folder could not be created"
                    ),
                    e,
                )
            })?;
        }
        render_composer_shim(
            &ctx.paths,
            &ctx.paths.composer_phar(&installed.version),
            &chosen,
        )
    }
    fn uninstall(
        &self,
        installed: &InstalledVersion,
        ctx: &InstallCtx,
        purge_data: bool,
    ) -> AppResult<()> {
        let chosen = composer_home(&ctx.paths);
        fsx::remove_dir_if_exists(&installed.path)?;
        match self
            .installed(&ctx.paths)
            .into_iter()
            .find(|v| v.version != installed.version)
        {
            // Another version is still there: point the shim at it instead of deleting it.
            Some(other) => render_composer_shim(
                &ctx.paths,
                &ctx.paths.composer_phar(&other.version),
                &chosen,
            )?,
            None => remove_composer_shim(&ctx.paths)?,
        }
        if purge_data && chosen == ctx.paths.composer_home_dir() {
            fsx::remove_dir_if_exists(&ctx.paths.composer_home_dir())?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "composer_tests.rs"]
mod tests;

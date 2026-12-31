use super::traits::{
    installed_versions_with_marker, sort_newest_first, InstalledVersion, ManifestNeeds, Package,
    PackageKind, INSTALLED_MARKER,
};
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::fsx;
use crate::core::paths::{php_series, Paths};
use crate::core::text::{msg, Text};
use crate::installer::manifest::VersionManifest;
use crate::installer::steps::{InstallCtx, InstallStep};
use crate::php::ini::ensure_php_config;
use crate::services::series_of;
use crate::shell::shims::render_shims;

pub const PHP_ID: &str = "php";
pub const PHP_FPM_MARKER: &str = "sbin/php-fpm";

pub struct PhpPackage;

impl Package for PhpPackage {
    fn id(&self) -> &'static str {
        PHP_ID
    }
    fn display_name(&self) -> Text {
        "PHP".into()
    }
    fn kind(&self) -> PackageKind {
        PackageKind::Runtime
    }

    fn manifest_needs(&self) -> ManifestNeeds {
        ManifestNeeds {
            assets: &["cli", "fpm"],
            series: true,
            ..ManifestNeeds::default()
        }
    }
    fn line(&self, version: &str) -> String {
        php_series(version)
    }
    fn side_by_side(&self) -> bool {
        true
    }
    fn installed(&self, paths: &Paths) -> Vec<InstalledVersion> {
        installed_versions_with_marker(
            &paths.service_root(PHP_ID),
            &[PHP_FPM_MARKER, INSTALLED_MARKER],
        )
        .into_iter()
        .map(|(version, path)| InstalledVersion {
            id: PHP_ID.into(),
            series: Some(php_series(&version)),
            version,
            path,
        })
        .collect()
    }

    fn install_steps(
        &self,
        version: &VersionManifest,
        paths: &Paths,
    ) -> AppResult<Vec<InstallStep>> {
        let cli = version.assets.get("cli").ok_or_else(|| {
            AppError::internal(msg!(
                "Manifest'te bu sürüm için dosya yok",
                "The manifest has no file for this version"
            ))
            .details("manifest: php cli asset missing")
        })?;
        let fpm = version.assets.get("fpm").ok_or_else(|| {
            AppError::internal(msg!(
                "Manifest'te bu sürüm için dosya yok",
                "The manifest has no file for this version"
            ))
            .details("manifest: php fpm asset missing")
        })?;
        let dir = paths.service_dir(PHP_ID, &version.version);
        let cache = paths.cache_downloads();
        let cli_archive = cache.join(cli.file_name());
        let fpm_archive = cache.join(fpm.file_name());
        Ok(vec![
            InstallStep::CreateDirs {
                dirs: vec![dir.join("bin"), dir.join("sbin")],
            },
            InstallStep::Download {
                label: format!("PHP {} CLI", version.version).into(),
                url: cli.url.clone(),
                sha256: cli.sha256.clone(),
                dest: cli_archive.clone(),
            },
            InstallStep::ExtractTarGz {
                archive: cli_archive,
                dest: dir.join("bin"),
                strip_components: cli.strip_components,
            },
            InstallStep::Download {
                label: format!("PHP {} FPM", version.version).into(),
                url: fpm.url.clone(),
                sha256: fpm.sha256.clone(),
                dest: fpm_archive.clone(),
            },
            InstallStep::ExtractTarGz {
                archive: fpm_archive,
                dest: dir.join("sbin"),
                strip_components: fpm.strip_components,
            },
            InstallStep::StripQuarantine { path: dir },
        ])
    }

    fn post_install(&self, installed: &InstalledVersion, ctx: &InstallCtx) -> AppResult<()> {
        let series = series_of(&installed.version, installed.series.as_deref());
        for bin in [
            installed.path.join("bin/php"),
            installed.path.join("sbin/php-fpm"),
        ] {
            if !bin.is_file() {
                return Err(AppError::new(
                    ErrorKind::ExtractFailed,
                    msg!(
                        "Beklenen dosya yok: {}",
                        "An expected file is missing: {}",
                        bin.display()
                    ),
                ));
            }
            fsx::set_mode(&bin, 0o755)?;
        }
        let cacert = crate::services::cacert::installed_bundle(&ctx.paths);
        ensure_php_config(&ctx.paths, &series, cacert.as_deref())?;
        // The same drop-in CacertPackage::post_install writes, so a PHP installed after the CA
        // bundle and one installed before it end up with an identical conf.d.
        if let Some(bundle) = &cacert {
            crate::services::cacert::write_dropin(&ctx.paths, &series, bundle)?;
        }
        let config = ctx.config.update(|c| {
            if c.default_php.is_none() {
                c.default_php = Some(series.clone());
            }
            c.autostart_by_default(&format!("php-{series}"));
        })?;
        // `install_package` writes the completion marker only after this returns, so the
        // version being installed is not in `installed()` yet — add it so its shim is written.
        let mut versions = self.installed(&ctx.paths);
        if !versions.iter().any(|v| v.version == installed.version) {
            versions.push(InstalledVersion {
                series: Some(series.clone()),
                ..installed.clone()
            });
            sort_newest_first(&mut versions);
        }
        render_shims(&ctx.paths, &config, &versions)
    }

    fn uninstall(
        &self,
        installed: &InstalledVersion,
        ctx: &InstallCtx,
        purge_data: bool,
    ) -> AppResult<()> {
        let series = series_of(&installed.version, installed.series.as_deref());
        fsx::remove_dir_if_exists(&installed.path)?;
        let remaining = self.installed(&ctx.paths);
        let same_series_left = remaining
            .iter()
            .any(|v| v.series.as_deref() == Some(series.as_str()));
        if purge_data && !same_series_left {
            fsx::remove_dir_if_exists(&ctx.paths.php_config_dir(&series))?;
            fsx::remove_dir_if_exists(&ctx.paths.php_log_dir(&series))?;
            fsx::remove_dir_if_exists(&ctx.paths.php_tmp_dir(&series))?;
        }
        let config = ctx.config.update(|c| {
            if !same_series_left {
                c.services.remove(&format!("php-{series}"));
                if c.default_php.as_deref() == Some(series.as_str()) {
                    c.default_php = remaining.first().and_then(|v| v.series.clone());
                }
            }
        })?;
        render_shims(&ctx.paths, &config, &remaining)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::installer::manifest::Manifest;
    use crate::installer::steps::InstallStep;

    #[test]
    fn install_steps_download_both_binaries_into_version_dir() {
        let paths = Paths::new("/Applications/StackPort");
        let m = Manifest::bundled().unwrap();
        let v = m.default_version("php").unwrap();
        let vv = v.version.as_str();
        let steps = PhpPackage.install_steps(v, &paths).unwrap();
        let downloads: Vec<_> = steps
            .iter()
            .filter(|s| matches!(s, InstallStep::Download { .. }))
            .collect();
        assert_eq!(downloads.len(), 2);
        assert!(steps.iter().any(|s| matches!(s, InstallStep::ExtractTarGz { dest, .. } if dest.ends_with(format!("services/php/{vv}/bin").as_str()))));
        assert!(steps.iter().any(|s| matches!(s, InstallStep::ExtractTarGz { dest, .. } if dest.ends_with(format!("services/php/{vv}/sbin").as_str()))));
        assert!(matches!(
            steps.last(),
            Some(InstallStep::StripQuarantine { .. })
        ));
    }

    #[test]
    fn detects_installed_versions_by_fpm_binary_and_completion_marker() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path());
        std::fs::create_dir_all(paths.service_dir("php", "8.3.33").join("sbin")).unwrap();
        std::fs::write(paths.service_dir("php", "8.3.33").join("sbin/php-fpm"), b"").unwrap();
        std::fs::create_dir_all(paths.service_dir("php", "8.4.24")).unwrap();
        assert!(
            PhpPackage.installed(&paths).is_empty(),
            "an unfinished install must not count as installed"
        );
        crate::services::traits::mark_installed(&paths.service_dir("php", "8.3.33")).unwrap();
        let found = PhpPackage.installed(&paths);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].series.as_deref(), Some("8.3"));
    }

    /// PHP installed after the CA bundle must get the same conf.d drop-in that
    /// `CacertPackage::post_install` writes for the reverse order.
    #[test]
    fn post_install_writes_the_cacert_dropin_when_a_bundle_is_present() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path());
        paths.ensure_layout().unwrap();
        let bundle_dir = paths.service_dir("cacert", "2026-08-13");
        std::fs::create_dir_all(&bundle_dir).unwrap();
        std::fs::write(bundle_dir.join("cacert.pem"), b"pem").unwrap();
        crate::services::traits::mark_installed(&bundle_dir).unwrap();

        let dir = paths.service_dir("php", "8.4.24");
        for (rel, body) in [("bin/php", "cli"), ("sbin/php-fpm", "fpm")] {
            std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
            std::fs::write(dir.join(rel), body).unwrap();
        }
        let installed = InstalledVersion {
            id: PHP_ID.into(),
            version: "8.4.24".into(),
            series: Some("8.4".into()),
            path: dir,
        };
        let ctx = InstallCtx {
            config: std::sync::Arc::new(
                crate::core::config::ConfigStore::load_or_default(&paths).unwrap(),
            ),
            manifest: std::sync::Arc::new(Manifest::bundled().unwrap()),
            http: crate::installer::download::http_client().unwrap(),
            paths: paths.clone(),
        };

        PhpPackage.post_install(&installed, &ctx).unwrap();

        let dropin = paths
            .php_config_dir("8.4")
            .join("conf.d")
            .join(crate::services::cacert::DROPIN_NAME);
        let text = std::fs::read_to_string(&dropin).unwrap();
        assert!(
            text.contains(&format!(
                "curl.cainfo = {}",
                bundle_dir.join("cacert.pem").display()
            )),
            "{text}"
        );
        assert!(text.contains("openssl.cafile = "), "{text}");
        // the shim for the version being installed is written even though the completion
        // marker is not there yet
        assert!(paths.bin().join("php84").is_file());
        assert_eq!(ctx.config.get().default_php.as_deref(), Some("8.4"));
    }
}

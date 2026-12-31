use std::path::PathBuf;
use std::process::Command;

use super::traits::{
    installed_versions_with_marker, InstalledVersion, ManifestNeeds, Package, PackageKind,
    INSTALLED_MARKER,
};
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::core::text::{msg, Text};
use crate::installer::manifest::VersionManifest;
use crate::installer::steps::{InstallCtx, InstallStep};
use crate::nginx::conf::{copy_factory_files, https_layout};
use crate::nginx::validate::{nginx_args, nginx_test};
use crate::process::child::SpawnSpec;
use crate::process::health::HealthCheck;
use crate::process::ports::ensure_port_free;
use crate::process::signals::Signal;
use crate::services::runtime::Runtime;

pub const NGINX_ID: &str = "nginx";
pub const NGINX_BIN: &str = "bin/nginx";

pub struct NginxPackage;

/// Building nginx from source — the environment, the `configure` flags, the step list and the
/// static-linkage check — lives in `nginx_build.rs` and is re-exported here, so
/// `services::nginx::{build_env, nginx_configure_args, BuildDirs, ...}` keeps resolving.
#[path = "nginx_build.rs"]
mod build;
pub use build::*;

pub fn installed_nginx(paths: &Paths) -> Option<InstalledVersion> {
    NginxPackage.installed(paths).into_iter().next()
}

impl Package for NginxPackage {
    fn id(&self) -> &'static str {
        NGINX_ID
    }
    fn display_name(&self) -> Text {
        "Nginx".into()
    }
    fn kind(&self) -> PackageKind {
        PackageKind::Runtime
    }
    fn manifest_needs(&self) -> ManifestNeeds {
        ManifestNeeds {
            build: &build::SOURCES,
            ..ManifestNeeds::default()
        }
    }
    fn installed(&self, paths: &Paths) -> Vec<InstalledVersion> {
        installed_versions_with_marker(
            &paths.service_root(NGINX_ID),
            &[NGINX_BIN, INSTALLED_MARKER],
        )
        .into_iter()
        .map(|(version, path)| InstalledVersion {
            id: NGINX_ID.into(),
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
        build::install_steps(version, paths)
    }

    fn post_install(&self, installed: &InstalledVersion, ctx: &InstallCtx) -> AppResult<()> {
        let bin = installed.path.join(NGINX_BIN);
        if !bin.is_file() {
            return Err(AppError::new(
                ErrorKind::BuildFailed,
                msg!(
                    "Derleme çıktısı yok: {}",
                    "The build produced no output: {}",
                    bin.display()
                ),
            ));
        }
        fsx::set_mode(&bin, 0o755)?;
        // `env_clear`, like every other command in the crate: the check has to see the binary
        // the build produced, not one a stray `DYLD_*`/`PATH` in the user's environment sends it
        // to — a post-install check that can be steered is not a check.
        let version_out = Command::new(&bin)
            .arg("-v")
            .env_clear()
            .env("PATH", BUILD_PATH)
            .output()
            .map_err(|e| {
                AppError::io(
                    msg!("nginx -v çalıştırılamadı", "nginx -v could not be run"),
                    e,
                )
            })?;
        if !version_out.status.success() {
            return Err(AppError::new(
                ErrorKind::BuildFailed,
                msg!(
                    "Derlenen nginx çalışmıyor",
                    "The nginx that was built does not run"
                ),
            )
            .details(String::from_utf8_lossy(&version_out.stderr).into_owned()));
        }
        verify_static(&bin)?;
        copy_factory_files(&ctx.paths, &installed.path)?;
        ctx.config.update(|c| c.autostart_by_default(NGINX_ID))?;
        Ok(())
    }

    fn uninstall(
        &self,
        installed: &InstalledVersion,
        ctx: &InstallCtx,
        purge_data: bool,
    ) -> AppResult<()> {
        fsx::remove_dir_if_exists(&installed.path)?;
        if purge_data && self.installed(&ctx.paths).is_empty() {
            fsx::remove_dir_if_exists(&ctx.paths.nginx_config_dir())?;
            fsx::remove_dir_if_exists(&ctx.paths.nginx_log_dir())?;
            fsx::remove_dir_if_exists(&ctx.paths.nginx_tmp_dir())?;
            ctx.config.update(|c| {
                c.services.remove(NGINX_ID);
            })?;
        }
        Ok(())
    }
}

pub struct NginxRuntime {
    pub version: String,
    pub path: PathBuf,
    pub php_series: Vec<String>,
}

impl Runtime for NginxRuntime {
    fn id(&self) -> String {
        NGINX_ID.into()
    }
    fn display_name(&self) -> String {
        format!("Nginx {}", self.version)
    }
    fn kind(&self) -> &'static str {
        "nginx"
    }
    fn version(&self) -> Option<String> {
        Some(self.version.clone())
    }
    fn endpoint(&self, ctx: &RuntimeCtx) -> Option<String> {
        let port = ctx.config.get().ports.http;
        Some(if port == 80 {
            "http://localhost".into()
        } else {
            format!("http://localhost:{port}")
        })
    }
    fn dependencies(&self) -> Vec<String> {
        self.php_series.iter().map(|s| format!("php-{s}")).collect()
    }
    fn preflight(&self, ctx: &RuntimeCtx) -> AppResult<()> {
        nginx_test(&ctx.paths, &self.path.join(NGINX_BIN))?;
        let ports = ctx.config.get().ports;
        ensure_port_free(ports.http, "Nginx")?;
        if https_layout(&ctx.paths, ports.https).is_some() {
            ensure_port_free(ports.https, "Nginx (HTTPS)")?;
        }
        Ok(())
    }
    fn spawn_spec(&self, ctx: &RuntimeCtx) -> AppResult<SpawnSpec> {
        let mut args = nginx_args(&ctx.paths);
        args.push("-g".into());
        args.push("daemon off;".into());
        Ok(SpawnSpec {
            program: self.path.join(NGINX_BIN),
            args,
            env: Vec::new(),
            cwd: ctx.paths.root().to_path_buf(),
            log_path: ctx.paths.service_out_log(NGINX_ID),
        })
    }
    fn health(&self, ctx: &RuntimeCtx) -> HealthCheck {
        let port = ctx.config.get().ports.http;
        HealthCheck::TcpConnect(std::net::SocketAddr::from(([127, 0, 0, 1], port)))
    }
    fn reload_signal(&self) -> Option<Signal> {
        Some(Signal::SIGHUP)
    }
    fn pre_reload(&self, ctx: &RuntimeCtx) -> AppResult<()> {
        nginx_test(&ctx.paths, &self.path.join(NGINX_BIN)).map(|_| ())
    }
    fn config_files(&self, ctx: &RuntimeCtx) -> Vec<PathBuf> {
        let conf = ctx.paths.nginx_config_dir();
        let mut files = vec![conf.join("nginx.conf"), conf.join("custom/http.conf")];
        if let Ok(entries) = std::fs::read_dir(conf.join("sites")) {
            let mut sites: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().map(|e| e == "conf").unwrap_or(false))
                .collect();
            sites.sort();
            files.extend(sites);
        }
        files
    }
    /// nginx's `-e` target (`nginx_args`). A failure that happens *after* the configuration has
    /// parsed — the bind that finds port 80 taken, a certificate file it cannot open — is
    /// written there and not to the redirected stdout, so that is the file a failed start has to
    /// tail (`process::supervisor::failure_logs`). Before the configuration parses nginx still
    /// writes to stderr, which the spawn log already holds; `FailureLogs` falls back to it on its
    /// own when this file gained nothing.
    fn diagnostics_log(&self, ctx: &RuntimeCtx) -> Option<PathBuf> {
        Some(ctx.paths.nginx_log_dir().join("error.log"))
    }
    fn log_files(&self, ctx: &RuntimeCtx) -> Vec<PathBuf> {
        let logs = ctx.paths.nginx_log_dir();
        vec![
            logs.join("error.log"),
            logs.join("access.log"),
            // The phpMyAdmin site writes to its own pair (see
            // `resources/templates/nginx/phpmyadmin.conf.j2`); listed unconditionally, like
            // the two above, since a log nothing has written to yet simply reads as empty.
            logs.join("phpmyadmin.access.log"),
            logs.join("phpmyadmin.error.log"),
            ctx.paths.service_out_log(NGINX_ID),
        ]
    }
}

#[cfg(test)]
#[path = "nginx_tests.rs"]
mod tests;

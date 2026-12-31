use std::os::unix::fs::symlink;
use std::path::Path;

use super::traits::{
    installed_versions_with_marker, InstalledVersion, ManifestNeeds, Package, PackageKind,
    INSTALLED_MARKER,
};
use crate::core::errors::{AppError, AppResult};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::core::text::{msg, Text};
use crate::installer::manifest::VersionManifest;
use crate::installer::steps::{InstallCtx, InstallStep};
use crate::services::series_of;
use crate::templates;

pub const PHPMYADMIN_ID: &str = "phpmyadmin";
const MARKER: &str = "index.php";
const SECRET_FILE: &str = "blowfish.secret";

pub struct PhpMyAdminPackage;

pub fn installed_phpmyadmin(paths: &Paths) -> Option<InstalledVersion> {
    PhpMyAdminPackage.installed(paths).into_iter().next()
}

/// The built-in phpMyAdmin site's address at the configured HTTP port. Port 80 is the one that
/// is spelled without a suffix, because that is the only one a browser assumes.
pub fn site_url(port: u16) -> String {
    match port {
        80 => "http://phpmyadmin.localhost".to_string(),
        other => format!("http://phpmyadmin.localhost:{other}"),
    }
}

/// Escapes for a single-quoted PHP string literal.
pub fn php_single_quote(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "\\'")
}

/// `auto_login` is true only while the MySQL root password is empty: phpMyAdmin then logs in by
/// itself (`auth_type = 'config'`). Once a password is set it shows its own login form
/// (`auth_type = 'cookie'`), which is why this never receives the password — it cannot end up
/// in config.inc.php.
pub fn render_config_inc(
    secret_hex: &str,
    mysql_port: u16,
    auto_login: bool,
    temp_dir: &Path,
) -> AppResult<String> {
    templates::render(
        "phpmyadmin-config",
        minijinja::context! {
            secret_hex => secret_hex,
            mysql_port => mysql_port,
            auto_login => auto_login,
            temp_dir => php_single_quote(&temp_dir.display().to_string()),
        },
    )
}

/// 32 random bytes as hex, generated once and kept so sessions survive re-renders.
pub fn ensure_secret(paths: &Paths) -> AppResult<String> {
    let file = paths.phpmyadmin_config_dir().join(SECRET_FILE);
    if let Ok(existing) = fsx::read_string(&file) {
        let trimmed = existing.trim().to_string();
        if trimmed.len() == 64 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
            return Ok(trimmed);
        }
    }
    let mut bytes = Vec::with_capacity(32);
    bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    let secret = hex::encode(bytes);
    fsx::write_atomic_with_mode(&file, secret.as_bytes(), 0o600)?;
    Ok(secret)
}

/// The port phpMyAdmin has to dial: the live `my.cnf`'s `[mysqld] port` when there is one,
/// else the configured port (Plan 03 backlog). The two drift apart between a port change and
/// the MySQL restart, and mysqld is bound to whatever the file said when it started. Every
/// unknown — no MySQL installed, no live file yet, an unreadable or portless file — falls back
/// to `config.ports.mysql`, because `configure_all` calls this on every boot and a missing
/// database must never stop phpMyAdmin's config from being written.
fn live_mysql_port(ctx: &InstallCtx, config: &crate::core::config::AppConfig) -> u16 {
    let Some(installed) = crate::services::mysql::installed_mysql_for(
        &ctx.paths,
        config.mysql.active_version.as_deref(),
    ) else {
        return config.ports.mysql;
    };
    let series = series_of(&installed.version, installed.series.as_deref());
    // `read_port_in` rather than `read_port`: the series is known here, and mysqld reads its
    // options from `[mysqld-<series>]` as well as `[mysqld]`. Reading only the plain group left
    // phpMyAdmin dialling the configured default while the server listened somewhere else
    // (addendum A4).
    crate::mysql::editing::read_cnf(&ctx.paths, &series)
        .ok()
        .and_then(|cnf| crate::mysql::cnf::read_port_in(&cnf, Some(&series)))
        .unwrap_or(config.ports.mysql)
}

/// Renders config.inc.php from the current MySQL settings and links it into the phpMyAdmin dir.
pub fn write_config(ctx: &InstallCtx, installed: &InstalledVersion) -> AppResult<()> {
    let config = ctx.config.get();
    let mysql_port = live_mysql_port(ctx, &config);
    let cfg_dir = ctx.paths.phpmyadmin_config_dir();
    std::fs::create_dir_all(&cfg_dir).map_err(|e| {
        AppError::io(
            msg!(
                "phpMyAdmin config klasörü oluşturulamadı",
                "The phpMyAdmin config folder could not be created"
            ),
            e,
        )
    })?;
    let temp = ctx.paths.phpmyadmin_tmp_dir();
    std::fs::create_dir_all(&temp).map_err(|e| {
        AppError::io(
            msg!(
                "phpMyAdmin geçici klasörü oluşturulamadı",
                "The temporary phpMyAdmin folder could not be created"
            ),
            e,
        )
    })?;
    let secret = ensure_secret(&ctx.paths)?;
    let php = render_config_inc(
        &secret,
        mysql_port,
        config.mysql.root_password.is_empty(),
        &temp,
    )?;
    let target = cfg_dir.join("config.inc.php");
    fsx::write_atomic_with_mode(&target, php.as_bytes(), 0o600)?;
    let link = installed.path.join("config.inc.php");
    // Atomic swap: a symlink created under a throwaway name, then renamed over the real one.
    // rename() replaces an existing symlink (or file) in a single filesystem operation, so a
    // request racing this never sees config.inc.php briefly missing — unlike remove + symlink.
    let tmp_link = installed
        .path
        .join(format!(".config.inc.php.tmp-{}", std::process::id()));
    let _ = fsx::remove_if_exists(&tmp_link); // stale leftover from a crashed previous run
    symlink(&target, &tmp_link).map_err(|e| {
        AppError::io(
            msg!(
                "config.inc.php bağlantısı oluşturulamadı",
                "The link to config.inc.php could not be created"
            ),
            e,
        )
    })?;
    std::fs::rename(&tmp_link, &link).map_err(|e| {
        let _ = fsx::remove_if_exists(&tmp_link);
        AppError::io(
            msg!(
                "config.inc.php bağlantısı değiştirilemedi",
                "The link to config.inc.php could not be replaced"
            ),
            e,
        )
    })?;
    fsx::remove_dir_if_exists(&installed.path.join("setup"))?;
    Ok(())
}

impl Package for PhpMyAdminPackage {
    fn id(&self) -> &'static str {
        PHPMYADMIN_ID
    }
    fn display_name(&self) -> Text {
        "phpMyAdmin".into()
    }
    fn kind(&self) -> PackageKind {
        PackageKind::WebApp
    }
    fn manifest_needs(&self) -> ManifestNeeds {
        ManifestNeeds {
            assets: &["zip"],
            ..ManifestNeeds::default()
        }
    }
    fn installed(&self, paths: &Paths) -> Vec<InstalledVersion> {
        installed_versions_with_marker(
            &paths.service_root(PHPMYADMIN_ID),
            &[MARKER, INSTALLED_MARKER],
        )
        .into_iter()
        .map(|(version, path)| InstalledVersion {
            id: PHPMYADMIN_ID.into(),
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
        let zip = version.assets.get("zip").ok_or_else(|| {
            AppError::internal(msg!(
                "Manifest'te bu sürüm için dosya yok",
                "The manifest has no file for this version"
            ))
            .details("manifest: phpmyadmin zip asset missing")
        })?;
        let dir = paths.service_dir(PHPMYADMIN_ID, &version.version);
        let archive = paths.cache_downloads().join(zip.file_name());
        Ok(vec![
            InstallStep::CreateDirs {
                dirs: vec![dir.clone()],
            },
            InstallStep::Download {
                label: format!("phpMyAdmin {}", version.version).into(),
                url: zip.url.clone(),
                sha256: zip.sha256.clone(),
                dest: archive.clone(),
            },
            InstallStep::ExtractZip {
                archive,
                dest: dir.clone(),
                strip_components: zip.strip_components,
            },
            InstallStep::StripQuarantine { path: dir },
        ])
    }
    fn post_install(&self, installed: &InstalledVersion, ctx: &InstallCtx) -> AppResult<()> {
        if !installed.path.join(MARKER).is_file() {
            return Err(AppError::new(
                crate::core::errors::ErrorKind::ExtractFailed,
                msg!(
                    "phpMyAdmin arşivi beklenen yapıda değil",
                    "The phpMyAdmin archive does not have the expected layout"
                ),
            ));
        }
        write_config(ctx, installed)
    }
    fn uninstall(
        &self,
        installed: &InstalledVersion,
        ctx: &InstallCtx,
        purge_data: bool,
    ) -> AppResult<()> {
        fsx::remove_dir_if_exists(&installed.path)?;
        if purge_data {
            fsx::remove_dir_if_exists(&ctx.paths.phpmyadmin_config_dir())?;
            fsx::remove_dir_if_exists(&ctx.paths.phpmyadmin_tmp_dir())?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "phpmyadmin_config_tests.rs"]
mod config_tests;
#[cfg(test)]
#[path = "phpmyadmin_tests.rs"]
mod tests;

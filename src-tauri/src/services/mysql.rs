use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::core::text::{msg, Text};
use crate::installer::manifest::VersionManifest;
use crate::installer::steps::{InstallCtx, InstallStep};
use crate::mysql::cnf::{ensure_my_cnf, sync_managed_paths};
use crate::mysql::init::{datadir_state, initialize_phase, write_bootstrap_sql, DatadirState};
use crate::services::series_of;
use crate::services::traits::{
    installed_versions_with_marker, sort_newest_first, InstalledVersion, ManifestNeeds, Package,
    PackageKind, INSTALLED_MARKER,
};
use crate::shell::shims::{remove_mysql_shims, render_mysql_shims};

#[path = "mysql_basedir.rs"]
mod basedir;
use basedir::sync_basedirs;

pub const MYSQL_ID: &str = "mysql";
pub const MYSQLD_BIN: &str = "bin/mysqld";
const ASSET: &str = "tarball";

pub struct MysqlPackage;

/// "8.4.11" -> "8.4"
pub fn mysql_series(version: &str) -> String {
    super::series_of(version, None)
}

/// Picks the active series' entry out of `versions` (already newest-first), or the newest
/// overall when `active` is unset or none of `versions` belongs to it. Shared by every place
/// that decides which installed MySQL to point shims/the runtime at, so that never depends on
/// which version happened to be installed or uninstalled most recently.
fn pick_active<'a>(
    versions: &'a [InstalledVersion],
    active: Option<&str>,
) -> Option<&'a InstalledVersion> {
    // An empty setting means "unset", not a series literally named "" — `config.json` is a file
    // the user can edit, and `Some("")` is what a cleared field leaves behind.
    let Some(series) = active.filter(|s| !s.is_empty()) else {
        return versions.first();
    };
    if let Some(found) = versions
        .iter()
        .find(|v| v.series.as_deref() == Some(series))
    {
        return Some(found);
    }
    // A stale or hand-edited `active_version` (a series that was uninstalled outside the app,
    // or a typo) must not leave the runtime with nothing to start — but it is worth saying out
    // loud, because everything downstream will now be about a different series than the one the
    // settings file names.
    if !versions.is_empty() {
        log::warn!(
            "mysql: config.mysql.active_version = {series:?} is not installed; \
             falling back to the newest installed series"
        );
    }
    versions.first()
}

/// The active series' newest installed version (per `config.mysql.active_version`), else the
/// newest installed one. Callers without a config pass `None`.
pub fn installed_mysql_for(paths: &Paths, active: Option<&str>) -> Option<InstalledVersion> {
    pick_active(&MysqlPackage.installed(paths), active).cloned()
}

pub fn installed_mysql(paths: &Paths) -> Option<InstalledVersion> {
    installed_mysql_for(paths, None)
}

impl Package for MysqlPackage {
    fn id(&self) -> &'static str {
        MYSQL_ID
    }
    fn display_name(&self) -> Text {
        "MySQL".into()
    }
    fn kind(&self) -> PackageKind {
        PackageKind::Runtime
    }
    fn manifest_needs(&self) -> ManifestNeeds {
        ManifestNeeds {
            assets: &[ASSET],
            series: true,
            ..ManifestNeeds::default()
        }
    }
    fn line(&self, version: &str) -> String {
        mysql_series(version)
    }
    fn side_by_side(&self) -> bool {
        true
    }
    fn installed(&self, paths: &Paths) -> Vec<InstalledVersion> {
        let mut out: Vec<InstalledVersion> = installed_versions_with_marker(
            &paths.service_root(MYSQL_ID),
            &[MYSQLD_BIN, INSTALLED_MARKER],
        )
        .into_iter()
        .map(|(version, path)| InstalledVersion {
            id: MYSQL_ID.into(),
            series: Some(mysql_series(&version)),
            version,
            path,
        })
        .collect();
        sort_newest_first(&mut out);
        out
    }
    fn install_steps(
        &self,
        version: &VersionManifest,
        paths: &Paths,
    ) -> AppResult<Vec<InstallStep>> {
        let asset = version.assets.get(ASSET).ok_or_else(|| {
            AppError::internal(msg!(
                "Manifest'te bu sürüm için dosya yok",
                "The manifest has no file for this version"
            ))
            .details("manifest: mysql tarball asset missing")
        })?;
        let series = series_of(&version.version, version.series.as_deref());
        let dir = paths.service_dir(MYSQL_ID, &version.version);
        let archive = paths.cache_downloads().join(asset.file_name());
        let datadir = paths.mysql_data_dir(&series);
        let mut steps = vec![
            InstallStep::CreateDirs {
                dirs: vec![
                    paths.service_root(MYSQL_ID),
                    datadir.clone(),
                    paths.mysql_log_dir(),
                    paths.mysql_config_dir(&series),
                    paths.mysql_tmp_dir(),
                    paths.run(),
                ],
            },
            InstallStep::Download {
                label: msg!(
                    "MySQL {} indiriliyor",
                    "Downloading MySQL {}",
                    version.version
                ),
                url: asset.url.clone(),
                sha256: asset.sha256.clone(),
                dest: archive.clone(),
            },
            InstallStep::ExtractTarGz {
                archive,
                dest: dir.clone(),
                strip_components: asset.strip_components,
            },
            InstallStep::StripQuarantine { path: dir.clone() },
            InstallStep::RemovePaths {
                paths: vec![
                    dir.join("bin/mysqld-debug"),
                    dir.join("lib/plugin/debug"),
                    dir.join("docs"),
                    dir.join("man"),
                ],
            },
        ];
        match datadir_state(&datadir) {
            DatadirState::Complete => {}
            DatadirState::Empty => {
                let bootstrap = write_bootstrap_sql(paths, &series)?;
                steps.push(InstallStep::RunCommands {
                    phases: vec![initialize_phase(&dir, &datadir, &bootstrap)],
                });
            }
            DatadirState::Partial => {
                // No user data is worth keeping here: the previous initialize-insecure never
                // finished (Jobs cancel, disk full, crash), so retrying on top of it would
                // leave a datadir that still reads as initialized without ever starting.
                steps.push(InstallStep::RemovePaths {
                    paths: vec![datadir.clone()],
                });
                steps.push(InstallStep::CreateDirs {
                    dirs: vec![datadir.clone()],
                });
                let bootstrap = write_bootstrap_sql(paths, &series)?;
                steps.push(InstallStep::RunCommands {
                    phases: vec![initialize_phase(&dir, &datadir, &bootstrap)],
                });
            }
        }
        Ok(steps)
    }
    fn post_install(&self, installed: &InstalledVersion, ctx: &InstallCtx) -> AppResult<()> {
        let series = series_of(&installed.version, installed.series.as_deref());
        for rel in [MYSQLD_BIN, "bin/mysql", "bin/mysqladmin", "bin/mysqldump"] {
            let bin = installed.path.join(rel);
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
        let port = ctx.config.get().ports.mysql;
        ensure_my_cnf(&ctx.paths, &series, &installed.path, port)?;
        // A live my.cnf that pre-dates this version (another patch of the same series was
        // already installed) still points `basedir` at the old version directory; keep the
        // StackPort-managed path keys in sync so an upgrade or a later uninstall of the old
        // version never leaves the running config pointing at a directory that is gone.
        sync_managed_paths(&ctx.paths, &series, &installed.path)?;
        let config = ctx.config.update(|c| {
            if c.mysql.active_version.is_none() {
                c.mysql.active_version = Some(series.clone());
            }
            c.autostart_by_default(&format!("mysql-{series}"));
        })?;
        // `install_package` writes the completion marker only after this returns, so the
        // version being installed is not in `installed()` yet (mirrors `services/php.rs`) —
        // add it so the shim can be re-pointed at it when it is (or becomes) the active series.
        let mut versions = self.installed(&ctx.paths);
        if !versions.iter().any(|v| v.version == installed.version) {
            versions.push(InstalledVersion {
                series: Some(series.clone()),
                ..installed.clone()
            });
            sort_newest_first(&mut versions);
        }
        let target = pick_active(&versions, config.mysql.active_version.as_deref())
            .cloned()
            .unwrap_or_else(|| installed.clone());
        let target_series = series_of(&target.version, target.series.as_deref());
        // After `pick_active` has decided (`basedir::sync_basedirs` says why).
        sync_basedirs(&ctx.paths, &versions);
        render_mysql_shims(
            &ctx.paths,
            &target.path,
            &ctx.paths.mysql_cnf(&target_series),
        )
    }
    fn uninstall(
        &self,
        installed: &InstalledVersion,
        ctx: &InstallCtx,
        purge_data: bool,
    ) -> AppResult<()> {
        let series = series_of(&installed.version, installed.series.as_deref());
        // Captured before the `config.update` below can re-point `active_version` at a
        // different remaining series — this must still answer "was this series active *before*
        // this uninstall", not after.
        let was_active = ctx.config.get().mysql.active_version.as_deref() == Some(series.as_str());
        fsx::remove_dir_if_exists(&installed.path)?;
        let remaining = self.installed(&ctx.paths);
        let same_series_left = remaining
            .iter()
            .any(|v| v.series.as_deref() == Some(series.as_str()));

        // Clearing `active_version` / the per-service autostart entry does not depend on
        // `purge_data`: keeping stale config around just because the files were left on disk
        // would point the runtime and the Services page at a series that no longer installs to
        // anything (mirrors `services/php.rs`'s `same_series_left` guard).
        let config = if !same_series_left {
            ctx.config.update(|c| {
                if c.mysql.active_version.as_deref() == Some(series.as_str()) {
                    c.mysql.active_version = remaining.first().and_then(|v| v.series.clone());
                }
                c.services.remove(&format!("mysql-{series}"));
            })?
        } else {
            ctx.config.get()
        };

        match pick_active(&remaining, config.mysql.active_version.as_deref()) {
            Some(other) => {
                let other_series = series_of(&other.version, other.series.as_deref());
                render_mysql_shims(&ctx.paths, &other.path, &ctx.paths.mysql_cnf(&other_series))?;
            }
            None => remove_mysql_shims(&ctx.paths)?,
        }
        // This uninstall may have removed the version every remaining my.cnf names.
        sync_basedirs(&ctx.paths, &remaining);

        // `data/mysql/<series>` and `config/mysql/<series>` are shared by every patch version of
        // the series (mirrors `services/php.rs:152`) — purging them while another version of the
        // same series is still installed would pull the running data directory and my.cnf out
        // from under it.
        if purge_data && !same_series_left {
            fsx::remove_dir_if_exists(&ctx.paths.mysql_data_dir(&series))?;
            fsx::remove_dir_if_exists(&ctx.paths.mysql_config_dir(&series))?;
            // The stored root password belongs to the datadir that was just wiped: the next
            // install runs a fresh `--initialize-insecure`, whose root accounts start with an
            // *empty* password, so leaving the old one in `config.mysql.root_password` would
            // desync phpMyAdmin's re-rendered `config.inc.php` (this uninstall's `configure_all`
            // call), the database listing, the connection card and the `.env` snippet from the
            // server that's actually there next time (review I3). A purge of a series that was
            // never active leaves the active series' own datadir — and therefore its password —
            // untouched, so only clear it when the purged series was active, or nothing at all
            // remains installed.
            if was_active || remaining.is_empty() {
                ctx.config
                    .update(|c| c.mysql.root_password = String::new())?;
            }
        }
        if purge_data && remaining.is_empty() {
            fsx::remove_dir_if_exists(&ctx.paths.mysql_log_dir())?;
            fsx::remove_dir_if_exists(&ctx.paths.mysql_tmp_dir())?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "mysql_install_tests.rs"]
mod install_tests;
#[cfg(test)]
#[path = "mysql_purge_tests.rs"]
mod purge_tests;
#[cfg(test)]
#[path = "mysql_tests.rs"]
mod tests;

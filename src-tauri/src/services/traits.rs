use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::core::errors::{AppError, AppResult};
use crate::core::paths::Paths;
use crate::core::text::{msg, Text};
use crate::installer::manifest::VersionManifest;
use crate::installer::steps::{InstallCtx, InstallStep};

pub use crate::installer::manifest::PackageKind;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledVersion {
    pub id: String,
    pub version: String,
    pub series: Option<String>,
    pub path: PathBuf,
}

/// What [`Package::install_steps`] looks up in a version's manifest entry. An online catalog is
/// checked against it before it is adopted (`installer::catalog`).
#[derive(Debug, Clone, Copy, Default)]
pub struct ManifestNeeds {
    /// Keys of `assets`.
    pub assets: &'static [&'static str],
    /// Keys of `build`.
    pub build: &'static [&'static str],
    /// Whether configuration and data are laid out per `major.minor` series, which the entry then
    /// has to name.
    pub series: bool,
}

/// An installable unit (runtime, tool or web app). Runtime behaviour is added by a separate trait in Plan 2.
pub trait Package: Send + Sync {
    fn id(&self) -> &'static str;
    fn display_name(&self) -> Text;
    fn kind(&self) -> PackageKind;
    fn manifest_needs(&self) -> ManifestNeeds;
    /// The line `version` belongs to. Versions of one line replace each other, so a newer one is
    /// offered as an update; moving to another line is the user's own decision. The major version
    /// unless a package says otherwise.
    fn line(&self, version: &str) -> String {
        version.split('.').next().unwrap_or(version).to_string()
    }
    /// Whether installed lines are used side by side: every PHP series serves its own sites and
    /// every MySQL series has its own data. Of any other package only the newest installed version
    /// is in use.
    fn side_by_side(&self) -> bool {
        false
    }
    fn installed(&self, paths: &Paths) -> Vec<InstalledVersion>;
    /// Whether the user has put something of their own into this version's folder, which then
    /// must not go without them being asked.
    fn holds_user_files(&self, _installed: &InstalledVersion) -> bool {
        false
    }
    fn install_steps(
        &self,
        version: &VersionManifest,
        paths: &Paths,
    ) -> AppResult<Vec<InstallStep>>;
    fn post_install(&self, installed: &InstalledVersion, ctx: &InstallCtx) -> AppResult<()>;
    fn uninstall(
        &self,
        installed: &InstalledVersion,
        ctx: &InstallCtx,
        purge_data: bool,
    ) -> AppResult<()>;
}

/// Dropped into `services/<id>/<version>/` once an install has fully succeeded (after
/// `post_install`). A version directory without it is the leftover of a cancelled or failed
/// run, so it must never be reported as installed.
pub const INSTALLED_MARKER: &str = ".stackport-installed";

/// Writes the completion marker into an installed version directory.
pub fn mark_installed(dir: &Path) -> AppResult<()> {
    let marker = dir.join(INSTALLED_MARKER);
    std::fs::write(&marker, b"").map_err(|e| {
        AppError::io(
            msg!(
                "Kurulum işareti yazılamadı: {}",
                "The install marker could not be written: {}",
                marker.display()
            ),
            e,
        )
    })
}

/// Lists `<dir>/<version>/` subdirectories that contain `marker` (a relative path), newest version first.
pub fn installed_versions_in(dir: &Path, marker: &str) -> Vec<(String, PathBuf)> {
    installed_versions_with_marker(dir, &[marker])
}

/// Like [`installed_versions_in`], but every marker in `markers` has to be present.
pub fn installed_versions_with_marker(dir: &Path, markers: &[&str]) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter(|e| {
            let path = e.path();
            path.is_dir() && markers.iter().all(|m| path.join(m).exists())
        })
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();
    found.sort_by_key(|a| std::cmp::Reverse(version_key(&a.0)));
    found
}

/// Orders installed versions newest first, the same way `installed_versions_with_marker` does.
pub fn sort_newest_first(versions: &mut [InstalledVersion]) {
    versions.sort_by_key(|v| std::cmp::Reverse(version_key(&v.version)));
}

/// Whether version `a` comes after `b`, compared number by number.
pub fn is_newer(a: &str, b: &str) -> bool {
    version_key(a) > version_key(b)
}

fn version_key(v: &str) -> Vec<u64> {
    v.split(|c: char| !c.is_ascii_digit())
        .filter_map(|p| p.parse().ok())
        .collect()
}

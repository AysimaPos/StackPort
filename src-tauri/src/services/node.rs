//! The Node.js LTS package (spec §1.1): Vite and npm for Laravel projects.
use super::traits::{
    installed_versions_with_marker, InstalledVersion, ManifestNeeds, Package, PackageKind,
    INSTALLED_MARKER,
};
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::core::text::{msg, Text};
use crate::installer::manifest::VersionManifest;
use crate::installer::steps::{InstallCtx, InstallStep};
use crate::shell::shims::{remove_node_shims, render_node_shims};

pub const NODE_ID: &str = "node";
pub const NODE_BIN: &str = "bin/node";
/// What Node.js itself puts into `lib/node_modules`.
const SHIPPED_MODULES: [&str; 2] = ["npm", "corepack"];

pub fn installed_node(paths: &Paths) -> Option<InstalledVersion> {
    NodePackage.installed(paths).into_iter().next()
}

pub struct NodePackage;

impl Package for NodePackage {
    fn id(&self) -> &'static str {
        NODE_ID
    }
    fn display_name(&self) -> Text {
        "Node.js".into()
    }
    fn kind(&self) -> PackageKind {
        PackageKind::Tool
    }
    fn manifest_needs(&self) -> ManifestNeeds {
        ManifestNeeds {
            assets: &["tar"],
            ..ManifestNeeds::default()
        }
    }
    fn installed(&self, paths: &Paths) -> Vec<InstalledVersion> {
        installed_versions_with_marker(&paths.node_root(), &[NODE_BIN, INSTALLED_MARKER])
            .into_iter()
            .map(|(version, path)| InstalledVersion {
                id: NODE_ID.into(),
                version,
                series: None,
                path,
            })
            .collect()
    }
    /// `npm install -g` writes into the version's own folder.
    fn holds_user_files(&self, installed: &InstalledVersion) -> bool {
        let Ok(modules) = std::fs::read_dir(installed.path.join("lib/node_modules")) else {
            return false;
        };
        modules
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .any(|name| !name.starts_with('.') && !SHIPPED_MODULES.contains(&name.as_str()))
    }
    fn install_steps(
        &self,
        version: &VersionManifest,
        paths: &Paths,
    ) -> AppResult<Vec<InstallStep>> {
        let tar = version.assets.get("tar").ok_or_else(|| {
            AppError::internal(msg!(
                "Manifest'te bu sürüm için dosya yok",
                "The manifest has no file for this version"
            ))
            .details("manifest: node tar asset missing")
        })?;
        let dir = paths.node_dir(&version.version);
        let cached = paths.cache_downloads().join(tar.file_name());
        Ok(vec![
            InstallStep::CreateDirs {
                dirs: vec![dir.clone()],
            },
            InstallStep::Download {
                label: "Node.js".into(),
                url: tar.url.clone(),
                sha256: tar.sha256.clone(),
                dest: cached.clone(),
            },
            InstallStep::ExtractTarGz {
                archive: cached,
                dest: dir.clone(),
                strip_components: tar.strip_components,
            },
            InstallStep::StripQuarantine { path: dir },
        ])
    }
    fn post_install(&self, installed: &InstalledVersion, ctx: &InstallCtx) -> AppResult<()> {
        if !installed.path.join(NODE_BIN).is_file() {
            return Err(AppError::new(
                ErrorKind::NotInstalled,
                msg!(
                    "Node.js arşivinde bin/node bulunamadı",
                    "bin/node was not found in the Node.js archive"
                ),
            )
            .hint(msg!(
                "Kurulumu tekrar dene; sorun sürerse manifest güncellenmeli",
                "Try the install again; if it keeps failing the manifest needs an update"
            )));
        }
        render_node_shims(&ctx.paths, &installed.path)
    }
    fn uninstall(
        &self,
        installed: &InstalledVersion,
        ctx: &InstallCtx,
        _purge_data: bool,
    ) -> AppResult<()> {
        fsx::remove_dir_if_exists(&installed.path)?;
        // The installer never deletes an older version directory, so after a manifest bump two
        // can coexist. Removing one must not take `node`/`npm` off the PATH while the other
        // still works: re-point the shims at it (the same rule as Composer's shim).
        match self
            .installed(&ctx.paths)
            .into_iter()
            .find(|v| v.version != installed.version)
        {
            Some(other) => render_node_shims(&ctx.paths, &other.path),
            None => remove_node_shims(&ctx.paths),
        }
    }
}

#[cfg(test)]
#[path = "node_tests.rs"]
mod tests;

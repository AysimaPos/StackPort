use std::collections::BTreeSet;
use std::sync::Arc;

use serde::Serialize;

use super::series::{new_series, NewSeries, SeenSeries};
use super::traits::{Package, PackageKind};
use super::updates::{available_updates, replaced_by, shares_data, PackageUpdate};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::installer::manifest::Manifest;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogVersion {
    pub version: String,
    pub series: Option<String>,
    pub is_default: bool,
    pub lts: bool,
    pub installed: bool,
    pub path: Option<std::path::PathBuf>,
    /// The newer installed version that is used instead of this one (`updates::replaced_by`).
    pub replaced_by: Option<String>,
    /// Another installed version uses the same settings and data, so they stay when this one goes.
    pub shares_data: bool,
    /// What removing it would free; only for an installed version that has been replaced.
    pub bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogEntry {
    pub id: String,
    pub name: String,
    pub kind: PackageKind,
    pub versions: Vec<CatalogVersion>,
    /// What is installed and has a newer version in `versions`.
    pub updates: Vec<PackageUpdate>,
    /// Series the user has not been shown yet.
    pub new_series: Vec<NewSeries>,
}

pub struct Registry {
    packages: Vec<Arc<dyn Package>>,
}

impl Registry {
    pub fn new(packages: Vec<Arc<dyn Package>>) -> Self {
        Self { packages }
    }

    /// Catalog order is install order for the setup wizard, so the CA bundle comes first:
    /// PHP's `post_install` can then point its config at an already installed bundle. Composer
    /// and Node come last — their `post_install` only needs `bin/php` (respectively nothing
    /// beyond their own archive) to exist, which is already true by then.
    pub fn default_registry() -> Self {
        Self::new(vec![
            Arc::new(crate::services::cacert::CacertPackage),
            Arc::new(crate::services::php::PhpPackage),
            Arc::new(crate::services::nginx::NginxPackage),
            Arc::new(crate::services::mysql::MysqlPackage),
            Arc::new(crate::services::phpmyadmin::PhpMyAdminPackage),
            Arc::new(crate::services::composer::ComposerPackage),
            Arc::new(crate::services::node::NodePackage),
        ])
    }

    pub fn get(&self, id: &str) -> Option<Arc<dyn Package>> {
        self.packages.iter().find(|p| p.id() == id).cloned()
    }

    pub fn all(&self) -> &[Arc<dyn Package>] {
        &self.packages
    }

    /// Manifest versions in manifest order, followed by anything installed that the manifest no
    /// longer names: a catalog refresh must never make a working installation disappear from the
    /// Services page.
    ///
    /// `seen` is `AppConfig::seen_series`; without it nothing is announced as new. Reads the
    /// installed versions, and the size of the replaced ones, from disk.
    pub fn catalog(
        &self,
        manifest: &Manifest,
        paths: &Paths,
        seen: Option<&SeenSeries>,
    ) -> Vec<CatalogEntry> {
        let nothing = BTreeSet::new();
        self.packages
            .iter()
            .map(|pkg| {
                let installed = pkg.installed(paths);
                let mut versions: Vec<CatalogVersion> = manifest
                    .package(pkg.id())
                    .map(|pm| {
                        pm.versions
                            .iter()
                            .map(|v| {
                                let hit = installed.iter().find(|i| i.version == v.version);
                                CatalogVersion {
                                    version: v.version.clone(),
                                    series: v.series.clone(),
                                    is_default: v.default,
                                    lts: v.lts,
                                    installed: hit.is_some(),
                                    path: hit.map(|i| i.path.clone()),
                                    replaced_by: None,
                                    shares_data: false,
                                    bytes: None,
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                for version in &installed {
                    if versions.iter().any(|v| v.version == version.version) {
                        continue;
                    }
                    versions.push(CatalogVersion {
                        version: version.version.clone(),
                        series: version.series.clone(),
                        is_default: false,
                        lts: false,
                        installed: true,
                        path: Some(version.path.clone()),
                        replaced_by: None,
                        shares_data: false,
                        bytes: None,
                    });
                }
                for v in &mut versions {
                    v.replaced_by =
                        replaced_by(pkg.as_ref(), &v.version, &installed).map(str::to_string);
                    v.shares_data =
                        v.installed && shares_data(pkg.as_ref(), &v.version, &installed);
                    if v.replaced_by.is_some() {
                        v.bytes = v.path.as_deref().map(fsx::dir_size);
                    }
                }
                CatalogEntry {
                    id: pkg.id().to_string(),
                    name: pkg.display_name().to_string(),
                    kind: pkg.kind(),
                    updates: available_updates(pkg.as_ref(), manifest, &installed),
                    new_series: seen
                        .map(|seen| {
                            let seen = seen.get(pkg.id()).unwrap_or(&nothing);
                            new_series(pkg.as_ref(), manifest, &installed, seen)
                        })
                        .unwrap_or_default(),
                    versions,
                }
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;

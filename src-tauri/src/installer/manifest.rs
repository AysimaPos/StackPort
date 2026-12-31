use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::text::msg;

const BUNDLED: &str = include_str!("../../resources/manifest.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PackageKind {
    Runtime,
    Tool,
    WebApp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ArchiveKind {
    #[default]
    TarGz,
    Zip,
    File,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub kind: ArchiveKind,
    #[serde(default)]
    pub strip_components: usize,
}

impl Asset {
    pub fn file_name(&self) -> String {
        self.url
            .rsplit('/')
            .next()
            .unwrap_or("download")
            .to_string()
    }
}

/// A source tarball for a local build (nginx and its static dependencies).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildSource {
    pub url: String,
    pub sha256: String,
    /// Top-level directory inside the tarball, e.g. `openssl-3.5.8`.
    pub dir: String,
    #[serde(default)]
    pub strip_components: usize,
}

impl BuildSource {
    pub fn file_name(&self) -> String {
        self.url
            .rsplit('/')
            .next()
            .unwrap_or("source.tar.gz")
            .to_string()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionManifest {
    pub version: String,
    #[serde(default)]
    pub series: Option<String>,
    #[serde(default)]
    pub default: bool,
    #[serde(default)]
    pub lts: bool,
    #[serde(default)]
    pub assets: BTreeMap<String, Asset>,
    #[serde(default)]
    pub build: BTreeMap<String, BuildSource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageManifest {
    pub name: String,
    pub kind: PackageKind,
    pub versions: Vec<VersionManifest>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    /// The schema version: which app builds can read this file at all.
    pub version: u32,
    /// The publication number, `YYYYMMDDNN`, raised with every edit of the file. A catalog only
    /// ever replaces one with a lower revision (`installer::catalog`), so neither a stale cache
    /// nor an online file that lags behind the build can take versions away. A file without one
    /// counts as the oldest there is.
    #[serde(default)]
    pub revision: u32,
    pub packages: BTreeMap<String, PackageManifest>,
}

impl Manifest {
    pub fn bundled() -> AppResult<Self> {
        serde_json::from_str(BUNDLED).map_err(|e| {
            AppError::new(
                ErrorKind::Internal,
                msg!(
                    "Gömülü manifest okunamadı",
                    "The built-in manifest could not be read"
                ),
            )
            .details(e.to_string())
        })
    }
    pub fn package(&self, id: &str) -> Option<&PackageManifest> {
        self.packages.get(id)
    }
    pub fn version(&self, id: &str, version: &str) -> Option<&VersionManifest> {
        self.package(id)
            .and_then(|p| p.versions.iter().find(|v| v.version == version))
    }
    /// The version flagged `default`, else the first listed one.
    pub fn default_version(&self, id: &str) -> Option<&VersionManifest> {
        let pkg = self.package(id)?;
        pkg.versions
            .iter()
            .find(|v| v.default)
            .or_else(|| pkg.versions.first())
    }
}

#[cfg(test)]
#[path = "manifest_tests.rs"]
mod tests;

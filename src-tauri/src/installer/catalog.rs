//! Online package catalog: fetch a newer `manifest.json` from a remote URL, validate it,
//! cache it under the StackPort root and make it the active manifest.
//!
//! The remote file is **untrusted input**: it is fetched over HTTPS only, bounded to
//! [`MAX_MANIFEST_BYTES`], validated by [`Manifest::validate`] and required to carry everything
//! the registered packages install from before anything on disk or in memory changes. Any failure
//! leaves the active manifest and the cache exactly as they were, so the user keeps the bundled
//! (or previously refreshed) catalog.
//!
//! Which catalog wins is decided by [`Manifest::revision`] alone: a cache has to be newer than the
//! bundled manifest, an online one newer than whatever is active.

use std::path::Path;
use std::sync::Arc;

use serde::Serialize;

pub use super::catalog_fetch::manifest_url;
use super::catalog_fetch::{fetch, MAX_MANIFEST_BYTES};
use super::manifest::Manifest;
use super::manifest_validate::invalid_manifest;
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::events::{PACKAGES_CHANGED, SETTINGS_CHANGED};
use crate::core::fsx;
use crate::core::paths::{php_series, Paths};
use crate::core::state::AppState;
use crate::core::text::msg;
use crate::services::registry::Registry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CatalogSource {
    Bundled,
    Remote,
}

/// The catalog the app is working from together with where it came from — one value, so what the
/// UI says about the catalog can never disagree with the versions it lists.
#[derive(Debug, Clone)]
pub struct ActiveCatalog {
    pub manifest: Arc<Manifest>,
    pub source: CatalogSource,
    /// RFC 3339 timestamp of the cache file's last write, only for a remote manifest.
    pub fetched_at: Option<String>,
}

impl ActiveCatalog {
    pub fn bundled(manifest: Arc<Manifest>) -> Self {
        Self {
            manifest,
            source: CatalogSource::Bundled,
            fetched_at: None,
        }
    }

    /// A validated online manifest that `cache` holds.
    fn remote(manifest: Manifest, cache: &Path) -> Self {
        Self {
            manifest: Arc::new(manifest),
            source: CatalogSource::Remote,
            fetched_at: modified_at(cache),
        }
    }
}

/// What the catalog UI shows: where the active manifest came from and when it was fetched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogInfo {
    pub source: CatalogSource,
    pub fetched_at: Option<String>,
    /// The URL a refresh would read from.
    pub url: String,
}

/// What a refresh came to: the catalog that is active now, and whether it is a new one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogRefresh {
    #[serde(flatten)]
    pub info: CatalogInfo,
    /// `false` when the server had nothing newer than the active catalog.
    pub updated: bool,
}

/// The cached catalog of a root, if the cache exists, passes every check and is newer than the
/// `bundled` manifest. Anything else is simply `None` — the bundled manifest is used.
pub fn load_cached(paths: &Paths, bundled: &Manifest) -> Option<ActiveCatalog> {
    let cache = paths.manifest_cache();
    let bytes = std::fs::read(&cache).ok()?;
    if bytes.is_empty() || bytes.len() > MAX_MANIFEST_BYTES {
        log::warn!("ignoring manifest cache: {} bytes", bytes.len());
        return None;
    }
    let manifest = match parse_trusted(&bytes) {
        Ok(manifest) => manifest,
        Err(e) => {
            log::warn!("ignoring manifest cache: {:?}", e.details);
            return None;
        }
    };
    if manifest.revision <= bundled.revision {
        log::info!(
            "ignoring manifest cache: revision {} is not newer than the bundled {}",
            manifest.revision,
            bundled.revision
        );
        return None;
    }
    Some(ActiveCatalog::remote(manifest, &cache))
}

/// Parses an untrusted manifest and runs every check on it.
fn parse_trusted(bytes: &[u8]) -> AppResult<Manifest> {
    let manifest: Manifest = serde_json::from_slice(bytes).map_err(|e| {
        AppError::new(
            ErrorKind::InvalidInput,
            msg!(
                "Katalog dosyası okunamadı",
                "The catalog file could not be read"
            ),
        )
        .hint(msg!(
            "Sunucudaki manifest.json bozuk; mevcut katalog çalışmaya devam eder",
            "The manifest.json on the server is broken; the current catalog keeps working"
        ))
        .details(e.to_string())
    })?;
    manifest.validate()?;
    ensure_installable(&manifest)?;
    Ok(manifest)
}

/// Every registered package must be described, and every version of it must carry the files its
/// installer looks up; otherwise the refresh would trade a working catalog for one whose installs
/// all fail.
fn ensure_installable(manifest: &Manifest) -> AppResult<()> {
    for pkg in Registry::default_registry().all() {
        let id = pkg.id();
        let entry = manifest
            .package(id)
            .ok_or_else(|| invalid_manifest(format!("manifest is missing package {id}")))?;
        let needs = pkg.manifest_needs();
        for v in &entry.versions {
            let missing = needs
                .assets
                .iter()
                .find(|key| !v.assets.contains_key(**key))
                .or_else(|| needs.build.iter().find(|key| !v.build.contains_key(**key)));
            if let Some(key) = missing {
                return Err(invalid_manifest(format!(
                    "{id} {} is missing {key}",
                    v.version
                )));
            }
            if needs.series && v.series.as_deref() != Some(php_series(&v.version).as_str()) {
                return Err(invalid_manifest(format!(
                    "{id} {} has series {:?}",
                    v.version, v.series
                )));
            }
        }
    }
    Ok(())
}

/// Where the active catalog came from.
pub fn info(state: &AppState) -> CatalogInfo {
    let active = state.catalog();
    CatalogInfo {
        source: active.source,
        fetched_at: active.fetched_at,
        url: manifest_url(),
    }
}

fn modified_at(path: &Path) -> Option<String> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let dt: chrono::DateTime<chrono::Utc> = modified.into();
    Some(dt.to_rfc3339())
}

/// Fetches the configured catalog URL and adopts it when it is newer.
pub async fn refresh(state: &AppState) -> AppResult<CatalogRefresh> {
    refresh_from(state, &manifest_url()).await
}

/// Fetches `url`, validates it and — when its revision is higher than the active catalog's —
/// writes the cache, swaps the active manifest and emits `packages:changed` +
/// `settings:changed`. On any error, and when there is nothing newer, nothing changes.
pub async fn refresh_from(state: &AppState, url: &str) -> AppResult<CatalogRefresh> {
    // Required up front: without a root there is nowhere to cache the manifest.
    let rt = state.runtime()?;
    let bytes = fetch(&state.http, url).await?;
    let manifest = parse_trusted(&bytes)?;

    // The guided uninstall holds this lock while it deletes the root and drops the runtime under
    // it. Writing the cache creates its parent folder, so a response that arrives late has to
    // wait here and then find out that its root is gone.
    let _ops = state.sites_ops.lock().await;
    if !state.runtime().is_ok_and(|now| Arc::ptr_eq(&now, &rt)) {
        return Err(AppError::not_configured());
    }
    let active = state.manifest().revision;
    if manifest.revision <= active {
        log::info!(
            "catalog at {url} has revision {}, the active one {active}; keeping it",
            manifest.revision
        );
        return Ok(CatalogRefresh {
            info: info(state),
            updated: false,
        });
    }

    let cache = rt.paths.manifest_cache();
    let size = bytes.len();
    let catalog = crate::commands::blocking(move || {
        fsx::write_atomic(&cache, &bytes)?;
        Ok(ActiveCatalog::remote(manifest, &cache))
    })
    .await?;
    state.set_catalog(catalog);
    state.sink.emit(PACKAGES_CHANGED, serde_json::json!({}));
    state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
    log::info!("catalog refreshed from {url} ({size} bytes)");
    Ok(CatalogRefresh {
        info: info(state),
        updated: true,
    })
}

#[cfg(test)]
#[path = "catalog_freshness_tests.rs"]
mod freshness_tests;
#[cfg(test)]
#[path = "catalog_testkit.rs"]
pub(crate) mod testkit;
#[cfg(test)]
#[path = "catalog_tests.rs"]
mod tests;

//! New series of installed packages: a PHP 8.6 next to 8.4, a Node.js 26 after 24.
//!
//! Unlike an update, moving to one is the user's decision, so each is announced once and stays
//! quiet after they installed or dismissed it.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::registry::Registry;
use super::traits::{is_newer, InstalledVersion, Package};
use crate::installer::manifest::Manifest;

/// The series of every package the user has been shown, by package id.
pub type SeenSeries = BTreeMap<String, BTreeSet<String>>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewSeries {
    /// "8.6" for PHP, "26" for Node.js.
    pub series: String,
    /// The version of it the catalog offers.
    pub version: String,
}

/// The series of `pkg` that are newer than everything installed and not in `seen`. A package that
/// is not installed has no news: nobody uses it.
pub fn new_series(
    pkg: &dyn Package,
    manifest: &Manifest,
    installed: &[InstalledVersion],
    seen: &BTreeSet<String>,
) -> Vec<NewSeries> {
    let newest = installed
        .iter()
        .map(|v| v.version.as_str())
        .reduce(|best, v| if is_newer(v, best) { v } else { best });
    let (Some(newest), Some(listed)) = (newest, manifest.package(pkg.id())) else {
        return Vec::new();
    };
    let mut found: Vec<NewSeries> = Vec::new();
    for candidate in &listed.versions {
        let series = pkg.line(&candidate.version);
        if series == pkg.line(newest)
            || !is_newer(&candidate.version, newest)
            || seen.contains(&series)
        {
            continue;
        }
        match found.iter_mut().find(|s| s.series == series) {
            Some(known) if !is_newer(&candidate.version, &known.version) => {}
            Some(known) => known.version = candidate.version.clone(),
            None => found.push(NewSeries {
                series,
                version: candidate.version.clone(),
            }),
        }
    }
    found
}

/// Every series `manifest` lists: what somebody who has looked at it has seen.
pub fn listed_series(registry: &Registry, manifest: &Manifest) -> SeenSeries {
    registry
        .all()
        .iter()
        .map(|pkg| {
            let versions = manifest.package(pkg.id()).map(|p| p.versions.as_slice());
            let series = versions
                .unwrap_or_default()
                .iter()
                .map(|v| pkg.line(&v.version))
                .collect();
            (pkg.id().to_string(), series)
        })
        .collect()
}

/// Adds the series of `more` to what has been seen.
pub fn see(seen: &mut Option<SeenSeries>, more: SeenSeries) {
    let seen = seen.get_or_insert_with(SeenSeries::new);
    for (id, series) in more {
        seen.entry(id).or_default().extend(series);
    }
}

#[cfg(test)]
#[path = "series_tests.rs"]
mod tests;

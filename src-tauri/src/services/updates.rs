//! Which installed versions the active catalog has something newer for.
//!
//! Versions replace each other only within one *line* ([`Package::line`]): PHP 8.4.29 updates
//! 8.4.28, while 8.5 is a different PHP that a project has to be moved to on purpose.

use serde::Serialize;

use super::traits::{is_newer, InstalledVersion, Package};
use crate::installer::manifest::Manifest;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageUpdate {
    /// The newest installed version of the line.
    pub from: String,
    pub to: String,
    pub series: Option<String>,
}

/// One entry per installed line that `manifest` has a newer version for, in the manifest's order.
pub fn available_updates(
    pkg: &dyn Package,
    manifest: &Manifest,
    installed: &[InstalledVersion],
) -> Vec<PackageUpdate> {
    let Some(listed) = manifest.package(pkg.id()) else {
        return Vec::new();
    };
    let mut updates: Vec<PackageUpdate> = Vec::new();
    for candidate in &listed.versions {
        let line = pkg.line(&candidate.version);
        let newest = installed
            .iter()
            .map(|v| v.version.as_str())
            .filter(|v| pkg.line(v) == line)
            .reduce(|best, v| if is_newer(v, best) { v } else { best });
        let Some(from) = newest.filter(|v| is_newer(&candidate.version, v)) else {
            continue;
        };
        if replaced_by(pkg, &candidate.version, installed).is_some() {
            continue;
        }
        // A list may name two versions of one line; only the newer one is worth offering.
        match updates.iter_mut().find(|u| pkg.line(&u.to) == line) {
            Some(known) if !is_newer(&candidate.version, &known.to) => {}
            Some(known) => known.to = candidate.version.clone(),
            None => updates.push(PackageUpdate {
                from: from.to_string(),
                to: candidate.version.clone(),
                series: candidate.series.clone(),
            }),
        }
    }
    updates
}

/// The installed version that is used instead of `version`, if a newer one took its place. An
/// installed version with one is only there as a way back; installing one would change nothing.
pub fn replaced_by<'a>(
    pkg: &dyn Package,
    version: &str,
    installed: &'a [InstalledVersion],
) -> Option<&'a str> {
    let line = pkg.line(version);
    installed
        .iter()
        .map(|v| v.version.as_str())
        .filter(|v| is_newer(v, version))
        .filter(|v| !pkg.side_by_side() || pkg.line(v) == line)
        .reduce(|best, v| if is_newer(v, best) { v } else { best })
}

/// Whether another installed version uses the same settings and data as `version`.
pub fn shares_data(pkg: &dyn Package, version: &str, installed: &[InstalledVersion]) -> bool {
    let line = pkg.line(version);
    installed
        .iter()
        .any(|v| v.version != version && (!pkg.side_by_side() || pkg.line(&v.version) == line))
}

#[cfg(test)]
#[path = "updates_tests.rs"]
mod tests;

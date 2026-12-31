use super::*;
use crate::services::registry::Registry;
use std::path::PathBuf;

fn seen(series: &[&str]) -> BTreeSet<String> {
    series.iter().map(|s| s.to_string()).collect()
}

/// The new series of package `id` when `listed` is offered, `there` installed and `known` seen.
fn announced(id: &str, listed: &[&str], there: &[&str], known: &[&str]) -> Vec<(String, String)> {
    let mut manifest = Manifest::bundled().unwrap();
    let entry = manifest.packages.get_mut(id).unwrap();
    let template = entry.versions[0].clone();
    entry.versions = listed
        .iter()
        .map(|version| {
            let mut v = template.clone();
            v.version = version.to_string();
            v
        })
        .collect();
    let installed: Vec<InstalledVersion> = there
        .iter()
        .map(|version| InstalledVersion {
            id: id.into(),
            version: version.to_string(),
            series: None,
            path: PathBuf::new(),
        })
        .collect();
    let pkg = Registry::default_registry().get(id).unwrap();
    new_series(pkg.as_ref(), &manifest, &installed, &seen(known))
        .into_iter()
        .map(|s| (s.series, s.version))
        .collect()
}

#[test]
fn an_unseen_series_newer_than_the_installed_one_is_announced() {
    assert_eq!(
        announced(
            "php",
            &["8.6.2", "8.5.13", "8.4.28"],
            &["8.4.28"],
            &["8.4", "8.5"]
        ),
        [("8.6".to_string(), "8.6.2".to_string())]
    );
    assert_eq!(
        announced("node", &["26.15.1", "24.24.0"], &["24.23.0"], &["24"]),
        [("26".to_string(), "26.15.1".to_string())]
    );
}

#[test]
fn nothing_is_announced_that_is_seen_installed_older_or_of_no_use() {
    let php = ["8.6.2", "8.4.28"];
    assert!(announced("php", &php, &["8.4.28"], &["8.4", "8.6"]).is_empty());
    assert!(announced("php", &php, &["8.6.1", "8.4.28"], &["8.4"]).is_empty());
    assert!(
        announced("php", &["8.3.37"], &["8.4.28"], &[]).is_empty(),
        "older"
    );
    assert!(
        announced("php", &php, &[], &["8.4"]).is_empty(),
        "PHP is not used"
    );
}

/// A CA bundle or a stable nginx is one line for ever; its new versions are updates.
#[test]
fn a_newer_version_of_the_same_line_is_an_update_and_not_a_series() {
    assert!(announced("cacert", &["2027-02-10"], &["2026-12-03"], &[]).is_empty());
    assert!(announced("nginx", &["1.32.0"], &["1.30.9"], &[]).is_empty());
}

#[test]
fn listed_series_names_every_line_of_every_package() {
    let listed = listed_series(&Registry::default_registry(), &Manifest::bundled().unwrap());
    assert_eq!(listed["php"], seen(&["8.2", "8.3", "8.4", "8.5"]));
    assert_eq!(listed["node"], seen(&["24"]));
}

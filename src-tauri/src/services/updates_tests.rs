use super::*;
use crate::services::registry::Registry;
use std::path::PathBuf;

/// `available_updates` of package `id` when the catalog lists `listed` and `installed` is there.
fn updates(id: &str, listed: &[&str], installed: &[&str]) -> Vec<(String, String)> {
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
    let installed: Vec<InstalledVersion> = installed
        .iter()
        .map(|version| InstalledVersion {
            id: id.into(),
            version: version.to_string(),
            series: None,
            path: PathBuf::new(),
        })
        .collect();
    let pkg = Registry::default_registry().get(id).unwrap();
    available_updates(pkg.as_ref(), &manifest, &installed)
        .into_iter()
        .map(|u| (u.from, u.to))
        .collect()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(from, to)| (from.to_string(), to.to_string()))
        .collect()
}

#[test]
fn a_newer_patch_of_an_installed_series_is_an_update() {
    assert_eq!(
        updates("php", &["8.5.13", "8.4.29"], &["8.4.28"]),
        pairs(&[("8.4.28", "8.4.29")])
    );
}

/// Every PHP series gets its release on the same day, so this is the ordinary case.
#[test]
fn every_installed_series_gets_its_own_update() {
    assert_eq!(
        updates(
            "php",
            &["8.5.14", "8.4.29", "8.3.37"],
            &["8.5.13", "8.4.28", "8.3.37"]
        ),
        pairs(&[("8.5.13", "8.5.14"), ("8.4.28", "8.4.29")])
    );
}

#[test]
fn another_series_is_not_an_update() {
    assert!(updates("php", &["8.5.13"], &["8.4.28"]).is_empty());
    assert!(updates("mysql", &["9.1.0"], &["8.4.13"]).is_empty());
}

/// The version an update replaced stays installed until the user removes it.
#[test]
fn an_older_version_kept_next_to_the_newest_one_is_not_offered_again() {
    assert!(updates("php", &["8.4.29"], &["8.4.29", "8.4.28"]).is_empty());
    assert_eq!(
        updates("php", &["8.4.30"], &["8.4.28", "8.4.29"]),
        pairs(&[("8.4.29", "8.4.30")])
    );
}

/// The app was updated past the list, or the list was set back: never offer a downgrade. Compared
/// as numbers — as text `8.4.9` would be newer than `8.4.28`.
#[test]
fn an_older_listed_version_is_never_an_update() {
    assert!(updates("php", &["8.4.9"], &["8.4.28"]).is_empty());
    assert_eq!(
        updates("php", &["8.4.10"], &["8.4.9"]),
        pairs(&[("8.4.9", "8.4.10")])
    );
}

#[test]
fn packages_without_a_series_follow_their_major_version() {
    assert_eq!(
        updates("nginx", &["1.32.0"], &["1.30.9"]),
        pairs(&[("1.30.9", "1.32.0")])
    );
    assert_eq!(
        updates("node", &["26.15.1", "24.25.0"], &["24.24.0"]),
        pairs(&[("24.24.0", "24.25.0")])
    );
    assert!(updates("node", &["26.15.1"], &["24.24.0"]).is_empty());
}

/// A CA bundle is named after its date, so the "major version" would be the year.
#[test]
fn a_ca_bundle_is_updated_across_the_year() {
    assert_eq!(
        updates("cacert", &["2027-02-10"], &["2026-12-03"]),
        pairs(&[("2026-12-03", "2027-02-10")])
    );
}

#[test]
fn a_list_naming_two_versions_of_a_line_offers_the_newer_one() {
    for listed in [["8.4.29", "8.4.30"], ["8.4.30", "8.4.29"]] {
        assert_eq!(
            updates("php", &listed, &["8.4.28"]),
            pairs(&[("8.4.28", "8.4.30")])
        );
    }
}

#[test]
fn nothing_installed_means_nothing_to_update() {
    assert!(updates("php", &["8.4.29"], &[]).is_empty());
}

#[test]
fn the_wire_format_is_camel_case_with_a_nullable_series() {
    let update = PackageUpdate {
        from: "8.4.28".into(),
        to: "8.4.29".into(),
        series: Some("8.4".into()),
    };
    assert_eq!(
        serde_json::to_value(update).unwrap(),
        serde_json::json!({ "from": "8.4.28", "to": "8.4.29", "series": "8.4" })
    );
}

fn installed(id: &str, versions: &[&str]) -> Vec<InstalledVersion> {
    versions
        .iter()
        .map(|version| InstalledVersion {
            id: id.into(),
            version: version.to_string(),
            series: None,
            path: PathBuf::new(),
        })
        .collect()
}

fn replaced(id: &str, version: &str, there: &[&str]) -> Option<String> {
    let pkg = Registry::default_registry().get(id).unwrap();
    replaced_by(pkg.as_ref(), version, &installed(id, there)).map(str::to_string)
}

/// Every PHP series serves its own sites, so only a newer patch takes a version's place.
#[test]
fn php_and_mysql_versions_are_replaced_within_their_series() {
    let there = ["8.5.13", "8.4.29", "8.4.28", "8.4.9"];
    assert_eq!(replaced("php", "8.4.9", &there).as_deref(), Some("8.4.29"));
    assert_eq!(replaced("php", "8.4.29", &there), None);
    assert_eq!(replaced("mysql", "8.4.13", &["9.7.4", "8.4.13"]), None);
}

/// There is one `node` command, and it is the newest installed one.
#[test]
fn of_every_other_package_only_the_newest_version_is_in_use() {
    assert_eq!(
        replaced("node", "24.24.0", &["26.15.1", "24.24.0"]).as_deref(),
        Some("26.15.1")
    );
    assert_eq!(replaced("node", "26.15.1", &["26.15.1", "24.24.0"]), None);
    assert_eq!(
        replaced("nginx", "1.30.9", &["1.32.0"]).as_deref(),
        Some("1.32.0")
    );
}

#[test]
fn a_replaced_line_is_not_offered_updates() {
    assert_eq!(
        updates("node", &["26.15.1", "24.25.0"], &["26.15.1", "24.24.0"]),
        pairs(&[])
    );
    assert_eq!(
        updates("node", &["26.16.0", "24.25.0"], &["26.15.1", "24.24.0"]),
        pairs(&[("26.15.1", "26.16.0")])
    );
}

#[test]
fn settings_and_data_are_shared_like_versions_are_used() {
    let shares = |id: &str, version: &str, there: &[&str]| {
        let pkg = Registry::default_registry().get(id).unwrap();
        shares_data(pkg.as_ref(), version, &installed(id, there))
    };
    assert!(shares("php", "8.4.29", &["8.4.29", "8.4.28"]));
    assert!(!shares("php", "8.4.29", &["8.5.13", "8.4.29"]));
    assert!(shares("phpmyadmin", "6.0.0", &["6.0.0", "5.2.3"]));
    assert!(!shares("phpmyadmin", "5.2.3", &["5.2.3"]));
}

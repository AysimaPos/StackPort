use super::*;
use crate::installer::manifest::Manifest;
use crate::services::traits::installed_versions_in;

#[test]
fn catalog_lists_manifest_versions_with_installed_flag() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = crate::core::paths::Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::create_dir_all(paths.service_dir("php", "8.4.28").join("sbin")).unwrap();
    std::fs::write(
        paths.service_dir("php", "8.4.28").join("sbin/php-fpm"),
        b"x",
    )
    .unwrap();
    crate::services::traits::mark_installed(&paths.service_dir("php", "8.4.28")).unwrap();
    let registry = Registry::default_registry();
    let catalog = registry.catalog(&Manifest::bundled().unwrap(), &paths, None);
    let php = catalog.iter().find(|e| e.id == "php").unwrap();
    let v = php.versions.iter().find(|v| v.version == "8.4.28").unwrap();
    assert!(v.installed);
    assert!(v.is_default);
    assert!(php.versions.iter().filter(|v| v.installed).count() == 1);
    assert!(php.updates.is_empty(), "the listed version is there");
}

#[test]
fn catalog_names_the_update_of_an_installed_version() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = crate::core::paths::Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    crate::services::testkit::mysqld(&paths, "8.4.1");
    let manifest = Manifest::bundled().unwrap();
    let listed = manifest.default_version("mysql").unwrap().version.clone();

    let catalog = Registry::default_registry().catalog(&manifest, &paths, None);

    let mysql = catalog.iter().find(|e| e.id == "mysql").unwrap();
    assert_eq!(mysql.updates.len(), 1);
    assert_eq!(mysql.updates[0].from, "8.4.1");
    assert_eq!(mysql.updates[0].to, listed);
    assert!(catalog
        .iter()
        .filter(|e| e.id != "mysql")
        .all(|e| e.updates.is_empty()));
}

#[test]
fn installed_versions_missing_from_the_manifest_are_still_listed() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = crate::core::paths::Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let dir = paths.service_dir("php", "8.4.10");
    std::fs::create_dir_all(dir.join("sbin")).unwrap();
    std::fs::write(dir.join("sbin/php-fpm"), b"x").unwrap();
    crate::services::traits::mark_installed(&dir).unwrap();
    let registry = Registry::default_registry();
    let catalog = registry.catalog(&Manifest::bundled().unwrap(), &paths, None);
    let php = catalog.iter().find(|e| e.id == "php").unwrap();
    // A manifest refresh that dropped 8.4.10 must not hide an installation that still exists.
    let v = php
        .versions
        .iter()
        .find(|v| v.version == "8.4.10")
        .expect("installed version absent from the manifest is still listed");
    assert!(v.installed);
    assert!(!v.is_default);
    assert_eq!(v.series.as_deref(), Some("8.4"));
    assert_eq!(v.path.as_deref(), Some(dir.as_path()));
    assert_eq!(php.versions.iter().filter(|v| v.installed).count(), 1);
}

/// `manifest_needs` is what an online catalog is vetted against, so it has to name exactly what
/// `install_steps` looks up: with those entries alone an install can be planned, and without
/// any one of them it cannot.
#[test]
fn manifest_needs_names_exactly_what_the_installer_looks_up() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = crate::core::paths::Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let manifest = Manifest::bundled().unwrap();
    for pkg in Registry::default_registry().all() {
        let id = pkg.id();
        let needs = pkg.manifest_needs();
        let mut version = manifest.default_version(id).unwrap().clone();
        version
            .assets
            .retain(|key, _| needs.assets.contains(&key.as_str()));
        version
            .build
            .retain(|key, _| needs.build.contains(&key.as_str()));
        assert!(pkg.install_steps(&version, &paths).is_ok(), "{id}");
        for key in needs.assets {
            let mut without = version.clone();
            without.assets.remove(*key).expect(key);
            assert!(pkg.install_steps(&without, &paths).is_err(), "{id} {key}");
        }
        for key in needs.build {
            let mut without = version.clone();
            without.build.remove(*key).expect(key);
            assert!(pkg.install_steps(&without, &paths).is_err(), "{id} {key}");
        }
    }
}

/// The wizard installs catalog entries in registry order; the CA bundle has to be first.
#[test]
fn cacert_is_installed_before_php() {
    let registry = Registry::default_registry();
    assert_eq!(registry.all()[0].id(), "cacert");
    assert_eq!(registry.all()[1].id(), "php");
}

#[test]
fn installed_versions_in_requires_marker() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("1.0/bin")).unwrap();
    std::fs::create_dir_all(tmp.path().join("2.0/bin")).unwrap();
    std::fs::write(tmp.path().join("2.0/bin/tool"), b"").unwrap();
    let found = installed_versions_in(tmp.path(), "bin/tool");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, "2.0");
}

#[test]
fn catalog_says_what_replaced_an_installed_version_and_what_it_occupies() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = crate::core::paths::Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    crate::services::testkit::mysqld(&paths, "8.4.12");
    crate::services::testkit::mysqld(&paths, "8.4.13");
    let old = paths.service_dir("mysql", "8.4.12");
    std::fs::write(old.join("bin/mysql"), [0u8; 5000]).unwrap();
    std::os::unix::fs::symlink(paths.root(), old.join("link")).unwrap();

    let catalog = Registry::default_registry().catalog(&Manifest::bundled().unwrap(), &paths, None);
    let mysql = catalog.iter().find(|e| e.id == "mysql").unwrap();
    let version = |v: &str| mysql.versions.iter().find(|e| e.version == v).unwrap();
    assert_eq!(version("8.4.12").replaced_by.as_deref(), Some("8.4.13"));
    let bytes = version("8.4.12").bytes.unwrap();
    assert!((5000..6000).contains(&bytes), "links not followed: {bytes}");
    assert_eq!(version("8.4.13").replaced_by, None);
    assert_eq!(version("8.4.13").bytes, None);
}

#[test]
fn catalog_announces_an_unseen_series_and_nothing_before_a_baseline_exists() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = crate::core::paths::Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    crate::services::testkit::mysqld(&paths, "8.0.40");
    let registry = Registry::default_registry();
    let manifest = Manifest::bundled().unwrap();
    let news = |seen: Option<&SeenSeries>| {
        let catalog = registry.catalog(&manifest, &paths, seen);
        let mysql = catalog.into_iter().find(|e| e.id == "mysql").unwrap();
        mysql
            .new_series
            .into_iter()
            .map(|s| s.series)
            .collect::<Vec<_>>()
    };
    assert!(news(None).is_empty());
    assert_eq!(news(Some(&SeenSeries::new())), ["8.4"]);
    assert!(news(Some(&crate::services::series::listed_series(
        &registry, &manifest
    )))
    .is_empty());
}

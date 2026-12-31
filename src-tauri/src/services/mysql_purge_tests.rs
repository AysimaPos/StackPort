use super::install_tests::{ctx, install_fake};
use super::*;
use crate::core::paths::Paths;
use crate::services::traits::{mark_installed, Package};

#[test]
fn post_install_writes_cnf_shims_and_config_then_uninstall_purges_on_request() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let dir = paths.service_dir("mysql", "8.4.11");
    for rel in ["bin/mysqld", "bin/mysql", "bin/mysqldump", "bin/mysqladmin"] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::write(dir.join(rel), b"#!/bin/sh\n").unwrap();
    }
    mark_installed(&dir).unwrap();
    let c = ctx(&paths);
    let installed = InstalledVersion {
        id: "mysql".into(),
        version: "8.4.11".into(),
        series: Some("8.4".into()),
        path: dir.clone(),
    };
    MysqlPackage.post_install(&installed, &c).unwrap();
    assert!(
        paths.mysql_cnf("8.4").exists()
            && paths
                .mysql_config_dir("8.4")
                .join("my.cnf.default")
                .exists()
    );
    let cfg = c.config.get();
    assert_eq!(cfg.mysql.active_version.as_deref(), Some("8.4"));
    assert!(cfg.services["mysql-8.4"].autostart);
    let shim = std::fs::read_to_string(paths.bin().join("mysql")).unwrap();
    assert!(
        shim.contains(&format!("\"{}/bin/mysql\"", dir.display()))
            && shim.contains(&format!(
                "--defaults-file=\"{}\"",
                paths.mysql_cnf("8.4").display()
            ))
    );
    assert!(paths.bin().join("mysqldump").exists());
    assert_eq!(installed_mysql(&paths).unwrap().version, "8.4.11");

    std::fs::create_dir_all(paths.mysql_data_dir("8.4")).unwrap();
    std::fs::write(paths.mysql_data_dir("8.4").join("mysql.ibd"), b"x").unwrap();
    MysqlPackage.uninstall(&installed, &c, false).unwrap();
    assert!(!dir.exists());
    assert!(
        paths.mysql_data_dir("8.4").join("mysql.ibd").exists(),
        "data kept without purge"
    );
    assert!(paths.mysql_cnf("8.4").exists());
    assert!(
        !paths.bin().join("mysql").exists(),
        "shims removed with the last version"
    );
    let cfg = c.config.get();
    assert!(
        cfg.mysql.active_version.is_none() && !cfg.services.contains_key("mysql-8.4"),
        "config cleared even without purge once nothing of the series remains"
    );

    let rel = "bin/mysqld";
    std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
    std::fs::write(dir.join(rel), b"#!/bin/sh\n").unwrap();
    mark_installed(&dir).unwrap();
    MysqlPackage.uninstall(&installed, &c, true).unwrap();
    assert!(
        !paths.mysql_data_dir("8.4").exists()
            && !paths.mysql_config_dir("8.4").exists()
            && !paths.mysql_log_dir().exists()
    );
    let cfg = c.config.get();
    assert!(cfg.mysql.active_version.is_none() && !cfg.services.contains_key("mysql-8.4"));
}

#[test]
fn purge_of_the_active_series_only_version_clears_the_stored_root_password() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let c = ctx(&paths);
    let installed = install_fake(&paths, &c, "8.4.11", "8.4");
    std::fs::create_dir_all(paths.mysql_data_dir("8.4")).unwrap();
    std::fs::write(paths.mysql_data_dir("8.4").join("mysql.ibd"), b"x").unwrap();
    c.config
        .update(|cfg| cfg.mysql.root_password = "gizli".to_string())
        .unwrap();
    assert_eq!(c.config.get().mysql.active_version.as_deref(), Some("8.4"));

    MysqlPackage.uninstall(&installed, &c, true).unwrap();

    assert_eq!(
        c.config.get().mysql.root_password,
        "",
        "purge of the active (and only) series must clear the now-stale password"
    );
}

#[test]
fn uninstall_without_purge_keeps_the_stored_root_password() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let c = ctx(&paths);
    let installed = install_fake(&paths, &c, "8.4.11", "8.4");
    std::fs::create_dir_all(paths.mysql_data_dir("8.4")).unwrap();
    std::fs::write(paths.mysql_data_dir("8.4").join("mysql.ibd"), b"x").unwrap();
    c.config
        .update(|cfg| cfg.mysql.root_password = "gizli".to_string())
        .unwrap();

    MysqlPackage.uninstall(&installed, &c, false).unwrap();

    assert_eq!(
        c.config.get().mysql.root_password,
        "gizli",
        "without purge the datadir — and its password — survive on disk"
    );
}

#[test]
fn purge_of_one_version_with_a_sibling_in_the_series_keeps_the_password() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let c = ctx(&paths);
    let v10 = install_fake(&paths, &c, "8.4.10", "8.4");
    let v11 = install_fake(&paths, &c, "8.4.11", "8.4");
    std::fs::create_dir_all(paths.mysql_data_dir("8.4")).unwrap();
    std::fs::write(paths.mysql_data_dir("8.4").join("mysql.ibd"), b"x").unwrap();
    c.config
        .update(|cfg| cfg.mysql.root_password = "gizli".to_string())
        .unwrap();

    MysqlPackage.uninstall(&v10, &c, true).unwrap();

    assert!(v11.path.exists(), "sibling version untouched");
    assert!(
        paths.mysql_data_dir("8.4").join("mysql.ibd").exists(),
        "the shared datadir survives while a sibling version of the series is installed"
    );
    assert_eq!(
        c.config.get().mysql.root_password,
        "gizli",
        "the active series' own datadir was never touched, so its password is still valid"
    );
}

// New Breakage Minor 3 (final-touchup item 3): the two tests above purge the *only*
// installed series each time, so `remaining.is_empty()` alone explains every green run and
// the `was_active` half of I3's condition (`services/mysql.rs`, the purge block in
// `uninstall`) is never exercised. These two cover the two-series case the ruling asked for.
#[test]
fn purge_of_a_non_active_series_keeps_the_password() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let c = ctx(&paths);
    install_fake(&paths, &c, "8.4.11", "8.4");
    let v91 = install_fake(&paths, &c, "9.1.0", "9.1");
    std::fs::create_dir_all(paths.mysql_data_dir("9.1")).unwrap();
    std::fs::write(paths.mysql_data_dir("9.1").join("mysql.ibd"), b"x").unwrap();
    c.config
        .update(|cfg| {
            cfg.mysql.root_password = "gizli".to_string();
            cfg.mysql.active_version = Some("8.4".to_string());
        })
        .unwrap();
    assert_eq!(c.config.get().mysql.active_version.as_deref(), Some("8.4"));

    MysqlPackage.uninstall(&v91, &c, true).unwrap();

    assert_eq!(
        c.config.get().mysql.root_password,
        "gizli",
        "purging a non-active series must not clear the active series' password"
    );
}

#[test]
fn purge_of_the_active_series_while_another_remains_clears_the_password_and_repoints_active() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let c = ctx(&paths);
    let v84 = install_fake(&paths, &c, "8.4.11", "8.4");
    install_fake(&paths, &c, "9.1.0", "9.1");
    std::fs::create_dir_all(paths.mysql_data_dir("8.4")).unwrap();
    std::fs::write(paths.mysql_data_dir("8.4").join("mysql.ibd"), b"x").unwrap();
    c.config
        .update(|cfg| {
            cfg.mysql.root_password = "gizli".to_string();
            cfg.mysql.active_version = Some("8.4".to_string());
        })
        .unwrap();

    MysqlPackage.uninstall(&v84, &c, true).unwrap();

    assert_eq!(
        c.config.get().mysql.root_password,
        "",
        "purging the active series while another remains must clear the now-stale password"
    );
    assert_eq!(
        c.config.get().mysql.active_version.as_deref(),
        Some("9.1"),
        "active_version re-points at the remaining series"
    );
}

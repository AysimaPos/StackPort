use super::*;
use crate::core::config::ConfigStore;
use crate::core::paths::Paths;
use crate::installer::manifest::Manifest;
use crate::installer::steps::{InstallCtx, InstallStep};
use crate::services::traits::{mark_installed, Package};
use std::sync::Arc;

pub(super) fn ctx(paths: &Paths) -> InstallCtx {
    InstallCtx {
        paths: paths.clone(),
        config: Arc::new(ConfigStore::load_or_default(paths).unwrap()),
        manifest: Arc::new(Manifest::bundled().unwrap()),
        http: crate::installer::download::http_client().unwrap(),
    }
}

#[test]
fn install_steps_download_extract_strip_trim_and_initialize_an_empty_datadir() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let m = Manifest::bundled().unwrap();
    let v = m.default_version("mysql").unwrap();
    let steps = MysqlPackage.install_steps(v, &paths).unwrap();
    let dir = paths.service_dir("mysql", "8.4.13");
    assert!(
        matches!(&steps[0], InstallStep::CreateDirs { dirs } if dirs.contains(&paths.mysql_data_dir("8.4")) && dirs.contains(&paths.mysql_log_dir()))
    );
    assert!(
        matches!(&steps[1], InstallStep::Download { sha256, dest, .. } if sha256.starts_with("f324f895") && dest.ends_with("cache/downloads/mysql-8.4.13-macos15-arm64.tar.gz"))
    );
    assert!(
        matches!(&steps[2], InstallStep::ExtractTarGz { dest, strip_components: 1, .. } if *dest == dir)
    );
    assert!(matches!(&steps[3], InstallStep::StripQuarantine { path } if *path == dir));
    assert!(
        matches!(&steps[4], InstallStep::RemovePaths { paths: p } if p.contains(&dir.join("bin/mysqld-debug")) && p.contains(&dir.join("lib/plugin/debug")))
    );
    assert_eq!(steps.len(), 6, "empty datadir: no extra wipe steps");
    let Some(InstallStep::RunCommands { phases }) = steps.get(5) else {
        panic!("initialize phase expected")
    };
    assert_eq!(phases.len(), 1);
    assert!(phases[0]
        .args
        .contains(&"--initialize-insecure".to_string()));
    assert!(phases[0]
        .args
        .iter()
        .any(|a| a == &format!("--datadir={}", paths.mysql_data_dir("8.4").display())));
    assert!(
        !phases[0].args.iter().any(|a| a.starts_with("--log-error")),
        "mysqld logs the init phase to stderr, which the job log captures"
    );
}

#[test]
fn install_steps_wipe_and_reinitialize_a_partial_datadir() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let m = Manifest::bundled().unwrap();
    let v = m.default_version("mysql").unwrap();
    let datadir = paths.mysql_data_dir("8.4");
    std::fs::create_dir_all(&datadir).unwrap();
    // mysql.ibd only: a previous initialize-insecure was cancelled or crashed part-way
    std::fs::write(datadir.join("mysql.ibd"), b"x").unwrap();
    let steps = MysqlPackage.install_steps(v, &paths).unwrap();
    assert_eq!(steps.len(), 8);
    assert!(
        matches!(&steps[5], InstallStep::RemovePaths { paths: p } if p == &vec![datadir.clone()])
    );
    assert!(
        matches!(&steps[6], InstallStep::CreateDirs { dirs } if dirs == &vec![datadir.clone()])
    );
    assert!(matches!(&steps[7], InstallStep::RunCommands { .. }));
}

#[test]
fn install_steps_skip_initialize_for_a_fully_initialized_datadir() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let m = Manifest::bundled().unwrap();
    let v = m.default_version("mysql").unwrap();
    let datadir = paths.mysql_data_dir("8.4");
    std::fs::create_dir_all(&datadir).unwrap();
    std::fs::write(datadir.join("mysql.ibd"), b"x").unwrap();
    std::fs::write(datadir.join("mysql_upgrade_history"), b"x").unwrap();
    let steps = MysqlPackage.install_steps(v, &paths).unwrap();
    // exactly the 5 unconditional steps: CreateDirs, Download, ExtractTarGz,
    // StripQuarantine, RemovePaths(debug files) — no wipe, no init phase
    assert_eq!(steps.len(), 5, "complete datadir: no init, no removal");
    assert!(!steps
        .iter()
        .any(|s| matches!(s, InstallStep::RunCommands { .. })));
}

#[test]
fn post_install_fails_when_a_required_binary_is_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let dir = paths.service_dir("mysql", "8.4.13");
    // bin/mysqldump is missing on purpose
    for rel in ["bin/mysqld", "bin/mysql", "bin/mysqladmin"] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::write(dir.join(rel), b"#!/bin/sh\n").unwrap();
    }
    mark_installed(&dir).unwrap();
    let c = ctx(&paths);
    let installed = InstalledVersion {
        id: "mysql".into(),
        version: "8.4.11".into(),
        series: Some("8.4".into()),
        path: dir,
    };
    let err = MysqlPackage.post_install(&installed, &c).unwrap_err();
    assert_eq!(err.kind, ErrorKind::ExtractFailed);
    assert!(err.message.contains("mysqldump"), "{}", err.message);
}

#[test]
fn uninstall_with_another_series_remaining_repoints_shims_and_keeps_shared_dirs() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::create_dir_all(paths.mysql_log_dir()).unwrap();
    let c = ctx(&paths);

    let dir84 = paths.service_dir("mysql", "8.4.13");
    let dir97 = paths.service_dir("mysql", "9.7.0");
    for dir in [&dir84, &dir97] {
        for rel in ["bin/mysqld", "bin/mysql", "bin/mysqldump", "bin/mysqladmin"] {
            std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
            std::fs::write(dir.join(rel), b"#!/bin/sh\n").unwrap();
        }
        mark_installed(dir).unwrap();
    }
    let v84 = InstalledVersion {
        id: "mysql".into(),
        version: "8.4.11".into(),
        series: Some("8.4".into()),
        path: dir84.clone(),
    };
    let v97 = InstalledVersion {
        id: "mysql".into(),
        version: "9.7.0".into(),
        series: Some("9.7".into()),
        path: dir97.clone(),
    };
    // 9.7 installed first, so it becomes (and stays) the active series
    MysqlPackage.post_install(&v97, &c).unwrap();
    MysqlPackage.post_install(&v84, &c).unwrap();
    // installing 8.4 (not the active series) must not hijack the shim away from 9.7
    let shim_after_second_install = std::fs::read_to_string(paths.bin().join("mysql")).unwrap();
    assert!(
        shim_after_second_install.contains(&format!("\"{}/bin/mysql\"", dir97.display())),
        "installing a non-active series must not move the shim: {shim_after_second_install}"
    );

    MysqlPackage.uninstall(&v84, &c, true).unwrap();

    assert!(!dir84.exists());
    assert!(dir97.exists());
    assert!(
        paths.mysql_log_dir().exists(),
        "shared logs/mysql kept: another MySQL is still installed"
    );
    let shim = std::fs::read_to_string(paths.bin().join("mysql")).unwrap();
    assert!(
        shim.contains(&format!("\"{}/bin/mysql\"", dir97.display())),
        "shim re-points at the remaining (active) series: {shim}"
    );
    let cfg = c.config.get();
    assert_eq!(cfg.mysql.active_version.as_deref(), Some("9.7"));
    assert!(!cfg.services.contains_key("mysql-8.4"));
    assert!(cfg.services["mysql-9.7"].autostart);
}

#[test]
fn purge_keeps_the_shared_datadir_and_cnf_while_another_version_of_the_series_remains() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let c = ctx(&paths);

    let dir10 = paths.service_dir("mysql", "8.4.10");
    let dir11 = paths.service_dir("mysql", "8.4.13");
    for dir in [&dir10, &dir11] {
        for rel in ["bin/mysqld", "bin/mysql", "bin/mysqldump", "bin/mysqladmin"] {
            std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
            std::fs::write(dir.join(rel), b"#!/bin/sh\n").unwrap();
        }
        mark_installed(dir).unwrap();
    }
    let v10 = InstalledVersion {
        id: "mysql".into(),
        version: "8.4.10".into(),
        series: Some("8.4".into()),
        path: dir10.clone(),
    };
    let v11 = InstalledVersion {
        id: "mysql".into(),
        version: "8.4.11".into(),
        series: Some("8.4".into()),
        path: dir11.clone(),
    };
    MysqlPackage.post_install(&v10, &c).unwrap();
    // The user's choice between the two installs is not the second install's to undo.
    c.config
        .update(|cfg| cfg.services.get_mut("mysql-8.4").unwrap().autostart = false)
        .unwrap();
    MysqlPackage.post_install(&v11, &c).unwrap();
    assert!(!c.config.get().services["mysql-8.4"].autostart);
    std::fs::create_dir_all(paths.mysql_data_dir("8.4")).unwrap();
    std::fs::write(paths.mysql_data_dir("8.4").join("mysql.ibd"), b"x").unwrap();

    // uninstalling the older patch of the same series must not touch the shared datadir
    // or my.cnf — 8.4.11 still needs them.
    MysqlPackage.uninstall(&v10, &c, true).unwrap();
    assert!(!dir10.exists());
    assert!(dir11.exists());
    assert!(
        paths.mysql_data_dir("8.4").join("mysql.ibd").exists(),
        "shared datadir kept: another version of the series is still installed"
    );
    assert!(paths.mysql_cnf("8.4").exists(), "shared my.cnf kept");
    let cfg = c.config.get();
    assert_eq!(cfg.mysql.active_version.as_deref(), Some("8.4"));
    let shim = std::fs::read_to_string(paths.bin().join("mysql")).unwrap();
    assert!(shim.contains(&format!("\"{}/bin/mysql\"", dir11.display())));

    // uninstalling the last version of the series does purge the shared datadir/my.cnf
    MysqlPackage.uninstall(&v11, &c, true).unwrap();
    assert!(!dir11.exists());
    assert!(
        !paths.mysql_data_dir("8.4").join("mysql.ibd").exists(),
        "datadir removed once nothing of the series remains"
    );
    assert!(!paths.mysql_cnf("8.4").exists());
    assert!(!paths.mysql_config_dir("8.4").exists());
    assert!(!paths.bin().join("mysql").exists());
    let cfg = c.config.get();
    assert!(cfg.mysql.active_version.is_none());
}

/// Installs a fake MySQL `version` (in `series`) with all four client/server binaries
/// present and runs `post_install`, so shims/config/`active_version` end up exactly as they
/// would after a real install — shared by the I3 (purge password) tests below.
pub(super) fn install_fake(
    paths: &Paths,
    c: &InstallCtx,
    version: &str,
    series: &str,
) -> InstalledVersion {
    let dir = paths.service_dir("mysql", version);
    for rel in ["bin/mysqld", "bin/mysql", "bin/mysqldump", "bin/mysqladmin"] {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::write(dir.join(rel), b"#!/bin/sh\n").unwrap();
    }
    mark_installed(&dir).unwrap();
    let installed = InstalledVersion {
        id: "mysql".into(),
        version: version.into(),
        series: Some(series.into()),
        path: dir,
    };
    MysqlPackage.post_install(&installed, c).unwrap();
    installed
}

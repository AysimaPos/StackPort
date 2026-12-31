use super::*;
use crate::core::config::AppConfig;
use crate::services::traits::InstalledVersion;
use std::os::unix::fs::PermissionsExt;

#[test]
fn writes_versioned_and_default_shims() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let config = AppConfig {
        default_php: Some("8.4".into()),
        ..AppConfig::default()
    };
    let installed = vec![
        InstalledVersion {
            id: "php".into(),
            version: "8.4.24".into(),
            series: Some("8.4".into()),
            path: paths.service_dir("php", "8.4.24"),
        },
        InstalledVersion {
            id: "php".into(),
            version: "8.3.33".into(),
            series: Some("8.3".into()),
            path: paths.service_dir("php", "8.3.33"),
        },
    ];
    render_shims(&paths, &config, &installed).unwrap();
    let php84 = std::fs::read_to_string(paths.bin().join("php84")).unwrap();
    assert!(php84.contains("services/php/8.4.24/bin/php"));
    assert!(php84.contains("PHPRC="));
    assert!(php84.contains("config/php/8.4/php.ini"));
    assert!(php84.contains("PHP_INI_SCAN_DIR="));
    assert_eq!(
        std::fs::metadata(paths.bin().join("php84"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o755
    );
    let php = std::fs::read_to_string(paths.bin().join("php")).unwrap();
    assert!(php.contains(".php-version"));
    assert!(php.contains("php84"));
    assert!(php.contains("php83"));
    assert!(php.trim_end().ends_with("/bin/php84\" \"$@\""));
}

#[test]
fn no_php_installed_removes_default_shim() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::write(paths.bin().join("php"), "old").unwrap();
    render_shims(&paths, &AppConfig::default(), &[]).unwrap();
    assert!(!paths.bin().join("php").exists());
}

/// A stale `bin/php<xy>` for a series that is no longer installed must be removed by
/// `render_shims`, even while other series keep their shim (so uninstalling a PHP series
/// leaves no dangling shim behind).
#[test]
fn stale_series_shim_is_removed_when_uninstalled() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::write(paths.bin().join("php83"), "stale").unwrap();
    let config = AppConfig {
        default_php: Some("8.4".into()),
        ..AppConfig::default()
    };
    let installed = vec![InstalledVersion {
        id: "php".into(),
        version: "8.4.24".into(),
        series: Some("8.4".into()),
        path: paths.service_dir("php", "8.4.24"),
    }];
    render_shims(&paths, &config, &installed).unwrap();
    assert!(
        !paths.bin().join("php83").exists(),
        "stale php83 shim should be removed"
    );
    assert!(paths.bin().join("php84").exists());
}

#[test]
fn mysql_shims_exec_the_client_with_the_defaults_file() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    render_mysql_shims(
        &paths,
        Path::new("/Applications/StackPort/services/mysql/8.4.11"),
        Path::new("/Applications/StackPort/config/mysql/8.4/my.cnf"),
    )
    .unwrap();
    let shim = std::fs::read_to_string(paths.bin().join("mysqldump")).unwrap();
    assert!(shim.starts_with("#!/bin/sh"));
    assert!(shim.contains("exec \"/Applications/StackPort/services/mysql/8.4.11/bin/mysqldump\" --defaults-file=\"/Applications/StackPort/config/mysql/8.4/my.cnf\" \"$@\""));
    // M4: the spec's `mysqladmin` shim must be rendered too, so it works from any terminal.
    let admin_shim = std::fs::read_to_string(paths.bin().join("mysqladmin")).unwrap();
    assert!(admin_shim.contains("exec \"/Applications/StackPort/services/mysql/8.4.11/bin/mysqladmin\" --defaults-file=\"/Applications/StackPort/config/mysql/8.4/my.cnf\" \"$@\""));
    let mode = std::fs::metadata(paths.bin().join("mysql"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o755);
    assert_eq!(
        std::fs::metadata(paths.bin().join("mysqladmin"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o755
    );
    remove_mysql_shims(&paths).unwrap();
    assert!(
        !paths.bin().join("mysql").exists()
            && !paths.bin().join("mysqldump").exists()
            && !paths.bin().join("mysqladmin").exists()
    );
}

/// Review fix round 1, Important #2: `render_composer_shim` takes `composer_home` as a
/// parameter instead of reaching into `services::composer` itself, so this module has no
/// dependency on it.
#[test]
fn composer_shim_execs_php_with_the_given_phar_and_composer_home() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let phar = paths.composer_phar("2.10.3");
    let composer_home = tmp.path().join("composer-home");

    render_composer_shim(&paths, &phar, &composer_home).unwrap();

    let shim = paths.bin().join("composer");
    let body = std::fs::read_to_string(&shim).unwrap();
    assert!(body.starts_with("#!/bin/sh"));
    // M5: a safe path (no shell-special characters) is spliced in bare — `shell_quote` only
    // adds quotes when the value actually needs them — so these lines carry no quotes at all.
    assert!(body.contains(&format!("PHAR={}", phar.display())));
    assert!(body.contains(&format!("COMPOSER_HOME={}", composer_home.display())));
    assert!(body.contains("$ROOT/bin/php"));
    assert!(body.trim_end().ends_with(r#"exec "$PHP" "$PHAR" "$@""#));
    assert_eq!(
        std::fs::metadata(&shim).unwrap().permissions().mode() & 0o777,
        0o755
    );

    remove_composer_shim(&paths).unwrap();
    assert!(!shim.exists());
}

use super::*;
use crate::core::paths::Paths;

#[test]
fn renders_defaults_with_paths() {
    let paths = Paths::new("/Applications/StackPort");
    let ini = render_php_ini(
        &PhpIniSettings::default(),
        &paths,
        "8.4",
        Some(std::path::Path::new(
            "/Applications/StackPort/services/cacert/x/cacert.pem",
        )),
    )
    .unwrap();
    assert!(ini.contains("memory_limit = 512M"));
    assert!(ini.contains("upload_max_filesize = 256M"));
    assert!(ini.contains("error_log = /Applications/StackPort/logs/php/8.4/php-error.log"));
    assert!(ini.contains("session.save_path = \"/Applications/StackPort/tmp/php/8.4/sessions\""));
    assert!(ini.contains("opcache.enable = 1"));
    assert!(ini.contains("opcache.jit = off"));
    assert!(ini.contains("curl.cainfo = /Applications/StackPort/services/cacert/x/cacert.pem"));
    assert!(!ini.contains("zend_extension"));
}

#[test]
fn fpm_conf_uses_socket_and_logs() {
    let paths = Paths::new("/Applications/StackPort");
    let conf = render_php_fpm_conf(&paths, "8.4").unwrap();
    assert!(conf.contains("listen = /Applications/StackPort/run/php-8.4.sock"));
    assert!(conf.contains("pid = /Applications/StackPort/run/php-8.4.pid"));
    assert!(conf.contains("pm.max_children = 10"));
    assert!(conf.contains("daemonize = no"));
}

#[test]
fn read_and_apply_round_trip() {
    let s = PhpIniSettings {
        memory_limit: "1G".into(),
        display_errors: false,
        opcache_enable: false,
        ..PhpIniSettings::default()
    };
    let paths = Paths::new("/Applications/StackPort");
    let ini = render_php_ini(&s, &paths, "8.4", None).unwrap();
    let parsed = read_settings(&ini);
    assert_eq!(parsed.memory_limit, "1G");
    assert!(!parsed.display_errors);
    assert!(!parsed.opcache_enable);
    let mut s2 = parsed.clone();
    s2.max_execution_time = 60;
    let applied = apply_settings(&ini, &s2);
    assert!(applied.contains("max_execution_time = 60"));
    assert!(!applied.contains("max_execution_time = 300"));
    assert_eq!(read_settings(&applied).max_execution_time, 60);
}

#[test]
fn apply_appends_missing_keys_without_touching_comments() {
    let ini = "; comment\n;memory_limit = 8M\n[PHP]\n";
    let out = apply_settings(ini, &PhpIniSettings::default());
    assert!(out.contains(";memory_limit = 8M"));
    assert!(out.contains("memory_limit = 512M"));
}

#[test]
fn the_ini_points_the_mysql_drivers_at_stackports_socket() {
    let paths = Paths::new("/Applications/StackPort");
    let ini = render_php_ini(&PhpIniSettings::default(), &paths, "8.4", None).unwrap();
    assert!(ini.contains("mysqli.default_socket = /Applications/StackPort/run/mysql.sock"));
    assert!(ini.contains("pdo_mysql.default_socket = /Applications/StackPort/run/mysql.sock"));
}

#[test]
fn ensure_config_creates_files_but_keeps_existing_ini_and_syncs_the_managed_sockets() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    ensure_php_config(&paths, "8.4", None).unwrap();
    let ini = paths.php_config_dir("8.4").join("php.ini");
    assert!(ini.exists());
    assert!(paths.php_config_dir("8.4").join("php.ini.default").exists());
    assert!(paths.php_config_dir("8.4").join("conf.d").is_dir());
    assert!(paths.php_tmp_dir("8.4").join("sessions").is_dir());
    // A user's raw, hand-edited ini (no managed socket keys at all) must survive verbatim...
    std::fs::write(&ini, "custom\n").unwrap();
    ensure_php_config(&paths, "8.4", None).unwrap();
    let after = std::fs::read_to_string(&ini).unwrap();
    assert!(after.starts_with("custom\n"), "{after}");
    // ...while I5's fix still reaches it: the two StackPort-owned socket keys are synced in.
    let sock = paths.mysql_sock().display().to_string();
    assert_eq!(
        after,
        format!(
            "custom\n; StackPort: MySQL soket yolu (DB_HOST=localhost için)\nmysqli.default_socket = {sock}\npdo_mysql.default_socket = {sock}\n"
        )
    );
}

// --- I5: sync_managed_sockets keeps mysqli.default_socket / pdo_mysql.default_socket correct
// in an *existing* php.ini, the same way mysql::cnf::sync_managed_paths keeps my.cnf's managed
// path keys correct. Every test proves byte-for-byte that nothing else in the user's file moves.

pub(super) fn config_root() -> (tempfile::TempDir, Paths) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    (tmp, paths)
}

pub(super) fn write_ini(paths: &Paths, series: &str, text: &str) {
    std::fs::create_dir_all(paths.php_config_dir(series)).unwrap();
    std::fs::write(paths.php_config_dir(series).join("php.ini"), text).unwrap();
}

pub(super) fn read_ini(paths: &Paths, series: &str) -> String {
    std::fs::read_to_string(paths.php_config_dir(series).join("php.ini")).unwrap()
}

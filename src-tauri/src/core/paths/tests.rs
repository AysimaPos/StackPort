use super::*;

#[test]
fn derives_layout_from_root() {
    let p = Paths::new("/Applications/StackPort");
    assert_eq!(p.www(), PathBuf::from("/Applications/StackPort/www"));
    assert_eq!(
        p.service_dir("php", "8.4.24"),
        PathBuf::from("/Applications/StackPort/services/php/8.4.24")
    );
    assert_eq!(
        p.php_config_dir("8.4"),
        PathBuf::from("/Applications/StackPort/config/php/8.4")
    );
    assert_eq!(
        p.php_sock("8.4"),
        PathBuf::from("/Applications/StackPort/run/php-8.4.sock")
    );
    assert_eq!(
        p.config_file(),
        PathBuf::from("/Applications/StackPort/config/stackport.json")
    );
    assert_eq!(
        p.cache_downloads(),
        PathBuf::from("/Applications/StackPort/cache/downloads")
    );
}

#[test]
fn ensure_layout_creates_every_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let p = Paths::new(tmp.path().join("root"));
    p.ensure_layout().unwrap();
    for d in p.layout_dirs() {
        assert!(d.is_dir(), "{} missing", d.display());
    }
    assert_eq!(p.layout_dirs().len(), 11);
}

#[test]
fn contains_rejects_escapes() {
    let p = Paths::new("/Applications/StackPort");
    assert!(p.contains(Path::new("/Applications/StackPort/www/site")));
    assert!(!p.contains(Path::new("/Applications/StackPort/../Other")));
    assert!(!p.contains(Path::new("/Applications/StackPortX")));
}

#[test]
fn php_series_takes_major_minor() {
    assert_eq!(php_series("8.4.24"), "8.4");
    assert_eq!(php_series("8.5"), "8.5");
}

#[test]
fn normalize_collapses_dots() {
    assert_eq!(
        normalize(Path::new("/a/b/../c/./d")),
        PathBuf::from("/a/c/d")
    );
}

#[test]
fn nginx_and_service_paths() {
    let p = Paths::new("/Applications/StackPort");
    assert_eq!(
        p.nginx_config_dir(),
        PathBuf::from("/Applications/StackPort/config/nginx")
    );
    assert_eq!(
        p.nginx_log_dir(),
        PathBuf::from("/Applications/StackPort/logs/nginx")
    );
    assert_eq!(
        p.nginx_tmp_dir(),
        PathBuf::from("/Applications/StackPort/tmp/nginx")
    );
    assert_eq!(
        p.nginx_pid(),
        PathBuf::from("/Applications/StackPort/run/nginx.pid")
    );
    assert_eq!(
        p.service_pid_file("php-8.4"),
        PathBuf::from("/Applications/StackPort/run/stackport-php-8.4.pid")
    );
    assert_eq!(
        p.service_out_log("nginx"),
        PathBuf::from("/Applications/StackPort/logs/nginx.out.log")
    );
    assert_eq!(
        p.phpmyadmin_config_dir(),
        PathBuf::from("/Applications/StackPort/config/phpmyadmin")
    );
}

#[test]
fn mysql_paths_follow_the_layout() {
    let p = Paths::new("/Applications/StackPort");
    assert_eq!(
        p.mysql_config_dir("8.4"),
        PathBuf::from("/Applications/StackPort/config/mysql/8.4")
    );
    assert_eq!(
        p.mysql_cnf("8.4"),
        PathBuf::from("/Applications/StackPort/config/mysql/8.4/my.cnf")
    );
    assert_eq!(
        p.mysql_bootstrap_sql("8.4"),
        PathBuf::from("/Applications/StackPort/config/mysql/8.4/bootstrap.sql")
    );
    assert_eq!(
        p.mysql_data_dir("8.4"),
        PathBuf::from("/Applications/StackPort/data/mysql/8.4")
    );
    assert_eq!(
        p.mysql_log_dir(),
        PathBuf::from("/Applications/StackPort/logs/mysql")
    );
    assert_eq!(
        p.mysql_error_log(),
        PathBuf::from("/Applications/StackPort/logs/mysql/mysql-error.log")
    );
    assert_eq!(
        p.mysql_sock(),
        PathBuf::from("/Applications/StackPort/run/mysql.sock")
    );
    assert_eq!(
        p.mysql_pid(),
        PathBuf::from("/Applications/StackPort/run/mysql.pid")
    );
    assert_eq!(
        p.mysql_tmp_dir(),
        PathBuf::from("/Applications/StackPort/tmp/mysql")
    );
    assert!(
        p.mysql_sock().as_os_str().len() < 100,
        "unix socket paths are limited to 103 bytes"
    );
}

#[test]
fn ssl_paths_follow_the_spec_layout() {
    let p = Paths::new("/Applications/StackPort");
    assert_eq!(
        p.ssl_ca_cert(),
        PathBuf::from("/Applications/StackPort/ssl/ca/stackport-ca.pem")
    );
    assert_eq!(
        p.ssl_ca_key(),
        PathBuf::from("/Applications/StackPort/ssl/ca/stackport-ca.key")
    );
    assert_eq!(
        p.ssl_site_cert("_default"),
        PathBuf::from("/Applications/StackPort/ssl/sites/_default/cert.pem")
    );
    assert_eq!(
        p.ssl_site_leaf("acmestore.test"),
        PathBuf::from("/Applications/StackPort/ssl/sites/acmestore.test/leaf.pem")
    );
    assert_eq!(
        p.ssl_site_key("acmestore.test"),
        PathBuf::from("/Applications/StackPort/ssl/sites/acmestore.test/key.pem")
    );
    assert_eq!(
        p.ssl_site_meta("acmestore.test"),
        PathBuf::from("/Applications/StackPort/ssl/sites/acmestore.test/issued.json")
    );
    assert_eq!(
        p.privileged_tmp_dir(),
        PathBuf::from("/Applications/StackPort/tmp/privileged")
    );
}

#[test]
fn site_and_composer_paths_follow_the_spec_layout() {
    let p = Paths::new("/Applications/StackPort");
    assert_eq!(
        p.nginx_sites_dir(),
        PathBuf::from("/Applications/StackPort/config/nginx/sites")
    );
    assert_eq!(
        p.nginx_site_conf("acmestore"),
        PathBuf::from("/Applications/StackPort/config/nginx/sites/20-acmestore.conf")
    );
    assert_eq!(
        p.nginx_site_custom_dir("acmestore"),
        PathBuf::from("/Applications/StackPort/config/nginx/sites/acmestore.custom")
    );
    assert_eq!(
        p.site_access_log("acmestore"),
        PathBuf::from("/Applications/StackPort/logs/nginx/sites/acmestore.access.log")
    );
    assert_eq!(
        p.site_error_log("acmestore"),
        PathBuf::from("/Applications/StackPort/logs/nginx/sites/acmestore.error.log")
    );
    assert_eq!(
        p.site_log_dir(),
        PathBuf::from("/Applications/StackPort/logs/nginx/sites")
    );
    assert_eq!(
        p.composer_phar("2.10.3"),
        PathBuf::from("/Applications/StackPort/services/composer/2.10.3/composer.phar")
    );
    assert_eq!(
        p.composer_home_dir(),
        PathBuf::from("/Applications/StackPort/config/composer")
    );
    // a project's .env backups live in StackPort's root, never next to the .env itself: beside
    // the config backups (`backups/config`), not inside them — they are not configuration, and
    // the UI texts and the spec name `backups/env`
    assert_eq!(
        p.backups_root(),
        PathBuf::from("/Applications/StackPort/backups")
    );
    assert_eq!(p.backups(), p.backups_root().join("config"));
    assert_eq!(
        p.env_backups_dir("acmestore"),
        PathBuf::from("/Applications/StackPort/backups/env/acmestore")
    );
}

#[test]
fn shell_backups_and_node_paths_follow_the_layout() {
    let p = Paths::new("/Applications/StackPort");
    // Files StackPort edits outside its own root (`~/.zshrc`) get their own sibling folder, so
    // a shell copy can never rotate a config backup out of its five slots.
    assert_eq!(p.shell_backups(), p.backups_root().join("shell"));
    assert_eq!(
        p.shell_backups(),
        PathBuf::from("/Applications/StackPort/backups/shell")
    );
    assert_ne!(p.shell_backups(), p.backups());
    assert_eq!(p.node_root(), p.service_root("node"));
    assert_eq!(
        p.node_dir("24.21.0"),
        PathBuf::from("/Applications/StackPort/services/node/24.21.0")
    );
}

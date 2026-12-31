use super::*;
use crate::core::config::ConfigStore;
use crate::core::paths::Paths;
use crate::installer::manifest::Manifest;
use crate::installer::steps::InstallCtx;
use std::sync::Arc;

/// A phpMyAdmin install plus an `InstallCtx` whose stored MySQL root password is `password`.
fn fixture(password: &str) -> (tempfile::TempDir, Paths, InstallCtx, InstalledVersion) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let dir = paths.service_dir(PHPMYADMIN_ID, "5.2.3");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("index.php"), "<?php").unwrap();
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    config
        .update(|c| c.mysql.root_password = password.to_string())
        .unwrap();
    let ctx = InstallCtx {
        config,
        manifest: Arc::new(Manifest::bundled().unwrap()),
        http: crate::installer::download::http_client().unwrap(),
        paths: paths.clone(),
    };
    let installed = InstalledVersion {
        id: PHPMYADMIN_ID.into(),
        version: "5.2.3".into(),
        series: None,
        path: dir,
    };
    (tmp, paths, ctx, installed)
}

fn written_config(paths: &Paths) -> String {
    std::fs::read_to_string(paths.phpmyadmin_config_dir().join("config.inc.php")).unwrap()
}

#[test]
fn an_empty_root_password_keeps_the_automatic_login() {
    let (_tmp, paths, ctx, installed) = fixture("");
    write_config(&ctx, &installed).unwrap();
    let php = written_config(&paths);
    assert!(
        php.contains("$cfg['Servers'][$i]['auth_type'] = 'config';"),
        "{php}"
    );
    assert!(
        php.contains("$cfg['Servers'][$i]['user'] = 'root';"),
        "{php}"
    );
    assert!(
        php.contains("$cfg['Servers'][$i]['password'] = '';"),
        "{php}"
    );
    assert!(
        php.contains("$cfg['Servers'][$i]['AllowNoPassword'] = true;"),
        "{php}"
    );
}

/// Plan 03 backlog: between a port change and the MySQL restart, the live `my.cnf` is what
/// mysqld will bind — `config.ports.mysql` is only what it was asked to. phpMyAdmin has to
/// dial the live file's port or it stops connecting in exactly that window.
#[test]
fn the_generated_config_follows_the_live_my_cnf_port() {
    let (_tmp, paths, ctx, installed) = fixture("");
    let mysql = paths.service_dir("mysql", "8.4.11");
    std::fs::create_dir_all(mysql.join("bin")).unwrap();
    std::fs::write(mysql.join("bin/mysqld"), b"").unwrap();
    crate::services::traits::mark_installed(&mysql).unwrap();
    crate::mysql::cnf::ensure_my_cnf(&paths, "8.4", &mysql, 3399).unwrap();
    assert_eq!(ctx.config.get().ports.mysql, 3306, "the two really differ");

    write_config(&ctx, &installed).unwrap();

    let php = written_config(&paths);
    assert!(php.contains("$cfg['Servers'][$i]['port'] = 3399;"), "{php}");
}

/// And with no MySQL installed there is no live file to read: the configured port is the
/// only answer, and this must not fail — `configure_all` calls it on every boot.
#[test]
fn without_mysql_the_configured_port_is_still_rendered() {
    let (_tmp, paths, ctx, installed) = fixture("");

    write_config(&ctx, &installed).unwrap();

    assert!(written_config(&paths).contains("$cfg['Servers'][$i]['port'] = 3306;"));
}

#[test]
fn the_site_url_carries_a_non_default_http_port() {
    assert_eq!(site_url(80), "http://phpmyadmin.localhost");
    assert_eq!(site_url(8080), "http://phpmyadmin.localhost:8080");
}

#[test]
fn a_set_root_password_shows_the_login_form_and_never_reaches_the_file() {
    let (_tmp, paths, ctx, installed) = fixture("s3cr'et\\pw");
    write_config(&ctx, &installed).unwrap();
    let php = written_config(&paths);
    assert!(
        php.contains("$cfg['Servers'][$i]['auth_type'] = 'cookie';"),
        "{php}"
    );
    assert!(
        php.contains("$cfg['Servers'][$i]['AllowNoPassword'] = false;"),
        "{php}"
    );
    assert!(
        !php.contains("['password']") && !php.contains("['user']"),
        "{php}"
    );
    assert!(
        !php.contains("s3cr"),
        "the root password must not be written: {php}"
    );
}

/// Addendum A4: a my.cnf may keep the server's options in the version-suffixed
/// `[mysqld-8.4]` group, which mysqld reads and the plain `read_port` does not. phpMyAdmin
/// dialling 3306 while mysqld listens on 3399 is a connection error with no visible cause.
#[test]
fn the_generated_config_follows_a_version_suffixed_mysqld_group() {
    let (_tmp, paths, ctx, installed) = fixture("");
    let mysql = paths.service_dir("mysql", "8.4.11");
    std::fs::create_dir_all(mysql.join("bin")).unwrap();
    std::fs::write(mysql.join("bin/mysqld"), b"").unwrap();
    crate::services::traits::mark_installed(&mysql).unwrap();
    crate::mysql::cnf::ensure_my_cnf(&paths, "8.4", &mysql, 3306).unwrap();
    // The user moved the port into the group mysqld reads for this series only.
    let cnf = paths.mysql_cnf("8.4");
    let text = std::fs::read_to_string(&cnf).unwrap();
    std::fs::write(&cnf, format!("{text}\n[mysqld-8.4]\nport = 3399\n")).unwrap();

    write_config(&ctx, &installed).unwrap();

    assert!(
        written_config(&paths).contains("$cfg['Servers'][$i]['port'] = 3399;"),
        "{}",
        written_config(&paths)
    );
}

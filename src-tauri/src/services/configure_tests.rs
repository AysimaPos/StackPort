use super::apply_tests::ok_nginx;
use super::*;
use crate::core::config::ConfigStore;
use crate::core::paths::Paths;
use crate::installer::manifest::Manifest;
use crate::services::traits::mark_installed;

pub(super) fn ctx(root: &std::path::Path) -> InstallCtx {
    let paths = Paths::new(root);
    paths.ensure_layout().unwrap();
    InstallCtx {
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
        manifest: Arc::new(Manifest::bundled().unwrap()),
        http: crate::installer::download::http_client().unwrap(),
        paths,
    }
}

pub(super) fn fake_php(paths: &Paths, version: &str) {
    let dir = paths.service_dir("php", version);
    std::fs::create_dir_all(dir.join("sbin")).unwrap();
    std::fs::write(dir.join("sbin/php-fpm"), b"").unwrap();
    mark_installed(&dir).unwrap();
}

pub(super) fn fake_nginx(paths: &Paths) {
    let dir = paths.service_dir("nginx", "1.30.5");
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::create_dir_all(dir.join("conf")).unwrap();
    std::fs::write(dir.join("bin/nginx"), b"").unwrap();
    std::fs::write(dir.join("conf/mime.types"), "types {}\n").unwrap();
    std::fs::write(dir.join("conf/fastcgi_params"), "fastcgi_param X y;\n").unwrap();
    mark_installed(&dir).unwrap();
}

#[test]
fn series_are_unique_and_newest_first() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    fake_php(&c.paths, "8.3.33");
    fake_php(&c.paths, "8.4.24");
    fake_php(&c.paths, "8.4.20");
    assert_eq!(
        installed_php_series(&c.paths),
        vec!["8.4".to_string(), "8.3".to_string()]
    );
}

#[test]
fn configure_all_renders_nginx_for_every_php_series() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    fake_php(&c.paths, "8.4.24");
    fake_php(&c.paths, "8.3.33");
    fake_nginx(&c.paths);
    configure_all(&c).unwrap();
    let conf = c.paths.nginx_config_dir();
    assert!(conf.join("nginx.conf").is_file());
    assert!(conf.join("mime.types").is_file() && conf.join("fastcgi_params").is_file());
    assert!(
        conf.join("snippets/php-8.4.conf").is_file()
            && conf.join("snippets/php-8.3.conf").is_file()
    );
    assert!(!conf.join("sites/10-phpmyadmin.conf").exists());
    // no nginx → nothing rendered, no error
    let tmp2 = tempfile::tempdir().unwrap();
    let c2 = ctx(tmp2.path());
    fake_php(&c2.paths, "8.4.24");
    configure_all(&c2).unwrap();
    assert!(!c2.paths.nginx_config_dir().join("nginx.conf").exists());
}

#[test]
fn configure_all_brings_the_mysql_socket_keys_to_a_php_that_was_installed_earlier() {
    // A PHP installed by an older build has a php.ini without the two socket keys; nothing
    // but a reinstall ran `ensure_php_config` again, so `DB_HOST=localhost` never worked on
    // an existing machine. Every configure pass (boot included) now syncs them.
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    fake_php(&c.paths, "8.4.24");
    let ini = c.paths.php_config_dir("8.4").join("php.ini");
    std::fs::create_dir_all(ini.parent().unwrap()).unwrap();
    std::fs::write(&ini, "memory_limit = 512M\n; kullanıcının notu\n").unwrap();

    configure_all(&c).unwrap();

    let text = std::fs::read_to_string(&ini).unwrap();
    let sock = c.paths.mysql_sock().display().to_string();
    assert!(
        text.starts_with("memory_limit = 512M\n; kullanıcının notu\n"),
        "{text}"
    );
    assert!(
        text.contains(&format!("mysqli.default_socket = {sock}")),
        "{text}"
    );
    assert!(
        text.contains(&format!("pdo_mysql.default_socket = {sock}")),
        "{text}"
    );

    // idempotent: a second pass leaves the file byte-identical
    configure_all(&c).unwrap();
    assert_eq!(std::fs::read_to_string(&ini).unwrap(), text);
}

#[test]
fn phpmyadmin_series_prefers_the_default_php() {
    let mut cfg = crate::core::config::AppConfig::default();
    let series = vec!["8.4".to_string(), "8.3".to_string()];
    assert_eq!(phpmyadmin_series(&cfg, &series).as_deref(), Some("8.4"));
    cfg.default_php = Some("8.3".into());
    assert_eq!(phpmyadmin_series(&cfg, &series).as_deref(), Some("8.3"));
    cfg.default_php = Some("7.4".into());
    assert_eq!(phpmyadmin_series(&cfg, &series).as_deref(), Some("8.4"));
    assert!(phpmyadmin_series(&cfg, &[]).is_none());
}

#[test]
fn configure_all_renders_the_phpmyadmin_site_when_installed() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    fake_php(&c.paths, "8.4.24");
    fake_nginx(&c.paths);
    let pma = c.paths.service_dir("phpmyadmin", "5.2.3");
    std::fs::create_dir_all(&pma).unwrap();
    std::fs::write(pma.join("index.php"), "<?php").unwrap();
    mark_installed(&pma).unwrap();
    c.config
        .update(|cfg| cfg.nginx.php_my_admin_client_max_body_size = "1g".into())
        .unwrap();
    configure_all(&c).unwrap();
    let site = std::fs::read_to_string(c.paths.nginx_config_dir().join("sites/10-phpmyadmin.conf"))
        .unwrap();
    assert!(site.contains(&format!("root {};", pma.display())));
    assert!(site.contains("snippets/php-8.4.conf"));
    assert!(site.contains("client_max_body_size 1g;"), "{site}");
    assert!(c
        .paths
        .phpmyadmin_config_dir()
        .join("config.inc.php")
        .is_file());
}

#[test]
fn a_broken_phpmyadmin_config_does_not_fail_the_rest_of_configure_all() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    fake_php(&c.paths, "8.4.24");
    fake_nginx(&c.paths);
    let pma = c.paths.service_dir("phpmyadmin", "5.2.3");
    std::fs::create_dir_all(&pma).unwrap();
    std::fs::write(pma.join("index.php"), "<?php").unwrap();
    mark_installed(&pma).unwrap();
    // write_config's symlink swap has nowhere to land: config.inc.php is a directory here.
    std::fs::create_dir_all(pma.join("config.inc.php")).unwrap();

    configure_all(&c).unwrap();

    let conf = c.paths.nginx_config_dir();
    assert!(
        conf.join("nginx.conf").is_file(),
        "the rest of configure_all must still run"
    );
    assert!(conf.join("snippets/php-8.4.conf").is_file());
    assert!(
        !conf.join("sites/10-phpmyadmin.conf").exists(),
        "a phpMyAdmin whose config could not be written must not get a site"
    );
}

/// A settings save that persisted and then failed to render is `Ok` — the file on disk really
/// did change, and an `Err` would tell the user the opposite and invite a second save over a
/// good file. The failure travels in `render_error` instead (ruling Q4/A2-1).
#[test]
fn a_save_whose_render_fails_is_reported_through_reload_error_not_through_err() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    fake_php(&c.paths, "8.4.24");
    let bin = ok_nginx(&c.paths);
    // A directory where `render_all` has to write nginx.conf: the rename over it cannot succeed.
    std::fs::create_dir_all(c.paths.nginx_config_dir().join("nginx.conf")).unwrap();
    let settings = crate::core::config::NginxSettings {
        worker_processes: 6,
        ..Default::default()
    };

    let outcome = save_nginx_settings(&c, Some(&bin), &settings).unwrap();

    let error = outcome
        .render_error
        .expect("the render failed, so the save has to say so");
    assert!(!error.message.is_empty());
    assert_eq!(
        c.config.get().nginx.worker_processes,
        6,
        "saved but not applied: the persisted settings really are the new ones"
    );
    assert_eq!(
        crate::core::config::ConfigStore::load_or_default(&c.paths)
            .unwrap()
            .get()
            .nginx
            .worker_processes,
        6,
        "and the file on disk holds them, not just the in-memory copy"
    );
}

/// The happy path, pinned beside it: a render that went through leaves nothing to report.
#[test]
fn a_save_that_rendered_leaves_no_render_error() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    fake_php(&c.paths, "8.4.24");
    let bin = ok_nginx(&c.paths);

    let outcome = save_nginx_settings(&c, Some(&bin), &NginxSettings::default()).unwrap();

    assert!(outcome.render_error.is_none(), "{:?}", outcome.render_error);
    assert!(outcome.output.contains("syntax is ok"));
    assert!(c.paths.nginx_config_dir().join("nginx.conf").is_file());
}

#[test]
fn a_pass_in_another_language_says_everything_in_it() {
    use crate::core::lang::{self, Language};
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx(&tmp.path().join("root"));
    fake_nginx(&ctx.paths);
    let conf = ctx.paths.nginx_config_dir();
    let read = |name: &str| std::fs::read_to_string(conf.join(name)).unwrap();

    lang::with(Language::Tr, || configure_all(&ctx)).unwrap();
    assert!(read("nginx.conf").contains("StackPort tarafından üretildi"));

    lang::with(Language::En, || configure_all(&ctx)).unwrap();
    assert!(read("nginx.conf").starts_with("# Generated by StackPort"));
    assert!(read("html/index.html").contains("StackPort is running"));
    assert!(read("custom/http.conf").starts_with("# StackPort: this file is yours"));
}

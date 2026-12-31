use super::*;
use crate::core::paths::Paths;
use crate::sites::model::{Site, SiteKind};
use std::os::unix::fs::PermissionsExt;

pub(super) fn laravel(root: &std::path::Path) {
    for dir in LARAVEL_CREATE {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::write(root.join("storage/logs/laravel.log"), b"").unwrap();
    std::fs::write(root.join("artisan"), b"x").unwrap();
}

pub(super) fn site(path: &std::path::Path) -> Site {
    Site {
        id: "shop".into(),
        name: "Shop".into(),
        domain: "shop.test".into(),
        aliases: Vec::new(),
        path: path.to_path_buf(),
        public_path: "public".into(),
        kind: SiteKind::Laravel,
        php: Some("8.4".into()),
        ssl: true,
        force_https: true,
        max_body_size: "256m".into(),
        created_at: "2026-09-17T10:00:00+03:00".into(),
    }
}

#[test]
fn a_healthy_tree_reports_nothing_to_do() {
    let tmp = tempfile::tempdir().unwrap();
    laravel(tmp.path());
    let report = writability(tmp.path());
    assert!(report.is_ok(), "{report:?}");
    assert!(report.checked > 0);
}

#[test]
fn a_read_only_directory_and_file_are_found_and_repaired() {
    let tmp = tempfile::tempdir().unwrap();
    laravel(tmp.path());
    let dir = tmp.path().join("storage/framework/views");
    let file = tmp.path().join("storage/logs/laravel.log");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o444)).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();

    let before = writability(tmp.path());
    assert!(!before.is_ok());
    assert!(before.not_writable.contains(&file), "{before:?}");
    assert!(before.not_writable.contains(&dir), "{before:?}");
    assert!(before.foreign.is_empty());

    let after = fix_permissions(tmp.path()).unwrap();
    assert!(after.is_ok(), "{after:?}");
    assert_eq!(
        std::fs::metadata(&file).unwrap().permissions().mode() & 0o600,
        0o600
    );
    assert_eq!(
        std::fs::metadata(&dir).unwrap().permissions().mode() & 0o700,
        0o700
    );
}

#[test]
fn an_executable_file_keeps_its_x_bit_and_a_plain_one_does_not_gain_it() {
    let tmp = tempfile::tempdir().unwrap();
    laravel(tmp.path());
    let script = tmp.path().join("storage/app/run.sh");
    std::fs::write(&script, b"#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o055)).unwrap();
    let plain = tmp.path().join("storage/app/data.txt");
    std::fs::write(&plain, b"x").unwrap();
    std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o044)).unwrap();

    fix_permissions(tmp.path()).unwrap();

    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        mode(&script) & 0o700,
        0o700,
        "u+rwX keeps x on an executable"
    );
    assert_eq!(
        mode(&plain) & 0o700,
        0o600,
        "u+rwX never adds x to a plain file"
    );
}

#[test]
fn missing_standard_directories_are_created_by_the_fix() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("public")).unwrap();
    let before = writability(tmp.path());
    assert!(!before.missing.is_empty());

    fix_permissions(tmp.path()).unwrap();
    for dir in LARAVEL_CREATE {
        assert!(tmp.path().join(dir).is_dir(), "{dir}");
    }
    assert!(writability(tmp.path()).is_ok());
}

#[test]
fn a_symlink_inside_storage_is_never_followed() {
    let tmp = tempfile::tempdir().unwrap();
    laravel(tmp.path());
    let outside = tmp.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let secret = outside.join("secret.txt");
    std::fs::write(&secret, b"x").unwrap();
    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o444)).unwrap();
    std::os::unix::fs::symlink(&outside, tmp.path().join("storage/app/link")).unwrap();

    fix_permissions(tmp.path()).unwrap();

    assert_eq!(
        std::fs::metadata(&secret).unwrap().permissions().mode() & 0o777,
        0o444,
        "nothing outside the project was touched"
    );
}

#[test]
fn the_chown_command_is_text_only_and_quotes_a_path_with_spaces() {
    let cmd = chown_command(std::path::Path::new("/Users/me/My Projects/shop"));
    assert!(cmd.starts_with("sudo chown -R "));
    assert!(cmd.contains("'/Users/me/My Projects/shop'"));
    assert!(cmd.contains(&nix::unistd::geteuid().as_raw().to_string()));
}

#[test]
fn the_command_specs_run_in_the_project_with_a_scrubbed_environment() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("root"));
    let project = tmp.path().join("shop");
    std::fs::create_dir_all(&project).unwrap();
    let s = site(&project);
    let php = paths.service_dir("php", "8.4.24").join("bin/php");

    let artisan = artisan_spec(&paths, &s, &php, "8.4", &["key:generate", "--force"]);
    assert_eq!(artisan.program, php);
    assert_eq!(artisan.args, vec!["artisan", "key:generate", "--force"]);
    assert_eq!(artisan.cwd, project);
    assert!(artisan.clear_env);
    assert!(artisan.env.iter().any(|(k, v)| k == "PHPRC"
        && v == &paths
            .php_config_dir("8.4")
            .join("php.ini")
            .display()
            .to_string()));

    let phar = paths.composer_phar("2.10.3");
    let composer = composer_install_spec(&paths, &s, &php, &phar, "8.4");
    assert_eq!(composer.program, php);
    assert_eq!(
        composer.args,
        vec![
            phar.display().to_string(),
            "install".to_string(),
            "--no-interaction".to_string(),
            "--no-ansi".to_string(),
            "--prefer-dist".to_string(),
        ]
    );
    assert_eq!(composer.cwd, project);
    assert!(composer.env.iter().any(|(k, _)| k == "COMPOSER_HOME"));
}

// ---- Fix round 1 ----

#[test]
fn a_symlinked_storage_root_is_reported_not_skipped() {
    let tmp = tempfile::tempdir().unwrap();
    let site_path = tmp.path().join("site");
    std::fs::create_dir_all(&site_path).unwrap();
    std::fs::create_dir_all(site_path.join("bootstrap/cache")).unwrap();

    let outside = tmp.path().join("shared-storage");
    std::fs::create_dir_all(outside.join("logs")).unwrap();
    let target_file = outside.join("logs/laravel.log");
    std::fs::write(&target_file, b"x").unwrap();
    std::fs::set_permissions(&target_file, std::fs::Permissions::from_mode(0o444)).unwrap();
    std::os::unix::fs::symlink(&outside, site_path.join("storage")).unwrap();

    let report = writability(&site_path);
    assert!(!report.is_ok(), "{report:?}");
    assert!(
        report.symlinked.contains(&site_path.join("storage")),
        "{report:?}"
    );
    assert!(
        report.not_writable.is_empty(),
        "the link target must never be walked: {report:?}"
    );

    fix_permissions(&site_path).unwrap();

    assert_eq!(
        std::fs::metadata(&target_file)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o444,
        "the symlink target keeps its mode — StackPort never wrote through the link"
    );
    assert!(
        !outside.join("app").exists(),
        "no Laravel directory was created inside the link target"
    );
}

#[test]
fn the_fix_never_creates_directories_through_a_symlink() {
    let tmp = tempfile::tempdir().unwrap();
    let site_path = tmp.path().join("site");
    std::fs::create_dir_all(&site_path).unwrap();
    let outside = tmp.path().join("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, site_path.join("storage")).unwrap();
    // bootstrap/cache is left entirely missing so the fix would normally mkdir -p it.

    let report = fix_permissions(&site_path).unwrap();

    assert!(
        report.symlinked.contains(&site_path.join("storage")),
        "{report:?}"
    );
    assert!(
        std::fs::symlink_metadata(site_path.join("storage"))
            .unwrap()
            .file_type()
            .is_symlink(),
        "the symlink itself must survive untouched"
    );
    for dir in [
        "app",
        "framework/cache",
        "framework/sessions",
        "framework/views",
        "logs",
    ] {
        assert!(
            !outside.join(dir).exists(),
            "{dir} must not be created inside the link target"
        );
    }
    // bootstrap/cache is an unrelated tree and must still be created normally.
    assert!(site_path.join("bootstrap/cache").is_dir());
}

#[test]
fn wanted_mode_follows_the_chmod_u_plus_rwx_capital_x_rule() {
    assert_eq!(
        wanted_mode(true, 0o000),
        0o700,
        "a directory always gains x"
    );
    assert_eq!(wanted_mode(true, 0o444), 0o744);
    assert_eq!(
        wanted_mode(false, 0o444),
        0o644,
        "a plain file never gains x"
    );
    assert_eq!(
        wanted_mode(false, 0o555),
        0o755,
        "an already-executable file keeps x"
    );
    assert_eq!(
        wanted_mode(false, 0o600),
        0o600,
        "already correct is a no-op"
    );
    assert_eq!(
        wanted_mode(true, 0o4700),
        0o4700,
        "setuid/sticky bits are preserved"
    );
}

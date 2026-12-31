use super::*;
use crate::core::config::ConfigStore;
use crate::installer::manifest::Manifest;
use crate::services::traits::mark_installed;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

fn ctx(root: &Path) -> InstallCtx {
    let paths = Paths::new(root);
    paths.ensure_layout().unwrap();
    InstallCtx {
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
        manifest: Arc::new(Manifest::bundled().unwrap()),
        http: crate::installer::download::http_client().unwrap(),
        paths,
    }
}

#[test]
fn the_bundled_manifest_pins_the_verified_phar() {
    let manifest = Manifest::bundled().unwrap();
    let version = manifest.default_version(COMPOSER_ID).unwrap();
    assert_eq!(version.version, "2.11.4");
    let phar = version.assets.get("phar").unwrap();
    assert_eq!(
        phar.sha256,
        "564e8ef1c09f08d3e3244b652e61379ee5153a8ea014debce0490ac9f81ec8de"
    );
    assert_eq!(phar.size, Some(3_846_884));
    assert_eq!(
        phar.url,
        "https://getcomposer.org/download/2.11.4/composer.phar"
    );
    assert_eq!(
        phar.kind,
        crate::installer::manifest::ArchiveKind::File,
        "a phar is copied, not extracted"
    );
}

#[test]
fn install_steps_download_to_a_version_named_cache_file_and_copy_the_phar() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    let manifest = Manifest::bundled().unwrap();
    let version = manifest.default_version(COMPOSER_ID).unwrap();
    let steps = ComposerPackage.install_steps(version, &c.paths).unwrap();
    let mut saw_download = false;
    let mut saw_copy = false;
    for step in &steps {
        match step {
            InstallStep::Download { dest, sha256, .. } => {
                saw_download = true;
                assert!(dest.ends_with("composer-2.11.4.phar"), "{dest:?}");
                assert_eq!(sha256.len(), 64);
            }
            InstallStep::CopyFile { dest, mode, .. } => {
                saw_copy = true;
                assert_eq!(*dest, c.paths.composer_phar("2.11.4"));
                assert_eq!(*mode, 0o644);
            }
            _ => {}
        }
    }
    assert!(saw_download && saw_copy);
}

#[test]
fn a_version_counts_as_installed_only_with_both_markers() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    let dir = c.paths.service_dir(COMPOSER_ID, "2.11.4");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(PHAR), b"phar").unwrap();
    assert!(
        installed_composer(&c.paths).is_none(),
        "no completion marker yet"
    );
    mark_installed(&dir).unwrap();
    let found = installed_composer(&c.paths).unwrap();
    assert_eq!(found.version, "2.11.4");
    assert_eq!(found.path, dir);
}

#[test]
fn composer_home_prefers_an_existing_user_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("root"));
    paths.ensure_layout().unwrap();
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();

    assert_eq!(composer_home_in(&home, &paths), paths.composer_home_dir());

    std::fs::create_dir_all(home.join(".config/composer")).unwrap();
    assert_eq!(
        composer_home_in(&home, &paths),
        home.join(".config/composer")
    );

    std::fs::create_dir_all(home.join(".composer")).unwrap();
    assert_eq!(
        composer_home_in(&home, &paths),
        home.join(".composer"),
        "~/.composer wins over ~/.config/composer"
    );
}

#[test]
fn php_env_is_scrubbed_and_points_at_stackports_own_ini() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    let env = php_env(&paths, "8.4");
    let get = |key: &str| {
        env.iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    assert_eq!(get("PATH"), "/usr/bin:/bin:/usr/sbin:/sbin");
    assert_eq!(
        get("PHPRC"),
        paths
            .php_config_dir("8.4")
            .join("php.ini")
            .display()
            .to_string()
    );
    assert_eq!(
        get("PHP_INI_SCAN_DIR"),
        paths
            .php_config_dir("8.4")
            .join("conf.d")
            .display()
            .to_string()
    );
    assert_eq!(get("COMPOSER_NO_INTERACTION"), "1");
    assert!(
        !get("HOME").is_empty(),
        "Composer needs a HOME even with COMPOSER_HOME set"
    );
    assert!(!get("COMPOSER_HOME").is_empty());
    assert!(env
        .iter()
        .all(|(k, _)| k != "PHP_INI_DIR" && !k.starts_with("CARGO_")));
}

#[test]
fn post_install_writes_an_executable_shim_and_uninstall_takes_it_away() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    let dir = c.paths.service_dir(COMPOSER_ID, "2.11.4");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(PHAR), b"phar").unwrap();
    mark_installed(&dir).unwrap();
    let installed = installed_composer(&c.paths).unwrap();

    ComposerPackage.post_install(&installed, &c).unwrap();

    let shim = c.paths.bin().join("composer");
    let body = std::fs::read_to_string(&shim).unwrap();
    assert!(body.starts_with("#!/bin/sh"));
    // M5: the shim quotes paths itself now (shell_quote in shell/shims.rs) — a safe temp path
    // like this one needs no quotes at all, so the rendered line carries none.
    assert!(body.contains(&format!(
        "PHAR={}",
        c.paths.composer_phar("2.11.4").display()
    )));
    assert!(body.contains("$ROOT/bin/php"));
    assert!(body.contains("COMPOSER_HOME="));
    assert!(body.trim_end().ends_with(r#"exec "$PHP" "$PHAR" "$@""#));
    assert_eq!(
        std::fs::metadata(&shim).unwrap().permissions().mode() & 0o777,
        0o755
    );

    ComposerPackage.uninstall(&installed, &c, false).unwrap();
    assert!(!dir.exists());
    assert!(!shim.exists());
}

#[test]
fn the_registry_offers_composer_after_the_web_apps() {
    let ids: Vec<&str> = crate::services::registry::Registry::default_registry()
        .all()
        .iter()
        .map(|p| p.id())
        .collect();
    assert_eq!(ids.first(), Some(&"cacert"));
    // Plan 06 (Task 5) appends Node after Composer, so Composer is no longer the very last
    // entry — it is still installed right after the web apps, one slot before Node.
    assert_eq!(
        ids.get(ids.len() - 2),
        Some(&COMPOSER_ID),
        "composer installs after the web apps, node comes last"
    );
}

/// Review fix round 1, Minor #2: the "another installed version survives, re-point the shim
/// instead of removing it" branch of `uninstall` had no direct test.
#[test]
fn uninstall_repoints_the_shim_at_a_remaining_version() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());

    let older = c.paths.service_dir(COMPOSER_ID, "2.9.0");
    std::fs::create_dir_all(&older).unwrap();
    std::fs::write(older.join(PHAR), b"phar").unwrap();
    mark_installed(&older).unwrap();

    let newer = c.paths.service_dir(COMPOSER_ID, "2.11.4");
    std::fs::create_dir_all(&newer).unwrap();
    std::fs::write(newer.join(PHAR), b"phar").unwrap();
    mark_installed(&newer).unwrap();

    let target = InstalledVersion {
        id: COMPOSER_ID.into(),
        version: "2.10.3".into(),
        series: None,
        path: newer.clone(),
    };

    ComposerPackage.uninstall(&target, &c, false).unwrap();

    let shim = c.paths.bin().join("composer");
    assert!(
        shim.exists(),
        "the shim must survive: another version is still installed"
    );
    let body = std::fs::read_to_string(&shim).unwrap();
    // M5: see the same note above — a safe path renders with no surrounding quotes.
    assert!(body.contains(&format!(
        "PHAR={}",
        c.paths.composer_phar("2.9.0").display()
    )));
    assert!(
        !newer.exists(),
        "the uninstalled version's directory is gone"
    );
    assert!(older.exists(), "the surviving version is untouched");
}

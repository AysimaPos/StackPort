use super::*;
use crate::core::config::ConfigStore;
use crate::core::paths::Paths;
use crate::installer::manifest::Manifest;
use crate::installer::steps::{InstallCtx, InstallStep};
use std::sync::Arc;

#[test]
fn config_inc_renders_the_server_secret_and_escaped_temp_dir_in_both_login_modes() {
    for auto_login in [true, false] {
        let php = render_config_inc(
            &"ab".repeat(32),
            3306,
            auto_login,
            std::path::Path::new("/tmp/it's pma"),
        )
        .unwrap();
        assert!(php.starts_with("<?php"));
        assert!(php.contains("$cfg['Servers'][$i]['host'] = '127.0.0.1';"));
        assert!(php.contains("$cfg['Servers'][$i]['port'] = 3306;"));
        assert!(php.contains(&format!("sodium_hex2bin('{}')", "ab".repeat(32))));
        assert!(
            php.contains("$cfg['TempDir'] = '/tmp/it\\'s pma';"),
            "{php}"
        );
    }
}

#[test]
fn secret_is_64_hex_and_stable() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let a = ensure_secret(&paths).unwrap();
    let b = ensure_secret(&paths).unwrap();
    assert_eq!(a.len(), 64);
    assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(a, b);
}

#[test]
fn install_steps_unzip_with_strip_and_write_config_links_it() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let m = Manifest::bundled().unwrap();
    let v = m.default_version(PHPMYADMIN_ID).unwrap();
    let steps = PhpMyAdminPackage.install_steps(v, &paths).unwrap();
    assert!(steps.iter().any(|s| matches!(
        s,
        InstallStep::ExtractZip {
            strip_components: 1,
            ..
        }
    )));
    let dir = paths.service_dir(PHPMYADMIN_ID, &v.version);
    std::fs::create_dir_all(dir.join("setup")).unwrap();
    std::fs::write(dir.join("index.php"), "<?php").unwrap();
    let ctx = InstallCtx {
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
        manifest: Arc::new(m.clone()),
        http: crate::installer::download::http_client().unwrap(),
        paths: paths.clone(),
    };
    let installed = crate::services::traits::InstalledVersion {
        id: PHPMYADMIN_ID.into(),
        version: v.version.clone(),
        series: None,
        path: dir.clone(),
    };
    write_config(&ctx, &installed).unwrap();
    let link = dir.join("config.inc.php");
    assert!(std::fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        std::fs::read_link(&link).unwrap(),
        paths.phpmyadmin_config_dir().join("config.inc.php")
    );
    assert!(!dir.join("setup").exists());
    assert!(paths.phpmyadmin_tmp_dir().is_dir());
    // a second run replaces the link without error, and leaves no .tmp-* symlink behind
    write_config(&ctx, &installed).unwrap();
    let stray: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
        .collect();
    assert!(stray.is_empty(), "leftover temp symlink(s): {stray:?}");
}

#[test]
fn write_config_leaves_config_and_secret_at_mode_0600() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let dir = paths.service_dir(PHPMYADMIN_ID, "5.2.3");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("index.php"), "<?php").unwrap();
    let ctx = InstallCtx {
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
        manifest: Arc::new(Manifest::bundled().unwrap()),
        http: crate::installer::download::http_client().unwrap(),
        paths: paths.clone(),
    };
    let installed = crate::services::traits::InstalledVersion {
        id: PHPMYADMIN_ID.into(),
        version: "5.2.3".into(),
        series: None,
        path: dir,
    };

    write_config(&ctx, &installed).unwrap();

    let mode_of = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        mode_of(&paths.phpmyadmin_config_dir().join("config.inc.php")),
        0o600
    );
    assert_eq!(
        mode_of(&paths.phpmyadmin_config_dir().join("blowfish.secret")),
        0o600
    );
}

/// The archive really is the only thing between the download and a phpMyAdmin that works: a zip
/// whose layout changed (a second wrapper directory, a renamed entry point) leaves a folder with
/// no `index.php`, and the install has to stop there rather than register a broken package.
#[test]
fn an_archive_without_index_php_fails_the_post_install_with_a_turkish_message() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let dir = paths.service_dir(PHPMYADMIN_ID, "5.2.3");
    std::fs::create_dir_all(dir.join("libraries")).unwrap();
    let ctx = InstallCtx {
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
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

    let err = PhpMyAdminPackage
        .post_install(&installed, &ctx)
        .unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::ExtractFailed);
    assert_eq!(err.message, "phpMyAdmin arşivi beklenen yapıda değil");
    assert!(
        !paths
            .phpmyadmin_config_dir()
            .join("config.inc.php")
            .exists(),
        "nothing is configured for an install that did not produce an application"
    );
}

/// The Gatekeeper strip has to be pointed at the extracted tree itself: a step that named the
/// archive, or the parent, would leave `com.apple.quarantine` on every PHP file phpMyAdmin then
/// tries to include.
#[test]
fn the_quarantine_step_names_the_extracted_directory() {
    let paths = Paths::new("/Applications/StackPort");
    let m = Manifest::bundled().unwrap();
    let v = m.default_version(PHPMYADMIN_ID).unwrap();

    let steps = PhpMyAdminPackage.install_steps(v, &paths).unwrap();

    let dir = paths.service_dir(PHPMYADMIN_ID, &v.version);
    assert!(
        matches!(steps.last(), Some(InstallStep::StripQuarantine { path }) if *path == dir),
        "the quarantine strip must run last, over the extracted directory: {steps:?}"
    );
    assert!(
        steps
            .iter()
            .any(|s| matches!(s, InstallStep::ExtractZip { dest, .. } if *dest == dir)),
        "and over the very directory the zip was extracted into"
    );
}

/// phpMyAdmin ships as `phpMyAdmin-<version>-all-languages/…`, so the manifest asks for one
/// component to be stripped. This runs the real extractor over a synthetic archive of that shape
/// and then the real `post_install`, which is the pair that has to agree: a wrong strip count
/// puts `index.php` one level too deep and the install fails with "beklenen yapıda değil".
#[test]
fn a_zip_with_a_nested_top_level_directory_is_stripped_to_one_component() {
    use std::io::Write;

    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let m = Manifest::bundled().unwrap();
    let v = m.default_version(PHPMYADMIN_ID).unwrap();
    let zip_asset = v.assets.get("zip").unwrap();
    let archive = tmp.path().join("pma.zip");
    {
        let file = std::fs::File::create(&archive).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        let top = format!("phpMyAdmin-{}-all-languages/", v.version);
        zip.add_directory(&top, opts).unwrap();
        zip.start_file(format!("{top}index.php"), opts).unwrap();
        zip.write_all(b"<?php").unwrap();
        zip.start_file(format!("{top}libraries/config.default.php"), opts)
            .unwrap();
        zip.write_all(b"<?php").unwrap();
        zip.finish().unwrap();
    }
    let dir = paths.service_dir(PHPMYADMIN_ID, &v.version);
    std::fs::create_dir_all(&dir).unwrap();

    crate::installer::extract::extract_zip(&archive, &dir, zip_asset.strip_components).unwrap();

    assert!(
        dir.join("index.php").is_file(),
        "the wrapper directory is stripped, not kept"
    );
    assert!(dir.join("libraries/config.default.php").is_file());
    let ctx = InstallCtx {
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
        manifest: Arc::new(m.clone()),
        http: crate::installer::download::http_client().unwrap(),
        paths: paths.clone(),
    };
    let installed = InstalledVersion {
        id: PHPMYADMIN_ID.into(),
        version: v.version.clone(),
        series: None,
        path: dir,
    };
    PhpMyAdminPackage.post_install(&installed, &ctx).unwrap();
    assert!(paths
        .phpmyadmin_config_dir()
        .join("config.inc.php")
        .is_file());
}

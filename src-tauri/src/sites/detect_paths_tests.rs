use super::kind_tests::{config, laravel_tree, paths};
use super::*;
use crate::sites::model::SiteKind;

#[test]
fn the_suggested_domain_avoids_the_names_already_in_use() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("shop");
    laravel_tree(&root);
    let existing = vec![crate::sites::model::Site {
        id: "shop".into(),
        name: "shop".into(),
        domain: "shop.test".into(),
        aliases: Vec::new(),
        path: "/tmp/other".into(),
        public_path: "public".into(),
        kind: SiteKind::Laravel,
        php: Some("8.4".into()),
        ssl: true,
        force_https: true,
        max_body_size: "256m".into(),
        created_at: "2026-09-17T10:00:00+03:00".into(),
    }];
    let d = detect(
        &paths(tmp.path()),
        &root,
        &config(),
        &["8.4".to_string()],
        &existing,
    )
    .unwrap();
    assert_eq!(d.suggested_domain, "shop-2.test");
}

#[test]
fn a_missing_folder_is_an_error() {
    let tmp = tempfile::tempdir().unwrap();
    let err = detect(
        &paths(tmp.path()),
        &tmp.path().join("nope"),
        &config(),
        &[],
        &[],
    )
    .unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::NotFound);
}

#[test]
fn detection_follows_symlinks_the_way_a_deploy_tools_current_release_does() {
    let tmp = tempfile::tempdir().unwrap();
    let shared = tmp.path().join("shared");
    laravel_tree(&shared);
    // An Envoyer/Deployer-style "current" release: the files themselves are symlinks into a
    // shared checkout, not regular files inside the release folder itself.
    let release = tmp.path().join("releases/20260917120000");
    std::fs::create_dir_all(release.join("public")).unwrap();
    std::os::unix::fs::symlink(shared.join("artisan"), release.join("artisan")).unwrap();
    std::os::unix::fs::symlink(
        shared.join("public/index.php"),
        release.join("public/index.php"),
    )
    .unwrap();
    std::os::unix::fs::symlink(shared.join("composer.json"), release.join("composer.json"))
        .unwrap();

    let d = detect(
        &paths(tmp.path()),
        &release,
        &config(),
        &["8.4".to_string()],
        &[],
    )
    .unwrap();
    assert_eq!(d.kind, SiteKind::Laravel);
    assert_eq!(d.php_constraint.as_deref(), Some("^8.2"));
}

// ---- final fix wave, M11: the folder rules apply at detection, not only on Save ----

#[test]
fn the_www_folder_itself_is_refused_at_detection_time() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = paths(tmp.path());

    let err = detect(&paths, &paths.www(), &config(), &["8.4".to_string()], &[]).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
    assert!(
        err.message.contains("www klasörünün kendisi"),
        "the form's own wording, not a second one: {}",
        err.message
    );
}

#[test]
fn a_folder_inside_the_stackport_root_is_refused_at_detection_time() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = paths(tmp.path());
    let inside = paths.config();

    let err = detect(&paths, &inside, &config(), &["8.4".to_string()], &[]).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
    assert!(
        err.message.contains("StackPort klasörünün içindeki"),
        "{}",
        err.message
    );
}

#[test]
fn a_folder_nginx_could_not_name_is_refused_at_detection_time() {
    let tmp = tempfile::tempdir().unwrap();
    let hostile = tmp.path().join("pro$ject");
    std::fs::create_dir_all(hostile.join("public")).unwrap();
    std::fs::write(hostile.join("public/index.php"), b"<?php").unwrap();

    let err = detect(
        &paths(tmp.path()),
        &hostile,
        &config(),
        &["8.4".to_string()],
        &[],
    )
    .unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
    assert_eq!(err.message, crate::sites::pathrules::NGINX_UNSAFE_MESSAGE);
}

#[test]
fn a_www_subfolder_is_still_a_perfectly_good_site() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = paths(tmp.path());
    let root = paths.www().join("shop");
    laravel_tree(&root);

    let d = detect(&paths, &root, &config(), &["8.4".to_string()], &[]).unwrap();

    assert_eq!(d.kind, SiteKind::Laravel);
    assert_eq!(d.suggested_domain, "shop.test");
}

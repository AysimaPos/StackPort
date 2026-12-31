use super::*;
use crate::core::config::AppConfig;
use crate::core::paths::Paths;
use crate::sites::model::SiteKind;

/// A real StackPort root, so the folder rules `detect` now pre-applies have something to
/// compare against. Every project fixture lives outside it.
pub(super) fn paths(tmp: &std::path::Path) -> Paths {
    let paths = Paths::new(tmp.join("root"));
    paths.ensure_layout().unwrap();
    paths
}

pub(super) fn config() -> AppConfig {
    AppConfig {
        tlds: vec!["test".into()],
        default_php: Some("8.4".into()),
        ..AppConfig::default()
    }
}

pub(super) fn laravel_tree(root: &std::path::Path) {
    std::fs::create_dir_all(root.join("public")).unwrap();
    std::fs::write(root.join("artisan"), b"#!/usr/bin/env php\n").unwrap();
    std::fs::write(root.join("public/index.php"), b"<?php").unwrap();
    std::fs::write(
        root.join("composer.json"),
        br#"{"require":{"php":"^8.2","laravel/framework":"^12.0"}}"#,
    )
    .unwrap();
}

#[test]
fn a_laravel_checkout_is_recognised_with_its_public_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("AcmeStore");
    laravel_tree(&root);
    std::fs::write(root.join(".env.example"), b"APP_NAME=Laravel\n").unwrap();

    let d = detect(
        &paths(tmp.path()),
        &root,
        &config(),
        &["8.4".to_string()],
        &[],
    )
    .unwrap();
    assert_eq!(d.kind, SiteKind::Laravel);
    assert_eq!(d.public_path, "public");
    assert_eq!(d.suggested_name, "AcmeStore");
    assert_eq!(d.suggested_domain, "acmestore.test");
    assert_eq!(d.php_constraint.as_deref(), Some("^8.2"));
    assert_eq!(d.suggested_php.as_deref(), Some("8.4"));
    assert!(!d.has_env && d.has_env_example && !d.has_vendor);
}

#[test]
fn a_plain_php_folder_is_php_and_a_folder_of_html_is_static() {
    let tmp = tempfile::tempdir().unwrap();
    let with_public = tmp.path().join("legacy");
    std::fs::create_dir_all(with_public.join("public")).unwrap();
    std::fs::write(with_public.join("public/index.php"), b"<?php").unwrap();
    let d = detect(
        &paths(tmp.path()),
        &with_public,
        &config(),
        &["8.4".to_string()],
        &[],
    )
    .unwrap();
    assert_eq!((d.kind, d.public_path.as_str()), (SiteKind::Php, "public"));

    let flat = tmp.path().join("flat");
    std::fs::create_dir_all(&flat).unwrap();
    std::fs::write(flat.join("index.php"), b"<?php").unwrap();
    let d = detect(
        &paths(tmp.path()),
        &flat,
        &config(),
        &["8.4".to_string()],
        &[],
    )
    .unwrap();
    assert_eq!((d.kind, d.public_path.as_str()), (SiteKind::Php, ""));

    let statik = tmp.path().join("brochure");
    std::fs::create_dir_all(&statik).unwrap();
    std::fs::write(statik.join("index.html"), b"<h1>hi</h1>").unwrap();
    let d = detect(
        &paths(tmp.path()),
        &statik,
        &config(),
        &["8.4".to_string()],
        &[],
    )
    .unwrap();
    assert_eq!(d.kind, SiteKind::Static);
    assert_eq!(d.suggested_php, None);
}

#[test]
fn the_php_constraint_is_read_as_a_lower_bound_only() {
    assert_eq!(
        composer_php_constraint(r#"{"require":{"php":"^8.2"}}"#).as_deref(),
        Some("^8.2")
    );
    assert_eq!(composer_php_constraint(r#"{"require":{}}"#), None);
    assert_eq!(composer_php_constraint("not json"), None);

    assert_eq!(constraint_min_series("^8.2").as_deref(), Some("8.2"));
    assert_eq!(constraint_min_series(">=8.1 <8.4").as_deref(), Some("8.1"));
    assert_eq!(constraint_min_series("8.3.*").as_deref(), Some("8.3"));
    assert_eq!(constraint_min_series("~8.2.0").as_deref(), Some("8.2"));
    assert_eq!(constraint_min_series("8.2|8.4").as_deref(), Some("8.2"));
    assert_eq!(constraint_min_series("^8").as_deref(), Some("8.0"));
    assert_eq!(constraint_min_series("*"), None);
    assert_eq!(
        constraint_min_series("<8.3"),
        None,
        "an upper bound alone states no minimum"
    );
    assert_eq!(constraint_min_series("<=8.2"), None);
    // Composer accepts whitespace between an operator and its version, so the ceiling has to be
    // recognised there too — otherwise `< 8.3` would be read as "at least 8.3".
    assert_eq!(
        constraint_min_series("< 8.3"),
        None,
        "a spaced upper bound is still an upper bound"
    );
    assert_eq!(constraint_min_series("<=  8.2"), None);
    assert_eq!(
        constraint_min_series(">= 8.1 <  8.4").as_deref(),
        Some("8.1"),
        "only the spaced ceiling is skipped, the spaced floor still counts"
    );

    assert!(series_at_least("8.4", "8.2"));
    assert!(series_at_least("8.2", "8.2"));
    assert!(!series_at_least("8.1", "8.2"));
    assert!(series_at_least("9.0", "8.9"));
}

#[test]
fn the_suggested_series_respects_the_constraint_and_falls_back_to_the_default() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("modern");
    std::fs::create_dir_all(root.join("public")).unwrap();
    std::fs::write(root.join("artisan"), b"x").unwrap();
    std::fs::write(root.join("public/index.php"), b"<?php").unwrap();
    std::fs::write(root.join("composer.json"), br#"{"require":{"php":"^8.5"}}"#).unwrap();

    // the default (8.4) is too old for ^8.5, so the newest series that satisfies it wins
    let d = detect(
        &paths(tmp.path()),
        &root,
        &config(),
        &["8.5".to_string(), "8.4".to_string()],
        &[],
    )
    .unwrap();
    assert_eq!(d.suggested_php.as_deref(), Some("8.5"));

    // nothing satisfies it: fall back to the default rather than refusing to suggest
    let d = detect(
        &paths(tmp.path()),
        &root,
        &config(),
        &["8.4".to_string()],
        &[],
    )
    .unwrap();
    assert_eq!(d.suggested_php.as_deref(), Some("8.4"));
}

#[test]
fn a_composer_json_larger_than_1_mib_is_treated_as_no_php_constraint_information() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("huge");
    std::fs::create_dir_all(root.join("public")).unwrap();
    std::fs::write(root.join("artisan"), b"x").unwrap();
    std::fs::write(root.join("public/index.php"), b"<?php").unwrap();
    let mut huge = String::from(r#"{"require":{"php":"^8.2","pad":""#);
    huge.push_str(&"a".repeat(1_100_000));
    huge.push_str(r#""}}"#);
    std::fs::write(root.join("composer.json"), huge.as_bytes()).unwrap();

    let d = detect(
        &paths(tmp.path()),
        &root,
        &config(),
        &["8.4".to_string()],
        &[],
    )
    .unwrap();
    assert_eq!(
        d.php_constraint, None,
        "a composer.json over the 1 MiB bound is skipped, not parsed"
    );
}

#[test]
fn a_composer_json_that_is_actually_a_symlink_to_a_directory_is_skipped_not_opened() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("weird");
    std::fs::create_dir_all(root.join("public")).unwrap();
    std::fs::write(root.join("artisan"), b"x").unwrap();
    std::fs::write(root.join("public/index.php"), b"<?php").unwrap();
    let decoy_dir = tmp.path().join("not-a-file");
    std::fs::create_dir_all(&decoy_dir).unwrap();
    std::os::unix::fs::symlink(&decoy_dir, root.join("composer.json")).unwrap();

    let d = detect(
        &paths(tmp.path()),
        &root,
        &config(),
        &["8.4".to_string()],
        &[],
    )
    .unwrap();
    assert_eq!(d.kind, SiteKind::Laravel);
    assert_eq!(d.php_constraint, None);
}

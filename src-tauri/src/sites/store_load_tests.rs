use super::*;
use crate::core::paths::Paths;
use crate::sites::model::{Site, SiteKind};

pub(super) fn site(id: &str, domain: &str) -> Site {
    Site {
        id: id.into(),
        name: domain.into(),
        domain: domain.into(),
        aliases: Vec::new(),
        path: format!("/Applications/StackPort/www/{id}").into(),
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
fn an_empty_root_has_no_sites() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    assert!(load(&paths).unwrap().is_empty());
}

#[test]
fn save_writes_the_spec_shape_and_load_round_trips() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    save(&paths, &[site("acmestore", "acmestore.test")]).unwrap();

    let raw = std::fs::read_to_string(paths.sites_file()).unwrap();
    let json: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(json["version"], 1);
    assert_eq!(json["sites"][0]["id"], "acmestore");
    assert_eq!(json["sites"][0]["publicPath"], "public");
    assert_eq!(json["sites"][0]["forceHttps"], true);
    assert_eq!(json["sites"][0]["maxBodySize"], "256m");
    assert_eq!(json["sites"][0]["kind"], "laravel");
    assert!(json["sites"][0]["aliases"].is_array());

    let back = load(&paths).unwrap();
    assert_eq!(back, vec![site("acmestore", "acmestore.test")]);
}

#[test]
fn every_save_rotates_a_backup() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    for i in 0..8 {
        save(&paths, &[site(&format!("s{i}"), &format!("s{i}.test"))]).unwrap();
    }
    // first save had no previous file to back up, so 7 backups were taken, 5 kept
    let backups = std::fs::read_dir(paths.backups().join("sites"))
        .unwrap()
        .count();
    assert_eq!(backups, 5);
}

#[test]
fn an_unreadable_file_is_refused_and_left_untouched() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::write(paths.sites_file(), "{ not json").unwrap();

    let err = load(&paths).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert!(err.message.contains("sites.json"), "{}", err.message);
    assert!(err.hint.unwrap().contains("config/sites.json"));
    assert!(
        err.details.is_some(),
        "the serde error is carried as details"
    );

    // Never touched: not rewritten, not emptied, not even copied away.
    assert_eq!(
        std::fs::read_to_string(paths.sites_file()).unwrap(),
        "{ not json"
    );
    assert!(
        !paths.backups().join("sites").exists(),
        "a file we could not parse is not backed up either — we do not act on it at all"
    );
}

#[test]
fn a_file_from_a_future_version_is_refused_rather_than_silently_emptied() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::write(paths.sites_file(), r#"{"version":2,"sites":[]}"#).unwrap();
    let err = load(&paths).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert!(err.message.contains("sites.json"), "{}", err.message);
    // Refused means untouched: the newer file stays byte for byte and no backup appears.
    assert_eq!(
        std::fs::read_to_string(paths.sites_file()).unwrap(),
        r#"{"version":2,"sites":[]}"#
    );
    assert!(!paths.backups().join("sites").exists());
}

#[test]
fn missing_optional_fields_fall_back_to_defaults() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::write(
        paths.sites_file(),
        r#"{"version":1,"sites":[{"id":"x","name":"X","domain":"x.test",
             "path":"/tmp/x","kind":"static","createdAt":"2026-09-17T10:00:00+03:00"}]}"#,
    )
    .unwrap();
    let sites = load(&paths).unwrap();
    assert_eq!(sites[0].aliases, Vec::<String>::new());
    assert_eq!(sites[0].public_path, "");
    assert_eq!(sites[0].php, None);
    assert!(sites[0].ssl && sites[0].force_https);
    assert_eq!(sites[0].max_body_size, "256m");
}

#[test]
fn find_matches_by_id_only() {
    let sites = vec![site("a", "a.test"), site("b", "b.test")];
    assert_eq!(find(&sites, "b").map(|s| s.domain.as_str()), Some("b.test"));
    assert!(find(&sites, "b.test").is_none());
}

/// A hand-written `sites.json` with one row, so a single field can be made hostile.
pub(super) fn write_one(paths: &Paths, row: &str) {
    std::fs::write(
        paths.sites_file(),
        format!(r#"{{"version":1,"sites":[{row}]}}"#),
    )
    .unwrap();
}

pub(super) fn row(id: &str, domain: &str, max_body_size: &str) -> String {
    format!(
        r#"{{"id":"{id}","name":"X","domain":"{domain}","aliases":[],"path":"/tmp/x",
           "publicPath":"public","kind":"laravel","php":"8.4","ssl":true,"forceHttps":true,
           "maxBodySize":"{max_body_size}","createdAt":"2026-09-17T10:00:00+03:00"}}"#
    )
}

/// A root the tests own, with `www/` and `config/` in place, plus the two folders a legitimate
/// site may live in.
pub(super) fn root_with_www() -> (tempfile::TempDir, Paths) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("root"));
    paths.ensure_layout().unwrap();
    (tmp, paths)
}

/// The tolerant read the display-only surfaces share (the Logs page's sources, the SSL page's
/// certificate list): never an error, and never a write either.
#[test]
fn load_or_log_answers_an_empty_list_where_load_answers_an_error() {
    let (_tmp, paths) = root_with_www();
    assert!(
        load_or_log(&paths).is_empty(),
        "a missing file is simply no sites"
    );

    write_one(&paths, &row("shop", "shop.test", "256m"));
    assert_eq!(load_or_log(&paths).len(), 1);

    std::fs::write(paths.sites_file(), "{ not json").unwrap();
    assert!(load(&paths).is_err(), "a mutation still refuses this file");
    assert!(load_or_log(&paths).is_empty());
    assert_eq!(
        std::fs::read_to_string(paths.sites_file()).unwrap(),
        "{ not json",
        "the tolerant read is still only a read"
    );
}

use super::*;
use crate::sites::model::{Site, SiteKind};

pub(super) fn site(path: &std::path::Path, kind: SiteKind) -> Site {
    Site {
        id: "shop".into(),
        name: "Shop".into(),
        domain: "shop.test".into(),
        aliases: Vec::new(),
        path: path.to_path_buf(),
        public_path: "public".into(),
        kind,
        php: (kind != SiteKind::Static).then(|| "8.4".to_string()),
        ssl: true,
        force_https: true,
        max_body_size: "256m".into(),
        created_at: "2026-09-17T10:00:00+03:00".into(),
    }
}

pub(super) fn ctx() -> DoctorCtx {
    DoctorCtx {
        site_url: "https://shop.test".into(),
        mysql: Some(MysqlFacts {
            port: 3306,
            password: String::new(),
            running: true,
            databases: Some(vec!["shop".into(), "mysql".into()]),
        }),
        php_installed: vec!["8.4".into()],
        fallback_php: Some("8.4".into()),
        composer_installed: true,
        cert_days_left: Some(390),
    }
}

/// A checkout that passes every check.
pub(super) fn healthy(root: &std::path::Path) {
    std::fs::create_dir_all(root.join("public")).unwrap();
    std::fs::write(root.join("public/index.php"), b"<?php").unwrap();
    std::fs::write(root.join("artisan"), b"x").unwrap();
    std::fs::create_dir_all(root.join("vendor")).unwrap();
    std::fs::write(root.join("vendor/autoload.php"), b"<?php").unwrap();
    std::fs::write(root.join("composer.json"), br#"{"require":{"php":"^8.2"}}"#).unwrap();
    for dir in crate::sites::fixes::LARAVEL_CREATE {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::write(
        root.join(".env"),
        "APP_KEY=base64:abc\nAPP_URL=https://shop.test\nDB_CONNECTION=mysql\nDB_HOST=127.0.0.1\n\
         DB_PORT=3306\nDB_DATABASE=shop\nDB_USERNAME=root\nDB_PASSWORD=\n",
    )
    .unwrap();
}

pub(super) fn checks(findings: &[Finding]) -> Vec<Check> {
    findings.iter().map(|f| f.check).collect()
}

#[test]
fn a_healthy_site_reports_one_ok_finding() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    let findings = run(&site(tmp.path(), SiteKind::Laravel), &ctx());
    assert_eq!(checks(&findings), vec![Check::Overall]);
    assert_eq!(findings[0].severity, Severity::Ok);
    assert!(!findings[0].fixable);
}

#[test]
fn a_missing_folder_stops_everything_else() {
    let tmp = tempfile::tempdir().unwrap();
    let findings = run(&site(&tmp.path().join("gone"), SiteKind::Laravel), &ctx());
    assert_eq!(checks(&findings), vec![Check::Folder]);
    assert_eq!(findings[0].severity, Severity::Error);
    assert!(!findings[0].fixable);
}

#[test]
fn a_missing_public_folder_is_reported_on_its_own() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    std::fs::remove_dir_all(tmp.path().join("public")).unwrap();
    let findings = run(&site(tmp.path(), SiteKind::Laravel), &ctx());
    assert!(checks(&findings).contains(&Check::DocumentRoot));
}

#[test]
fn an_old_php_for_the_projects_constraint_and_a_fallback_series_both_warn() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    std::fs::write(
        tmp.path().join("composer.json"),
        br#"{"require":{"php":"^8.5"}}"#,
    )
    .unwrap();
    let finding = run(&site(tmp.path(), SiteKind::Laravel), &ctx())
        .into_iter()
        .find(|f| f.check == Check::PhpVersion)
        .unwrap();
    assert_eq!(finding.severity, Severity::Warn);
    assert!(finding.detail.contains("8.5"));

    // the site's own series was uninstalled and it now runs on another one
    std::fs::write(
        tmp.path().join("composer.json"),
        br#"{"require":{"php":"^8.2"}}"#,
    )
    .unwrap();
    let mut moved = site(tmp.path(), SiteKind::Laravel);
    moved.php = Some("8.2".into());
    let finding = run(&moved, &ctx())
        .into_iter()
        .find(|f| f.check == Check::PhpVersion)
        .unwrap();
    assert!(finding.detail.contains("8.2") && finding.detail.contains("8.4"));
}

#[test]
fn certificate_findings_follow_the_days_left() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    let s = site(tmp.path(), SiteKind::Laravel);

    let mut missing = ctx();
    missing.cert_days_left = None;
    let f = run(&s, &missing)
        .into_iter()
        .find(|f| f.check == Check::Certificate)
        .unwrap();
    assert_eq!(f.severity, Severity::Warn);

    let mut soon = ctx();
    soon.cert_days_left = Some(12);
    let f = run(&s, &soon)
        .into_iter()
        .find(|f| f.check == Check::Certificate)
        .unwrap();
    assert_eq!(f.severity, Severity::Info);
    assert!(f.detail.contains("12"));

    // a site without SSL is never asked about certificates
    let mut plain = s.clone();
    plain.ssl = false;
    assert!(run(&plain, &missing)
        .iter()
        .all(|f| f.check != Check::Certificate));
}

#[test]
fn an_expired_certificate_is_an_error_not_an_informational_countdown() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    let mut expired = ctx();
    expired.cert_days_left = Some(-5);
    let f = run(&site(tmp.path(), SiteKind::Laravel), &expired)
        .into_iter()
        .find(|f| f.check == Check::Certificate)
        .unwrap();
    assert_eq!(f.severity, Severity::Error);
    assert!(f.title.contains("dolmuş"), "{}", f.title);
}

#[test]
fn recent_laravel_errors_are_reported_as_information() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    std::fs::write(
        tmp.path().join("storage/logs/laravel.log"),
        "[2026-09-17 09:00:00] local.INFO: fine\n[2026-09-17 09:01:00] local.ERROR: boom\n",
    )
    .unwrap();
    let f = run(&site(tmp.path(), SiteKind::Laravel), &ctx())
        .into_iter()
        .find(|f| f.check == Check::LaravelLog)
        .unwrap();
    assert_eq!(f.severity, Severity::Info);
    assert!(f.detail.contains("boom"));
}

#[test]
fn a_laravel_log_that_is_not_a_regular_file_is_reported_but_never_opened() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    // `healthy()` never writes the log file itself, only the `storage/logs` directory — put a
    // directory at the log's own path instead.
    std::fs::create_dir_all(tmp.path().join("storage/logs/laravel.log")).unwrap();
    let f = run(&site(tmp.path(), SiteKind::Laravel), &ctx())
        .into_iter()
        .find(|f| f.check == Check::LaravelLog)
        .expect("a directory there is still reported");
    assert_eq!(f.severity, Severity::Info);
    assert!(f.title.contains("laravel.log"), "{}", f.title);
}

#[test]
fn a_static_site_is_only_asked_about_its_folders_and_certificate() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("public")).unwrap();
    let findings = run(&site(tmp.path(), SiteKind::Static), &ctx());
    assert_eq!(checks(&findings), vec![Check::Overall]);
}

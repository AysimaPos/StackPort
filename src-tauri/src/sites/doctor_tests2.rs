//! Fix round 2 additions, split from `doctor_tests.rs` to keep that file under ~650 lines (per
//! the fix round 2 instructions). A sibling test module of `doctor::tests`, not a descendant of
//! it, so its own small fixtures are duplicated here rather than shared.
use super::*;
use crate::sites::model::{Site, SiteKind};

fn site(path: &std::path::Path, kind: SiteKind) -> Site {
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

fn ctx() -> DoctorCtx {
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
fn healthy(root: &std::path::Path) {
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

fn checks(findings: &[Finding]) -> Vec<Check> {
    findings.iter().map(|f| f.check).collect()
}

// ---- Fix round 2, item 1: truncation must not render as a permanently-fixable Error ----

#[test]
fn a_truncated_walk_alongside_a_real_problem_stays_a_fixable_error() {
    let report = crate::sites::fixes::PermissionReport {
        checked: 2505,
        truncated: true,
        not_writable_total: 3,
        not_writable: vec![std::path::PathBuf::from("/tmp/a")],
        ..Default::default()
    };
    let finding = permission_finding(
        &site(std::path::Path::new("/tmp"), SiteKind::Laravel),
        &report,
    )
    .expect("a non-ok report always produces a finding");
    assert_eq!(finding.severity, Severity::Error);
    assert!(finding.fixable);
    assert!(finding.detail.contains('3'), "{}", finding.detail);
    assert!(
        finding.detail.contains("2505"),
        "the truncation note stays even when a real problem was also found: {}",
        finding.detail
    );
}

// ---- Fix round 2, item 6: an .env Laravel itself would refuse to load ----

#[test]
fn an_unterminated_quote_is_reported_as_env_invalid_with_its_line_number() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    std::fs::write(tmp.path().join(".env"), "APP_KEY=\"unterminated\n").unwrap();
    let findings = run(&site(tmp.path(), SiteKind::Laravel), &ctx());
    let f = findings
        .iter()
        .find(|f| f.check == Check::EnvInvalid)
        .expect("an unterminated quote makes the file unloadable");
    assert_eq!(f.severity, Severity::Error);
    assert!(!f.fixable);
    assert_eq!(
        f.title, ".env Laravel tarafından doğru okunamıyor",
        "a quote left open at EOF does not stop Laravel booting — it drops the keys after it, \
         so the wording must not claim the file cannot be read at all"
    );
    assert!(f.detail.contains('1'), "{}", f.detail);
    assert!(
        !f.detail.to_lowercase().contains("unterminated"),
        "no file content leaks into the finding: {}",
        f.detail
    );
}

#[test]
fn a_bare_unquoted_value_with_a_space_is_reported_as_env_invalid() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    std::fs::write(
        tmp.path().join(".env"),
        "APP_KEY=base64:abc\nFOO=hello world\n",
    )
    .unwrap();
    let f = run(&site(tmp.path(), SiteKind::Laravel), &ctx())
        .into_iter()
        .find(|f| f.check == Check::EnvInvalid)
        .expect("a bare unquoted space makes the file unloadable");
    assert!(f.detail.contains('2'), "{}", f.detail);
}

#[test]
fn env_invalid_sits_right_after_env_and_skips_every_content_dependent_check() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    // Overwrites the otherwise-clean `.env` `healthy()` wrote: this is the *only* problem in
    // the whole fixture, so its position in the emitted order is unambiguous.
    std::fs::write(tmp.path().join(".env"), "APP_KEY=\"unterminated\n").unwrap();
    let findings = run(&site(tmp.path(), SiteKind::Laravel), &ctx());
    assert_eq!(checks(&findings), vec![Check::EnvInvalid], "{findings:?}");
    assert!(checks(&findings).iter().all(|c| {
        !matches!(
            c,
            Check::AppKey | Check::AppUrl | Check::Database | Check::DatabaseMissing
        )
    }));
}

#[test]
fn a_syntactically_clean_env_never_reports_env_invalid() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    let findings = run(&site(tmp.path(), SiteKind::Laravel), &ctx());
    assert!(checks(&findings).iter().all(|c| *c != Check::EnvInvalid));
}

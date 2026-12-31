use super::checks_tests::{checks, ctx, healthy, site};
use super::*;
use crate::sites::model::SiteKind;
use std::os::unix::fs::PermissionsExt;

#[test]
fn a_foreign_owner_is_a_warning_that_shows_the_command_and_offers_no_fix() {
    // Simulated rather than actually chowning (that would need root): a report with a foreign
    // entry must render as a warning carrying `command`, never as a fixable error.
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    let report = crate::sites::fixes::PermissionReport {
        checked: 3,
        foreign: vec![tmp.path().join("storage/logs")],
        foreign_total: 1,
        ..Default::default()
    };
    let finding = permission_finding(&site(tmp.path(), SiteKind::Laravel), &report)
        .expect("a non-ok report always produces a finding");
    assert_eq!(finding.severity, Severity::Warn);
    assert!(!finding.fixable);
    let command = finding
        .command
        .expect("the chown command is shown, never run");
    assert!(command.starts_with("sudo chown -R "));
}

#[test]
fn only_the_listed_checks_advertise_a_fix() {
    for check in [
        Check::Env,
        Check::AppKey,
        Check::Vendor,
        Check::Permissions,
        Check::AppUrl,
        Check::Database,
        Check::DatabaseMissing,
    ] {
        assert!(check.is_fixable(), "{check:?}");
    }
    for check in [
        Check::Overall,
        Check::Folder,
        Check::DocumentRoot,
        Check::EnvUnreadable,
        Check::EnvInvalid,
        Check::PhpVersion,
        Check::Certificate,
        Check::LaravelLog,
    ] {
        assert!(!check.is_fixable(), "{check:?}");
    }
}

#[test]
fn permission_finding_reports_the_true_total_not_the_capped_list_length() {
    let report = crate::sites::fixes::PermissionReport {
        checked: 3400,
        not_writable_total: 3400,
        not_writable: vec![std::path::PathBuf::from("/tmp/a")],
        ..Default::default()
    };
    let finding = permission_finding(
        &site(std::path::Path::new("/tmp"), SiteKind::Laravel),
        &report,
    )
    .expect("a non-ok report always produces a finding");
    assert!(finding.detail.contains("3400"), "{}", finding.detail);
}

#[test]
fn a_truncated_walk_is_never_ok_but_alone_it_is_a_non_fixable_warning() {
    // Fix round 2: a merely-large, otherwise-healthy `storage/` must not render as a red,
    // permanently-fixable "yazılamıyor" error the fix can never clear — that was the round 1
    // regression. Truncation alone is a Warn suggesting `php artisan cache:clear`, not a
    // promise `fix_permissions` can keep.
    let report = crate::sites::fixes::PermissionReport {
        checked: 2500,
        truncated: true,
        ..Default::default()
    };
    assert!(!report.is_ok());
    let finding = permission_finding(
        &site(std::path::Path::new("/tmp"), SiteKind::Laravel),
        &report,
    )
    .expect("a truncated walk always produces a finding");
    assert!(finding.detail.contains("2500"), "{}", finding.detail);
    assert!(finding.detail.contains("cache:clear"), "{}", finding.detail);
    assert_eq!(finding.severity, Severity::Warn);
    assert!(
        !finding.fixable,
        "the fix cannot make a big-but-healthy storage/ smaller"
    );
    assert!(finding.command.is_none(), "not a foreign-owner scenario");
}

#[test]
fn a_symlinked_storage_root_is_a_non_fixable_warning() {
    let report = crate::sites::fixes::PermissionReport {
        symlinked: vec![std::path::PathBuf::from("/tmp/shop/storage")],
        ..Default::default()
    };
    let finding = permission_finding(
        &site(std::path::Path::new("/tmp/shop"), SiteKind::Laravel),
        &report,
    )
    .expect("a symlinked root always produces a finding");
    assert_eq!(finding.severity, Severity::Warn);
    assert!(!finding.fixable);
    assert!(finding.detail.contains("storage"), "{}", finding.detail);
}

#[test]
fn an_ok_report_produces_no_finding_at_all() {
    let report = crate::sites::fixes::PermissionReport {
        checked: 12,
        ..Default::default()
    };
    assert!(report.is_ok());
    assert!(permission_finding(
        &site(std::path::Path::new("/tmp"), SiteKind::Laravel),
        &report
    )
    .is_none());
}

#[test]
fn debug_output_never_contains_the_mysql_password() {
    let mut c = ctx();
    if let Some(m) = c.mysql.as_mut() {
        m.password = "super-secret-password".to_string();
    }
    let text = format!("{c:?}");
    assert!(!text.contains("super-secret-password"), "{text}");
    assert!(text.contains("redacted"), "{text}");
}

#[test]
fn findings_are_emitted_in_the_tables_binding_order() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    std::fs::remove_dir_all(tmp.path().join("public")).unwrap();
    std::fs::remove_dir_all(tmp.path().join("vendor")).unwrap();
    std::fs::write(
        tmp.path().join(".env"),
        "APP_KEY=\nAPP_URL=http://localhost\nDB_CONNECTION=sqlite\nDB_DATABASE=missing_db\n",
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("composer.json"),
        br#"{"require":{"php":"^8.5"}}"#,
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("storage/logs/laravel.log"),
        "[2026-09-17 09:00:00] local.ERROR: boom\n",
    )
    .unwrap();
    // Written before the chmod below: creating a file needs write access to its directory.
    std::fs::set_permissions(
        tmp.path().join("storage/logs"),
        std::fs::Permissions::from_mode(0o555),
    )
    .unwrap();

    let mut broken_cert = ctx();
    broken_cert.cert_days_left = None;

    let order = checks(&run(&site(tmp.path(), SiteKind::Laravel), &broken_cert));
    let expected = vec![
        Check::DocumentRoot,
        Check::AppKey,
        Check::Vendor,
        Check::Permissions,
        Check::AppUrl,
        Check::Database,
        Check::DatabaseMissing,
        Check::PhpVersion,
        Check::Certificate,
        Check::LaravelLog,
    ];
    assert_eq!(order, expected, "{order:?}");

    // restore so the tempdir can clean itself up without surprises
    std::fs::set_permissions(
        tmp.path().join("storage/logs"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
}

use crate::doctor::checks::run;
use crate::doctor::checks::testkit::{healthy, ids, one};
use crate::doctor::facts::CertFact;
use crate::doctor::finding::*;

#[test]
fn low_disk_space_a_crash_marker_and_an_expiring_certificate_are_reported() {
    let mut facts = healthy();
    facts.disk_free_bytes = 512 * 1024 * 1024;
    assert_eq!(one(&run(&facts), CheckId::DiskLow).severity, Severity::Warn);

    let mut facts = healthy();
    facts.mysql_crash = Some("InnoDB: Starting crash recovery.".into());
    let f = one(&run(&facts), CheckId::MysqlCrash).clone();
    assert_eq!(f.severity, Severity::Info);
    assert!(f.detail.contains("crash recovery"));

    let mut facts = healthy();
    facts.certificates = vec![
        CertFact {
            name: "shop.test".into(),
            days_left: Some(12),
        },
        CertFact {
            name: "_default".into(),
            days_left: Some(200),
        },
    ];
    let findings = run(&facts);
    let f = one(&findings, CheckId::CertificateExpiring);
    assert_eq!(f.key.as_deref(), Some("shop.test"));
    assert_eq!(
        findings
            .iter()
            .filter(|f| f.id == CheckId::CertificateExpiring)
            .count(),
        1,
        "a healthy certificate is not mentioned"
    );
}

#[test]
fn an_unreadable_site_list_is_an_error_with_no_automatic_fix() {
    let mut facts = healthy();
    facts.sites_error = Some("sites.json okunamadı: expected value at line 1".into());
    let findings = run(&facts);
    let f = one(&findings, CheckId::SitesUnreadable);
    assert_eq!(f.severity, Severity::Error);
    assert!(
        f.fix.is_none(),
        "a file StackPort cannot parse is never rewritten for the user"
    );
    assert!(f.detail.contains("config/sites.json"), "{}", f.detail);
    assert!(f.detail.contains("backups/config/sites"), "{}", f.detail);
    assert!(!ids(&findings).contains(&CheckId::AllGood));
}

/// Addendum A7: leftover `write_atomic` temp files are litter, not breakage — so the finding is
/// `Info` — but it leads somewhere: one click runs `core::fsx::sweep_stale_temps` over the very
/// directories the facts looked at.
#[test]
fn leftover_temp_files_are_reported_with_a_one_click_sweep() {
    let mut facts = healthy();
    facts.stale_temps = vec![
        "/Users/x/projects/shop/..env.tmp-4242".into(),
        "/Applications/StackPort/config/.stackport.json.tmp-4243".into(),
    ];

    let findings = run(&facts);
    let f = one(&findings, CheckId::StaleTemp);

    assert_eq!(f.severity, Severity::Info);
    assert_eq!(f.fix, Some(FixId::SweepStaleTemps));
    assert!(!f.needs_admin);
    assert!(
        f.detail.contains("2"),
        "the count is in the detail: {}",
        f.detail
    );
    assert!(
        f.detail.contains("..env.tmp-4242"),
        "and at least one real path, so the user can look: {}",
        f.detail
    );
    assert!(
        ids(&run(&healthy()))
            .iter()
            .all(|id| *id != CheckId::StaleTemp),
        "a clean machine says nothing about temp files"
    );
}

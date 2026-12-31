use crate::doctor::checks::run;
use crate::doctor::checks::testkit::{healthy, ids, one};
use crate::doctor::finding::*;

#[test]
fn the_ca_is_checked_for_existence_trust_and_expiry() {
    let mut facts = healthy();
    facts.ca_present = false;
    facts.ca_trusted = false;
    facts.ca_days_left = None;
    assert_eq!(
        one(&run(&facts), CheckId::CaMissing).fix,
        Some(FixId::TrustCa)
    );

    let mut facts = healthy();
    facts.ca_trusted = false;
    let findings = run(&facts);
    assert_eq!(
        one(&findings, CheckId::CaUntrusted).fix,
        Some(FixId::TrustCa)
    );
    assert!(!ids(&findings).contains(&CheckId::CaMissing));

    let mut facts = healthy();
    facts.ca_days_left = Some(30);
    let f = one(&run(&facts), CheckId::CaExpiring).clone();
    assert_eq!(f.severity, Severity::Info);
    assert!(f.title.contains("30"), "{}", f.title);
    assert!(
        f.fix.is_none(),
        "regenerating the CA is the SSL page's deliberate button"
    );
}

#[test]
fn firefox_is_only_mentioned_when_it_is_installed_and_the_ca_exists() {
    let mut facts = healthy();
    facts.firefox_ca_installed = false;
    assert_eq!(
        one(&run(&facts), CheckId::FirefoxPolicy).fix,
        Some(FixId::ApplyFirefoxPolicy)
    );

    let mut facts = healthy();
    facts.firefox_installed = false;
    facts.firefox_ca_installed = false;
    assert!(!ids(&run(&facts)).contains(&CheckId::FirefoxPolicy));

    let mut facts = healthy();
    facts.ca_present = false;
    facts.ca_trusted = false;
    facts.firefox_ca_installed = false;
    assert!(
        !ids(&run(&facts)).contains(&CheckId::FirefoxPolicy),
        "no CA to install into Firefox yet"
    );
}

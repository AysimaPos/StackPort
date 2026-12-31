use super::*;
use crate::doctor::checks::run;
use crate::doctor::checks::testkit::{healthy, ids, one};
use crate::doctor::facts::PortFact;
use crate::doctor::finding::*;
use crate::process::ports::PortOwner;

#[test]
fn a_foreign_listener_on_our_port_is_an_error_naming_the_process() {
    let mut facts = healthy();
    facts.ports[0] = PortFact {
        role: PortRole::Http,
        port: 80,
        listening: true,
        owner: Some(PortOwner {
            pid: 733,
            name: "httpd".into(),
        }),
        ours: false,
        expected: true,
    };
    let findings = run(&facts);
    let f = one(&findings, CheckId::PortConflict);
    assert_eq!(f.severity, Severity::Error);
    assert_eq!(f.key.as_deref(), Some("80"));
    assert!(
        f.detail.contains("httpd") && f.detail.contains("733"),
        "{}",
        f.detail
    );
    assert!(
        f.fix.is_none(),
        "StackPort never kills a process it does not own"
    );
    assert!(!ids(&findings).contains(&CheckId::AllGood));
}

#[test]
fn a_running_nginx_whose_https_port_is_silent_is_reported_with_a_restart_fix() {
    let mut facts = healthy();
    facts.ports[1] = PortFact {
        role: PortRole::Https,
        port: 443,
        listening: false,
        owner: None,
        ours: false,
        expected: true,
    };
    let findings = run(&facts);
    let f = one(&findings, CheckId::PortNotListening);
    assert_eq!(f.severity, Severity::Warn);
    assert_eq!(f.key.as_deref(), Some("443"));
    assert!(f.detail.contains("HTTPS"), "{}", f.detail);
    assert_eq!(f.fix, Some(FixId::RestartNginx));
    assert!(
        ids(&findings).contains(&CheckId::Firewall),
        "a silent port is when the firewall note is worth showing"
    );
}

#[test]
fn a_port_nobody_is_expected_to_hold_is_not_a_finding() {
    let mut facts = healthy();
    facts.ports[2] = PortFact {
        role: PortRole::Mysql,
        port: 3306,
        listening: false,
        owner: None,
        ours: false,
        expected: false,
    };
    assert_eq!(ids(&run(&facts)), vec![CheckId::AllGood]);
}

#[test]
fn every_resolver_state_maps_to_its_own_finding_and_the_same_fix() {
    for (state, id) in [
        (ResolverState::Missing, CheckId::ResolverMissing),
        (ResolverState::Stale { port: 5300 }, CheckId::ResolverStale),
        (
            ResolverState::Foreign {
                content: "nameserver 127.0.0.1\nport 53".into(),
            },
            CheckId::ResolverForeign,
        ),
    ] {
        let mut facts = healthy();
        facts.resolvers = vec![("test".into(), state)];
        let findings = run(&facts);
        let f = one(&findings, id);
        assert_eq!(f.severity, Severity::Warn);
        assert_eq!(f.key.as_deref(), Some("test"));
        assert_eq!(f.fix, Some(FixId::InstallResolvers));
        assert!(f.needs_admin, "rewriting /etc/resolver asks for a password");
    }
}

#[test]
fn the_dns_server_is_checked_for_running_and_for_answering() {
    let mut facts = healthy();
    facts.dns_running = false;
    facts.dns_answers = false;
    let findings = run(&facts);
    assert_eq!(
        one(&findings, CheckId::DnsNotRunning).fix,
        Some(FixId::StartDns)
    );
    assert!(
        !ids(&findings).contains(&CheckId::DnsNotAnswering),
        "it is not running — one finding is enough"
    );

    let mut facts = healthy();
    facts.dns_answers = false;
    let findings = run(&facts);
    let f = one(&findings, CheckId::DnsNotAnswering);
    assert_eq!(f.severity, Severity::Error);
    assert_eq!(f.fix, Some(FixId::RestartDns));
}

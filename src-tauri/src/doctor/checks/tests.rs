use super::*;
use crate::dns::resolver::ResolverState;
use crate::doctor::checks::testkit::{healthy, ids, one};
use crate::doctor::facts::{CertFact, Leftover, OrphanProcess, PortFact, PortRole};
use crate::doctor::finding::*;
use crate::process::ports::PortOwner;
use crate::shell::path::{BlockState, FileStatus};

#[test]
fn a_healthy_machine_reports_one_ok_finding() {
    let findings = run(&healthy());
    assert_eq!(ids(&findings), vec![CheckId::AllGood]);
    assert_eq!(findings[0].severity, Severity::Ok);
    assert!(findings[0].fix.is_none());
    let counts = counts(&findings);
    assert_eq!(
        (counts.ok, counts.info, counts.warn, counts.error),
        (1, 0, 0, 0)
    );
}

#[test]
fn an_orphan_process_can_be_stopped_by_its_pid() {
    let mut facts = healthy();
    facts.orphans = vec![OrphanProcess {
        pid: 4242,
        exe: "/Applications/StackPort/services/nginx/1.30.5/bin/nginx".into(),
    }];
    let f = one(&run(&facts), CheckId::OrphanProcess).clone();
    assert_eq!(f.severity, Severity::Warn);
    assert_eq!(f.key.as_deref(), Some("4242"));
    assert_eq!(f.fix, Some(FixId::StopProcess));
    assert!(f.detail.contains("nginx"), "{}", f.detail);
}

#[test]
fn leftovers_are_listed_with_the_command_the_user_can_run() {
    let mut facts = healthy();
    facts.leftovers = vec![Leftover {
        tool: "FlyEnv".into(),
        detail: "/Users/h/Library/FlyEnv".into(),
        command: Some("rm -rf /Users/h/Library/FlyEnv".into()),
    }];
    let f = one(&run(&facts), CheckId::Leftover).clone();
    assert_eq!(f.severity, Severity::Info);
    assert_eq!(f.key.as_deref(), Some("FlyEnv"));
    assert_eq!(f.command.as_deref(), Some("rm -rf /Users/h/Library/FlyEnv"));
    assert!(
        f.fix.is_none(),
        "StackPort never deletes another tool's files"
    );
    assert!(
        ids(&run(&facts)).contains(&CheckId::AllGood),
        "an info-only machine is still healthy"
    );
}

#[test]
fn a_finding_serialises_in_the_shape_the_frontend_expects() {
    let mut facts = healthy();
    facts.ca_trusted = false;
    let json = serde_json::to_value(one(&run(&facts), CheckId::CaUntrusted)).unwrap();
    assert_eq!(json["id"], "caUntrusted");
    assert_eq!(json["severity"], "warn");
    assert_eq!(json["fix"], "trustCa");
    assert_eq!(json["needsAdmin"], false);
    assert_eq!(json["link"], "/ssl");
    assert!(json["title"].is_string() && json["detail"].is_string());
    assert!(json["key"].is_null());
    assert!(json["command"].is_null());
}

#[test]
fn a_finding_without_a_fix_still_leads_somewhere() {
    // The whole point of `link` (controller ruling, 2026-09-17).
    let mut facts = healthy();
    facts.ca_days_left = Some(10);
    facts.certificates = vec![CertFact {
        name: "shop.test".into(),
        days_left: Some(5),
    }];
    facts.mysql_crash = Some("InnoDB: Starting crash recovery.".into());
    facts.sites_error = Some("sites.json okunamadı".into());
    let findings = run(&facts);

    for (id, route) in [
        (CheckId::CaExpiring, "/ssl"),
        (CheckId::CertificateExpiring, "/ssl"),
        (CheckId::MysqlCrash, "/mysql"),
        (CheckId::SitesUnreadable, "/sites"),
    ] {
        let f = one(&findings, id);
        assert!(f.fix.is_none(), "{id:?} must not offer a fix");
        assert_eq!(f.link.as_deref(), Some(route), "{id:?}");
    }

    // A finding that has a fix does not need a link to be useful, but the table still answers.
    let mut facts = healthy();
    facts.leftovers = vec![Leftover {
        tool: "FlyEnv".into(),
        detail: "/Users/h/Library/FlyEnv".into(),
        command: Some("rm -rf /Users/h/Library/FlyEnv".into()),
    }];
    assert!(one(&run(&facts), CheckId::Leftover).link.is_none());
}

/// Every id the table can produce, except `allGood`, which is the "nothing to do" finding.
const EVERY_ID: [CheckId; 22] = [
    CheckId::PortConflict,
    CheckId::PortNotListening,
    CheckId::ResolverMissing,
    CheckId::ResolverStale,
    CheckId::ResolverForeign,
    CheckId::DnsNotRunning,
    CheckId::DnsNotAnswering,
    CheckId::CaMissing,
    CheckId::CaUntrusted,
    CheckId::CaExpiring,
    CheckId::FirefoxPolicy,
    CheckId::PathMissing,
    CheckId::PathStale,
    CheckId::PathBroken,
    CheckId::OrphanProcess,
    CheckId::DiskLow,
    CheckId::MysqlCrash,
    CheckId::CertificateExpiring,
    CheckId::SitesUnreadable,
    CheckId::Leftover,
    CheckId::StaleTemp,
    CheckId::Firewall,
];

/// Two machines, because several checks exclude each other: `dnsNotRunning` suppresses
/// `dnsNotAnswering`, and `caMissing` suppresses both `caUntrusted` and `firefoxPolicy`.
fn every_kind_of_trouble() -> Vec<Facts> {
    let mut wrong = healthy();
    wrong.ports[0] = PortFact {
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
    wrong.ports[1] = PortFact {
        role: PortRole::Https,
        port: 443,
        listening: false,
        owner: None,
        ours: false,
        expected: true,
    };
    wrong.resolvers = vec![
        ("test".into(), ResolverState::Missing),
        ("dev".into(), ResolverState::Stale { port: 5300 }),
        (
            "local2".into(),
            ResolverState::Foreign {
                content: "nameserver 127.0.0.1\nport 53".into(),
            },
        ),
    ];
    wrong.dns_answers = false;
    wrong.ca_trusted = false;
    wrong.ca_days_left = Some(10);
    wrong.firefox_ca_installed = false;
    wrong.path_files = vec![
        FileStatus {
            path: "/Users/h/.zshrc".into(),
            exists: true,
            state: BlockState::Missing,
        },
        FileStatus {
            path: "/Users/h/.bash_profile".into(),
            exists: true,
            state: BlockState::Stale {
                root: "/Users/h/Old".into(),
            },
        },
        FileStatus {
            path: "/Users/h/.profile".into(),
            exists: true,
            state: BlockState::Broken,
        },
    ];
    wrong.orphans = vec![OrphanProcess {
        pid: 4242,
        exe: "/Applications/StackPort/services/nginx/1.30.5/sbin/nginx".into(),
    }];
    wrong.disk_free_bytes = 512 * 1024 * 1024;
    wrong.mysql_crash = Some("InnoDB: Starting crash recovery.".into());
    wrong.certificates = vec![CertFact {
        name: "shop.test".into(),
        days_left: Some(5),
    }];
    wrong.sites_error = Some("sites.json okunamadı".into());
    wrong.leftovers = vec![Leftover {
        tool: "FlyEnv".into(),
        detail: "/Users/h/Library/FlyEnv".into(),
        command: Some("rm -rf /Users/h/Library/FlyEnv".into()),
    }];
    wrong.stale_temps = vec!["/Users/h/projects/shop/..env.tmp-4242".into()];

    let mut nothing_started = healthy();
    nothing_started.dns_running = false;
    nothing_started.dns_answers = false;
    nothing_started.ca_present = false;
    nothing_started.ca_trusted = false;
    nothing_started.ca_days_left = None;
    nothing_started.firefox_ca_installed = false;

    vec![wrong, nothing_started]
}

/// A finding the user cannot act on is a dead end. `diskLow` and `firewall` are the two the
/// brief's link table deliberately leaves without a `fix`, a `link` or a `command` — asserting
/// the exact set means a third one cannot slip in unnoticed (fix round 1, ruled minor).
#[test]
fn every_finding_leads_somewhere() {
    const DEAD_ENDS: [CheckId; 2] = [CheckId::DiskLow, CheckId::Firewall];

    let mut seen: Vec<CheckId> = Vec::new();
    for facts in every_kind_of_trouble() {
        for finding in run(&facts) {
            if finding.id == CheckId::AllGood {
                continue;
            }
            if !seen.contains(&finding.id) {
                seen.push(finding.id);
            }
            let leads =
                finding.fix.is_some() || finding.link.is_some() || finding.command.is_some();
            assert_eq!(
                leads,
                !DEAD_ENDS.contains(&finding.id),
                "{:?} leads={leads}",
                finding.id
            );
        }
    }
    for id in EVERY_ID {
        assert!(
            seen.contains(&id),
            "{id:?} was never produced by the fixtures"
        );
    }
}

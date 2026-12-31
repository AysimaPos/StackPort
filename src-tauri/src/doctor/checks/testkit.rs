use super::*;
use crate::dns::resolver::ResolverState;
use crate::doctor::facts::{CertFact, Facts, PortFact, PortRole};
use crate::process::ports::PortOwner;
use crate::shell::path::{BlockState, FileStatus};

/// A machine where everything is exactly as StackPort wants it.
pub(crate) fn healthy() -> Facts {
    Facts {
        root: "/Applications/StackPort".into(),
        root_exists: true,
        disk_free_bytes: 50 * 1024 * 1024 * 1024,
        ports: vec![
            PortFact {
                role: PortRole::Http,
                port: 80,
                listening: true,
                owner: Some(PortOwner {
                    pid: 1,
                    name: "nginx".into(),
                }),
                ours: true,
                expected: true,
            },
            PortFact {
                role: PortRole::Https,
                port: 443,
                listening: true,
                owner: Some(PortOwner {
                    pid: 1,
                    name: "nginx".into(),
                }),
                ours: true,
                expected: true,
            },
            PortFact {
                role: PortRole::Mysql,
                port: 3306,
                listening: true,
                owner: Some(PortOwner {
                    pid: 2,
                    name: "mysqld".into(),
                }),
                ours: true,
                expected: true,
            },
            PortFact {
                role: PortRole::Dns,
                port: 35353,
                listening: true,
                owner: None,
                ours: true,
                expected: true,
            },
        ],
        resolvers: vec![("test".into(), ResolverState::Ok)],
        dns_running: true,
        dns_answers: true,
        ca_present: true,
        ca_trusted: true,
        ca_days_left: Some(3600),
        firefox_installed: true,
        firefox_ca_installed: true,
        path_files: vec![FileStatus {
            path: "/Users/h/.zshrc".into(),
            exists: true,
            state: BlockState::Ok,
        }],
        path_integration_wanted: true,
        orphans: Vec::new(),
        leftovers: Vec::new(),
        mysql_crash: None,
        certificates: vec![CertFact {
            name: "_default".into(),
            days_left: Some(390),
        }],
        sites_error: None,
        stale_temps: Vec::new(),
    }
}

pub(crate) fn ids(findings: &[Finding]) -> Vec<CheckId> {
    findings.iter().map(|f| f.id).collect()
}

pub(crate) fn one(findings: &[Finding], id: CheckId) -> &Finding {
    findings
        .iter()
        .find(|f| f.id == id)
        .unwrap_or_else(|| panic!("no {id:?} in {:?}", ids(findings)))
}

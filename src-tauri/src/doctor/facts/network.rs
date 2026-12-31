//! Ports, resolver files and the DNS server: the network half of the machine's facts.
use std::path::{Path, PathBuf};

use crate::core::paths::Paths;
use crate::dns::resolver::{resolver_state, ResolverState, BUILTIN_TLD};
use crate::process::pidfile::{exe_of, real_path};
use crate::process::ports::{port_owner_with, udp_port_owner_with, PortOwner};
use crate::services::runtime::{ServiceState, ServiceStatus};

use super::DoctorCtx;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortRole {
    Http,
    Https,
    Mysql,
    Dns,
}

impl PortRole {
    pub fn label(self) -> &'static str {
        match self {
            PortRole::Http => "HTTP",
            PortRole::Https => "HTTPS",
            PortRole::Mysql => "MySQL",
            PortRole::Dns => "DNS",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortFact {
    pub role: PortRole,
    pub port: u16,
    pub listening: bool,
    pub owner: Option<PortOwner>,
    /// The listener is one of StackPort's own processes (its executable lives under `services/`).
    pub ours: bool,
    /// StackPort expects something to be listening here right now.
    pub expected: bool,
}

/// The one comparison form the whole crate uses for executable paths, re-exported under the name
/// `doctor::fixes` already calls it by. It used to be a `canonicalize`-or-the-raw-path of its own
/// — the second copy of the bug in triage row 76 — and is now [`real_path`], which also strips a
/// `..` that `Path::starts_with` would otherwise have walked straight past.
pub(crate) fn canonical(path: &Path) -> PathBuf {
    real_path(path)
}

pub(crate) fn running(statuses: &[ServiceStatus], id: &str) -> bool {
    statuses
        .iter()
        .any(|s| s.id == id && s.state == ServiceState::Running)
}

/// `app_pid` is StackPort's own process id, injected so this stays testable.
///
/// The built-in DNS server is an **in-process tokio task**, not a child: its `ServiceStatus.pid`
/// is always `None`, so the app's own pid never reaches `known`, and the UDP socket on the DNS
/// port belongs to the StackPort executable, which does not live under `services/`. Without the
/// first rule below, every healthy machine reports the DNS port as a foreign squatter — an
/// `Error` against StackPort itself.
fn owner_is_ours(paths: &Paths, owner: Option<&PortOwner>, known: &[u32], app_pid: u32) -> bool {
    let Some(owner) = owner else {
        return false;
    };
    if owner.pid == app_pid || known.contains(&owner.pid) {
        return true;
    }
    exe_of(owner.pid)
        .map(|exe| real_path(&exe).starts_with(real_path(&paths.services())))
        .unwrap_or(false)
}

pub(crate) fn port_facts(ctx: &DoctorCtx, known: &[u32], app_pid: u32) -> Vec<PortFact> {
    let nginx_running = running(ctx.statuses, crate::services::nginx::NGINX_ID);
    let mysql_running = ctx
        .statuses
        .iter()
        .any(|s| s.id.starts_with("mysql-") && s.state == ServiceState::Running);
    let dns_running = running(ctx.statuses, crate::dns::service::DNS_ID);
    let rows = [
        (PortRole::Http, ctx.config.ports.http, nginx_running),
        (
            PortRole::Https,
            ctx.config.ports.https,
            nginx_running && ctx.https_rendered,
        ),
        (PortRole::Mysql, ctx.config.ports.mysql, mysql_running),
        (PortRole::Dns, ctx.config.ports.dns, dns_running),
    ];
    rows.into_iter()
        .map(|(role, port, expected)| {
            let owner = match role {
                PortRole::Dns => udp_port_owner_with(ctx.runner, port),
                _ => port_owner_with(ctx.runner, port),
            };
            PortFact {
                role,
                port,
                listening: owner.is_some(),
                ours: owner_is_ours(ctx.paths, owner.as_ref(), known, app_pid),
                owner,
                expected,
            }
        })
        .collect()
}

/// One entry per configured TLD that needs a file at all — `localhost` is macOS's own.
pub(crate) fn resolver_facts(ctx: &DoctorCtx) -> Vec<(String, ResolverState)> {
    ctx.config
        .tlds
        .iter()
        .filter(|tld| *tld != BUILTIN_TLD)
        .map(|tld| {
            (
                tld.clone(),
                resolver_state(ctx.resolver_dir, tld, ctx.config.ports.dns),
            )
        })
        .collect()
}

/// `(running, answers)`. The probe is skipped entirely when the service is not running: a
/// query nobody is listening for would only cost the doctor its timeout.
pub(crate) fn dns_facts(ctx: &DoctorCtx) -> (bool, bool) {
    let running = running(ctx.statuses, crate::dns::service::DNS_ID);
    if !running {
        return (false, false);
    }
    let probe_host = format!(
        "stackport-doctor.{}",
        ctx.config
            .tlds
            .first()
            .cloned()
            .unwrap_or_else(|| "test".into())
    );
    let answers = crate::dns::server::probe(ctx.config.ports.dns, &probe_host)
        .map(|ips| !ips.is_empty())
        .unwrap_or(false);
    (true, answers)
}

#[cfg(test)]
#[path = "network_tests.rs"]
mod tests;

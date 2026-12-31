//! The DNS page's read model: what one view carries, how it is assembled from `/etc/resolver`
//! and the configuration, and the two reads behind the lookup test.
//!
//! Split out of [`super::dns`] so both files stay under the size limit (CLAUDE.md §4.1), and
//! re-exported by it — `commands::dns::DnsView` stays the path everything else uses. The cut is
//! building the view versus changing the world: nothing in here writes, prompts or renders.
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;

use serde::Serialize;

use super::blocking;
use crate::core::errors::{AppError, AppResult};
use crate::core::state::AppState;
use crate::core::text::msg;
use crate::dns::resolver::{
    expected_content, resolver_state, system_resolves, valid_hostname, ResolverState, RESOLVER_DIR,
};
use crate::dns::server::probe;
use crate::installer::steps::InstallCtx;
use crate::process::cmd::CommandRunner;
use crate::services::runtime::ServiceStatus;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TldStatus {
    pub tld: String,
    pub resolver: ResolverState,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DnsView {
    pub service: ServiceStatus,
    pub port: u16,
    pub tlds: Vec<TldStatus>,
    pub resolver_dir: String,
    pub resolver_content: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DnsTestResult {
    pub host: String,
    pub server_answers: bool,
    pub system_resolves: bool,
}

/// The page's state. `dir` is a parameter so tests can point it at a scratch directory; the
/// commands always pass [`RESOLVER_DIR`].
pub(crate) fn view_blocking(ctx: &InstallCtx, dir: &Path, service: ServiceStatus) -> DnsView {
    let config = ctx.config.get();
    let port = config.ports.dns;
    let tlds = config
        .tlds
        .iter()
        .map(|tld| TldStatus {
            tld: tld.clone(),
            resolver: resolver_state(dir, tld, port),
        })
        .collect();
    DnsView {
        service,
        port,
        tlds,
        resolver_dir: dir.display().to_string(),
        resolver_content: expected_content(port),
    }
}

/// Both halves of "does this name reach StackPort": our own server answers it, and macOS's
/// resolver (what a browser without DoH follows) sends it to 127.0.0.1.
pub(crate) fn test_blocking(
    ctx: &InstallCtx,
    runner: &dyn CommandRunner,
    host: &str,
) -> AppResult<DnsTestResult> {
    let host = host.trim().to_ascii_lowercase();
    if !valid_hostname(&host) {
        return Err(AppError::invalid(msg!(
            "Geçersiz alan adı: {host}",
            "Invalid host name: {host}"
        ))
        .hint(msg!("Örnek: projem.test", "Example: myapp.test")));
    }
    let port = ctx.config.get().ports.dns;
    let server_answers =
        probe(port, &host).is_some_and(|ips| ips.contains(&IpAddr::V4(Ipv4Addr::LOCALHOST)));
    let system = system_resolves(runner, &host)?;
    Ok(DnsTestResult {
        host,
        server_answers,
        system_resolves: system,
    })
}

pub(super) async fn current_view(state: &AppState) -> AppResult<DnsView> {
    let ctx = state.install_ctx()?;
    let service = state.dns()?.refresh();
    blocking(move || Ok(view_blocking(&ctx, Path::new(RESOLVER_DIR), service))).await
}

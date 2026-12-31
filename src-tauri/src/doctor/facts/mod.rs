//! Everything the checks need to know about this machine, gathered behind one seam.
//!
//! Every external command goes through the injected [`CommandRunner`] with a timeout, and every
//! probe that can fail degrades to "cannot tell". The doctor must never be the reason the app
//! looks broken: [`gather`] never panics and never propagates an error.
//!
//! **Every location this module looks at is a [`DoctorCtx`] field** (review I5) — `home`,
//! `resolver_dir`, `system_root`, `brew`, `firefox_app`, and the ports out of `config`. Nothing
//! here may hard-code a real path or a well-known port, because a unit test would then be
//! describing the developer's Mac instead of its own temp root.
//!
//! **`FakeRunner` replays its scripted outputs positionally** (`process::cmd::fake`:
//! `outputs.pop_front()`, keyed by nothing at all). A scripted doctor test must therefore list
//! its outputs in the exact order [`gather`] makes the calls, and an extra call — the kind a
//! machine-dependent probe used to add — shifts the whole script by one.
use std::path::Path;

use crate::core::config::AppConfig;
use crate::core::logtail::read_tail;
use crate::core::paths::Paths;
use crate::core::text::Text;
use crate::dns::resolver::ResolverState;
use crate::process::cmd::CommandRunner;
use crate::services::runtime::ServiceStatus;
use crate::shell::path::FileStatus;

pub mod leftovers;
pub mod network;
pub mod processes;
pub mod storage;
pub mod trust;

pub use leftovers::{brew_candidates, brew_leftovers, leftover_paths, Leftover, BREW_WATCHED};
pub use network::{PortFact, PortRole};
pub use processes::{parse_pgrep_pids, OrphanProcess};
// The uninstall's stop step reaches the sweep as `facts::processes::sweep_orphans` (Task 5 wires
// it); it is deliberately not re-exported here, because a `pub(crate) use` nothing has called yet
// is an unused import, and `-D warnings` would fail on it.
pub use storage::{crash_marker, stale_temps, temp_dirs, CRASH_MARKERS, STALE_TEMP_AGE};
pub use trust::{firefox_app_in, CertFact};

const LOG_TAIL_BYTES: u64 = 32 * 1024;

#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub root: String,
    pub root_exists: bool,
    pub disk_free_bytes: u64,
    pub ports: Vec<PortFact>,
    pub resolvers: Vec<(String, ResolverState)>,
    pub dns_running: bool,
    pub dns_answers: bool,
    pub ca_present: bool,
    pub ca_trusted: bool,
    pub ca_days_left: Option<i64>,
    pub firefox_installed: bool,
    pub firefox_ca_installed: bool,
    pub path_files: Vec<FileStatus>,
    pub path_integration_wanted: bool,
    pub orphans: Vec<OrphanProcess>,
    pub leftovers: Vec<Leftover>,
    pub mysql_crash: Option<String>,
    pub certificates: Vec<CertFact>,
    /// `sites.json` could not be read; the message Plan 05's `store::load` produced.
    pub sites_error: Option<Text>,
    /// Leftover `core::fsx::write_atomic` temp files no live process owns (addendum A7).
    pub stale_temps: Vec<std::path::PathBuf>,
}

pub struct DoctorCtx<'a> {
    pub paths: &'a Paths,
    pub config: &'a AppConfig,
    pub runner: &'a dyn CommandRunner,
    pub statuses: &'a [ServiceStatus],
    /// `/etc/resolver` in production; a scratch directory in tests.
    pub resolver_dir: &'a Path,
    pub home: &'a Path,
    /// `/` in production; a scratch directory in tests.
    pub system_root: &'a Path,
    /// Where `brew` might live — the first entry that is a file is the one asked. A field
    /// rather than a constant (review I5): a unit test must not be able to reach this Mac's
    /// `/opt/homebrew`.
    pub brew: &'a [std::path::PathBuf],
    /// Firefox's application bundle. Existence is the whole probe, and it is a field for the
    /// same reason `brew` is.
    pub firefox_app: &'a Path,
    /// Certificate names to check (the `_default` one plus every site domain).
    pub cert_names: Vec<String>,
    /// Why `sites.json` could not be read, when it could not (Plan 05's `ConfigInvalid`).
    pub sites_error: Option<Text>,
    /// The project folders of the sites the caller already loaded, so this pass parses
    /// `sites.json` once. Empty when the file could not be read at all.
    pub site_paths: Vec<std::path::PathBuf>,
    pub disk_free_bytes: u64,
    /// nginx actually renders a `listen <https> ssl` block right now.
    pub https_rendered: bool,
}

pub fn gather(ctx: &DoctorCtx) -> Facts {
    let known: Vec<u32> = ctx.statuses.iter().filter_map(|s| s.pid).collect();
    let trust = trust::trust_facts(ctx);
    let (dns_running, dns_answers) = network::dns_facts(ctx);
    let mysql_crash = read_tail(&ctx.paths.mysql_error_log(), None, LOG_TAIL_BYTES)
        .ok()
        .and_then(|chunk| crash_marker(&chunk.text));
    let mut leftovers = leftover_paths(ctx.home, ctx.system_root);
    leftovers.extend(leftovers::brew_services(ctx.runner, ctx.brew));

    Facts {
        root: ctx.paths.root().display().to_string(),
        root_exists: ctx.paths.root().is_dir(),
        disk_free_bytes: ctx.disk_free_bytes,
        ports: network::port_facts(ctx, &known, std::process::id()),
        resolvers: network::resolver_facts(ctx),
        dns_running,
        dns_answers,
        ca_present: trust.ca_present,
        ca_trusted: trust.ca_trusted,
        ca_days_left: trust.ca_days_left,
        firefox_installed: trust.firefox_installed,
        firefox_ca_installed: trust.firefox_ca_installed,
        path_files: crate::shell::path::status(ctx.home, ctx.paths.root()),
        path_integration_wanted: ctx.config.path_integration,
        orphans: processes::orphan_processes(ctx.paths, ctx.runner, &known),
        leftovers,
        mysql_crash,
        certificates: trust.certificates,
        sites_error: ctx.sites_error.clone(),
        stale_temps: stale_temps(&temp_dirs(ctx.paths, &ctx.site_paths)),
    }
}

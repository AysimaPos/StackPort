use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex, RwLock};

use super::config::{load_pointer_from, ConfigStore};
use super::errors::{AppError, AppResult};
use super::events::EventSink;
use super::jobs::JobManager;
use super::paths::Paths;
use crate::dns::service::DnsService;
use crate::installer::catalog::{self, ActiveCatalog};
use crate::installer::manifest::Manifest;
use crate::installer::steps::InstallCtx;
use crate::process::supervisor::Supervisor;
use crate::services::registry::Registry;

pub struct RuntimeCtx {
    pub paths: Paths,
    pub config: Arc<ConfigStore>,
}

/// Package ids with a running install job. Keyed by the **package id alone**, never by
/// `(id, version)`: `php 8.3` and `php 8.4` both rewrite `config.default_php` and the shared
/// `bin/` shims, so two versions of one package installing at once is a race, not parallelism.
/// Shared (not just owned by `AppState`) because the job closure clears its own entry when it
/// finishes.
pub type InFlightInstalls = Arc<Mutex<HashSet<String>>>;

/// The lock every `sites.json` mutation and every re-render derived from it is serialised by
/// (see [`AppState::sites_ops`]). Shared so a spawned job can hold it for the stretch that
/// re-renders, without pinning it for the whole download.
pub type SitesLock = Arc<tokio::sync::Mutex<()>>;

pub struct AppState {
    pub runtime: RwLock<Option<Arc<RuntimeCtx>>>,
    pub supervisor: RwLock<Option<Arc<Supervisor>>>,
    /// The in-process DNS server. It sits next to the supervisor rather than inside it: the
    /// supervisor manages child processes by pid, and this one is a tokio task.
    pub dns: RwLock<Option<Arc<DnsService>>>,
    pub jobs: Arc<JobManager>,
    pub registry: Arc<Registry>,
    /// The manifest this build ships — what the active catalog falls back to.
    bundled: Arc<Manifest>,
    /// The active package catalog. Bundled at startup, replaced by a newer validated online
    /// catalog (`installer::catalog::refresh_from`) or by a newer valid cache when a root is
    /// adopted. Every reader takes [`AppState::manifest`] — an `Arc` clone, never a borrow held
    /// across an `.await`.
    catalog: RwLock<ActiveCatalog>,
    pub http: reqwest::Client,
    pub sink: Arc<dyn EventSink>,
    pub installing: InFlightInstalls,
    pub runner: Arc<dyn crate::process::cmd::CommandRunner>,
    /// Serialises every `sites.json` mutation **and every re-render derived from it**
    /// (`services::configure::configure_all` writes and prunes the site-owned files).
    /// `sites::store` is stateless and each mutation re-reads the file under this lock, so two
    /// overlapping adds can never lose one another's site. A `tokio` mutex because the pipeline
    /// awaits (nginx reload, service start), and shared like [`InFlightInstalls`] because an
    /// install job has to take it from inside its own task, long after the command returned.
    ///
    /// It is **not** re-entrant: a second `lock()` on the same task deadlocks silently, so
    /// everything that re-renders goes through `commands::blocking_under_sites_lock` exactly
    /// once.
    pub sites_ops: SitesLock,
    /// Makes the guided uninstall's check-then-act atomic (review M6):
    /// `commands::settings::guard_uninstall_can_start` reads the jobs drawer and
    /// `JobManager::spawn` writes to it, and two `settings_uninstall` calls could otherwise both
    /// pass the guard before either registered a job. A `std::sync::Mutex` on purpose — it is
    /// held for the few instructions between the two and never across an `.await`.
    pub uninstall_gate: Mutex<()>,
}

impl AppState {
    pub fn new(
        sink: Arc<dyn EventSink>,
        manifest: Arc<Manifest>,
        registry: Arc<Registry>,
        http: reqwest::Client,
    ) -> Self {
        Self {
            runtime: RwLock::new(None),
            supervisor: RwLock::new(None),
            dns: RwLock::new(None),
            jobs: JobManager::new(sink.clone()),
            registry,
            bundled: manifest.clone(),
            catalog: RwLock::new(ActiveCatalog::bundled(manifest)),
            http,
            sink,
            installing: Arc::new(Mutex::new(HashSet::new())),
            runner: Arc::new(crate::process::cmd::SystemRunner),
            sites_ops: Arc::new(tokio::sync::Mutex::new(())),
            uninstall_gate: Mutex::new(()),
        }
    }
    /// The active manifest as an owned handle, so callers never hold the lock while working.
    pub fn manifest(&self) -> Arc<Manifest> {
        self.catalog().manifest
    }
    /// The manifest this build ships.
    pub fn bundled_manifest(&self) -> &Manifest {
        &self.bundled
    }
    /// The active manifest with its provenance.
    pub fn catalog(&self) -> ActiveCatalog {
        match self.catalog.read() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }
    /// Swaps the active catalog (online refresh, or adopting a root's cached manifest).
    pub fn set_catalog(&self, catalog: ActiveCatalog) {
        match self.catalog.write() {
            Ok(mut slot) => *slot = catalog,
            Err(poisoned) => *poisoned.into_inner() = catalog,
        }
    }
    pub fn runtime(&self) -> AppResult<Arc<RuntimeCtx>> {
        self.runtime
            .read()
            .ok()
            .and_then(|r| r.clone())
            .ok_or_else(AppError::not_configured)
    }
    /// Also (re)creates the supervisor and the DNS service for the new root, so a fresh
    /// install or a root switch always leaves `AppState` with both matching the current
    /// `RuntimeCtx`.
    ///
    /// Replacing an already-live supervisor here does **not** stop whatever services it was
    /// running — the old `Supervisor` (and its running child processes) is simply dropped from
    /// this slot. Only `commands::setup::setup_create_root` re-enters this mid-session (first
    /// run has nothing running yet, so this is moot there); anything else calling this on a
    /// configured `AppState` would leak the old supervisor's services.
    ///
    /// The old `DnsService` is softer but not free either: its server task ends a moment after
    /// the drop (that is when its shutdown channel goes with it) and the port comes back —
    /// unless something else still holds an `Arc` clone of it, in which case the server lives
    /// on until that clone is dropped too. And nothing restarts DNS after a root switch: the
    /// new service starts `Stopped`, exactly like the new supervisor's slots. Unreachable
    /// today for the same reason as above.
    pub fn set_runtime(&self, ctx: RuntimeCtx) {
        let ctx = Arc::new(ctx);
        // A root with a valid, newer cached online catalog starts on it; any other root starts on
        // the bundled one — never on what a previous root left active.
        self.set_catalog(
            catalog::load_cached(&ctx.paths, &self.bundled)
                .unwrap_or_else(|| ActiveCatalog::bundled(self.bundled.clone())),
        );
        if let Ok(mut slot) = self.runtime.write() {
            *slot = Some(ctx.clone());
        }
        if let Ok(mut sup) = self.supervisor.write() {
            *sup = Some(Supervisor::new(ctx.clone(), self.sink.clone()));
        }
        if let Ok(mut dns) = self.dns.write() {
            *dns = Some(DnsService::new(ctx, self.sink.clone()));
        }
    }
    /// Drops every handle that points at the root: the runtime, the supervisor and the DNS
    /// service, plus the in-flight install set (review I3).
    ///
    /// The guided uninstall calls this the moment `RemoveRoot` reports `Done`. Until then the
    /// app still holds an `Arc<ConfigStore>` whose path is `<root>/config/stackport.json`, and
    /// `ConfigStore::save` → `fsx::write_atomic_with_mode` begins with
    /// `create_dir_all(parent)` — so any toggle the user flips after the dialog closes would
    /// re-create the folder they were just told had been deleted. Afterwards every command that
    /// needs a runtime answers its existing `not_configured` error, which is the truth.
    ///
    /// The online catalog goes with the root its cache lived in; the bundled one takes over.
    ///
    /// `sites_ops` is deliberately untouched: it is not a handle on the root, and whatever is
    /// still running is serialised by it.
    pub fn clear_runtime(&self) {
        self.set_catalog(ActiveCatalog::bundled(self.bundled.clone()));
        if let Ok(mut slot) = self.runtime.write() {
            *slot = None;
        }
        if let Ok(mut sup) = self.supervisor.write() {
            *sup = None;
        }
        if let Ok(mut dns) = self.dns.write() {
            *dns = None;
        }
        if let Ok(mut installing) = self.installing.lock() {
            installing.clear();
        }
    }

    pub fn supervisor(&self) -> AppResult<Arc<Supervisor>> {
        self.supervisor
            .read()
            .ok()
            .and_then(|s| s.clone())
            .ok_or_else(AppError::not_configured)
    }
    pub fn dns(&self) -> AppResult<Arc<DnsService>> {
        self.dns
            .read()
            .ok()
            .and_then(|d| d.clone())
            .ok_or_else(AppError::not_configured)
    }
    /// The four handles an installer step needs, cloned out of the shared state.
    ///
    /// Triage row 57 listed this as a blocking read to move off the async runtime; it is not one.
    /// It takes the `runtime` read lock for the length of an `Option` clone and then clones a
    /// `PathBuf` and three reference-counted handles (`reqwest::Client` is itself an `Arc`
    /// inside). Nothing here touches the filesystem, so the ~forty async command bodies that call
    /// it keep calling it directly; `core/state_tests`' `install_ctx_is_reachable_from_a_blocking
    /// _task` pins the other half — the whole thing is `Send + 'static`, so a caller that *is*
    /// already inside `commands::blocking` can call it there too.
    pub fn install_ctx(&self) -> AppResult<InstallCtx> {
        let rt = self.runtime()?;
        Ok(InstallCtx {
            paths: rt.paths.clone(),
            config: rt.config.clone(),
            manifest: self.manifest(),
            http: self.http.clone(),
        })
    }
}

/// Reads the pointer file; returns None when StackPort has not been set up (or the root vanished).
pub fn bootstrap_runtime(pointer: &Path) -> AppResult<Option<RuntimeCtx>> {
    let Some(p) = load_pointer_from(pointer)? else {
        return Ok(None);
    };
    if !p.root_path.is_dir() {
        log::warn!("root folder missing: {}", p.root_path.display());
        return Ok(None);
    }
    let paths = Paths::new(&p.root_path);
    paths.ensure_layout()?;
    let config = Arc::new(ConfigStore::load_or_default(&paths)?);
    Ok(Some(RuntimeCtx { paths, config }))
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;

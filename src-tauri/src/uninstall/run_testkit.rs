use super::*;
use crate::core::config::ConfigStore;
use crate::core::events::RecordingSink;
use crate::core::paths::{Paths, APP_IDENTIFIER};
use crate::core::state::{AppState, RuntimeCtx};
use crate::installer::manifest::Manifest;
use crate::process::cmd::fake::{ok, FakeRunner};
use crate::services::registry::Registry;
use crate::services::runtime::{ServiceState, ServiceStatus};
use crate::uninstall::plan::{StepId, UninstallFacts};
use std::path::PathBuf;
use std::sync::Arc;

pub(super) struct Fixture {
    pub(super) _tmp: tempfile::TempDir,
    pub(super) state: AppState,
    pub(super) paths: Paths,
    pub(super) home: PathBuf,
    pub(super) resolver_dir: PathBuf,
    pub(super) app_support: PathBuf,
    pub(super) app_logs: PathBuf,
    /// The facts the plan was built from — the executor reads the resolver TLDs and the planned
    /// root back out of them, so a test can make them disagree with the machine on purpose.
    pub(super) facts: UninstallFacts,
    /// The DNS port the planted resolver file names, so a test can assert the exact `remove`
    /// argument vector the admin script would have been given.
    pub(super) dns_port: u16,
}

/// The scripted runner answers, with the stop step's orphan sweep in front of them.
///
/// `stop_everything` runs first and asks the runner (`pgrep`) whether a daemon of ours is still
/// up, so every other scripted answer sits behind that one. `ok("")` is an empty listing —
/// nothing running, nothing to stop, and no second sweep.
pub(super) fn runner_after_sweep(
    outputs: Vec<crate::core::errors::AppResult<crate::process::cmd::CmdOutput>>,
) -> Arc<FakeRunner> {
    let mut all = vec![ok("")];
    all.extend(outputs);
    Arc::new(FakeRunner::new(all))
}

pub(super) fn fixture(runner: Arc<FakeRunner>) -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("root"));
    paths.ensure_layout().unwrap();
    std::fs::create_dir_all(paths.www().join("acmestore")).unwrap();
    std::fs::write(paths.www().join("acmestore/artisan"), b"x").unwrap();
    std::fs::create_dir_all(paths.services().join("php")).unwrap();

    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join(".zshrc"), "# mine\n").unwrap();
    crate::shell::path::enable(&home, paths.root(), &paths.shell_backups()).unwrap();

    // A port of its own so a real StackPort running on 35353 is irrelevant to the test, and
    // the planted file names exactly that port — `resolver_state` then reads it as `Ok`.
    let dns_port = crate::dns::testkit::free_port();
    let resolver_dir = tmp.path().join("resolver");
    std::fs::create_dir_all(&resolver_dir).unwrap();
    std::fs::write(
        resolver_dir.join("test"),
        crate::dns::resolver::expected_content(dns_port),
    )
    .unwrap();

    // Spelled exactly as macOS spells them: the executor refuses a directory that is not
    // `<…>/Library/{Application Support,Logs}/com.aysimapos.stackport`.
    let app_support = home
        .join("Library")
        .join("Application Support")
        .join(APP_IDENTIFIER);
    std::fs::create_dir_all(&app_support).unwrap();
    std::fs::write(app_support.join("app.json"), "{}").unwrap();
    let app_logs = home.join("Library").join("Logs").join(APP_IDENTIFIER);
    std::fs::create_dir_all(&app_logs).unwrap();
    std::fs::write(app_logs.join("stackport.log"), "log").unwrap();

    let mut state = AppState::new(
        Arc::new(RecordingSink::default()),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().unwrap(),
    );
    state.runner = runner;
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    config.update(|c| c.ports.dns = dns_port).unwrap();
    state.set_runtime(RuntimeCtx {
        paths: paths.clone(),
        config,
    });

    let facts = UninstallFacts {
        root: paths.root().to_path_buf(),
        running_services: Vec::new(),
        resolver_tlds: vec!["test".into()],
        ca_present: false,
        firefox_policy: false,
        login_item_enabled: true,
        path_files: vec![home.join(".zshrc").display().to_string()],
        app_support: app_support.clone(),
        app_logs: app_logs.clone(),
        www_entries: 1,
    };

    Fixture {
        _tmp: tmp,
        state,
        paths,
        home,
        resolver_dir,
        app_support,
        app_logs,
        facts,
        dns_port,
    }
}

pub(super) fn ctx<'a>(
    f: &'a Fixture,
    login: &'a (dyn Fn() -> crate::core::errors::AppResult<()> + Sync),
) -> UninstallCtx<'a> {
    UninstallCtx {
        state: &f.state,
        facts: &f.facts,
        home: f.home.clone(),
        resolver_dir: f.resolver_dir.clone(),
        app_support: f.app_support.clone(),
        app_logs: f.app_logs.clone(),
        disable_login_item: login,
        log: &|_| {},
    }
}

pub(super) fn okay() -> impl Fn() -> crate::core::errors::AppResult<()> + Sync {
    || Ok(())
}

pub(super) fn result_for(results: &[StepResult], id: StepId) -> &StepResult {
    results.iter().find(|r| r.id == id).unwrap()
}

pub(super) fn status(id: &str, state: ServiceState) -> ServiceStatus {
    ServiceStatus {
        id: id.to_string(),
        name: id.to_string(),
        kind: "fake".into(),
        version: None,
        pending_version: None,
        state,
        pid: None,
        started_at: None,
        message: None,
        error: None,
        autostart: false,
        endpoint: None,
        restarts: 0,
        supports_reload: false,
    }
}

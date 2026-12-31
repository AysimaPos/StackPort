use super::tests::ctx;
use super::*;
use crate::process::cmd::CmdOutput;
use crate::process::testkit::DaemonGuard;
use std::sync::Arc;
use std::time::Duration;

/// Answers every system tool with an empty success: the lock test below runs a whole `trust_ca`,
/// whose keychain call and view step would otherwise reach `AppState`'s default `SystemRunner`
/// and talk to the developer's real keychain and Firefox preferences.
struct Silent;

impl CommandRunner for Silent {
    fn run(
        &self,
        _program: &str,
        _args: &[String],
        _stdin: Option<&[u8]>,
        _timeout: Duration,
    ) -> AppResult<CmdOutput> {
        Ok(CmdOutput {
            code: Some(0),
            stdout: String::new(),
            stderr: String::new(),
        })
    }
}

/// An `AppState` sharing `ctx`'s paths and config, with no running service and a runner that
/// never touches the real machine.
fn state_for(ctx: &InstallCtx) -> AppState {
    let mut state = AppState::new(
        Arc::new(crate::core::events::NullSink),
        ctx.manifest.clone(),
        Arc::new(crate::services::registry::Registry::default_registry()),
        ctx.http.clone(),
    );
    state.runner = Arc::new(Silent);
    if let Ok(mut slot) = state.runtime.write() {
        *slot = Some(Arc::new(crate::core::state::RuntimeCtx {
            paths: ctx.paths.clone(),
            config: ctx.config.clone(),
        }));
    }
    state
}

/// Review I1, the SSL door. `trust_ca_blocking` re-renders through `configure_all`, which reads
/// `sites.json` and prunes every site-owned file whose id is not in the list it read — so it
/// must not run next to a site mutation.
#[tokio::test(flavor = "multi_thread")]
async fn trusting_the_ca_waits_for_the_sites_lock() {
    let (_tmp, ctx) = ctx();
    let state = state_for(&ctx);

    let held = state.sites_ops.lock().await;
    let blocked = tokio::time::timeout(Duration::from_millis(250), trust_ca(&state)).await;

    assert!(
        blocked.is_err(),
        "the SSL page must wait for whatever mutation holds sites_ops"
    );
    assert!(
        !ctx.paths.ssl_ca_cert().exists(),
        "and it must not have written the CA while it waited"
    );
    drop(held);

    // Free again: the same call gets through. Only the CA is asserted — the view step afterwards
    // talks to `Silent`, whose answers are not the point.
    let _ = tokio::time::timeout(Duration::from_secs(10), trust_ca(&state)).await;
    assert!(ctx.paths.ssl_ca_cert().is_file());
}

/// A nginx that only counts. The supervisor runs `pre_reload` on every reload, so it doubles as
/// "how many times was nginx asked to pick up a new configuration"; the daemon itself is a
/// `sleep`, because the reload signal needs a live pid to go to.
struct CountingNginx {
    reloads: Arc<std::sync::atomic::AtomicUsize>,
}

impl crate::services::runtime::Runtime for CountingNginx {
    fn id(&self) -> String {
        crate::services::nginx::NGINX_ID.to_string()
    }
    fn display_name(&self) -> String {
        "Fake nginx".to_string()
    }
    fn kind(&self) -> &'static str {
        "fake"
    }
    fn version(&self) -> Option<String> {
        None
    }
    fn endpoint(&self, _: &crate::core::state::RuntimeCtx) -> Option<String> {
        None
    }
    fn dependencies(&self) -> Vec<String> {
        Vec::new()
    }
    fn preflight(&self, _: &crate::core::state::RuntimeCtx) -> AppResult<()> {
        Ok(())
    }
    fn spawn_spec(
        &self,
        ctx: &crate::core::state::RuntimeCtx,
    ) -> AppResult<crate::process::child::SpawnSpec> {
        Ok(crate::process::child::SpawnSpec {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "sleep 30".into()],
            env: Vec::new(),
            cwd: ctx.paths.root().to_path_buf(),
            log_path: ctx.paths.service_out_log(crate::services::nginx::NGINX_ID),
        })
    }
    fn health(&self, _: &crate::core::state::RuntimeCtx) -> crate::process::health::HealthCheck {
        crate::process::health::HealthCheck::PidAlive(0)
    }
    fn health_timeout(&self) -> Duration {
        Duration::from_secs(3)
    }
    fn stop_policy(&self) -> crate::services::runtime::StopPolicy {
        crate::services::runtime::StopPolicy {
            graceful: crate::process::signals::Signal::SIGQUIT,
            graceful_timeout: Duration::from_millis(300),
            term_timeout: Duration::from_millis(300),
        }
    }
    fn reload_signal(&self) -> Option<crate::process::signals::Signal> {
        Some(crate::process::signals::Signal::SIGHUP)
    }
    fn pre_reload(&self, _: &crate::core::state::RuntimeCtx) -> AppResult<()> {
        self.reloads
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
    fn config_files(&self, _: &crate::core::state::RuntimeCtx) -> Vec<std::path::PathBuf> {
        Vec::new()
    }
    fn log_files(&self, _: &crate::core::state::RuntimeCtx) -> Vec<std::path::PathBuf> {
        Vec::new()
    }
}

/// [`state_for`] plus a supervisor holding one running fake nginx, so the reload the SSL page
/// asks for has something to arrive at.
async fn state_with_running_nginx(
    ctx: &InstallCtx,
    reloads: Arc<std::sync::atomic::AtomicUsize>,
) -> AppState {
    let state = state_for(ctx);
    let rt = Arc::new(crate::core::state::RuntimeCtx {
        paths: ctx.paths.clone(),
        config: ctx.config.clone(),
    });
    let sup = crate::process::supervisor::Supervisor::with_instances(
        rt,
        Arc::new(crate::core::events::NullSink),
        vec![Arc::new(CountingNginx { reloads })],
    );
    sup.start(crate::services::nginx::NGINX_ID).await.unwrap();
    if let Ok(mut slot) = state.supervisor.write() {
        *slot = Some(sup);
    }
    state
}

/// Item 6: the render and the reload are one helper now. Trusting the CA writes a certificate,
/// so a running nginx has to be handed it — exactly once, not once per copy of the old
/// "render here, reload there" block.
#[tokio::test(flavor = "multi_thread")]
async fn trusting_the_ca_renders_and_reloads_through_the_shared_helper() {
    let (_tmp, ctx) = ctx();
    let reloads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let state = state_with_running_nginx(&ctx, reloads.clone()).await;
    // Before the assertions, so a red test never leaves the `sleep` behind.
    let _daemon = DaemonGuard(
        state
            .supervisor()
            .ok()
            .and_then(|sup| sup.status(crate::services::nginx::NGINX_ID))
            .and_then(|status| status.pid),
    );

    trust_ca(&state).await.unwrap();

    assert_eq!(
        reloads.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "one certificate change, one reload"
    );
    assert!(ctx.paths.ssl_ca_cert().is_file());
    if let Ok(sup) = state.supervisor() {
        sup.stop_all().await;
    }
}

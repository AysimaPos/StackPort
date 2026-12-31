use super::*;
use crate::core::events::RecordingSink;
use crate::core::state::RuntimeCtx;
use crate::installer::install::testkit::state_with_fake_php;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread")]
async fn an_uninstall_waits_for_the_sites_lock() {
    let (_tmp, state, paths) = state_with_fake_php();

    let held = state.sites_ops.lock().await;
    let blocked = tokio::time::timeout(
        Duration::from_millis(250),
        uninstall_package(&state, "php", "8.4.24", false),
    )
    .await;

    assert!(
        blocked.is_err(),
        "an uninstall must wait for whatever mutation holds sites_ops"
    );
    assert!(
        paths.service_dir("php", "8.4.24").is_dir(),
        "and it must not have removed the version while it waited"
    );
    drop(held);

    tokio::time::timeout(
        Duration::from_secs(10),
        uninstall_package(&state, "php", "8.4.24", false),
    )
    .await
    .expect("the door opens once the lock is free")
    .unwrap();
    assert!(!paths.service_dir("php", "8.4.24").exists());
}

// ---------------------------------------------------------------------------------------
// Fix round 1 — the uninstall guard's lock discipline (review C1, C2, I1) and an unknown
// free-space reading (review I2).
// ---------------------------------------------------------------------------------------

/// An "nginx" whose daemon is `/bin/sleep`: enough for the supervisor to report it `Running`, and
/// therefore enough for the closing `apply_nginx_if_running` to reach `Supervisor::reload` — the
/// call that takes the very `ops` mutex the uninstall guard holds. `pre_reload` counts, so a test
/// can tell whether that reload was actually attempted.
struct FakeNginx {
    reloads: Arc<std::sync::atomic::AtomicUsize>,
}

impl crate::services::runtime::Runtime for FakeNginx {
    fn id(&self) -> String {
        "nginx".into()
    }
    fn display_name(&self) -> String {
        "Sahte nginx".into()
    }
    fn kind(&self) -> &'static str {
        "web"
    }
    fn version(&self) -> Option<String> {
        None
    }
    fn endpoint(&self, _: &RuntimeCtx) -> Option<String> {
        None
    }
    fn dependencies(&self) -> Vec<String> {
        Vec::new()
    }
    fn preflight(&self, _: &RuntimeCtx) -> AppResult<()> {
        Ok(())
    }
    fn spawn_spec(&self, ctx: &RuntimeCtx) -> AppResult<crate::process::child::SpawnSpec> {
        Ok(crate::process::child::SpawnSpec {
            program: PathBuf::from("/bin/sleep"),
            args: vec!["30".into()],
            env: Vec::new(),
            cwd: ctx.paths.root().to_path_buf(),
            log_path: ctx.paths.service_out_log("nginx"),
        })
    }
    fn health(&self, _: &RuntimeCtx) -> crate::process::health::HealthCheck {
        crate::process::health::HealthCheck::PidAlive(0)
    }
    fn reload_signal(&self) -> Option<crate::process::signals::Signal> {
        Some(crate::process::signals::Signal::SIGHUP)
    }
    fn pre_reload(&self, _: &RuntimeCtx) -> AppResult<()> {
        self.reloads
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
    fn config_files(&self, _: &RuntimeCtx) -> Vec<PathBuf> {
        Vec::new()
    }
    fn log_files(&self, _: &RuntimeCtx) -> Vec<PathBuf> {
        Vec::new()
    }
}

/// Swaps the state's supervisor for one whose only instance is [`FakeNginx`], started and
/// `Running`. Returns the supervisor and its reload counter.
async fn with_running_fake_nginx(
    state: &AppState,
) -> (
    Arc<crate::process::supervisor::Supervisor>,
    Arc<std::sync::atomic::AtomicUsize>,
) {
    let reloads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let ctx = state.runtime().unwrap();
    // A fake whose daemon dies on the reload signal must not be restarted underneath the test.
    ctx.config
        .update(|c| c.restart_policy.enabled = false)
        .unwrap();
    let sup = crate::process::supervisor::Supervisor::with_instances(
        ctx,
        Arc::new(RecordingSink::default()),
        vec![Arc::new(FakeNginx {
            reloads: reloads.clone(),
        })],
    );
    sup.start("nginx").await.unwrap();
    assert_eq!(
        sup.status("nginx").map(|s| s.state),
        Some(crate::services::runtime::ServiceState::Running)
    );
    *state.supervisor.write().unwrap() = Some(sup.clone());
    (sup, reloads)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_uninstall_releases_the_supervisor_guard_before_the_reload_it_ends_with() {
    let (_tmp, state, paths) = state_with_fake_php();
    let (sup, reloads) = with_running_fake_nginx(&state).await;

    tokio::time::timeout(
        Duration::from_secs(20),
        uninstall_package(&state, "php", "8.4.24", false),
    )
    .await
    .expect("the uninstall must not still hold the ops lock its own reload needs")
    .unwrap();

    assert!(!paths.service_dir("php", "8.4.24").exists());
    assert_eq!(
        reloads.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "and the reload has to actually run once the guard is released"
    );
    let _ = sup.stop("nginx").await;
}

/// php-fpm reads the CA bundle's path when it loads its ini files. A pool that is not told keeps
/// the path of the bundle just removed, and every HTTPS request PHP makes fails until a restart.
#[tokio::test(flavor = "multi_thread")]
async fn removing_a_ca_bundle_reloads_a_running_php_fpm() {
    let (_tmp, state, paths) = state_with_fake_php();
    for version in ["2026-08-13", "2026-12-03"] {
        let dir = paths.service_dir("cacert", version);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("cacert.pem"), b"pem").unwrap();
        crate::services::traits::mark_installed(&dir).unwrap();
    }
    let ctx = state.runtime().unwrap();
    ctx.config
        .update(|c| c.restart_policy.enabled = false)
        .unwrap();
    let reloads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let sup = crate::process::supervisor::Supervisor::with_instances(
        ctx,
        Arc::new(RecordingSink::default()),
        vec![crate::services::testkit::fake_counting(
            "php-8.4",
            "sleep 30",
            reloads.clone(),
        )],
    );
    sup.start("php-8.4").await.unwrap();
    *state.supervisor.write().unwrap() = Some(sup.clone());

    uninstall_package(&state, "cacert", "2026-08-13", false)
        .await
        .unwrap();

    assert_eq!(reloads.load(std::sync::atomic::Ordering::SeqCst), 1);
    let _ = sup.stop("php-8.4").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_uninstall_takes_the_sites_lock_before_the_supervisor_lock() {
    let (_tmp, state, _paths) = state_with_fake_php();
    // Both locks held, by the two commands the review's deadlock scenario names. Taking the
    // supervisor lock first would make this a fast `Conflict`; taking `sites_ops` first — the
    // order `commands/sites.rs` and `uninstall/run.rs` use — makes it wait, and waiting on one
    // lock at a time is what keeps the cycle from forming.
    let supervisor_held = state
        .supervisor()
        .unwrap()
        .uninstall_guard("nginx", None, "0.0.0")
        .unwrap();
    let sites_held = state.sites_ops.lock().await;

    let raced = tokio::time::timeout(
        Duration::from_millis(250),
        uninstall_package(&state, "php", "8.4.24", false),
    )
    .await;

    assert!(
        raced.is_err(),
        "sites_ops comes first: {:?}",
        raced.map(|r| r.map(|_| ()))
    );
    drop(sites_held);
    drop(supervisor_held);
}

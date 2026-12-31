use super::tests::fake_nginx;
use super::*;
use crate::core::config::ConfigStore;
use crate::core::events::NullSink;
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::services::runtime::Runtime;
use crate::services::testkit::{fake_runtime, FakeRuntime};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// `Supervisor::with_instances` over one [`FakeRuntime`] per id, all sharing one reload
/// counter. The supervisor needs a real, writable root for pid/log files for as long as the
/// caller keeps using it, so the backing `TempDir` is handed back with it: binding it keeps
/// the root alive for the test and removes it again afterwards.
///
/// `healthy: false` gives fakes whose health check can never pass, so a start stays in
/// `Starting` for the whole (short) timeout and then fails — the only way to observe a service
/// mid-start from outside the supervisor, which is exactly the state both reload gates skip.
fn supervisor_with(
    ids: &[&str],
    healthy: bool,
) -> (Arc<Supervisor>, Arc<AtomicUsize>, tempfile::TempDir) {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::new(root.path());
    paths.ensure_layout().unwrap();
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    let rt_ctx = Arc::new(RuntimeCtx { paths, config });
    let reloads = Arc::new(AtomicUsize::new(0));
    let instances: Vec<Arc<dyn Runtime>> = ids
        .iter()
        .map(|id| {
            Arc::new(FakeRuntime {
                reloads: reloads.clone(),
                never_healthy: !healthy,
                health_timeout: match healthy {
                    true => Duration::from_secs(3),
                    false => Duration::from_secs(1),
                },
                ..fake_runtime(id, "sleep 30")
            }) as Arc<dyn Runtime>
        })
        .collect();
    let sup = Supervisor::with_instances(rt_ctx, Arc::new(NullSink), instances);
    (sup, reloads, root)
}

fn fake_supervisor_with(ids: &[&str]) -> (Arc<Supervisor>, Arc<AtomicUsize>, tempfile::TempDir) {
    supervisor_with(ids, true)
}

fn stalling_supervisor_with(
    ids: &[&str],
) -> (Arc<Supervisor>, Arc<AtomicUsize>, tempfile::TempDir) {
    supervisor_with(ids, false)
}

#[tokio::test(flavor = "multi_thread")]
async fn php_reload_only_touches_a_running_series() {
    let (sup, reloads, _root) = fake_supervisor_with(&["php-8.4"]);
    assert!(!reload_php_if_running(&sup, "8.4").await.unwrap());
    assert_eq!(reloads.load(std::sync::atomic::Ordering::SeqCst), 0);
    sup.start("php-8.4").await.unwrap();
    assert!(reload_php_if_running(&sup, "8.4").await.unwrap());
    assert_eq!(reloads.load(std::sync::atomic::Ordering::SeqCst), 1);
    sup.stop_all().await;
}

/// A fake nginx binary that accepts every `nginx -t`, planted over [`fake_nginx`]'s empty one.
pub(super) fn ok_nginx(paths: &Paths) -> PathBuf {
    fake_nginx(paths);
    let bin = paths.service_dir("nginx", "1.30.5").join("bin/nginx");
    std::fs::write(&bin, "#!/bin/sh\necho 'syntax is ok' >&2\n").unwrap();
    crate::core::fsx::set_mode(&bin, 0o755).unwrap();
    bin
}

/// Polls until `id`'s slot reports `Starting`, or gives up after two seconds.
async fn wait_until_starting(sup: &Arc<Supervisor>, id: &str) -> bool {
    for _ in 0..200 {
        if sup.status(id).map(|s| s.state) == Some(ServiceState::Starting) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

/// Pins today's nginx behaviour so a later "cleanup" cannot loosen it back to `is_running`
/// (which is true for `Starting` and `Stopping` too). Nothing is attempted and nothing is
/// recorded against the service: a mid-start nginx has no configuration to reload yet.
#[tokio::test(flavor = "multi_thread")]
async fn apply_nginx_if_running_skips_a_starting_service_without_a_warning() {
    let (sup, reloads, _root) = stalling_supervisor_with(&[NGINX_ID]);
    let starter = {
        let sup = sup.clone();
        tokio::spawn(async move {
            let _ = sup.start(NGINX_ID).await;
        })
    };
    assert!(
        wait_until_starting(&sup, NGINX_ID).await,
        "the fake never reached Starting"
    );

    assert!(!apply_nginx_if_running(&sup).await.unwrap());

    assert_eq!(reloads.load(Ordering::SeqCst), 0, "pre_reload never ran");
    assert_eq!(
        sup.status(NGINX_ID).and_then(|s| s.message),
        None,
        "a skip is not a warning: nothing is written onto the service card"
    );
    let _ = starter.await;
    sup.stop_all().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn apply_nginx_if_running_reloads_only_in_the_strict_running_state() {
    let (sup, reloads, _root) = fake_supervisor_with(&[NGINX_ID]);
    assert!(
        !apply_nginx_if_running(&sup).await.unwrap(),
        "stopped: nothing to reload"
    );
    sup.start(NGINX_ID).await.unwrap();

    assert!(apply_nginx_if_running(&sup).await.unwrap());

    assert_eq!(reloads.load(Ordering::SeqCst), 1);
    sup.stop_all().await;
}

/// The php half of the same rule (item 2): `is_running` counts `Starting` as running, so a pool
/// mid-start was sent a reload it cannot serve. Both gates now read the state once and test it
/// strictly, because a user who saves php.ini and nginx.conf in the same minute must not get two
/// different stories.
#[tokio::test(flavor = "multi_thread")]
async fn reload_php_if_running_skips_a_starting_pool_instead_of_reloading_it() {
    let (sup, reloads, _root) = stalling_supervisor_with(&["php-8.4"]);
    let starter = {
        let sup = sup.clone();
        tokio::spawn(async move {
            let _ = sup.start("php-8.4").await;
        })
    };
    assert!(
        wait_until_starting(&sup, "php-8.4").await,
        "the fake never reached Starting"
    );

    assert!(!reload_php_if_running(&sup, "8.4").await.unwrap());

    assert_eq!(reloads.load(Ordering::SeqCst), 0, "pre_reload never ran");
    let _ = starter.await;
    sup.stop_all().await;
}

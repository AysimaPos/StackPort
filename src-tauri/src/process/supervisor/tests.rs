use super::*;
// Explicit since the split (Plan 07): `mod.rs` no longer imports these, so `use super::*` no
// longer carries them into this file.
use super::harness::{generation_of, harness};
use crate::core::config::ConfigStore;
use crate::core::events::RecordingSink;
use crate::core::paths::Paths;
use crate::services::testkit::{
    fake, fake_counting, fake_failing_reload, fake_without_reload, mysqld,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

#[tokio::test(flavor = "multi_thread")]
async fn start_then_stop_a_daemon() {
    let (_tmp, sup, sink) = harness(false, vec![fake("svc", "sleep 30")]);
    let status = sup.start("svc").await.unwrap();
    assert_eq!(status.state, ServiceState::Running);
    let pid = status.pid.unwrap();
    assert!(crate::process::pidfile::is_alive(pid));
    assert!(sup.is_running("svc"));
    assert_eq!(sup.list().len(), 1);
    let err = sup.start("svc").await.unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::AlreadyRunning);
    let stopped = sup.stop("svc").await.unwrap();
    assert_eq!(stopped.state, ServiceState::Stopped);
    assert!(stopped.pid.is_none());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!crate::process::pidfile::is_alive(pid));
    let events = sink.events.lock().unwrap();
    let states: Vec<String> = events
        .iter()
        .filter(|(n, _)| n == crate::core::events::SERVICE_STATUS)
        .map(|(_, p)| p["state"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(states, vec!["starting", "running", "stopping", "stopped"]);
}

/// A monitor is only allowed to touch a slot while it still owns the current generation.
/// Settling a stop has to retire that generation on the spot: otherwise the monitor of the
/// process that just died is still "current" until the *next* `start_locked` bumps it, and in
/// that window it can delete the freshly written pid file of the new process and emit a
/// `stopped` that never happened.
#[tokio::test(flavor = "multi_thread")]
async fn a_settled_stop_retires_the_generation_its_monitor_holds() {
    let (_tmp, sup, sink) = harness(false, vec![fake("svc", "sleep 30")]);
    sup.start("svc").await.unwrap();
    let watched = generation_of(&sup, "svc");
    sup.stop("svc").await.unwrap();
    assert!(
        generation_of(&sup, "svc") > watched,
        "the stopped process's monitor must be stale the moment the stop settles"
    );

    // And the practical consequence: a restart's pid file survives the old monitor.
    let restarted = sup.start("svc").await.unwrap();
    let pid_file = sup.ctx().paths.service_pid_file("svc");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(pid_file.exists(), "a stale monitor must not remove it");
    assert_eq!(sup.status("svc").unwrap().state, ServiceState::Running);
    sup.stop("svc").await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!crate::process::pidfile::is_alive(restarted.pid.unwrap()));

    let events = sink.events.lock().unwrap();
    let states: Vec<String> = events
        .iter()
        .filter(|(n, _)| n == crate::core::events::SERVICE_STATUS)
        .map(|(_, p)| p["state"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(
        states,
        vec![
            "starting", "running", "stopping", "stopped", "starting", "running", "stopping",
            "stopped"
        ],
        "no spurious stop announcements"
    );
}

/// `configure_all` only writes files. A nginx that is already running keeps serving the
/// configuration it started with until it is told otherwise, so every install/uninstall has to
/// hand it the new one — and a nginx that is *not* running must not be poked at all.
#[tokio::test(flavor = "multi_thread")]
async fn a_running_nginx_is_reloaded_after_configuring_but_a_stopped_one_is_not() {
    let reloads = Arc::new(AtomicUsize::new(0));
    let (_tmp, sup, _sink) = harness(
        false,
        vec![fake_counting("nginx", "sleep 30", reloads.clone())],
    );

    let reloaded = crate::services::configure::apply_nginx_if_running(&sup)
        .await
        .unwrap();
    assert!(!reloaded, "nothing to reload before it has ever started");
    assert_eq!(
        reloads.load(Ordering::SeqCst),
        0,
        "a stopped nginx has nothing to reload"
    );

    sup.start("nginx").await.unwrap();
    let reloaded = crate::services::configure::apply_nginx_if_running(&sup)
        .await
        .unwrap();
    assert!(reloaded, "a running nginx must report that it reloaded");
    assert_eq!(
        reloads.load(Ordering::SeqCst),
        1,
        "a running nginx must be handed the freshly rendered configuration"
    );

    sup.stop("nginx").await.unwrap();
    let reloaded = crate::services::configure::apply_nginx_if_running(&sup)
        .await
        .unwrap();
    assert!(!reloaded, "a stopped nginx has nothing to reload either");
    assert_eq!(
        reloads.load(Ordering::SeqCst),
        1,
        "nothing more once it is stopped again"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_escalates_to_sigkill() {
    let (_tmp, sup, _sink) = harness(false, vec![fake("stubborn", "trap '' QUIT TERM; sleep 30")]);
    let status = sup.start("stubborn").await.unwrap();
    let pid = status.pid.unwrap();
    let t0 = std::time::Instant::now();
    let stopped = sup.stop("stubborn").await.unwrap();
    assert_eq!(stopped.state, ServiceState::Stopped);
    assert!(t0.elapsed() < Duration::from_secs(5));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!crate::process::pidfile::is_alive(pid));
}

/// `refresh` keeps a slot whose runtime is gone only while a live process still belongs to
/// it. A `Failed` php-8.3 that was then uninstalled has no process and nothing that could
/// start it again, so keeping it would pin a dead entry to the services list forever.
#[tokio::test(flavor = "multi_thread")]
async fn refresh_forgets_an_uninstalled_service_unless_it_is_still_live() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let php = |version: &str| {
        let dir = paths.service_dir("php", version);
        std::fs::create_dir_all(dir.join("sbin")).unwrap();
        std::fs::write(dir.join("sbin/php-fpm"), b"").unwrap();
        crate::services::traits::mark_installed(&dir).unwrap();
        dir
    };
    let failed_dir = php("8.3.33");
    let live_dir = php("8.4.24");
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    let ctx = Arc::new(RuntimeCtx {
        paths: paths.clone(),
        config,
    });
    let sup = Supervisor::new(ctx, Arc::new(RecordingSink::default()));
    assert!(sup.status("php-8.3").is_some() && sup.status("php-8.4").is_some());

    sup.set_state("php-8.3", ServiceState::Failed, Some("boom".into()), None);
    sup.set_state("php-8.4", ServiceState::Running, None, None);
    crate::core::fsx::remove_dir_if_exists(&failed_dir).unwrap();
    crate::core::fsx::remove_dir_if_exists(&live_dir).unwrap();
    sup.refresh();

    assert!(
        sup.status("php-8.3").is_none(),
        "a Failed slot of an uninstalled runtime must not linger: {:?}",
        sup.list()
    );
    assert!(
        sup.status("php-8.4").is_some(),
        "a still-running process must stay listed so it can be stopped"
    );
}

/// The UI hides the Reload button for a service that has no reload signal, so the status has
/// to carry that fact — a Reload button that can only ever fail is worse than no button.
#[test]
fn supports_reload_follows_the_runtimes_reload_signal() {
    let (_tmp, sup, _sink) = harness(
        false,
        vec![
            fake("hup", "sleep 30"),
            fake_without_reload("quiet", "sleep 30"),
        ],
    );
    assert!(sup.status("hup").unwrap().supports_reload);
    assert!(!sup.status("quiet").unwrap().supports_reload);
    // And a refresh over the existing slots keeps saying so.
    sup.refresh();
    assert!(sup.status("hup").unwrap().supports_reload);
    assert!(!sup.status("quiet").unwrap().supports_reload);
}

/// Installing 8.4.28 next to a running 8.4.24 replaces the runtime the *next* start uses; the
/// process that is serving is still 8.4.24. The card used to name the new version at once, so an
/// update that had not taken effect looked finished.
#[test]
fn a_live_service_keeps_the_version_it_was_started_with_until_it_stops() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    installed_nginx(&paths, "1.30.5");
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    let ctx = Arc::new(RuntimeCtx {
        paths: paths.clone(),
        config,
    });
    let sup = Supervisor::new(ctx, Arc::new(RecordingSink::default()));
    sup.set_state("nginx", ServiceState::Running, None, None);

    installed_nginx(&paths, "1.30.9");
    sup.refresh();

    let live = sup.status("nginx").unwrap();
    assert_eq!(live.version.as_deref(), Some("1.30.5"));
    assert_eq!(live.name, "Nginx 1.30.5");
    assert_eq!(live.pending_version.as_deref(), Some("1.30.9"));

    sup.set_state("nginx", ServiceState::Stopped, None, None);
    let stopped = sup.status("nginx").unwrap();
    assert_eq!(stopped.version.as_deref(), Some("1.30.9"));
    assert_eq!(stopped.name, "Nginx 1.30.9");
    assert_eq!(stopped.pending_version, None);
}

fn installed_nginx(paths: &Paths, version: &str) {
    let dir = paths.service_dir("nginx", version);
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(dir.join("bin/nginx"), b"").unwrap();
    crate::services::traits::mark_installed(&dir).unwrap();
}

/// Which mysqld the supervisor manages is the user's choice (`config.mysql.active_version`), not
/// simply the newest installed one: `runtime_instances` called the no-active variant, so a
/// machine with 8.0 selected and 8.4 also installed managed — and started, and pointed the shims
/// at — the wrong server.
#[test]
fn runtime_instances_registers_the_mysql_runtime_the_active_version_names() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    mysqld(&paths, "8.0.40");
    mysqld(&paths, "8.4.11");
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    config
        .update(|c| c.mysql.active_version = Some("8.0".into()))
        .unwrap();
    let ctx = Arc::new(RuntimeCtx { paths, config });

    let sup = Supervisor::new(ctx, Arc::new(RecordingSink::default()));

    let ids: Vec<String> = sup.list().into_iter().map(|s| s.id).collect();
    assert_eq!(ids, vec!["mysql-8.0".to_string()]);
    assert_eq!(
        sup.status("mysql-8.0").unwrap().version.as_deref(),
        Some("8.0.40")
    );
}

/// The setting can name a series that is no longer installed (the user removed it by hand, or an
/// uninstall lost the race to the config write). Falling back to the newest installed one keeps
/// MySQL manageable at all; the log line is what explains the surprise afterwards.
#[test]
fn an_active_version_naming_an_uninstalled_series_falls_back_to_the_newest() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    mysqld(&paths, "8.0.40");
    mysqld(&paths, "8.4.11");
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    config
        .update(|c| c.mysql.active_version = Some("5.7".into()))
        .unwrap();
    let ctx = Arc::new(RuntimeCtx { paths, config });

    let sup = Supervisor::new(ctx, Arc::new(RecordingSink::default()));

    let ids: Vec<String> = sup.list().into_iter().map(|s| s.id).collect();
    assert_eq!(
        ids,
        vec!["mysql-8.4".to_string()],
        "an uninstalled series is not a reason to manage no MySQL at all"
    );
}

/// `nginx -t` (or `php-fpm -t`) runs before the reload signal is sent. When it refuses, the
/// reload did not happen — and the card used to show a running service with no hint of why its
/// new configuration never took effect, because the error went to the caller and nowhere else.
#[tokio::test(flavor = "multi_thread")]
async fn a_reload_whose_pre_check_fails_records_the_message_on_the_slot_and_returns_the_error() {
    let (_tmp, sup, _sink) = harness(
        false,
        vec![fake_failing_reload(
            "web",
            "sleep 30",
            "Nginx yapılandırması geçersiz",
        )],
    );
    sup.start("web").await.unwrap();

    let err = sup.reload("web").await.unwrap_err();

    assert_eq!(err.message, "Nginx yapılandırması geçersiz");
    let status = sup.status("web").unwrap();
    assert_eq!(
        status.state,
        ServiceState::Running,
        "a refused reload does not mean the process died"
    );
    assert_eq!(
        status.message.as_deref(),
        Some("Nginx yapılandırması geçersiz")
    );
    sup.stop("web").await.unwrap();
}

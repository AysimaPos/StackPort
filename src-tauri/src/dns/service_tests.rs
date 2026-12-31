//! Tests for [`super::service`]: the DNS service's lifecycle, status and events.
use super::*;
use crate::core::config::ConfigStore;
use crate::core::errors::ErrorKind;
use crate::core::events::{RecordingSink, SERVICE_STATUS};
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::dns::server;
use crate::dns::testkit::{free_port, released};
use crate::services::runtime::ServiceState;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

pub(super) struct Harness {
    pub(super) _tmp: tempfile::TempDir,
    pub(super) dns: Arc<DnsService>,
    pub(super) sink: Arc<RecordingSink>,
    pub(super) config: Arc<ConfigStore>,
}

pub(super) fn harness(port: u16) -> Harness {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    config.update(|c| c.ports.dns = port).unwrap();
    let sink = Arc::new(RecordingSink::default());
    let ctx = Arc::new(RuntimeCtx {
        paths,
        config: config.clone(),
    });
    let dns = DnsService::new(ctx, sink.clone());
    Harness {
        _tmp: tmp,
        dns,
        sink,
        config,
    }
}

pub(super) fn announced(sink: &RecordingSink) -> Vec<serde_json::Value> {
    sink.events
        .lock()
        .unwrap()
        .iter()
        .filter(|(name, _)| name == SERVICE_STATUS)
        .map(|(_, payload)| payload.clone())
        .collect()
}

pub(super) fn ask(port: u16, host: &'static str) -> Option<Vec<IpAddr>> {
    server::probe(port, host)
}

/// Polls `predicate` until it holds or `deadline` elapses; returns whether it held. The
/// watcher runs on its own task, so a fixed sleep would either be flaky or slow.
pub(super) async fn wait_for(
    deadline: std::time::Duration,
    mut predicate: impl FnMut() -> bool,
) -> bool {
    let until = tokio::time::Instant::now() + deadline;
    loop {
        if predicate() {
            return true;
        }
        if tokio::time::Instant::now() >= until {
            return false;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn start_binds_answers_and_reports_running() {
    let port = free_port();
    let h = harness(port);

    let status = h.dns.start().await.unwrap();
    assert_eq!(status.id, DNS_ID);
    assert_eq!(status.name, DNS_NAME);
    assert_eq!(status.kind, DNS_KIND);
    assert_eq!(status.state, ServiceState::Running);
    assert_eq!(status.endpoint, Some(format!("127.0.0.1:{port}")));
    assert!(status.started_at.is_some(), "started_at is stamped");
    assert!(status.pid.is_none(), "an in-process service has no pid");
    assert!(!status.supports_reload);
    assert!(h.dns.is_running());

    let answers = tokio::task::spawn_blocking(move || ask(port, "x.test"))
        .await
        .unwrap();
    assert_eq!(answers, Some(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]));

    let events = announced(&h.sink);
    assert!(
        events
            .iter()
            .any(|p| p["id"] == "dns" && p["state"] == "starting"),
        "{events:?}"
    );
    let running = events
        .iter()
        .find(|p| p["id"] == "dns" && p["state"] == "running")
        .expect("a running service:status event");
    assert_eq!(running["supportsReload"], serde_json::Value::Bool(false));
    assert_eq!(running["endpoint"], format!("127.0.0.1:{port}"));

    h.dns.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_start_is_already_running() {
    let port = free_port();
    let h = harness(port);
    h.dns.start().await.unwrap();

    let err = h.dns.start().await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::AlreadyRunning);
    assert_eq!(err.message, format!("{DNS_NAME} zaten çalışıyor"));
    assert_eq!(
        h.dns.status().state,
        ServiceState::Running,
        "the refused start must not disturb the running server"
    );

    h.dns.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_frees_the_port_and_a_restart_works() {
    let port = free_port();
    let h = harness(port);
    h.dns.start().await.unwrap();

    let stopped = h.dns.stop().await.unwrap();
    assert_eq!(stopped.state, ServiceState::Stopped);
    assert!(stopped.started_at.is_none());
    assert!(!h.dns.is_running());
    released(port).await;
    let rebound = server::bind(port).await;
    assert!(
        rebound.is_ok(),
        "the port is free the moment stop() returns: {:?}",
        rebound.err()
    );
    drop(rebound);
    released(port).await;

    let err = h.dns.stop().await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotRunning);
    assert_eq!(err.message, format!("{DNS_NAME} çalışmıyor"));

    let restarted = h.dns.restart().await.unwrap();
    assert_eq!(
        restarted.state,
        ServiceState::Running,
        "restart from stopped"
    );
    let answers = tokio::task::spawn_blocking(move || ask(port, "x.test"))
        .await
        .unwrap();
    assert_eq!(answers, Some(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]));
    h.dns.stop().await.unwrap();
    assert_no_failure_announced(&h);
}

pub(super) fn assert_no_failure_announced(h: &Harness) {
    assert!(
        !announced(&h.sink).iter().any(|p| p["state"] == "failed"),
        "a stop the user asked for must never be announced as a failure"
    );
}

/// The supervisor turns a daemon that dies on its own into a Failed card; a DNS task that ends
/// without anybody asking has to be treated the same way. Aborting it through the handle the
/// service already keeps is the closest a test gets to `serve` panicking.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_task_that_ends_on_its_own_is_reported_as_failed() {
    let port = free_port();
    let h = harness(port);
    h.dns.start().await.unwrap();

    h.dns
        .running
        .lock()
        .unwrap()
        .as_ref()
        .expect("a running server")
        .abort
        .abort();

    let failed = wait_for(std::time::Duration::from_secs(5), || {
        h.dns.status().state == ServiceState::Failed
    })
    .await;
    assert!(failed, "status stayed {:?}", h.dns.status().state);
    let status = h.dns.status();
    assert_eq!(
        status.message.as_deref(),
        Some("Yerleşik DNS beklenmedik şekilde durdu")
    );
    assert_eq!(status.error.map(|e| e.kind), Some(ErrorKind::ProcessFailed));
    assert!(!h.dns.is_running());
    assert!(
        announced(&h.sink)
            .iter()
            .any(|p| p["id"] == "dns" && p["state"] == "failed"),
        "the card has to learn about it too"
    );

    // Stopping something that already died is not a stop.
    let err = h.dns.stop().await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotRunning);
    // And the port really was released with the task.
    released(port).await;
    let restarted = h.dns.start().await.unwrap();
    assert_eq!(restarted.state, ServiceState::Running);
    h.dns.stop().await.unwrap();
}

/// N1: the last thing `start_locked` does is write `Running`, and by then the watcher may
/// already have turned the card into `Failed` — the task can die between the healthy probe and
/// that write. The write is therefore only allowed while this start still owns the running
/// slot; otherwise the start reports the watcher's failure instead of a card that says Running
/// with nothing behind it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_final_running_write_only_lands_while_this_start_still_owns_the_slot() {
    let port = free_port();
    let h = harness(port);
    h.dns.start().await.unwrap();
    let generation = h
        .dns
        .running
        .lock()
        .unwrap()
        .as_ref()
        .expect("a running server")
        .generation;

    // A start that is no longer the current one may not write the card…
    assert!(h.dns.set_running_if_current(generation + 1).is_none());
    // …and the one that is, may.
    assert_eq!(
        h.dns
            .set_running_if_current(generation)
            .map(|s| s.state)
            .as_ref(),
        Some(&ServiceState::Running)
    );

    // Now let the task end on its own, so the watcher claims the slot and records the failure.
    h.dns
        .running
        .lock()
        .unwrap()
        .as_ref()
        .expect("a running server")
        .abort
        .abort();
    assert!(
        wait_for(std::time::Duration::from_secs(5), || {
            h.dns.status().state == ServiceState::Failed
        })
        .await,
        "status stayed {:?}",
        h.dns.status().state
    );

    assert!(
        h.dns.set_running_if_current(generation).is_none(),
        "the slot is the watcher's now"
    );
    assert_eq!(
        h.dns.status().state,
        ServiceState::Failed,
        "the failure must stand"
    );
    // And that is the failure the start would have handed back to its caller.
    let err = h.dns.watcher_failure().await;
    assert_eq!(err.kind, ErrorKind::ProcessFailed);
    assert_eq!(err.message, format!("{DNS_NAME} beklenmedik şekilde durdu"));
    assert!(!h.dns.is_running());
}

/// N1, the other half: if the watcher's own status write has not landed yet (it claims the slot
/// first and writes a moment later), the start still has to return *something* the user can act
/// on rather than wait forever.
#[tokio::test]
async fn a_start_that_loses_the_slot_falls_back_to_a_generic_failure() {
    let h = harness(free_port());

    let err = h.dns.watcher_failure().await;

    assert_eq!(err.kind, ErrorKind::ProcessFailed);
    assert_eq!(err.message, format!("{DNS_NAME} beklenmedik şekilde durdu"));
    assert!(err.hint.is_some(), "the user is told what to do about it");
}

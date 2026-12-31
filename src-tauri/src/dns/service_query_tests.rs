//! Tests for [`super::service`]: the DNS service's lifecycle, status and events.
use super::tests::{announced, ask, assert_no_failure_announced, harness, wait_for};
use super::*;
use crate::commands::services::apply_autostart;
use crate::core::config::{AppConfig, ConfigStore};
use crate::core::errors::ErrorKind;
use crate::core::events::SERVICE_STATUS;
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::dns::server;
use crate::dns::testkit::{free_port, released};
use crate::services::runtime::ServiceState;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_busy_port_fails_with_port_in_use_and_the_status_says_failed() {
    let port = free_port();
    let h = harness(port);
    let held = server::bind(port).await.unwrap();

    let err = h.dns.start().await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::PortInUse);
    assert!(err.message.contains(&port.to_string()), "{}", err.message);
    assert!(err.hint.is_some(), "the user is told what to do about it");
    let failed = h.dns.status();
    assert_eq!(failed.state, ServiceState::Failed);
    assert_eq!(failed.message.as_deref(), Some(err.message.as_str()));
    assert_eq!(failed.error.map(|e| e.kind), Some(ErrorKind::PortInUse));
    assert!(!h.dns.is_running());

    drop(held);
    released(port).await;
    let started = h.dns.start().await.unwrap();
    assert_eq!(started.state, ServiceState::Running);
    assert!(started.error.is_none(), "the old failure is cleared");
    h.dns.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_running_server_restarts_in_place() {
    let port = free_port();
    let h = harness(port);
    h.dns.start().await.unwrap();

    let again = match h.dns.restart().await {
        // Stop and bind are one call here, so a child that inherited the old socket can only be
        // waited for afterwards. A port this process kept is still a failure.
        Err(e) if e.kind == ErrorKind::PortInUse => {
            released(port).await;
            h.dns.start().await.unwrap()
        }
        restarted => {
            assert_no_failure_announced(&h);
            restarted.unwrap()
        }
    };

    assert_eq!(again.state, ServiceState::Running);
    h.dns.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tld_added_to_the_config_is_answered_without_a_restart() {
    let port = free_port();
    let h = harness(port);
    h.dns.start().await.unwrap();
    let before = tokio::task::spawn_blocking(move || ask(port, "shop.localdev"))
        .await
        .unwrap();
    assert_eq!(before, Some(Vec::new()), "refused while the tld is unknown");

    h.config
        .update(|c| c.tlds.push("localdev".to_string()))
        .unwrap();

    let after = tokio::task::spawn_blocking(move || ask(port, "shop.localdev"))
        .await
        .unwrap();
    assert_eq!(after, Some(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]));
    assert_eq!(
        h.dns.status().state,
        ServiceState::Running,
        "nothing was restarted"
    );
    h.dns.stop().await.unwrap();
}

#[test]
fn autostart_defaults_to_on_and_follows_the_config() {
    let mut config = AppConfig::default();
    assert!(
        autostart_enabled(&config),
        "an absent services.dns entry means on"
    );
    apply_autostart(&mut config, DNS_ID, false);
    assert!(!autostart_enabled(&config));
    apply_autostart(&mut config, DNS_ID, true);
    assert!(autostart_enabled(&config));

    let h = harness(free_port());
    assert!(h.dns.status().autostart, "the default reaches the status");
    h.config
        .update(|c| apply_autostart(c, DNS_ID, false))
        .unwrap();
    assert!(
        h.dns.status().autostart,
        "the status is a snapshot until it is refreshed"
    );
    assert!(!h.dns.refresh().autostart);
    assert!(!h.dns.status().autostart);
}

/// N1's residual: the `Running` event has to go out **while** the running slot is still locked.
/// Announcing after the lock is released leaves a window in which the watcher can claim the
/// slot, write `Failed` and emit it, after which the stale `Running` event follows — and the
/// services store upserts events blindly, so the card would settle on Running for a server that
/// is already gone.
///
/// Whether the slot is held during the emit is the only observable difference between the two
/// orders, so the sink is what asserts it: it probes the lock the moment a `running` payload
/// arrives.
#[derive(Default)]
struct SlotProbeSink {
    service: std::sync::Mutex<Option<std::sync::Weak<DnsService>>>,
    events: std::sync::Mutex<Vec<(String, serde_json::Value)>>,
    /// `Some(true)` once a `running` event was emitted while the slot was locked.
    slot_locked_on_running: std::sync::Mutex<Option<bool>>,
}

impl SlotProbeSink {
    fn watch(&self, service: &Arc<DnsService>) {
        if let Ok(mut slot) = self.service.lock() {
            *slot = Some(Arc::downgrade(service));
        }
    }

    fn running_events(&self) -> usize {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, payload)| {
                name == SERVICE_STATUS && payload["id"] == "dns" && payload["state"] == "running"
            })
            .count()
    }
}

impl crate::core::events::EventSink for SlotProbeSink {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        if event == SERVICE_STATUS && payload["state"] == "running" {
            let service = self.service.lock().unwrap().clone();
            if let Some(service) = service.and_then(|weak| weak.upgrade()) {
                // From another thread: `std::sync::Mutex` is not reentrant, and this emit runs
                // on the very thread that may be holding the slot.
                let locked = std::thread::spawn(move || service.running.try_lock().is_err())
                    .join()
                    .unwrap_or(false);
                *self.slot_locked_on_running.lock().unwrap() = Some(locked);
            }
        }
        self.events
            .lock()
            .unwrap()
            .push((event.to_string(), payload));
    }
}

fn probed_harness(port: u16) -> (tempfile::TempDir, Arc<DnsService>, Arc<SlotProbeSink>) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    config.update(|c| c.ports.dns = port).unwrap();
    let sink = Arc::new(SlotProbeSink::default());
    let ctx = Arc::new(RuntimeCtx { paths, config });
    let dns = DnsService::new(ctx, sink.clone());
    sink.watch(&dns);
    (tmp, dns, sink)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_running_event_goes_out_while_the_slot_is_still_held() {
    let (_tmp, dns, sink) = probed_harness(free_port());

    dns.start().await.unwrap();

    assert_eq!(
        *sink.slot_locked_on_running.lock().unwrap(),
        Some(true),
        "a watcher racing the final write must not be able to claim the slot, write Failed and \
         emit it before the Running event has gone out"
    );
    dns.stop().await.unwrap();
}

/// The consequence for the event stream: the watcher's `Failed` can only ever follow the
/// start's `Running`, and a start that lost its slot to the watcher announces nothing at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_event_order_follows_the_status_order() {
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

    assert!(h.dns.set_running_if_current(generation).is_some());
    // The watcher path for that same generation: the task ends on its own, the watcher claims
    // the slot and records the failure.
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

    let states: Vec<String> = announced(&h.sink)
        .iter()
        .filter(|p| p["id"] == "dns")
        .filter_map(|p| p["state"].as_str().map(str::to_string))
        .collect();
    let last_running = states.iter().rposition(|s| s == "running");
    let first_failed = states.iter().position(|s| s == "failed");
    assert!(
        first_failed.is_some(),
        "the watcher announced nothing: {states:?}"
    );
    assert!(
        last_running < first_failed,
        "running has to be announced before the watcher's failure: {states:?}"
    );

    // And a start that finds the slot gone announces nothing: no stale `running` event.
    let (_tmp, dns, sink) = probed_harness(free_port());
    dns.start().await.unwrap();
    let generation = dns
        .running
        .lock()
        .unwrap()
        .as_ref()
        .expect("a running server")
        .generation;
    let running = dns.claim(Some(generation)).expect("the slot");
    dns.shutdown(running).await;
    let before = sink.running_events();
    assert!(dns.set_running_if_current(generation).is_none());
    assert_eq!(sink.running_events(), before);
}

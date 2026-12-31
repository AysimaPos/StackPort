use super::*;
// Explicit since the split (Plan 07): `mod.rs` no longer imports these, so `use super::*` no
// longer carries them into this file.
use super::harness::{harness, wait_for};
use crate::core::errors::AppResult;
use crate::services::testkit::{fake, fake_dep, fake_term};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

#[tokio::test(flavor = "multi_thread")]
async fn unexpected_exit_triggers_restart_policy() {
    let (_tmp, sup, _sink) = harness(true, vec![fake("flaky", "sleep 0.4")]);
    sup.start("flaky").await.unwrap();
    let observed = wait_for(Duration::from_secs(15), || {
        sup.status("flaky")
            .map(|s| s.restarts >= 1)
            .unwrap_or(false)
    })
    .await;
    let status = sup.status("flaky").unwrap();
    assert!(observed && status.restarts >= 1, "{status:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn manual_stop_during_restart_backoff_cancels_the_pending_restart() {
    let (_tmp, sup, _sink) = harness(true, vec![fake("flaky", "sleep 0.4")]);
    sup.start("flaky").await.unwrap();
    // Let it crash and settle into its restart backoff (1s for attempt 1).
    let crashed = wait_for(Duration::from_secs(10), || {
        sup.status("flaky")
            .map(|s| s.state == ServiceState::Failed)
            .unwrap_or(false)
    })
    .await;
    assert!(
        crashed,
        "should have crashed and be waiting out its restart backoff by now: {:?}",
        sup.status("flaky")
    );
    let stopped = sup.stop("flaky").await.unwrap();
    assert_eq!(stopped.state, ServiceState::Stopped);
    // The scheduled restart would fire around 1s after the crash. Nothing announces "it did
    // not happen", so watch for the violation instead: this returns the moment the slot
    // leaves Stopped, and otherwise spends the whole window confirming it never did.
    let restarted = wait_for(Duration::from_secs(3), || {
        sup.status("flaky")
            .map(|s| s.state != ServiceState::Stopped)
            .unwrap_or(false)
    })
    .await;
    let status = sup.status("flaky").unwrap();
    assert!(
        !restarted,
        "a manual stop during the backoff must cancel the pending automatic restart: {status:?}"
    );
    assert_eq!(status.state, ServiceState::Stopped);
    assert!(status.pid.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn start_all_honours_autostart_and_stop_all_stops_everything() {
    let (_tmp, sup, sink) = harness(
        false,
        vec![
            fake("a", "sleep 30"),
            fake("b", "sleep 30"),
            fake_dep("c", "sleep 30", &["a", "b"]),
        ],
    );
    sup.ctx()
        .config
        .update(|c| {
            c.services.entry("a".into()).or_default().autostart = true;
        })
        .unwrap();
    let results = sup.start_all(true).await;
    assert_eq!(results.len(), 1);
    assert_eq!(sup.status("a").unwrap().state, ServiceState::Running);
    assert_eq!(sup.status("b").unwrap().state, ServiceState::Stopped);
    sup.start("b").await.unwrap();
    sup.start("c").await.unwrap();
    sup.stop_all().await;
    assert!(sup.list().iter().all(|s| s.state == ServiceState::Stopped));
    let stop_order: Vec<String> = sink
        .events
        .lock()
        .unwrap()
        .iter()
        .filter(|(n, p)| {
            n == crate::core::events::SERVICE_STATUS && p["state"].as_str() == Some("stopping")
        })
        .map(|(_, p)| p["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        stop_order,
        vec!["c", "b", "a"],
        "dependents must stop before the services they depend on"
    );
}

/// mysqld may use all of its 60 s SIGTERM wait to shut down cleanly. Quitting must give each
/// service that much: a shared global budget smaller than a slow service's shutdown SIGKILLs it
/// mid-shutdown (InnoDB crash recovery at the next start) and leaves nothing for the rest.
#[tokio::test(flavor = "multi_thread")]
async fn stop_all_lets_a_slow_graceful_shutdown_run_to_completion() {
    let (tmp, sup, _sink) = harness(
        false,
        vec![fake_term(
            "db",
            "trap 'sleep 1.5; echo clean > shutdown.marker; exit 0' TERM; \
             while :; do sleep 0.1; done",
            Duration::from_secs(5),
        )],
    );
    sup.start("db").await.unwrap();
    sup.stop_all().await;
    assert_eq!(sup.status("db").unwrap().state, ServiceState::Stopped);
    assert!(
        tmp.path().join("shutdown.marker").exists(),
        "the graceful shutdown must finish, not be SIGKILLed halfway"
    );
}

/// What the quit path waits for is a property of the **registry**, not of what happens to be
/// running at the instant it is asked (Plan 07): a service that is mid-`Starting` when the quit
/// begins still has to fit inside the budget, and a budget that grew and shrank with the running
/// set would have given that start nothing at all. See `stop_tests.rs` for the arithmetic.
#[tokio::test(flavor = "multi_thread")]
async fn the_shutdown_budget_does_not_depend_on_what_happens_to_be_running() {
    let (_tmp, sup, _sink) = harness(
        false,
        vec![
            fake_term("db", "sleep 30", Duration::from_secs(5)),
            fake("web", "sleep 30"),
        ],
    );
    // db: 5 s graceful + 300 ms SIGTERM + 2 s SIGKILL wait + 1 s margin = 8.3 s
    // web: 300 ms + 300 ms + 2 s + 1 s = 3.6 s; plus the longest health timeout (3 s).
    let registry = Duration::from_millis(8_300 + 3_600) + Duration::from_secs(3);
    assert_eq!(sup.shutdown_budget(), registry, "nothing runs yet");
    sup.start("db").await.unwrap();
    assert_eq!(sup.shutdown_budget(), registry);
    sup.start("web").await.unwrap();
    assert_eq!(sup.shutdown_budget(), registry);
    sup.stop_all().await;
    assert_eq!(sup.shutdown_budget(), registry, "nothing runs any more");
}

/// Task 4's password reset starts a one-shot `mysqld --skip-grant-tables` of its own. It may only
/// do that while the supervisor's own mysqld is down **and** cannot come up underneath it, so the
/// closure runs with the `ops` lock held and the slot verified `Stopped`.
#[tokio::test(flavor = "multi_thread")]
async fn run_while_stopped_refuses_while_the_service_runs_and_runs_the_closure_once_it_is_stopped()
{
    let (_tmp, sup, _sink) = harness(false, vec![fake("db", "sleep 30")]);
    let ran = Arc::new(AtomicUsize::new(0));
    sup.start("db").await.unwrap();

    let err = sup
        .run_while_stopped("db", || {
            ran.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
        .unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::Conflict);
    assert_eq!(
        ran.load(Ordering::SeqCst),
        0,
        "the closure must not run while the service is up"
    );

    sup.stop("db").await.unwrap();
    sup.run_while_stopped("db", || {
        ran.fetch_add(1, Ordering::SeqCst);
        Ok(())
    })
    .unwrap();
    assert_eq!(ran.load(Ordering::SeqCst), 1, "exactly once");

    // And a second call while the first still holds the lock does not interleave with it.
    let inner = sup.clone();
    sup.run_while_stopped("db", || {
        let err = inner
            .run_while_stopped("db", || {
                ran.fetch_add(1, Ordering::SeqCst);
                Ok(())
            })
            .unwrap_err();
        assert_eq!(err.kind, crate::core::errors::ErrorKind::Conflict);
        Ok(())
    })
    .unwrap();
    assert_eq!(ran.load(Ordering::SeqCst), 1, "nothing interleaved");
}

/// The lock is released by a `Drop` guard rather than by a line at the end of the function: a
/// closure that panics must not wedge every later start, stop and reset.
#[tokio::test(flavor = "multi_thread")]
async fn run_while_stopped_releases_the_lock_when_the_closure_panics() {
    let (_tmp, sup, _sink) = harness(false, vec![fake("db", "sleep 30")]);

    let boom = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = sup.run_while_stopped("db", || -> AppResult<()> { panic!("boom") });
    }));

    assert!(boom.is_err(), "the panic reaches the caller");
    sup.run_while_stopped("db", || Ok(()))
        .expect("the ops lock survived the panic");
    sup.start("db").await.unwrap();
    sup.stop("db").await.unwrap();
}

/// Task 2 holds this for the whole of an uninstall (`installer::remove::uninstall_package`), so
/// nothing can start the version it is deleting halfway through — the window the check-then-act
/// guard in the installer left open.
#[tokio::test(flavor = "multi_thread")]
async fn an_uninstall_guard_refuses_while_any_version_of_the_series_runs_and_allows_once_it_stops()
{
    let (_tmp, sup, _sink) = harness(false, vec![fake("php-8.4", "sleep 30")]);
    sup.start("php-8.4").await.unwrap();

    let err = sup
        .uninstall_guard("php", Some("8.4"), "0.0.0")
        .unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::Conflict);
    assert!(err.message.contains("php-8.4"), "{}", err.message);
    // Another series of the same package is not this one's business.
    sup.uninstall_guard("php", Some("8.3"), "0.0.0")
        .expect("8.3 is not running");

    sup.stop("php-8.4").await.unwrap();
    let guard = sup.uninstall_guard("php", Some("8.4"), "0.0.0").unwrap();
    let raced = tokio::time::timeout(Duration::from_millis(300), sup.start("php-8.4")).await;
    assert!(
        raced.is_err(),
        "the guard holds the ops lock for as long as it lives"
    );
    drop(guard);
    sup.start("php-8.4").await.unwrap();
    sup.stop("php-8.4").await.unwrap();
}

/// Controller ruling (Plan 07 Task 3 addendum): `Failed` is not "running". A mysqld that died is
/// exactly when the root password has to be reset, and the process behind a `Failed` slot has
/// already been reaped by whoever set that state — refusing there would lock the user out of the
/// one repair that still works.
#[tokio::test(flavor = "multi_thread")]
async fn run_while_stopped_runs_when_the_service_failed() {
    let (_tmp, sup, _sink) = harness(false, vec![fake("db", "sleep 30")]);
    sup.set_state(
        "db",
        ServiceState::Failed,
        Some("çıkış kodu 1".into()),
        None,
    );
    let ran = Arc::new(AtomicUsize::new(0));

    sup.run_while_stopped("db", || {
        ran.fetch_add(1, Ordering::SeqCst);
        Ok(())
    })
    .expect("a failed service is a stopped one");

    assert_eq!(ran.load(Ordering::SeqCst), 1);
    assert_eq!(
        sup.status("db").unwrap().state,
        ServiceState::Failed,
        "and running the closure does not change the slot"
    );
}

/// Review Minor 5: `Some("")` used to match neither the runtime id the pair names nor the sibling
/// rule, so the guard was handed out while php-8.4 was running. Not reachable through today's
/// callers (a series comes from version parsing), which is exactly why it has to be pinned.
#[tokio::test(flavor = "multi_thread")]
async fn an_uninstall_guard_with_an_empty_series_still_sees_the_running_runtime() {
    let (_tmp, sup, _sink) = harness(false, vec![fake("php-8.4", "sleep 30")]);
    sup.start("php-8.4").await.unwrap();

    let err = sup.uninstall_guard("php", Some(""), "0.0.0").unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::Conflict);
    assert!(err.message.contains("php-8.4"), "{}", err.message);
    sup.stop("php-8.4").await.unwrap();
    sup.uninstall_guard("php", Some(""), "0.0.0")
        .expect("and it allows once nothing of that package runs");
}

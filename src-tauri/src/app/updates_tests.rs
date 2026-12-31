use super::*;
use crate::core::events::RecordingSink;
use crate::installer::catalog::testkit::{remote_manifest, state_over};
use std::sync::Arc;

fn state(root: &std::path::Path, setup_completed: bool) -> AppState {
    let state = state_over(root, Arc::new(RecordingSink::default()));
    state
        .runtime()
        .unwrap()
        .config
        .update(|c| c.setup.completed = setup_completed)
        .unwrap();
    state
}

/// A server that has a newer list, and how often it expects to be asked for it.
async fn server(times: usize) -> (mockito::ServerGuard, mockito::Mock, String) {
    let mut server = mockito::Server::new_async().await;
    let mock = server
        .mock("GET", "/manifest.json")
        .with_body(serde_json::to_vec(&remote_manifest()).unwrap())
        .expect(times)
        .create_async()
        .await;
    let url = format!("{}/manifest.json", server.url());
    (server, mock, url)
}

#[tokio::test]
async fn a_newer_list_is_adopted_and_the_next_check_is_hours_away() {
    let (_server, mock, url) = server(1).await;
    let tmp = tempfile::tempdir().unwrap();
    let state = state(tmp.path(), true);

    assert_eq!(check(&state, &url).await, CHECK_EVERY);

    mock.assert_async().await;
    assert!(state.manifest().version("php", "9.9.9").is_some());
}

/// The wizard works through the list it shows; swapping it underneath would make it ask for
/// versions that are gone.
#[tokio::test]
async fn nothing_is_fetched_before_setup_is_complete() {
    let (_server, mock, url) = server(0).await;
    let tmp = tempfile::tempdir().unwrap();
    let state = state(tmp.path(), false);

    assert_eq!(check(&state, &url).await, RETRY_AFTER);

    mock.assert_async().await;
    assert!(state.manifest().version("php", "9.9.9").is_none());
}

#[tokio::test]
async fn a_failed_check_keeps_the_list_and_comes_back_sooner() {
    let mut server = mockito::Server::new_async().await;
    let mock = server
        .mock("GET", "/manifest.json")
        .with_status(503)
        .create_async()
        .await;
    let tmp = tempfile::tempdir().unwrap();
    let state = state(tmp.path(), true);
    let before = state.manifest().revision;

    let wait = check(&state, &format!("{}/manifest.json", server.url())).await;

    mock.assert_async().await;
    assert_eq!(wait, RETRY_AFTER);
    assert_eq!(state.manifest().revision, before);
}

/// Timers stand still while the Mac sleeps, so the wait is measured on the clock.
#[test]
fn the_wait_is_measured_on_the_clock() {
    let then = SystemTime::now();
    let hour = Duration::from_secs(3600);
    assert_eq!(
        remaining(then, CHECK_EVERY, then + hour),
        CHECK_EVERY - hour
    );
    assert_eq!(
        remaining(then, CHECK_EVERY, then + 10 * hour),
        Duration::ZERO
    );
    // A clock that was set back must not postpone the check for as long as it was wrong.
    assert_eq!(remaining(then, CHECK_EVERY, then - hour), Duration::ZERO);
}

/// The first check of an app that was set up before series were announced.
#[tokio::test]
async fn the_first_check_records_what_the_app_was_built_with() {
    let (_server, _mock, url) = server(1).await;
    let tmp = tempfile::tempdir().unwrap();
    let state = state(tmp.path(), true);

    check(&state, &url).await;

    let seen = state.runtime().unwrap().config.get().seen_series;
    let seen = seen.expect("a baseline");
    assert!(seen["php"].contains("8.4"));
    assert!(!seen["php"].contains("9.9"), "that one is news");
}

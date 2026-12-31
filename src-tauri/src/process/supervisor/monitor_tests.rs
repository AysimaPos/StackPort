use std::time::Duration;

use crate::process::supervisor::harness::{generation_of, harness, states_of, wait_for};
use crate::services::runtime::ServiceState;
use crate::services::testkit::fake;

/// A monitor may only act on the slot it was started for. The check used to be "is this still the
/// current generation?" followed by an unconditional settle, and a start that raced in between
/// those two steps had its brand-new `Running` overwritten with the previous process's `Stopped`.
/// The comparison and the mutation now happen under one `slots` lock, so the start wins.
#[tokio::test(flavor = "multi_thread")]
async fn a_settle_is_skipped_when_the_generation_moved() {
    let (_tmp, sup, _sink) = harness(false, vec![fake("svc", "sleep 2")]);
    sup.start("svc").await.unwrap();
    let watched = generation_of(&sup, "svc");

    assert!(
        sup.settle_stopped_if_generation("svc", watched - 1)
            .is_none(),
        "a monitor holding a retired generation changes nothing"
    );
    assert_eq!(sup.status("svc").unwrap().state, ServiceState::Running);
    assert_eq!(
        generation_of(&sup, "svc"),
        watched,
        "and it does not retire the live generation either"
    );

    let settled = sup
        .settle_stopped_if_generation("svc", watched)
        .expect("the monitor that owns the slot settles it");
    assert_eq!(settled.state, ServiceState::Stopped);
    assert!(
        generation_of(&sup, "svc") > watched,
        "settling retires the generation in the same breath"
    );
}

/// One exit, one announcement. The monitor reconciles the slot and the restart policy in the same
/// task, and every path through it has to end in exactly one `service:status` — a second one for
/// the same transition would show up in the UI as a service that failed twice.
#[tokio::test(flavor = "multi_thread")]
async fn the_monitor_emits_at_most_one_status_for_one_exit() {
    let (_tmp, sup, sink) = harness(false, vec![fake("blip", "sleep 0.3")]);
    sup.start("blip").await.unwrap();

    let failed = wait_for(Duration::from_secs(10), || {
        sup.status("blip")
            .map(|s| s.state == ServiceState::Failed)
            .unwrap_or(false)
    })
    .await;

    assert!(failed, "{:?}", sup.status("blip"));
    // Long enough for a second, duplicate announcement to have arrived if one were coming.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        states_of(&sink, "blip"),
        vec!["starting", "running", "failed"]
    );
}

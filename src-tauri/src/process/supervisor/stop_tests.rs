use std::sync::Arc;
use std::time::Duration;

use crate::core::errors::ErrorKind;
use crate::process::signals::Signal;
use crate::process::supervisor::harness::{generation_of, harness_with, pretend_running};
use crate::process::supervisor::signalseam::{RecordingSignals, Signals};
use crate::services::runtime::{ServiceState, StopPolicy};
use crate::services::testkit::{fake, fake_never_healthy, fake_term};

/// A pid nothing on this machine is: every signal in these tests goes to the recording seam, so
/// the number only has to be stable, never real.
const PID: u32 = 424_242;
const OTHER_PID: u32 = 525_252;

fn recording(survives: usize) -> Arc<RecordingSignals> {
    RecordingSignals::surviving(survives)
}

fn seam(signals: &Arc<RecordingSignals>) -> Arc<dyn Signals> {
    signals.clone()
}

/// The whole escalation, in order, against a daemon that ignores everything but SIGKILL. Watching
/// it through the seam is what makes this provable without spawning something that traps signals.
#[tokio::test(flavor = "multi_thread")]
async fn a_process_that_survives_sigterm_is_escalated_to_sigkill() {
    let signals = recording(3);
    let (_tmp, sup, _sink) = harness_with(false, vec![fake("stubborn", "")], seam(&signals));
    pretend_running(&sup, "stubborn", PID);

    let stopped = sup.stop("stubborn").await.unwrap();

    assert_eq!(stopped.state, ServiceState::Stopped);
    assert_eq!(
        signals.signals_for(PID),
        vec![Signal::SIGQUIT, Signal::SIGTERM, Signal::SIGKILL],
        "the policy's graceful signal, then SIGTERM, then SIGKILL"
    );
}

/// The escalation stops at the first observed exit. Nothing may fire into the pid afterwards: the
/// kernel is free to hand that number to an unrelated process the instant it is free, and a late
/// SIGKILL would then land on a stranger.
#[tokio::test(flavor = "multi_thread")]
async fn a_process_that_exits_on_the_first_signal_is_never_sent_sigkill() {
    let signals = recording(1);
    let (_tmp, sup, _sink) = harness_with(false, vec![fake("polite", "")], seam(&signals));
    pretend_running(&sup, "polite", PID);

    let stopped = sup.stop("polite").await.unwrap();

    assert_eq!(stopped.state, ServiceState::Stopped);
    assert_eq!(signals.signals_for(PID), vec![Signal::SIGQUIT]);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        signals.signals_for(PID),
        vec![Signal::SIGQUIT],
        "nothing left over from the stop fires later"
    );
}

/// "Tümünü durdur" must not quietly cancel a restart the policy already scheduled: a `Failed`
/// slot's pending restart is cancelled by its generation moving, and settling it here would move
/// it. The quit path stops everything unconditionally through `stop_locked`, not through this,
/// so nothing depends on `stop_all` being the broader of the two.
#[tokio::test(flavor = "multi_thread")]
async fn stop_all_leaves_a_failed_slot_alone() {
    let signals = recording(1);
    let (_tmp, sup, _sink) = harness_with(
        false,
        vec![fake("up", ""), fake("bad", ""), fake("down", "")],
        seam(&signals),
    );
    pretend_running(&sup, "up", PID);
    sup.set_state("bad", ServiceState::Failed, Some("boom".into()), None);
    // A pid on a Failed slot is not something the supervisor ever records; it is here so that a
    // widened predicate would leave a trace to assert on.
    sup.mutate("bad", |slot| slot.status.pid = Some(OTHER_PID));
    let generation = generation_of(&sup, "bad");

    sup.stop_all().await;

    assert_eq!(sup.status("bad").unwrap().state, ServiceState::Failed);
    assert_eq!(
        generation_of(&sup, "bad"),
        generation,
        "the generation a pending restart re-checks must not move"
    );
    assert!(
        signals.signals_for(OTHER_PID).is_empty(),
        "nothing is signalled for a slot whose process is already gone"
    );
    assert_eq!(sup.status("up").unwrap().state, ServiceState::Stopped);
    assert_eq!(signals.signals_for(PID), vec![Signal::SIGQUIT]);
    assert_eq!(sup.status("down").unwrap().state, ServiceState::Stopped);
}

/// A start that runs out of health timeout used to be given a flat 500 ms between SIGTERM and
/// SIGKILL, whatever the service was: mysqld, whose own policy allows 60 s for a clean shutdown,
/// was SIGKILLed half a second in — straight into InnoDB crash recovery at the next start. The
/// timeout path now walks the same escalation a normal stop does.
#[tokio::test(flavor = "multi_thread")]
async fn the_health_timeout_stop_uses_the_services_own_budget_not_500_ms() {
    let signals = recording(3);
    let policy = StopPolicy {
        graceful: Signal::SIGQUIT,
        graceful_timeout: Duration::from_millis(700),
        term_timeout: Duration::from_millis(100),
    };
    let (_tmp, sup, _sink) = harness_with(
        false,
        vec![fake_never_healthy(
            "slow",
            "sleep 1",
            policy,
            Duration::from_millis(200),
        )],
        seam(&signals),
    );

    let err = sup.start("slow").await.unwrap_err();

    assert_eq!(err.kind, ErrorKind::Timeout);
    let sent: Vec<Signal> = signals.sent().into_iter().map(|(_, sig)| sig).collect();
    assert_eq!(
        sent,
        vec![Signal::SIGQUIT, Signal::SIGTERM, Signal::SIGKILL],
        "the runtime's own plan, not a hard-coded SIGTERM/SIGKILL pair"
    );
    assert!(
        signals.gap_from_first(2) >= Duration::from_millis(650),
        "SIGKILL came {:?} after the first signal; the policy allows 800 ms",
        signals.gap_from_first(2)
    );
    assert_eq!(sup.status("slow").unwrap().state, ServiceState::Failed);
}

/// The quit path asks for this budget once, before it stops anything, and then spends it. Summing
/// only the services that are running at that instant left nothing for a service that was still
/// `Starting` — whose start holds the very `ops` lock `stop_all` is about to wait on. Summing the
/// registry instead, plus the longest health timeout, covers that case by construction.
#[tokio::test(flavor = "multi_thread")]
async fn shutdown_budget_covers_every_registered_service_plus_the_longest_health_timeout() {
    let signals = recording(1);
    let (_tmp, sup, _sink) = harness_with(
        false,
        vec![fake_term("db", "", Duration::from_secs(5)), fake("web", "")],
        seam(&signals),
    );

    // db: 5 s graceful + 300 ms SIGTERM + 2 s SIGKILL wait + 1 s margin = 8.3 s
    // web: 300 ms + 300 ms + 2 s + 1 s = 3.6 s; both fakes wait 3 s for health.
    let expected = Duration::from_millis(8_300 + 3_600) + Duration::from_secs(3);
    assert_eq!(
        sup.shutdown_budget(),
        expected,
        "the registry's budget, with nothing running at all"
    );

    pretend_running(&sup, "db", PID);
    assert_eq!(
        sup.shutdown_budget(),
        expected,
        "and it does not grow when something starts"
    );
}

/// Review Minor 4: the last-resort force was the one signal in the module that could still land
/// after the process was gone — the very thing `escalate_stop` was unified to prevent. A budget
/// that ran out while the process was already dying is exactly when that happens.
#[tokio::test(flavor = "multi_thread")]
async fn a_forced_stop_probes_before_it_kills() {
    let signals = recording(0); // gone before the first signal
    let (_tmp, sup, _sink) = harness_with(false, vec![fake("gone", "")], seam(&signals));
    pretend_running(&sup, "gone", PID);

    sup.force_stop_and_reconcile("gone").await;

    assert!(
        signals.sent().is_empty(),
        "a process that is already gone is not signalled: {:?}",
        signals.sent()
    );
    assert_eq!(sup.status("gone").unwrap().state, ServiceState::Stopped);
}

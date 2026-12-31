use super::*;
use std::sync::Arc;

use crate::core::events::RecordingSink;
use crate::installer::manifest::Manifest;
use crate::services::registry::Registry;

fn state_without_a_runtime() -> AppState {
    AppState::new(
        Arc::new(RecordingSink::default()),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().unwrap(),
    )
}

#[test]
fn only_the_first_caller_begins_the_quit() {
    let flag = QuitFlag::default();
    assert!(!flag.is_quitting());
    assert!(flag.begin(), "the first request owns the quit path");
    assert!(flag.is_quitting());
    assert!(!flag.begin(), "a second request must be ignored");
    assert!(flag.is_quitting());
}

/// Nothing is running (no runtime at all), so the services' share is zero and the budget is
/// just the two fixed phases.
#[test]
fn a_shutdown_budget_without_a_runtime_is_the_two_fixed_phases() {
    assert_eq!(
        shutdown_budget(&state_without_a_runtime()),
        DNS_STOP_BUDGET + SLACK
    );
}

/// Ruling Q2: `shutdown_budget` is the TOTAL, so `stop_all` gets the total minus the DNS phase
/// — never the total *and* the DNS phase on top of it.
#[test]
fn the_services_get_the_total_minus_the_dns_phase() {
    let services = Duration::from_secs(73);
    let total = services + DNS_STOP_BUDGET + SLACK;
    assert_eq!(stop_all_budget(total), services + SLACK);
    assert_eq!(stop_all_budget(total) + DNS_STOP_BUDGET, total);
}

#[test]
fn the_services_phase_never_falls_below_its_floor() {
    assert_eq!(stop_all_budget(Duration::ZERO), STOP_ALL_FLOOR);
    assert_eq!(stop_all_budget(DNS_STOP_BUDGET), STOP_ALL_FLOOR);
    assert!(stop_all_budget(Duration::from_secs(1)) >= STOP_ALL_FLOOR);
}

/// Review M9: after a clean quit, `RunEvent::Exit` started the whole sequence again with a
/// *fresh full budget*, so a first pass that timed out could spend the documented total twice —
/// at logout, macOS's own watchdog is then what ends the app. The completion flag makes the
/// safety net skip a pass that already ran.
#[test]
fn the_exit_safety_net_skips_a_stop_sequence_that_already_ran() {
    let fresh = QuitFlag::default();
    assert!(!fresh.has_stopped());
    assert!(
        exit_needs_stop(&fresh),
        "nothing stopped anything yet: the safety net has to"
    );
    assert!(
        fresh.is_quitting(),
        "and it raises the flag before it blocks the main thread"
    );

    let after_a_clean_quit = QuitFlag::default();
    after_a_clean_quit.begin();
    after_a_clean_quit.mark_stopped();
    assert!(
        !exit_needs_stop(&after_a_clean_quit),
        "the quit path already spent the budget"
    );
}

/// The two flags are independent: a quit that is under way has not stopped anything yet.
#[test]
fn beginning_a_quit_does_not_mark_it_stopped() {
    let flag = QuitFlag::default();
    flag.begin();
    assert!(flag.is_quitting());
    assert!(!flag.has_stopped());
    flag.mark_stopped();
    assert!(flag.has_stopped());
    assert!(flag.is_quitting(), "and marking does not clear the other");
}

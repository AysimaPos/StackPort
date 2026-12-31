use super::*;
use crate::services::runtime::{ServiceState, ServiceStatus};
use crate::tray::labels::Language;
use std::time::{Duration, Instant};

fn status(state: ServiceState, message: Option<&str>) -> StatusEvent {
    StatusEvent {
        id: "nginx".into(),
        name: "Nginx".into(),
        state,
        message: message.map(str::to_string),
    }
}

/// The listener deserialises whatever the supervisor emitted, so the wire shape has to round
/// trip. `ServiceStatus` is `Serialize`-only, which is exactly why `StatusEvent` exists.
#[test]
fn the_wire_payload_of_a_real_service_status_deserialises_into_a_status_event() {
    let status = ServiceStatus {
        id: "php-8.4".into(),
        name: "PHP 8.4".into(),
        kind: "php-fpm".into(),
        version: Some("8.4.24".into()),
        pending_version: None,
        state: ServiceState::Failed,
        pid: None,
        started_at: None,
        message: Some("çıkış kodu 1".into()),
        error: Some(crate::core::errors::AppError::new(
            crate::core::errors::ErrorKind::ProcessFailed,
            "çıkış kodu 1",
        )),
        autostart: true,
        endpoint: None,
        restarts: 0,
        supports_reload: true,
    };
    let payload = serde_json::to_string(&status).unwrap();

    let event: StatusEvent = serde_json::from_str(&payload).unwrap();

    assert_eq!(event.id, "php-8.4");
    assert_eq!(event.name, "PHP 8.4");
    assert_eq!(event.state, ServiceState::Failed);
    assert_eq!(event.message.as_deref(), Some("çıkış kodu 1"));
    assert!(notice_for(Language::Tr, &event, true).is_some());
}

#[test]
fn only_a_failure_is_worth_a_notification() {
    let notice = notice_for(
        Language::Tr,
        &status(ServiceState::Failed, Some("çıkış kodu 1")),
        true,
    )
    .unwrap();
    assert!(notice.title.contains("Nginx"), "{}", notice.title);
    assert!(notice.body.contains("çıkış kodu 1"), "{}", notice.body);
    for state in [
        ServiceState::Stopped,
        ServiceState::Running,
        ServiceState::Starting,
        ServiceState::Stopping,
    ] {
        assert!(
            notice_for(Language::Tr, &status(state, None), true).is_none(),
            "{state:?} is not a failure"
        );
    }
}

#[test]
fn a_failure_without_a_message_still_says_something_useful() {
    let notice = notice_for(Language::Tr, &status(ServiceState::Failed, None), true).unwrap();
    assert!(!notice.body.is_empty());
}

#[test]
fn one_notice_per_service_per_cooldown() {
    let limiter = NoticeLimiter::default();
    let t0 = Instant::now();
    assert!(limiter.allow("nginx", t0, COOLDOWN));
    assert!(!limiter.allow("nginx", t0 + Duration::from_secs(30), COOLDOWN));
    assert!(
        limiter.allow("mysql-8.4", t0 + Duration::from_secs(30), COOLDOWN),
        "another service is not rate limited by the first"
    );
    assert!(
        limiter.allow("nginx", t0 + COOLDOWN + Duration::from_secs(1), COOLDOWN),
        "after the cooldown it may speak again"
    );
}

/// A native notification cannot call the frontend's `t()` either, so it takes its words from the
/// same two-language table the tray and the app menu use (controller ruling, 2026-09-17).
#[test]
fn a_failure_notice_follows_the_language_setting() {
    let failed = status(ServiceState::Failed, None);

    let tr = notice_for(Language::Tr, &failed, true).unwrap();
    let en = notice_for(Language::En, &failed, true).unwrap();

    // This one had been running: it is not running any more. The other half of that sentence is
    // `a_service_that_never_came_up_could_not_start_rather_than_stopped` below.
    assert_eq!(tr.title, "Nginx çalışmıyor");
    assert_eq!(en.title, "Nginx is not running");
    assert_ne!(tr.body, en.body, "{} / {}", tr.body, en.body);
}

/// Fix round 1, I1: the visibility probe is a window getter — it posts to the event loop and
/// blocks on the answer — and the `RunEvent::Exit` safety net runs with the main thread blocked
/// in `block_on`. Listeners run inline on the emitting thread, so a probe from there would park
/// the emitter until the net's whole budget burnt out. The rule therefore settles "are we
/// quitting", a lock-free atomic read, first — and this test proves the probe is never reached.
#[test]
fn a_notice_is_suppressed_while_quitting_without_probing_the_window() {
    let failed = status(ServiceState::Failed, Some("çıkış kodu 1"));

    let notice = should_notify(
        Language::Tr,
        true,
        || panic!("the window must not be probed while the app is quitting"),
        &failed,
        true,
    );

    assert!(notice.is_none());
}

/// The same laziness for the cheapest filter of all: an ordinary transition (there are four per
/// start/stop) is refused without touching the window at all.
#[test]
fn an_ordinary_state_change_never_probes_the_window_either() {
    for state in [
        ServiceState::Stopped,
        ServiceState::Running,
        ServiceState::Starting,
        ServiceState::Stopping,
    ] {
        assert!(
            should_notify(
                Language::Tr,
                false,
                || panic!("{state:?} must not reach the window probe"),
                &status(state, None),
                true,
            )
            .is_none(),
            "{state:?} is not a failure"
        );
    }
}

#[test]
fn a_failure_notifies_only_while_the_window_is_hidden() {
    let failed = status(ServiceState::Failed, Some("çıkış kodu 1"));

    assert!(
        should_notify(Language::Tr, false, || false, &failed, true).is_some(),
        "with the window hidden the notification is the only channel there is"
    );
    assert!(
        should_notify(Language::Tr, false, || true, &failed, true).is_none(),
        "a visible window already carries the failure on the card and in a toast"
    );
}

/// A service that never came up did not "stop": until Plan 07 both halves of `Failed` were
/// announced with the same word, so a start that was refused outright (a busy port, a broken
/// config) told the user their service "is not running any more".
#[test]
fn a_service_that_never_came_up_could_not_start_rather_than_stopped() {
    let failed = status(ServiceState::Failed, None);

    let never = notice_for(Language::Tr, &failed, false).unwrap();
    let crashed = notice_for(Language::Tr, &failed, true).unwrap();

    assert_eq!(never.title, "Nginx başlatılamadı");
    assert_eq!(crashed.title, "Nginx çalışmıyor");
    assert_eq!(
        notice_for(Language::En, &failed, false).unwrap().title,
        "Nginx could not start"
    );
}

/// The notifier answers "had this ever been running?" from the events it has already seen — the
/// payload carries no previous state, and the DTO does not grow a field for a native
/// notification's sake. An adopted orphan is announced as `Running` too, so a service taken over
/// from a previous session counts from the moment it is adopted.
#[test]
fn seen_running_remembers_a_service_from_its_first_running_event() {
    let seen = SeenRunning::default();

    assert!(
        !seen.ever_running(&status(ServiceState::Starting, None)),
        "nothing has been seen running yet"
    );
    assert!(!seen.ever_running(&status(ServiceState::Failed, None)));
    assert!(seen.ever_running(&status(ServiceState::Running, None)));
    assert!(
        seen.ever_running(&status(ServiceState::Failed, None)),
        "and the crash that follows knows it had been up"
    );

    let other = StatusEvent {
        id: "mysql-8.4".into(),
        name: "MySQL".into(),
        state: ServiceState::Failed,
        message: None,
    };
    assert!(
        !seen.ever_running(&other),
        "one service's history is not another's"
    );
}

#[test]
fn a_new_series_notice_names_the_series_and_the_page() {
    let names = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    let notice = series_notice(Language::Tr, &names(&["Node.js 26"])).unwrap();
    assert_eq!(notice.title, "Yeni sürüm: Node.js 26");
    assert!(notice.body.contains("Servisler"), "{}", notice.body);
    let notice = series_notice(Language::En, &names(&["PHP 8.6", "Node.js 26"])).unwrap();
    assert_eq!(notice.title, "New version: PHP 8.6, Node.js 26");
    assert_eq!(series_notice(Language::Tr, &[]), None);
}

#[test]
fn a_notice_names_the_built_in_dns_in_the_chosen_language() {
    let mut failed = status(ServiceState::Failed, None);
    failed.id = "dns".into();
    failed.name = "Yerleşik DNS".into();
    let title = |lang| notice_for(lang, &failed, true).unwrap().title;
    assert_eq!(title(Language::En), "Built-in DNS is not running");
    assert_eq!(title(Language::Tr), "Yerleşik DNS çalışmıyor");
}

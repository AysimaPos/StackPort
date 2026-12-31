use super::*;
use crate::commands::services::tests::state_with_nginx;
use crate::core::errors::ErrorKind;
use crate::core::state::AppState;
use crate::dns::service::DNS_ID;
use crate::sites::model::{Site, SiteKind};
use crate::tray::model::ServiceVerb;

fn site(paths: &crate::core::paths::Paths, id: &str, domain: &str) -> Site {
    Site {
        id: id.into(),
        name: domain.into(),
        domain: domain.into(),
        aliases: Vec::new(),
        path: paths.www().join(id),
        public_path: "public".into(),
        kind: SiteKind::Laravel,
        php: Some("8.4".into()),
        ssl: true,
        force_https: true,
        max_body_size: "256m".into(),
        created_at: "2026-09-17T10:00:00+03:00".into(),
    }
}

/// The two items that keep working with no root, no supervisor and no `sites.json`: they never
/// reach the service layer at all.
#[tokio::test(flavor = "multi_thread")]
async fn the_window_and_quit_items_are_decided_without_the_service_layer() {
    let state = AppState::new(
        std::sync::Arc::new(crate::core::events::RecordingSink::default()),
        std::sync::Arc::new(crate::installer::manifest::Manifest::bundled().expect("manifest")),
        std::sync::Arc::new(crate::services::registry::Registry::default_registry()),
        crate::installer::download::http_client().expect("an http client"),
    );

    assert_eq!(
        perform(&state, &TrayAction::ShowWindow).await.unwrap(),
        Outcome::ShowWindow
    );
    assert_eq!(
        perform(&state, &TrayAction::Quit).await.unwrap(),
        Outcome::Quit
    );
}

/// The tray opens the address the Sites page opens — one helper, which prefers HTTPS and falls
/// back to HTTP by itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_site_item_opens_the_url_the_sites_page_opens() {
    let (_tmp, state) = state_with_nginx();
    let rt = state.runtime().expect("a runtime");
    let site = site(&rt.paths, "demo", "demo.test");
    crate::sites::store::save(&rt.paths, std::slice::from_ref(&site)).expect("sites.json");

    let outcome = perform(&state, &TrayAction::OpenSite("demo".into()))
        .await
        .unwrap();

    let expected = crate::sites::service::site_url(&rt.paths, &rt.config.get(), &site);
    assert_eq!(outcome, Outcome::Open(expected));
}

/// The menu is built from a snapshot and clicked later. A site removed in between is a log line,
/// never an error dialog over something the user already did on purpose.
#[tokio::test(flavor = "multi_thread")]
async fn a_site_that_is_gone_is_ignored_rather_than_reported() {
    let (_tmp, state) = state_with_nginx();

    let outcome = perform(&state, &TrayAction::OpenSite("gone".into()))
        .await
        .unwrap();

    assert_eq!(outcome, Outcome::Done);
}

/// Same rule for a service uninstalled while the menu was open.
#[tokio::test(flavor = "multi_thread")]
async fn a_service_that_is_gone_is_ignored_rather_than_reported() {
    let (_tmp, state) = state_with_nginx();

    for verb in [
        ServiceVerb::Start,
        ServiceVerb::Stop,
        ServiceVerb::Restart,
        ServiceVerb::Reload,
    ] {
        let action = TrayAction::Service {
            id: "does-not-exist".into(),
            verb,
        };
        assert_eq!(perform(&state, &action).await.unwrap(), Outcome::Done);
    }
}

/// But a real failure still comes back as one, so `report` can show it.
#[tokio::test(flavor = "multi_thread")]
async fn a_real_failure_is_still_returned() {
    let (_tmp, state) = state_with_nginx();

    let error = perform(
        &state,
        &TrayAction::Service {
            id: DNS_ID.into(),
            verb: ServiceVerb::Reload,
        },
    )
    .await
    .unwrap_err();

    assert_eq!(error.kind, ErrorKind::InvalidInput);
}

/// phpMyAdmin is reached over the configured HTTP port, from the one helper that spells it.
#[tokio::test(flavor = "multi_thread")]
async fn phpmyadmin_opens_at_the_configured_http_port() {
    let (_tmp, state) = state_with_nginx();
    state
        .runtime()
        .expect("a runtime")
        .config
        .update(|c| c.ports.http = 8080)
        .expect("the port is written");

    let outcome = perform(&state, &TrayAction::OpenPhpMyAdmin).await.unwrap();

    assert_eq!(
        outcome,
        Outcome::Open("http://phpmyadmin.localhost:8080".into())
    );
}

/// Review M10: `report` probed the window from a spawned task with no quit guard — the third
/// copy of the unguarded main-thread round trip that `app::notify::should_notify` and the
/// `settings:changed` listener both close. While the app is going down there is nothing to
/// deliver to: the log is the report.
#[test]
fn a_tray_failure_is_only_logged_while_the_app_is_quitting() {
    assert_eq!(
        delivery(true, || panic!(
            "the window must not be probed while quitting"
        )),
        None
    );
    assert_eq!(
        delivery(false, || true),
        Some(true),
        "a toast in the window"
    );
    assert_eq!(
        delivery(false, || false),
        Some(false),
        "a notification when the window is hidden"
    );
}

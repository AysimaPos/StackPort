use super::tests::{find, ids, service, snapshot};
use super::*;
use crate::services::runtime::ServiceState;
use crate::tray::labels::Language;

#[test]
fn every_id_the_menu_produces_parses_back_into_an_action() {
    let mut snap = snapshot(vec![
        service("nginx", "Nginx", ServiceState::Running, true),
        service("php-8.4", "PHP 8.4", ServiceState::Stopped, true),
        service("mysql-8.4", "MySQL 8.4", ServiceState::Running, false),
        service("dns", "Yerleşik DNS", ServiceState::Running, false),
    ]);
    snap.sites = vec![TraySite {
        id: "shop".into(),
        label: "shop.test".into(),
        url: "https://shop.test".into(),
    }];
    snap.phpmyadmin_url = Some("http://phpmyadmin.localhost".into());

    let menu = build(&snap);
    let ids = ids(&menu.items);
    assert!(ids.len() >= 17, "{ids:?}");
    for id in &ids {
        assert!(parse_action(id).is_some(), "unparseable menu id: {id}");
    }
    assert_eq!(
        parse_action("svc:php-8.4:reload"),
        Some(TrayAction::Service {
            id: "php-8.4".into(),
            verb: ServiceVerb::Reload
        })
    );
    assert_eq!(
        parse_action("site:shop"),
        Some(TrayAction::OpenSite("shop".into()))
    );
    assert_eq!(parse_action("all:stop"), Some(TrayAction::StopAll));
    assert_eq!(parse_action("pma"), Some(TrayAction::OpenPhpMyAdmin));
    assert_eq!(parse_action("open"), Some(TrayAction::ShowWindow));
    assert_eq!(parse_action("quit"), Some(TrayAction::Quit));
}

#[test]
fn an_unknown_or_malformed_id_is_ignored_rather_than_guessed() {
    for id in [
        "",
        "svc:",
        "svc:nginx",
        "svc:nginx:explode",
        "svc::start",
        "site:",
        "nope",
    ] {
        assert!(parse_action(id).is_none(), "{id}");
    }
}

#[test]
fn state_labels_follow_the_language_setting() {
    assert_eq!(
        state_label(Language::Tr, ServiceState::Running),
        "çalışıyor"
    );
    // The tray speaks the Services page's vocabulary (`src/i18n/tr.ts`, `services.state.*`):
    // "Durdu" / "Başlıyor…", not a second set of words for the same five states.
    assert_eq!(state_label(Language::Tr, ServiceState::Stopped), "durdu");
    assert_eq!(
        state_label(Language::Tr, ServiceState::Starting),
        "başlıyor"
    );
    assert_eq!(
        state_label(Language::Tr, ServiceState::Stopping),
        "durduruluyor"
    );
    assert_eq!(state_label(Language::Tr, ServiceState::Failed), "hata");
    assert_eq!(state_label(Language::En, ServiceState::Running), "running");
    assert_eq!(state_label(Language::En, ServiceState::Failed), "failed");
}

#[test]
fn the_whole_menu_switches_language_with_the_setting() {
    let mut snap = snapshot(vec![service("nginx", "Nginx", ServiceState::Running, true)]);
    snap.lang = Language::En;
    snap.phpmyadmin_url = Some("http://phpmyadmin.localhost".into());
    let menu = build(&snap);

    match find(&menu.items, "svc:nginx:start") {
        Some(TrayItem::Command { label, .. }) => assert_eq!(label, "Start"),
        other => panic!("{other:?}"),
    }
    match find(&menu.items, "quit") {
        Some(TrayItem::Command { label, .. }) => assert_eq!(label, "Quit"),
        other => panic!("{other:?}"),
    }
    assert!(
        menu.items
            .iter()
            .any(|i| matches!(i, TrayItem::Text(t) if t == "Sites — no sites")),
        "the Sites entry is translated too: {:?}",
        menu.items
    );
    assert!(
        menu.tooltip.contains("1/1") && menu.tooltip.contains("running"),
        "{}",
        menu.tooltip
    );
    // the ids never change with the language — they are the action contract
    assert!(ids(&menu.items).contains(&"svc:nginx:start".to_string()));

    snap.quitting = true;
    assert!(matches!(&build(&snap).items[0], TrayItem::Text(t) if t == "StackPort — Stopping…"));
}

/// The backend names the DNS server in Turkish; the menu says it in the chosen language.
#[test]
fn the_built_in_dns_is_named_in_the_language_of_the_menu() {
    let title = |lang| {
        let row = service("dns", "Yerleşik DNS", ServiceState::Running, false);
        match service_item(lang, &row) {
            TrayItem::Submenu { label, .. } => label,
            other => panic!("not a submenu: {other:?}"),
        }
    };
    assert!(title(Language::En).contains("Built-in DNS"));
    assert!(title(Language::Tr).contains("Yerleşik DNS"));
}

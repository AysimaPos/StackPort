use super::*;
use crate::services::runtime::{ServiceState, ServiceStatus};
use crate::tray::labels::{label, LabelKey, Language};

/// The wording under test is [`snapshot`]'s language, and it belongs to `labels.rs`: an
/// assertion that spells it out here fails when somebody rewords a menu entry, which is not what
/// any of these tests is about (item 20). They are about *which* label goes where.
fn tr(key: LabelKey) -> String {
    label(Language::Tr, key).to_string()
}

/// The "Siteler — …" lines `model::sites_item` builds out of two keys.
fn section(detail: LabelKey) -> String {
    format!("{} — {}", tr(LabelKey::Sites), tr(detail))
}

pub(super) fn service(id: &str, name: &str, state: ServiceState, reload: bool) -> ServiceStatus {
    ServiceStatus {
        id: id.into(),
        name: name.into(),
        kind: "test".into(),
        version: None,
        pending_version: None,
        state,
        pid: None,
        started_at: None,
        message: None,
        error: None,
        autostart: true,
        endpoint: None,
        restarts: 0,
        supports_reload: reload,
    }
}

pub(super) fn snapshot(services: Vec<ServiceStatus>) -> TraySnapshot {
    TraySnapshot {
        lang: Language::Tr,
        configured: true,
        setup_completed: true,
        quitting: false,
        services,
        sites: Vec::new(),
        sites_error: false,
        phpmyadmin_url: None,
    }
}

/// Every clickable id in a menu, depth first.
pub(super) fn ids(items: &[TrayItem]) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        match item {
            TrayItem::Command { id, .. } => out.push(id.clone()),
            TrayItem::Submenu { items, .. } => out.extend(ids(items)),
            _ => {}
        }
    }
    out
}

pub(super) fn find<'a>(items: &'a [TrayItem], id: &str) -> Option<&'a TrayItem> {
    for item in items {
        match item {
            TrayItem::Command { id: got, .. } if got == id => return Some(item),
            TrayItem::Submenu { items, .. } => {
                if let Some(hit) = find(items, id) {
                    return Some(hit);
                }
            }
            _ => {}
        }
    }
    None
}

fn enabled(items: &[TrayItem], id: &str) -> bool {
    match find(items, id) {
        Some(TrayItem::Command { enabled, .. }) => *enabled,
        other => panic!("no command {id}: {other:?}"),
    }
}

#[test]
fn health_needs_every_service_running() {
    assert_eq!(health(&[]), TrayHealth::Stopped);
    assert_eq!(
        health(&[service("a", "A", ServiceState::Running, false)]),
        TrayHealth::AllRunning
    );
    assert_eq!(
        health(&[
            service("a", "A", ServiceState::Running, false),
            service("b", "B", ServiceState::Stopped, false),
        ]),
        TrayHealth::Partial
    );
    assert_eq!(
        health(&[
            service("a", "A", ServiceState::Stopped, false),
            service("b", "B", ServiceState::Failed, false),
        ]),
        TrayHealth::Stopped
    );
    assert_eq!(
        health(&[service("a", "A", ServiceState::Starting, false)]),
        TrayHealth::Partial,
        "something is happening — not 'stopped'"
    );
}

#[test]
fn a_service_becomes_a_submenu_whose_items_match_its_state() {
    let menu = build(&snapshot(vec![
        service("nginx", "Nginx", ServiceState::Running, true),
        service("mysql-8.4", "MySQL 8.4", ServiceState::Stopped, false),
    ]));

    assert_eq!(menu.health, TrayHealth::Partial);
    assert!(menu.tooltip.contains("1/2"), "{}", menu.tooltip);

    match find(&menu.items, "svc:nginx:start") {
        Some(TrayItem::Command { label, .. }) => assert_eq!(label, &tr(LabelKey::Start)),
        other => panic!("{other:?}"),
    }
    assert!(!enabled(&menu.items, "svc:nginx:start"), "already running");
    assert!(enabled(&menu.items, "svc:nginx:stop"));
    assert!(enabled(&menu.items, "svc:nginx:restart"));
    assert!(enabled(&menu.items, "svc:nginx:reload"));

    assert!(enabled(&menu.items, "svc:mysql-8.4:start"));
    assert!(!enabled(&menu.items, "svc:mysql-8.4:stop"));
    assert!(
        find(&menu.items, "svc:mysql-8.4:reload").is_none(),
        "mysqld cannot reload, so it gets no item that could only fail"
    );
}

#[test]
fn a_failed_service_can_be_started_and_stopped() {
    let menu = build(&snapshot(vec![service(
        "php-8.4",
        "PHP 8.4",
        ServiceState::Failed,
        true,
    )]));
    assert!(enabled(&menu.items, "svc:php-8.4:start"));
    assert!(
        enabled(&menu.items, "svc:php-8.4:stop"),
        "stopping a failed slot is what cancels a pending auto-restart"
    );
    assert!(
        !enabled(&menu.items, "svc:php-8.4:reload"),
        "nothing is running to signal"
    );
}

#[test]
fn start_all_and_stop_all_follow_what_there_is_to_do() {
    let all_running = build(&snapshot(vec![service(
        "nginx",
        "Nginx",
        ServiceState::Running,
        true,
    )]));
    assert!(!enabled(&all_running.items, "all:start"));
    assert!(enabled(&all_running.items, "all:stop"));
    assert_eq!(all_running.health, TrayHealth::AllRunning);

    let all_stopped = build(&snapshot(vec![service(
        "nginx",
        "Nginx",
        ServiceState::Stopped,
        true,
    )]));
    assert!(enabled(&all_stopped.items, "all:start"));
    assert!(!enabled(&all_stopped.items, "all:stop"));
}

#[test]
fn sites_and_phpmyadmin_appear_only_when_there_is_something_to_open() {
    let mut snap = snapshot(vec![service("nginx", "Nginx", ServiceState::Running, true)]);
    let bare = build(&snap);
    assert!(find(&bare.items, "pma").is_none());
    // Shape 1 — nothing to open: a single disabled line, not a submenu. macOS refuses to open a
    // disabled submenu, so an explanation parked inside one can never be read (fix round 1).
    assert!(
        !bare
            .items
            .iter()
            .any(|i| matches!(i, TrayItem::Submenu { label, .. } if label == &tr(LabelKey::Sites))),
        "{:?}",
        bare.items
    );
    assert!(
        bare.items
            .iter()
            .any(|i| matches!(i, TrayItem::Text(t) if t == &section(LabelKey::NoSites))),
        "{:?}",
        bare.items
    );

    snap.sites = vec![TraySite {
        id: "shop".into(),
        label: "shop.test".into(),
        url: "https://shop.test".into(),
    }];
    snap.phpmyadmin_url = Some("http://phpmyadmin.localhost".into());
    // Shape 2 — with sites it is an enabled submenu, and that one really does open.
    let full = build(&snap);
    assert!(full
        .items
        .iter()
        .any(|i| matches!(i, TrayItem::Submenu { label, .. } if label == &tr(LabelKey::Sites))));
    assert!(enabled(&full.items, "site:shop"));
    assert!(enabled(&full.items, "pma"));
    assert!(
        !ids(&full.items).iter().any(|id| id.contains("http")),
        "no URL is ever baked into a menu id"
    );
}

#[test]
fn an_unreadable_site_list_says_so_instead_of_claiming_there_are_none() {
    let mut snap = snapshot(vec![service("nginx", "Nginx", ServiceState::Running, true)]);
    snap.sites_error = true;
    let menu = build(&snap);
    // Shape 3 — unreadable: the reason is on the line itself, for the same reason as shape 1.
    assert!(
        menu.items
            .iter()
            .any(|i| matches!(i, TrayItem::Text(t) if t == &section(LabelKey::SitesUnreadable))),
        "{:?}",
        menu.items
    );
    assert!(
        !menu
            .items
            .iter()
            .any(|i| matches!(i, TrayItem::Submenu { label, .. } if label == &tr(LabelKey::Sites))),
        "{:?}",
        menu.items
    );
}

#[test]
fn quitting_disables_everything_and_says_so() {
    let mut snap = snapshot(vec![service("nginx", "Nginx", ServiceState::Running, true)]);
    snap.quitting = true;
    let menu = build(&snap);
    assert_eq!(menu.items.len(), 1);
    assert!(matches!(&menu.items[0], TrayItem::Text(t) if t == &tr(LabelKey::TooltipQuitting)));
    assert!(
        ids(&menu.items).is_empty(),
        "nothing is clickable while quitting"
    );
    assert_eq!(menu.tooltip, tr(LabelKey::TooltipQuitting));
    assert_eq!(
        menu.health,
        TrayHealth::AllRunning,
        "the icon keeps its state"
    );
}

#[test]
fn an_unfinished_setup_offers_only_open_and_quit() {
    let mut snap = snapshot(Vec::new());
    snap.setup_completed = false;
    let menu = build(&snap);
    assert_eq!(
        ids(&menu.items),
        vec!["open".to_string(), "quit".to_string()]
    );
    assert!(matches!(&menu.items[0], TrayItem::Text(t)
        if t == &format!("StackPort — {}", tr(LabelKey::SetupIncomplete))));

    let mut snap = snapshot(Vec::new());
    snap.configured = false;
    assert_eq!(
        ids(&build(&snap).items),
        vec!["open".to_string(), "quit".to_string()]
    );
}

#[test]
fn a_configured_root_with_no_services_still_offers_the_basics() {
    let menu = build(&snapshot(Vec::new()));
    assert!(menu
        .items
        .iter()
        .any(|i| matches!(i, TrayItem::Text(t) if t == &tr(LabelKey::TooltipNoServices))));
    assert!(find(&menu.items, "open").is_some());
    assert!(find(&menu.items, "quit").is_some());
    assert!(!enabled(&menu.items, "all:start"));
    assert_eq!(menu.health, TrayHealth::Stopped);
    assert!(menu.tooltip.contains("servis yok"), "{}", menu.tooltip);
}

#[test]
fn the_menu_opens_with_a_running_count_line() {
    let menu = build(&snapshot(vec![
        service("a", "A", ServiceState::Running, false),
        service("b", "B", ServiceState::Stopped, false),
    ]));
    assert!(
        matches!(&menu.items[0], TrayItem::Text(t) if t == "StackPort — 1/2 servis çalışıyor"),
        "{:?}",
        menu.items[0]
    );
    assert!(matches!(&menu.items[1], TrayItem::Separator));

    let mut snap = snapshot(vec![service("a", "A", ServiceState::Running, false)]);
    snap.lang = Language::En;
    let menu = build(&snap);
    assert!(
        matches!(&menu.items[0], TrayItem::Text(t) if t == "StackPort — 1/1 services running"),
        "{:?}",
        menu.items[0]
    );
}

/// One voice: the line the menu opens with **is** the tooltip's sentence, in every state.
/// The icon's hover text and the menu's first line can never drift apart, because there is
/// only one function deciding either.
#[test]
fn every_menu_opens_with_the_line_the_tooltip_wears() {
    let quitting = {
        let mut snap = snapshot(vec![service("a", "A", ServiceState::Running, false)]);
        snap.quitting = true;
        snap
    };
    let unfinished = {
        let mut snap = snapshot(Vec::new());
        snap.setup_completed = false;
        snap
    };
    for snap in [
        snapshot(vec![service("a", "A", ServiceState::Running, false)]),
        snapshot(Vec::new()),
        unfinished,
        quitting,
    ] {
        let menu = build(&snap);
        assert!(
            matches!(&menu.items[0], TrayItem::Text(t) if *t == menu.tooltip),
            "{snap:?} → {:?} ≠ {}",
            menu.items[0],
            menu.tooltip
        );
    }
}

#[test]
fn the_configured_menu_signs_itself_with_the_app_version() {
    let with_services = snapshot(vec![service("a", "A", ServiceState::Running, false)]);
    let version = format!("Sürüm {}", env!("CARGO_PKG_VERSION"));
    assert!(build(&with_services)
        .items
        .iter()
        .any(|i| matches!(i, TrayItem::Text(t) if t == &version)));

    let mut en = with_services.clone();
    en.lang = Language::En;
    let en_version = format!("Version {}", env!("CARGO_PKG_VERSION"));
    assert!(build(&en)
        .items
        .iter()
        .any(|i| matches!(i, TrayItem::Text(t) if t == &en_version)));

    let empty = snapshot(Vec::new());
    assert!(build(&empty)
        .items
        .iter()
        .any(|i| matches!(i, TrayItem::Text(t) if t == &version)));
}

#[test]
fn a_service_row_leads_with_its_state_glyph_and_keeps_the_word() {
    let menu = build(&snapshot(vec![
        service("nginx", "Nginx", ServiceState::Running, true),
        service("mysql", "MySQL", ServiceState::Failed, false),
        service("php", "PHP", ServiceState::Starting, false),
        service("dns", "Yerleşik DNS", ServiceState::Stopped, false),
    ]));
    let row = |needle: &str| {
        menu.items
            .iter()
            .find_map(|i| match i {
                TrayItem::Submenu { label, .. } if label.contains(needle) => Some(label.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no row for {needle}"))
    };
    assert_eq!(
        row("Nginx"),
        format!("● Nginx · {}", tr(LabelKey::StateRunning))
    );
    assert_eq!(
        row("MySQL"),
        format!("✕ MySQL · {}", tr(LabelKey::StateFailed))
    );
    assert_eq!(
        row("PHP"),
        format!("◐ PHP · {}", tr(LabelKey::StateStarting))
    );
    assert_eq!(
        row("DNS"),
        format!("○ Yerleşik DNS · {}", tr(LabelKey::StateStopped))
    );
}

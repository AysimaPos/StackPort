use super::*;
use crate::commands::services::{all_statuses, tests::state_with_nginx};
use crate::core::events::RecordingSink;
use crate::core::state::AppState;
use crate::installer::manifest::Manifest;
use crate::services::registry::Registry;
use crate::tray::labels::Language;
use crate::tray::model::{TrayItem, ID_OPEN, ID_QUIT};
use std::sync::Arc;

fn command_ids(items: &[TrayItem]) -> Vec<&str> {
    items
        .iter()
        .filter_map(|item| match item {
            TrayItem::Command { id, .. } => Some(id.as_str()),
            _ => None,
        })
        .collect()
}

/// Before the first run there is no root, no supervisor and no `sites.json` — and the tray
/// still has to be a menu, not a crash.
#[test]
fn a_snapshot_without_a_runtime_is_not_configured() {
    let state = AppState::new(
        Arc::new(RecordingSink::default()),
        Arc::new(Manifest::bundled().expect("the bundled manifest parses")),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().expect("an http client"),
    );

    let snapshot = snapshot_from(&state, false);

    assert!(!snapshot.configured);
    assert!(snapshot.services.is_empty());
    assert!(snapshot.sites.is_empty());
    assert!(!snapshot.sites_error);
    assert_eq!(snapshot.lang, Language::Tr, "Turkish is the default");
    let menu = model::build(&snapshot);
    assert_eq!(command_ids(&menu.items), vec![ID_OPEN, ID_QUIT]);
}

/// The tray and the Services page are two views of one list, so they read it from one place.
#[test]
fn a_snapshot_lists_the_services_the_services_page_lists() {
    let (_tmp, state) = state_with_nginx();

    let snapshot = snapshot_from(&state, false);

    let tray: Vec<&str> = snapshot.services.iter().map(|s| s.id.as_str()).collect();
    let page = all_statuses(&state).expect("a configured state has a service list");
    let page: Vec<&str> = page.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(tray, page);
    assert_eq!(
        tray.first(),
        Some(&"dns"),
        "DNS starts first, so it is first"
    );
    assert!(snapshot.configured);
}

/// Plan 05 makes an unparseable `sites.json` an error rather than an empty list, and the tray
/// says so instead of quietly showing "no sites" over a file full of them.
#[test]
fn an_unreadable_sites_json_sets_the_error_flag() {
    let (_tmp, state) = state_with_nginx();
    let paths = state.runtime().expect("a runtime").paths.clone();
    std::fs::write(paths.sites_file(), "{ not json").expect("the fixture writes sites.json");

    let snapshot = snapshot_from(&state, false);

    assert!(snapshot.sites_error);
    assert!(snapshot.sites.is_empty());
}

/// A native menu cannot call the frontend's `t()`, but it still follows the language setting.
#[test]
fn a_snapshot_carries_the_configured_language() {
    let (_tmp, state) = state_with_nginx();
    state
        .runtime()
        .expect("a runtime")
        .config
        .update(|c| c.language = "en".into())
        .expect("the language is written");

    let snapshot = snapshot_from(&state, false);

    assert_eq!(snapshot.lang, Language::En);
    let menu = model::build(&snapshot);
    assert!(
        menu.items.iter().any(|item| matches!(
            item,
            TrayItem::Command { id, label, .. } if id == ID_QUIT && label == "Quit"
        )),
        "{:?}",
        menu.items
    );
}

/// Building a menu is one main-thread hop per item, so the app can begin quitting between
/// `to_menu` and `set_menu`. The normal menu that was already in flight must never land on top
/// of the "Durduruluyor…" one `paint_quitting` drew — and on the native `terminate:` path the
/// main thread is blocked in `block_on`, so that `set_menu` would never be answered either.
#[test]
fn a_menu_built_before_the_quit_is_never_committed_over_the_quitting_one() {
    // The generation is the same in all four: this test is about the quit flag alone.
    assert!(
        !should_paint(false, true, 1, 1),
        "a normal menu is dropped once the quit has begun"
    );
    assert!(
        should_paint(true, true, 1, 1),
        "the quitting menu itself is exactly what has to land"
    );
    assert!(should_paint(false, false, 1, 1), "the ordinary case");
    assert!(
        should_paint(true, false, 1, 1),
        "a quitting menu whose flag somehow cleared is still the menu that was asked for"
    );
}

/// The debounce is the mechanism the whole rebuild rests on: a burst collapses into one repaint,
/// and an event arriving after the flag is cleared (i.e. while the snapshot is being read) earns
/// exactly one more.
#[test]
fn a_burst_of_rebuild_requests_collapses_into_one() {
    let state = TrayState::default();

    assert!(state.begin_pending(), "the first caller of a burst wins");
    assert!(!state.begin_pending(), "the second is already covered");
    assert!(!state.begin_pending(), "and so is the third");

    state.clear_pending();
    assert!(
        state.begin_pending(),
        "an event arriving during the snapshot earns the next rebuild"
    );
    assert!(!state.begin_pending());
}

/// The quit's inline "Durduruluyor…" repaint and a debounced normal one can overlap: the worker
/// reads `is_quitting` before the flag goes up, and its `set_menu` then lands on top of the menu
/// the quit already painted. Every paint claims a generation before it builds, so a paint whose
/// generation has moved on is dropped instead of applied — and the quitting menu, which is the one
/// that has to land, is never dropped by this rule.
#[test]
fn a_repaint_whose_generation_moved_is_dropped() {
    let state = TrayState::default();

    let mine = state.begin_paint();
    assert!(
        should_paint(false, false, mine, state.generation()),
        "the paint that owns the tray applies"
    );

    let newer = state.begin_paint();
    assert!(
        !should_paint(false, false, mine, state.generation()),
        "a newer paint has claimed the tray since"
    );
    assert!(should_paint(false, false, newer, state.generation()));
    assert!(
        should_paint(true, false, mine, state.generation()),
        "the quitting menu is never dropped for being late"
    );
}

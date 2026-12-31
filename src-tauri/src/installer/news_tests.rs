use super::*;
use crate::installer::catalog::ActiveCatalog;
use crate::installer::install::testkit::state_with_fake_php;
use crate::installer::manifest::Manifest;
use std::collections::BTreeSet;
use std::sync::Arc;

/// Makes the list offer PHP 8.6.2 as well, as the robot would add it.
fn list_php_8_6(state: &AppState) {
    let mut manifest = Manifest::clone(&state.manifest());
    let php = manifest.packages.get_mut("php").unwrap();
    let mut newer = php.versions[0].clone();
    newer.version = "8.6.2".into();
    newer.series = Some("8.6".into());
    newer.default = false;
    php.versions.insert(0, newer);
    state.set_catalog(ActiveCatalog::bundled(Arc::new(manifest)));
}

fn seen(state: &AppState) -> Option<SeenSeries> {
    state.runtime().unwrap().config.get().seen_series
}

/// What the Services page would announce for PHP.
fn announced(state: &AppState) -> Vec<String> {
    let seen = seen(state);
    let paths = &state.runtime().unwrap().paths;
    let catalog = state
        .registry
        .catalog(&state.manifest(), paths, seen.as_ref());
    let php = catalog.into_iter().find(|e| e.id == "php").unwrap();
    php.new_series.into_iter().map(|s| s.series).collect()
}

/// The app knew these series when it was built; a list that already holds more is news.
#[test]
fn the_baseline_is_the_list_the_app_was_built_with() {
    let (_tmp, state, _paths) = state_with_fake_php();
    list_php_8_6(&state);
    assert!(announced(&state).is_empty(), "nothing before a baseline");

    ensure_baseline(&state).unwrap();
    assert_eq!(announced(&state), ["8.6"]);

    // Only the first start: what was dismissed since then stays dismissed.
    dismiss_series(&state, "php", "8.6").unwrap();
    ensure_baseline(&state).unwrap();
    assert!(announced(&state).is_empty());
}

#[test]
fn what_the_wizard_listed_is_no_news() {
    let (_tmp, state, _paths) = state_with_fake_php();
    list_php_8_6(&state);
    see_listed(&state).unwrap();
    assert!(seen(&state).unwrap()["php"].contains("8.6"));
    ensure_baseline(&state).unwrap();
    assert!(announced(&state).is_empty());
}

#[test]
fn only_what_is_announced_can_be_dismissed() {
    let (_tmp, state, _paths) = state_with_fake_php();
    list_php_8_6(&state);
    ensure_baseline(&state).unwrap();
    let before = seen(&state);
    dismiss_series(&state, "php", "9.9").unwrap();
    dismiss_series(&state, "nope", "8.6").unwrap();
    assert_eq!(seen(&state), before);
    dismiss_series(&state, "php", "8.6").unwrap();
    assert!(seen(&state).unwrap()["php"].contains("8.6"));
}

/// A list comes every few days; the same series is only told about once.
#[test]
fn news_since_names_only_what_the_previous_list_did_not_have() {
    let (_tmp, state, _paths) = state_with_fake_php();
    ensure_baseline(&state).unwrap();
    let mut known = SeenSeries::new();
    list_php_8_6(&state);
    assert_eq!(news_since(&state, &known), ["PHP 8.6"]);
    known.insert("php".into(), BTreeSet::from(["8.6".to_string()]));
    assert!(news_since(&state, &known).is_empty());
}

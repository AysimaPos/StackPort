//! What the user has been told about new series (`services::series`), kept in the app's settings.

use std::collections::BTreeSet;

use crate::core::config::ConfigStore;
use crate::core::errors::AppResult;
use crate::core::events::PACKAGES_CHANGED;
use crate::core::state::AppState;
use crate::services::series::{listed_series, new_series, see, NewSeries, SeenSeries};
use crate::services::traits::Package;

/// Gives an app that was set up before series were announced its starting point: the list it was
/// built with. Without one nothing is announced, so everything newer shows up from here on.
pub fn ensure_baseline(state: &AppState) -> AppResult<()> {
    let rt = state.runtime()?;
    if rt.config.get().seen_series.is_some() {
        return Ok(());
    }
    let listed = listed_series(&state.registry, state.bundled_manifest());
    rt.config.update(|c| see(&mut c.seen_series, listed))?;
    state.sink.emit(PACKAGES_CHANGED, serde_json::json!({}));
    Ok(())
}

/// The user has just chosen from the active list, so nothing in it is news to them.
pub fn see_listed(state: &AppState) -> AppResult<()> {
    let listed = listed_series(&state.registry, &state.manifest());
    let rt = state.runtime()?;
    rt.config.update(|c| see(&mut c.seen_series, listed))?;
    Ok(())
}

/// Installed is seen: the series is not announced again should the user remove it later.
pub(super) fn see_installed(config: &ConfigStore, pkg: &dyn Package, version: &str) {
    if config.get().seen_series.is_none() {
        return;
    }
    let one = one_series(pkg.id(), pkg.line(version));
    if let Err(e) = config.update(|c| see(&mut c.seen_series, one)) {
        log::warn!("{} {version} may be announced again: {e}", pkg.id());
    }
}

/// Stops announcing `series` of package `id`. It stays in the list of versions. Asking for one
/// that is not announced changes nothing.
pub fn dismiss_series(state: &AppState, id: &str, series: &str) -> AppResult<()> {
    let rt = state.runtime()?;
    let seen = rt.config.get().seen_series.unwrap_or_default();
    let announced = state.registry.get(id).is_some_and(|pkg| {
        let news = unseen(state, pkg.as_ref(), seen.get(id));
        news.iter().any(|s| s.series == series)
    });
    if !announced {
        return Ok(());
    }
    let one = one_series(id, series.to_string());
    rt.config.update(|c| see(&mut c.seen_series, one))?;
    state.sink.emit(PACKAGES_CHANGED, serde_json::json!({}));
    Ok(())
}

/// The announced series that are not in `known`, the list before the active one, as names to show:
/// "Node.js 26".
pub fn news_since(state: &AppState, known: &SeenSeries) -> Vec<String> {
    let Ok(rt) = state.runtime() else {
        return Vec::new();
    };
    let Some(seen) = rt.config.get().seen_series else {
        return Vec::new();
    };
    let listed_before = |id: &str, series: &str| known.get(id).is_some_and(|s| s.contains(series));
    let mut names = Vec::new();
    for pkg in state.registry.all() {
        for news in unseen(state, pkg.as_ref(), seen.get(pkg.id())) {
            if !listed_before(pkg.id(), &news.series) {
                names.push(format!("{} {}", pkg.display_name(), news.series));
            }
        }
    }
    names
}

fn one_series(id: &str, series: String) -> SeenSeries {
    SeenSeries::from([(id.to_string(), BTreeSet::from([series]))])
}

fn unseen(state: &AppState, pkg: &dyn Package, seen: Option<&BTreeSet<String>>) -> Vec<NewSeries> {
    let Ok(rt) = state.runtime() else {
        return Vec::new();
    };
    let installed = pkg.installed(&rt.paths);
    let nothing = BTreeSet::new();
    new_series(pkg, &state.manifest(), &installed, seen.unwrap_or(&nothing))
}

#[cfg(test)]
#[path = "news_tests.rs"]
mod tests;

//! What the tray menu is built **from**: the live snapshot, and the language it is worded in.
//! A pure split out of `mod.rs` (addendum A7), which keeps the tray handle and the debounce.
use tauri::{AppHandle, Manager};

use crate::core::state::AppState;
use crate::tray::labels::Language;
use crate::tray::model::{TraySite, TraySnapshot};

/// The configured language, or Turkish while there is no runtime to read it from.
pub fn language_of(app: &AppHandle) -> Language {
    app.try_state::<AppState>()
        .map(|state| language_of_state(&state))
        .unwrap_or_default()
}

pub(crate) fn language_of_state(state: &AppState) -> Language {
    state
        .runtime()
        .map(|rt| Language::from_code(&rt.config.get().language))
        .unwrap_or_default()
}

/// The live snapshot the menu is built from. Two parts on purpose: everything that needs an
/// `AppHandle` is here, and [`snapshot_from`] — which is all of the decisions — is testable
/// without a running app.
pub fn snapshot(app: &AppHandle) -> TraySnapshot {
    let quitting = crate::app::quit::is_quitting(app);
    match app.try_state::<AppState>() {
        Some(state) => snapshot_from(&state, quitting),
        None => TraySnapshot {
            quitting,
            ..Default::default()
        },
    }
}

/// Reads the app into a snapshot. Nothing here fails: a tray that shows no services is better
/// than no tray, and an unreadable `sites.json` is a flag the menu can say out loud.
pub(crate) fn snapshot_from(state: &AppState, quitting: bool) -> TraySnapshot {
    let Ok(rt) = state.runtime() else {
        return TraySnapshot {
            quitting,
            configured: false,
            ..Default::default()
        };
    };
    let config = rt.config.get();
    let (sites, sites_error) = match crate::sites::store::load(&rt.paths) {
        Ok(list) => (
            list.iter()
                .map(|site| TraySite {
                    id: site.id.clone(),
                    label: site.domain.clone(),
                    // Prefers HTTPS and falls back to HTTP by itself, so the tray never has to
                    // decide a scheme.
                    url: crate::sites::service::site_url(&rt.paths, &config, site),
                })
                .collect(),
            false,
        ),
        // `load`, not the tolerant `load_or_log`: the tray has a line to say "unreadable" with,
        // so it says that rather than showing an empty list over a file full of sites (P2).
        Err(e) => {
            log::error!("the tray could not read sites.json: {e}");
            (Vec::new(), true)
        }
    };
    TraySnapshot {
        lang: Language::from_code(&config.language),
        configured: true,
        setup_completed: config.setup.completed,
        quitting,
        services: crate::commands::services::all_statuses(state).unwrap_or_default(),
        sites,
        sites_error,
        phpmyadmin_url: crate::services::phpmyadmin::installed_phpmyadmin(&rt.paths)
            .map(|_| crate::services::phpmyadmin::site_url(config.ports.http)),
    }
}

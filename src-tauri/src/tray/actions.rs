//! Menu id → the same function the matching IPC command calls. No business logic here.
//!
//! A menu event arrives on the main thread, so nothing is done there: [`handle`] parses the id
//! and hands the work to a spawned task (starting mysqld on the main thread would freeze the
//! menu bar for a minute). The verbs themselves are `commands::services_verbs`, which is what
//! the IPC commands call too — one sequence, one place (controller ruling Q5).
use tauri::menu::MenuEvent;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;

use crate::commands::services::{
    reload_checked, restart_checked, start_all_checked, start_checked, stop_all_checked,
    stop_checked,
};
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::events::APP_ERROR;
use crate::core::state::AppState;
use crate::core::text::msg;
use crate::services::phpmyadmin;
use crate::sites::store;
use crate::tray::model::{parse_action, ServiceVerb, TrayAction};

/// What is left for the `AppHandle` once the `AppState` half of an action is done. Splitting it
/// this way is what makes the dispatch testable without a running app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Nothing further; the action either finished or was deliberately ignored.
    Done,
    Open(String),
    ShowWindow,
    Quit,
}

/// The menu was built from a snapshot and is clicked later, so its targets can disappear in
/// between — a service uninstalled, a site removed in the window. That is not the user's mistake
/// and not worth a dialog: it is a log line, and the next rebuild drops the item.
fn is_gone(error: &AppError) -> bool {
    matches!(error.kind, ErrorKind::NotInstalled | ErrorKind::NotFound)
}

/// Everything an action does that needs only [`AppState`].
pub(crate) async fn perform(state: &AppState, action: &TrayAction) -> AppResult<Outcome> {
    match action {
        TrayAction::Service { id, verb } => {
            let result = match verb {
                ServiceVerb::Start => start_checked(state, id).await,
                ServiceVerb::Stop => stop_checked(state, id).await,
                ServiceVerb::Restart => restart_checked(state, id).await,
                ServiceVerb::Reload => reload_checked(state, id).await,
            };
            match result {
                Ok(_) => Ok(Outcome::Done),
                Err(e) if is_gone(&e) => {
                    log::warn!("the tray asked for a service that is gone ({id}): {e}");
                    Ok(Outcome::Done)
                }
                Err(e) => Err(e),
            }
        }
        TrayAction::StartAll => start_all_checked(state).await.map(|_| Outcome::Done),
        TrayAction::StopAll => stop_all_checked(state).await.map(|_| Outcome::Done),
        TrayAction::OpenSite(id) => {
            let rt = state.runtime()?;
            let paths = rt.paths.clone();
            let config = rt.config.get();
            let wanted = id.clone();
            // `sites.json` is small, but it is still a filesystem read, so it goes off the async
            // runtime like every other one (CLAUDE.md §4.3, fix round 1 M2) — the tray's own
            // snapshot already does the same through `spawn_blocking`.
            let url = crate::commands::blocking(move || {
                let sites = store::load(&paths)?;
                Ok(store::find(&sites, &wanted)
                    .map(|site| crate::sites::service::site_url(&paths, &config, site)))
            })
            .await?;
            match url {
                Some(url) => Ok(Outcome::Open(url)),
                None => {
                    log::warn!("the tray asked for a site that is gone ({id})");
                    Ok(Outcome::Done)
                }
            }
        }
        TrayAction::OpenPhpMyAdmin => Ok(Outcome::Open(phpmyadmin::site_url(
            state.runtime()?.config.get().ports.http,
        ))),
        TrayAction::ShowWindow => Ok(Outcome::ShowWindow),
        TrayAction::Quit => Ok(Outcome::Quit),
    }
}

/// The tray's `on_menu_event`. The app menu's ids arrive here too (and ours arrive there):
/// `parse_action` answers `None` for anything this menu did not hand out, so neither handler can
/// act on the other's items.
pub fn handle(app: &AppHandle, event: MenuEvent) {
    let Some(action) = parse_action(event.id().as_ref()) else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move { run(app, action).await });
}

async fn run(app: AppHandle, action: TrayAction) {
    // Neither of these needs the application state, and both have to work before setup.
    match action {
        TrayAction::ShowWindow => return crate::app::window::show(&app),
        TrayAction::Quit => return crate::app::quit::request_quit(&app),
        _ => {}
    }
    // The borrow below outlives the `.await`, and that is safe rather than sloppy: `State<'_, T>`
    // is a plain `&'r T` (`tauri/src/state.rs:21`) and `StateManager::try_get` releases the map's
    // mutex before it hands the reference back (`:160-170`), so **no lock is held across the
    // await** — the rule audit 9-C4 states. It cannot be shortened either: `perform` and the
    // `*_checked` verbs take `&AppState` because ruling Q5 makes them the very functions the IPC
    // commands call, and the crate manages `AppState` by value, so there is no `Arc` to clone.
    let outcome = {
        let Some(state) = app.try_state::<AppState>() else {
            log::warn!("a tray action arrived before the application state was managed");
            return;
        };
        perform(&state, &action).await
    };
    match outcome {
        Ok(Outcome::Done) => {}
        Ok(Outcome::Open(url)) => {
            if let Err(e) = app.opener().open_url(&url, None::<&str>) {
                report(
                    &app,
                    AppError::internal(msg!(
                        "Adres tarayıcıda açılamadı",
                        "The address could not be opened in the browser"
                    ))
                    .details(e.to_string()),
                );
            }
        }
        // `run` returns above for both of these; the arms exist so a new `Outcome` cannot be
        // added without deciding what the tray does with it.
        Ok(Outcome::ShowWindow) => crate::app::window::show(&app),
        Ok(Outcome::Quit) => crate::app::quit::request_quit(&app),
        Err(e) => report(&app, e),
    }
}

/// How a tray failure is delivered. `None` → the log and nothing else: the app is going down,
/// the main thread is `block_on`-ing the stop sequence, and both the window probe and the
/// notification would post to an event loop that will never pump again (review M10, the same
/// rule as [`crate::app::notify::should_notify`] and
/// [`crate::app::window::settings_change_plan`]). `Some(true)` → a toast in the open window,
/// `Some(false)` → a macOS notification. A window whose visibility cannot be read counts as
/// hidden.
pub(crate) fn delivery(quitting: bool, visible: impl FnOnce() -> bool) -> Option<bool> {
    if quitting {
        return None;
    }
    Some(visible())
}

/// The one way a tray failure reaches the user. With the window up it is a toast, through the
/// `app:error` event the frontend already listens for; with the window hidden — the tray's
/// normal state — a toast nobody can see is no report at all, so that case gets a macOS
/// notification instead. A window whose visibility cannot be read counts as hidden.
fn report(app: &AppHandle, error: AppError) {
    log::warn!("a tray action failed: {error}");
    // The quit flag first, the window probe lazily behind it — see [`delivery`].
    let Some(visible) = delivery(crate::app::quit::is_quitting(app), || {
        crate::app::window::window_of(app)
            .and_then(|window| window.is_visible().ok())
            .unwrap_or(false)
    }) else {
        return;
    };
    if visible {
        match serde_json::to_value(&error) {
            Ok(payload) => {
                if let Err(e) = app.emit(APP_ERROR, payload) {
                    log::warn!("a tray failure could not be announced: {e}");
                }
            }
            Err(e) => log::warn!("a tray failure could not be serialised: {e}"),
        }
        return;
    }
    // The app's own name as the title: the two notification labels belong to a *service*
    // failure ("Nginx durdu"), and there is no service to name here.
    // `notification()` panics when the plugin is unregistered — unlike the autostart one it
    // needs no `try_state` guard, because `lib.rs` registers it unconditionally.
    if let Err(e) = app
        .notification()
        .builder()
        .title(app.package_info().name.clone())
        .body(error.message.to_string())
        .show()
    {
        log::warn!("a tray failure notification was not shown: {e}");
    }
}

#[cfg(test)]
#[path = "actions_tests.rs"]
mod tests;

//! The run loop's three arms: hold an exit until the quit path has run, bring the window back
//! from the Dock, and stop everything on the native `terminate:` paths.
//!
//! It lives next to the quit path rather than in `lib.rs` because it *is* the quit path's other
//! half, and because `lib.rs` is meant to be registration only (CLAUDE.md §4.1).
use tauri::{AppHandle, Manager, RunEvent};

use crate::app::quit::{self, QuitFlag};
use crate::core::state::AppState;

/// Every `RunEvent` StackPort acts on. `Builder::run` takes this by function item.
pub(crate) fn on_run_event(app: &AppHandle, event: RunEvent) {
    match event {
        RunEvent::ExitRequested { code, api, .. } => {
            if quit::is_quitting(app) {
                // Our own `app.exit(0)` at the end of `stop_everything` comes back through here.
                log::debug!("exit requested (code {code:?}) while quitting; letting it through");
                return;
            }
            // Nothing has been stopped yet: hold the exit, run the one quit path, and let the
            // `app.exit(0)` at its end come back through here with the flag set.
            log::info!("exit requested (code {code:?}); holding it for the quit path");
            api.prevent_exit();
            quit::request_quit(app);
        }
        // The window is hidden, the Dock icon is not: clicking it has to bring the window back,
        // or the user has an icon that does nothing. Only while nothing is on screen, though —
        // `show` re-applies the configured window mode, and a Dock click on a window that is
        // already up would re-maximise it under the user's hands. And never while quitting: the
        // services are going down, so re-opening the window would show a dying app.
        RunEvent::Reopen {
            has_visible_windows,
            ..
        } => {
            if !has_visible_windows && !quit::is_quitting(app) {
                crate::app::window::show(app);
            }
        }
        RunEvent::Exit => on_exit(app),
        _ => {}
    }
}

/// The safety net for the native `terminate:` paths macOS does not route through
/// `ExitRequested` (the Dock icon's Quit, logout, `AppHandle::restart`): tao implements no
/// `applicationShouldTerminate:`, so there is no veto and nothing async can run there. After a
/// clean `request_quit` it finds nothing running and returns at once.
fn on_exit(app: &AppHandle) {
    // The flag goes up before anything else (fix round 1, I1). On this path nothing set it, and
    // the stop below blocks the main thread: while it runs, the failure notifier must not probe
    // the window and the tray must not repaint, because both would post to an event loop that is
    // not pumping and park the thread they run on — which at logout is the difference between a
    // clean stop and macOS force-killing the app with mysqld and nginx still holding their ports.
    // After a clean quit the sequence has already run to completion, and a second pass would
    // spend the whole budget again (review M9), so `exit_needs_stop` decides both.
    if let Some(flag) = app.try_state::<QuitFlag>() {
        if !quit::exit_needs_stop(&flag) {
            log::debug!("exit: the quit path already stopped everything");
            return;
        }
    }
    // `try_state` because `setup()` may have bailed before managing anything.
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let budget = quit::shutdown_budget(&state);
    // The same sequence the quit path awaits, run to completion here instead.
    tauri::async_runtime::block_on(quit::stop_services_then_dns(&state, budget));
}

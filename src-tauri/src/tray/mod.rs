//! The menu-bar icon (spec §3.1): a pure menu model plus thin Tauri glue.
//!
//! [`model`] decides what the menu says, [`menu`] turns that into a real `tauri::menu::Menu`,
//! [`actions`] runs what a click asks for and [`icon`] hands out the three template icons. This
//! file is the seam between them and the live app: it holds the tray handle, takes the snapshot
//! the model is built from, and debounces the rebuild.
//!
//! **Nothing here takes `AppState::sites_ops` and nothing here re-renders** (Global Constraints):
//! the snapshot only *reads* `sites.json`, and every action is a start/stop/open/show/quit.
pub mod actions;
pub mod icon;
pub mod labels;
pub mod menu;
pub mod model;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Listener, Manager};

use crate::core::errors::{AppError, AppResult};
use crate::core::events::{PACKAGES_CHANGED, SERVICE_STATUS, SETTINGS_CHANGED, SITES_CHANGED};
use crate::core::state::AppState;
use crate::core::text::msg;
use crate::tray::model::{TrayHealth, TrayMenu, TraySnapshot};

pub const TRAY_ID: &str = "stackport";

/// A burst of events — a `start_all` emits one `service:status` per service — is collapsed into
/// one rebuild. Long enough to swallow the burst, short enough that the menu is already right by
/// the time a hand reaches the menu bar.
const DEBOUNCE: Duration = Duration::from_millis(150);

/// The tray's own managed state: the handle every repaint goes through, and the debounce flag.
///
/// The handle is held rather than looked up by id (controller ruling Q7) — it is set once in
/// [`install`] and cloned out for each repaint, so nothing has to search the tray registry and
/// nothing can paint a tray this app did not build.
#[derive(Default)]
pub struct TrayState {
    icon: Mutex<Option<TrayIcon>>,
    pending: AtomicBool,
    /// Claimed by every paint before it begins. Building a menu is one main-thread hop per item,
    /// so a worker can still be holding one when a newer paint — the quit's inline
    /// "Durduruluyor…", or simply the next debounced rebuild — has already been applied; the
    /// builder compares the number it claimed against this one and drops a menu that is no longer
    /// the current answer instead of applying it over a newer one.
    generation: AtomicU64,
}

impl TrayState {
    fn set_icon(&self, icon: TrayIcon) {
        match self.icon.lock() {
            Ok(mut slot) => *slot = Some(icon),
            Err(_) => log::error!("the tray handle slot is poisoned; the menu will not repaint"),
        }
    }

    /// A clone of the handle. `TrayIcon` is reference counted, so the clone is the same icon —
    /// and taking it by value is what keeps the `std::sync::Mutex` out of the async code below.
    fn icon(&self) -> Option<TrayIcon> {
        self.icon.lock().ok().and_then(|slot| slot.clone())
    }

    /// `true` for the first caller of a burst; the rest are already covered by its rebuild.
    fn begin_pending(&self) -> bool {
        !self.pending.swap(true, Ordering::SeqCst)
    }

    /// Cleared *before* the snapshot is taken, so an event that arrives while the snapshot is
    /// being read schedules another rebuild instead of being swallowed by this one.
    fn clear_pending(&self) {
        self.pending.store(false, Ordering::SeqCst);
    }

    /// Claims the tray for a paint that is starting and returns the generation it owns.
    fn begin_paint(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// The generation of the most recent paint to have begun.
    fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }
}

/// Builds the tray icon, keeps its handle, subscribes to everything that changes the menu and
/// paints it once. A failure here is not fatal — `lib.rs` logs it and the window still works.
pub fn install(app: &AppHandle) -> AppResult<()> {
    app.manage(TrayState::default());
    let tray = TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon::image_for(TrayHealth::Stopped)?)
        .icon_as_template(true)
        .show_menu_on_left_click(true)
        .on_menu_event(actions::handle)
        .build(app)
        .map_err(|e| {
            AppError::internal(msg!(
                "Menü çubuğu simgesi oluşturulamadı",
                "The menu bar icon could not be created"
            ))
            .details(e.to_string())
        })?;
    match app.try_state::<TrayState>() {
        Some(state) => state.set_icon(tray),
        // Unreachable: `manage` ran three lines up. Dropping the handle here would remove the
        // icon again (it is reference counted), so say why rather than fail silently.
        None => log::error!("the tray state went missing right after it was managed"),
    }
    // `settings:changed` is also what a language change emits, and `packages:changed` is what an
    // install/uninstall emits — both change which services the menu lists.
    for event in [
        SERVICE_STATUS,
        SETTINGS_CHANGED,
        SITES_CHANGED,
        PACKAGES_CHANGED,
    ] {
        let handle = app.clone();
        app.listen(event, move |_| rebuild(&handle));
    }
    // The first menu is painted here and now, not through the debounce (fix round 1, M1):
    // `TrayIconBuilder` was built without a `.menu(..)`, so a debounced first paint would leave
    // the icon with nothing to show for 150 ms. `install` runs on the main thread, where every
    // menu call is inline, and the one `sites.json` read this costs happens during `setup()`.
    let first = snapshot(app);
    let quitting = first.quitting;
    paint(app, &model::build(&first), quitting);
    Ok(())
}

/// Repaints the menu, at most once per [`DEBOUNCE`].
///
/// Every `tauri::menu::*` and `TrayIcon::set_*` call hops to the main thread and blocks on the
/// answer, so this is safe from a spawned task and **unsafe** from anywhere the main thread is
/// itself waiting on — which is exactly why the quit path stops services in a spawned task.
pub fn rebuild(app: &AppHandle) {
    let Some(state) = app.try_state::<TrayState>() else {
        log::debug!("no tray to rebuild yet");
        return;
    };
    if !state.begin_pending() {
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(DEBOUNCE).await;
        if let Some(state) = handle.try_state::<TrayState>() {
            state.clear_pending();
        }
        // Not while the app is going down (fix round 1, I1). `paint_quitting` has already drawn
        // the "Durduruluyor…" menu, and on the native `terminate:` path the main thread is
        // blocked in `block_on` for the whole stop — a `set_menu` from here would post to an
        // event loop that is not pumping and park this task until the budget ran out.
        if crate::app::quit::is_quitting(&handle) {
            return;
        }
        // The snapshot reads `sites.json`, so it goes off the async runtime (CLAUDE.md §4.3).
        let for_blocking = handle.clone();
        match tauri::async_runtime::spawn_blocking(move || snapshot(&for_blocking)).await {
            Ok(snapshot) => {
                let quitting = snapshot.quitting;
                paint(&handle, &model::build(&snapshot), quitting)
            }
            Err(e) => log::warn!("the tray snapshot could not be taken: {e}"),
        }
    });
}

/// The "Durduruluyor…" repaint, drawn **synchronously** on the held handle so it is on screen
/// before the first service goes down (controller ruling Q3). It bypasses the debounce for the
/// same reason, and it deliberately skips the `sites.json` read: [`model::build`] returns early
/// for a quitting snapshot, so nothing it would produce is ever looked at.
pub fn paint_quitting(app: &AppHandle) {
    let snapshot = match app.try_state::<AppState>() {
        Some(state) => TraySnapshot {
            lang: language_of_state(&state),
            quitting: true,
            services: crate::commands::services::all_statuses(&state).unwrap_or_default(),
            ..Default::default()
        },
        None => TraySnapshot {
            quitting: true,
            ..Default::default()
        },
    };
    paint(app, &model::build(&snapshot), true);
}

/// Whether a menu that has just been built may still be committed to the tray.
///
/// Pure, because it is the whole of the decision. Two ways a built menu can already be stale:
/// the quit began while it was being built — the "Durduruluyor…" menu must never be overwritten
/// by a normal one that was in flight, and on the native `terminate:` path the main thread is
/// blocked in `block_on` so the `set_menu` would not be answered anyway — or another paint
/// claimed the tray in the meantime, which the flag alone cannot see. A quitting menu is always
/// allowed: it *is* the one that has to land, however late it is.
pub(crate) fn should_paint(
    is_quitting_menu: bool,
    quitting_now: bool,
    painted_at: u64,
    current: u64,
) -> bool {
    is_quitting_menu || (!quitting_now && painted_at == current)
}

/// Hands a built model to the live tray. Everything that can go wrong here is cosmetic, so it is
/// logged rather than propagated: a stale menu is better than a quit that does not happen.
///
/// `is_quitting_menu` says which kind of menu this is, so the re-check `menu::apply` makes after
/// the build (one main-thread hop per item) can tell "the quit started while I was building"
/// from "this is the quitting menu".
fn paint(app: &AppHandle, model: &TrayMenu, is_quitting_menu: bool) {
    let Some(state) = app.try_state::<TrayState>() else {
        log::debug!("no tray state to paint onto");
        return;
    };
    let Some(tray) = state.icon() else {
        log::warn!("there is no tray icon to paint onto");
        return;
    };
    // Claimed here rather than where the model was built: this is the window `menu::apply`'s own
    // re-check covers, from the first main-thread hop to the `set_menu`.
    let painted_at = state.begin_paint();
    let guard = || {
        should_paint(
            is_quitting_menu,
            crate::app::quit::is_quitting(app),
            painted_at,
            state.generation(),
        )
    };
    if let Err(e) = menu::apply(app, &tray, model, guard) {
        log::warn!("the tray menu was not repainted: {e}");
    }
}

/// The snapshot and the language it is worded in, next door (addendum A7).
#[path = "snapshot.rs"]
mod snap;
pub use snap::*;

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;

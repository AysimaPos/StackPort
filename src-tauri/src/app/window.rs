//! Show/hide, the Dock activation policy, the window mode and the hidden-start rule.
//!
//! Closing the window never closes StackPort (spec §3.1): the close button hides it and the app
//! keeps running in the menu bar. Because the window is hidden and never destroyed, the
//! "last window destroyed" `RunEvent::ExitRequested` never fires either.
//!
//! The Dock icon follows the window: `Regular` while it is up, `Accessory` once it is hidden.
//! A bundled build starts as an accessory app anyway (`src-tauri/Info.plist` sets
//! `LSUIElement`, controller ruling Q1), so a hidden login start never flashes an icon; a dev
//! build is unbundled and therefore starts `Regular`, which is why the hidden path sets
//! `Accessory` explicitly (CLAUDE.md §8: tray/autostart behaviour is verified in the bundle).
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use tauri::webview::{PageLoadEvent, PageLoadPayload};
use tauri::{ActivationPolicy, AppHandle, Listener, Manager, Webview, WebviewWindow, WindowEvent};

use crate::core::config::{Theme, WindowMode};
use crate::core::events::SETTINGS_CHANGED;
use crate::core::state::AppState;

/// The label of the one window, as `tauri.conf.json` declares it.
pub const MAIN_WINDOW: &str = "main";

/// How long the first appearance waits for the page. A page that never reports back must not
/// leave the user without a window.
const FIRST_SHOW_TIMEOUT: Duration = Duration::from_secs(3);

/// The window mode that was applied last, so that only a new one touches the window.
#[derive(Default)]
pub struct AppliedMode(Mutex<Option<WindowMode>>);

impl AppliedMode {
    /// Remembers `mode` and says whether it differs from the last one.
    pub fn replace(&self, mode: WindowMode) -> bool {
        let mut last = self.0.lock().unwrap_or_else(|e| e.into_inner());
        last.replace(mode) != Some(mode)
    }
}

/// Whether the window still has to appear for the first time. The page and the timeout both ask,
/// and one of them gets it.
#[derive(Default)]
pub struct FirstShow(AtomicBool);

impl FirstShow {
    pub fn expect(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn take(&self) -> bool {
        self.0.swap(false, Ordering::SeqCst)
    }
}

/// Whether this process was started by the login item. Matched exactly: a stray `-hidden`
/// somewhere in `argv` must not put the app into a state the user cannot get out of.
pub fn has_hidden_flag(args: &[String]) -> bool {
    args.iter().any(|a| a == crate::autostart::HIDDEN_FLAG)
}

/// Spec §6: a login start only stays hidden when there is a finished setup to hide.
///
/// The flag alone is not enough — the LaunchAgent keeps passing it after the root has been
/// deleted or the setup abandoned, and a hidden window with an unfinished wizard behind it
/// leaves the user no way in.
pub fn should_start_hidden(
    args: &[String],
    configured: bool,
    setup_completed: bool,
    start_hidden: bool,
) -> bool {
    has_hidden_flag(args) && configured && setup_completed && start_hidden
}

pub fn window_of(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(MAIN_WINDOW)
}

/// The configured window mode, or the default while there is no runtime to read it from.
fn configured_mode(app: &AppHandle) -> WindowMode {
    app.try_state::<AppState>()
        .and_then(|state| state.runtime().ok())
        .map(|rt| rt.config.get().window_mode)
        .unwrap_or_default()
}

/// Applies the window mode. A failure is logged, never propagated: a window that would not
/// maximise is still a usable window.
///
/// **This is the only place that maximises.** AppKit's `zoom:` is a toggle and tao queues it, so a
/// second `maximize()` before the first one has run undoes it. The configuration therefore must not
/// say `"maximized": true` (it did, and every start grew the window and shrank it again), and
/// `settings:changed` comes here only for a new mode.
///
/// **Every mode states the whole geometry, in both directions** (fix round 1, I2). A `Normal`
/// that only left full screen was inert: the user picked "normal" in Settings and the window
/// stayed maximised. `tauri-plugin-window-state` cannot rescue it either — with SIZE | POSITION it skips saving geometry while the window is maximised, so
/// the cached state stays the default and is filtered out on restore. `Normal` is still the one
/// mode in which the restored size and position are visible at all, because the other two
/// overwrite them on every start.
///
/// Both non-fullscreen modes leave full screen **first**: `maximize()`/`unmaximize()` do nothing
/// to a window that is still full screen, so the order is what makes Fullscreen → Maximized and
/// Fullscreen → Normal work.
pub fn apply_window_mode(window: &WebviewWindow, mode: WindowMode) {
    let applied = match mode {
        WindowMode::Maximized => window.set_fullscreen(false).and_then(|_| window.maximize()),
        WindowMode::Fullscreen => window.set_fullscreen(true),
        WindowMode::Normal => window
            .set_fullscreen(false)
            .and_then(|_| window.unmaximize()),
    };
    if let Err(e) = applied {
        log::warn!("window mode {mode:?} could not be applied: {e}");
    }
}

/// The appearance AppKit is told to use; `None` follows macOS. The page has its own copy of the
/// choice (`useTheme.ts`), but the window behind it, its drop-down menus and the file dialogs
/// only listen to this one.
pub fn native_theme(theme: Theme) -> Option<tauri::Theme> {
    match theme {
        Theme::System => None,
        Theme::Light => Some(tauri::Theme::Light),
        Theme::Dark => Some(tauri::Theme::Dark),
    }
}

fn apply_theme(app: &AppHandle) {
    let theme = app
        .try_state::<AppState>()
        .and_then(|state| state.runtime().ok())
        .map(|rt| rt.config.get().theme)
        .unwrap_or_default();
    app.set_theme(native_theme(theme));
}

/// Shows the window for the first time as soon as its page has loaded, so that it opens in its
/// final size and colours instead of blank.
pub fn show_when_loaded(app: &AppHandle) {
    let Some(pending) = app.try_state::<FirstShow>() else {
        return show(app);
    };
    pending.expect();
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_SHOW_TIMEOUT).await;
        if take_first_show(&handle) {
            log::warn!("the page did not load in {FIRST_SHOW_TIMEOUT:?}; showing the window");
            show(&handle);
        }
    });
}

fn take_first_show(app: &AppHandle) -> bool {
    app.try_state::<FirstShow>().is_some_and(|f| f.take())
}

/// `Builder::on_page_load` takes this by function item.
pub fn on_page_load(webview: &Webview, payload: &PageLoadPayload<'_>) {
    let app = webview.app_handle();
    if payload.event() == PageLoadEvent::Finished
        && webview.label() == MAIN_WINDOW
        && take_first_show(app)
    {
        show(app);
    }
}

/// Brings the window forward. The activation policy goes first so the Dock icon appears with
/// the window rather than a frame after it. A window that is already up keeps the size the user
/// gave it.
pub fn show(app: &AppHandle) {
    if let Err(e) = app.set_activation_policy(ActivationPolicy::Regular) {
        log::warn!("could not switch to the regular activation policy: {e}");
    }
    let Some(window) = window_of(app) else {
        log::warn!("there is no `{MAIN_WINDOW}` window to show");
        return;
    };
    let was_visible = window.is_visible().unwrap_or(false);
    if let Err(e) = window.show() {
        log::warn!("could not show the main window: {e}");
    }
    // A window hidden while minimised comes back minimised otherwise.
    if let Err(e) = window.unminimize() {
        log::warn!("could not unminimize the main window: {e}");
    }
    if !was_visible {
        apply_window_mode(&window, configured_mode(app));
    }
    if let Err(e) = window.set_focus() {
        log::warn!("could not focus the main window: {e}");
    }
}

/// Hides the window and gives the Dock icon back. StackPort keeps running in the menu bar.
pub fn hide(app: &AppHandle) {
    if let Some(window) = window_of(app) {
        if let Err(e) = window.hide() {
            log::warn!("could not hide the main window: {e}");
        }
    }
    if let Err(e) = app.set_activation_policy(ActivationPolicy::Accessory) {
        log::warn!("could not switch to the accessory activation policy: {e}");
    }
}

/// Whether the `settings:changed` listener does anything at all, and whether it applies the
/// window mode: `None` while the app is quitting, `Some(apply)` otherwise (review I4). Most
/// settings changes have nothing to do with the window (a package was installed, a service
/// starts with the app), and those must not resize it under the user's hands.
///
/// The order is load-bearing, not cosmetic. `is_visible`, `maximize` and every `menu::*`
/// builder inside [`crate::app::appmenu::install`] go through tauri's `run_main_thread!` — post
/// the task to the event loop, then `rx.recv()` with **no timeout**. Event listeners run inline
/// on the thread that emitted, and `app::lifecycle::on_exit` `block_on`s the whole stop
/// sequence on the main thread, so a `settings:changed` emitted from a tokio worker during a
/// logout shutdown parks that worker until the process dies — the loop is never going to pump
/// again. So the flag is read first and the probe is lazy behind it, exactly like
/// [`crate::app::notify::should_notify`].
pub fn settings_change_plan(
    quitting: bool,
    mode_changed: bool,
    visible: impl FnOnce() -> bool,
) -> Option<bool> {
    if quitting {
        return None;
    }
    Some(mode_changed && visible())
}

/// Wires the window into the shell: the close button hides instead of closing, and a settings
/// change applies the theme and a new window mode and rebuilds the native menu.
///
/// The window is still hidden here and gets its colours and its size now. Full screen has to wait
/// for `show`: a hidden window has no Space to move to.
pub fn install(app: &AppHandle) {
    let mode = configured_mode(app);
    let applied = AppliedMode::default();
    applied.replace(mode);
    app.manage(applied);
    app.manage(FirstShow::default());
    apply_theme(app);
    match window_of(app) {
        Some(window) => {
            if mode == WindowMode::Maximized {
                apply_window_mode(&window, mode);
            }
            let handle = app.clone();
            // `on_window_event` returns `()`, and the window-state plugin has a handler of its
            // own on the same event (it caches the live geometry there). Both run; that is the
            // behaviour we want, so neither is consolidated into the other.
            window.on_window_event(move |event| {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    hide(&handle);
                }
            });
        }
        None => log::warn!("there is no `{MAIN_WINDOW}` window to wire the shell onto"),
    }
    let handle = app.clone();
    app.listen(SETTINGS_CHANGED, move |_| {
        // The quit flag is read first and every main-thread round trip sits behind it — see
        // [`settings_change_plan`] for why. Nothing in this closure may call a window getter or
        // an `appmenu` builder before that flag has been consulted.
        let quitting = crate::app::quit::is_quitting(&handle);
        let mode = configured_mode(&handle);
        let mode_changed = handle
            .try_state::<AppliedMode>()
            .is_some_and(|applied| applied.replace(mode));
        let Some(apply_mode) = settings_change_plan(quitting, mode_changed, || {
            window_of(&handle)
                .and_then(|window| window.is_visible().ok())
                .unwrap_or(false)
        }) else {
            return;
        };
        apply_theme(&handle);
        // Only while it is on screen: re-maximising a hidden window would show it again.
        if apply_mode {
            if let Some(window) = window_of(&handle) {
                apply_window_mode(&window, mode);
            }
        }
        // The language may have changed, and the native menu is the one surface the frontend's
        // `t()` cannot reach. A stale menu is better than no app, so a failure is only logged.
        if let Err(e) = crate::app::appmenu::install(&handle) {
            log::warn!("app menu not rebuilt after a settings change: {e}");
        }
    });
}

#[cfg(test)]
#[path = "window_tests.rs"]
mod tests;

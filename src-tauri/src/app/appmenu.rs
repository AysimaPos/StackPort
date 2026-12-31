//! StackPort's own macOS app menu, whose Quit goes through the quit path.
//!
//! tauri's default menu ends in `PredefinedMenuItem::quit`, which is `sel!(terminate:)` →
//! `applicationWillTerminate:`. tao implements no `applicationShouldTerminate:`, so that exit
//! cannot be intercepted and the services would be left running. A **custom** `MenuItem` is
//! created with `sel!(fireMenuItemAction:)` and its accelerator is a plain `NSMenuItem` key
//! equivalent, so Cmd-Q on it delivers a `MenuEvent` that `Builder::on_menu_event` routes into
//! [`crate::app::quit::request_quit`]. `Builder::enable_macos_default_menu(false)` in `lib.rs`
//! is the other half: without it `Builder::build()` installs the default menu, and Cmd-Q in the
//! window between `build()` and this `install` would hit the uninterceptable item.
//!
//! Every label comes from [`crate::tray::labels`]; this module spells none of its own.
use tauri::menu::{MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::{AppHandle, Manager};

use crate::core::state::AppState;
use crate::tray::labels::{label, LabelKey, Language};

/// The id of our Quit item. Deliberately different from the tray's `"quit"`: both menus' events
/// reach both handlers, and each one only acts on the ids it hands out itself.
pub const MENU_QUIT: &str = "app:quit";

/// The language the menu is built in: the configured one, or the default while there is no
/// runtime to read it from (setup is unfinished, or the root has gone).
pub fn menu_language(configured: Option<&str>) -> Language {
    configured.map(Language::from_code).unwrap_or_default()
}

fn language_of(app: &AppHandle) -> Language {
    let configured = app
        .try_state::<AppState>()
        .and_then(|state| state.runtime().ok())
        .map(|rt| rt.config.get().language);
    menu_language(configured.as_deref())
}

/// Builds a fresh menu from the current language and installs it.
///
/// Idempotent — `set_as_app_menu` replaces whatever is there — so the `settings:changed`
/// listener simply calls it again after a language change, exactly like the tray rebuild.
pub fn install(app: &AppHandle) -> tauri::Result<()> {
    let lang = language_of(app);
    // Every predefined item needs its text as well: left alone, tauri writes it in English.
    let say = |key| label(lang, key);
    let quit = MenuItemBuilder::with_id(MENU_QUIT, say(LabelKey::MenuQuit))
        .accelerator("CmdOrCtrl+Q")
        .build(app)?;
    // macOS titles the first submenu after the bundle itself, so its text is only a fallback.
    let about = SubmenuBuilder::new(app, &app.package_info().name)
        .about_with_text(say(LabelKey::MenuAbout), None)
        .separator()
        .services_with_text(say(LabelKey::MenuServices))
        .separator()
        .hide_with_text(say(LabelKey::MenuHide))
        .hide_others_with_text(say(LabelKey::MenuHideOthers))
        .show_all_with_text(say(LabelKey::MenuShowAll))
        .separator()
        .item(&quit)
        .build()?;
    // Without these, Cmd-C/Cmd-V stop working in every text field in the app.
    let edit = SubmenuBuilder::new(app, say(LabelKey::MenuEdit))
        .undo_with_text(say(LabelKey::MenuUndo))
        .redo_with_text(say(LabelKey::MenuRedo))
        .separator()
        .cut_with_text(say(LabelKey::MenuCut))
        .copy_with_text(say(LabelKey::MenuCopy))
        .paste_with_text(say(LabelKey::MenuPaste))
        .select_all_with_text(say(LabelKey::MenuSelectAll))
        .build()?;
    // `WINDOW_SUBMENU_ID` is the id `init_for_nsapp` looks for to keep macOS's automatic
    // window list attached to this submenu.
    let window = SubmenuBuilder::with_id(
        app,
        tauri::menu::WINDOW_SUBMENU_ID,
        say(LabelKey::MenuWindow),
    )
    .minimize_with_text(say(LabelKey::MenuMinimize))
    .close_window_with_text(say(LabelKey::MenuClose))
    .build()?;
    let menu = MenuBuilder::new(app)
        .items(&[&about, &edit, &window])
        .build()?;
    menu.set_as_app_menu()?;
    Ok(())
}

#[cfg(test)]
#[path = "appmenu_tests.rs"]
mod tests;

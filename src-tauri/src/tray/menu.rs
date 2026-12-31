//! Turns a `TrayMenu` into a real `tauri::menu::Menu` and hands it to the tray icon.
//!
//! Every builder method in `tauri::menu` consumes `self`, and `item(&dyn IsMenuItem)` borrows,
//! so the tree is walked into **owned** [`MenuItemKind`]s first and the references are taken
//! from a `Vec` that outlives the call. Each of these calls hops to the main thread and blocks
//! on the answer — see [`crate::tray::rebuild`] for where that is safe from.
use tauri::menu::{IsMenuItem, Menu, MenuItem, MenuItemKind, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIcon;
use tauri::{AppHandle, Wry};

use crate::core::errors::{AppError, AppResult};
use crate::core::text::msg;
use crate::tray::icon::image_for;
use crate::tray::model::{TrayItem, TrayMenu};

/// muda has no plain label item, so a [`TrayItem::Text`] becomes a **disabled** `MenuItem` —
/// and muda requires an id even for that. `model::parse_action` answers `None` for anything
/// behind this prefix, so even if macOS ever delivered a click from a disabled item it could
/// not act on it.
const NOOP_PREFIX: &str = "noop:";

fn refs(items: &[MenuItemKind<Wry>]) -> Vec<&dyn IsMenuItem<Wry>> {
    items
        .iter()
        .map(|item| item as &dyn IsMenuItem<Wry>)
        .collect()
}

fn to_item(app: &AppHandle, item: &TrayItem) -> tauri::Result<MenuItemKind<Wry>> {
    Ok(match item {
        TrayItem::Text(text) => MenuItem::with_id(
            app,
            format!("{NOOP_PREFIX}{text}"),
            text,
            false,
            None::<&str>,
        )?
        .kind(),
        TrayItem::Separator => PredefinedMenuItem::separator(app)?.kind(),
        TrayItem::Command { id, label, enabled } => {
            MenuItem::with_id(app, id, label, *enabled, None::<&str>)?.kind()
        }
        TrayItem::Submenu { label, items } => {
            let children = to_items(app, items)?;
            // Always `true`: see `TrayItem::Submenu`'s own doc for why there is no knob.
            Submenu::with_items(app, label, true, &refs(&children))?.kind()
        }
    })
}

fn to_items(app: &AppHandle, items: &[TrayItem]) -> tauri::Result<Vec<MenuItemKind<Wry>>> {
    items.iter().map(|item| to_item(app, item)).collect()
}

pub fn to_menu(app: &AppHandle, model: &TrayMenu) -> tauri::Result<Menu<Wry>> {
    let items = to_items(app, &model.items)?;
    Menu::with_items(app, &refs(&items))
}

/// Menu, icon and tooltip, in that order: the menu is what a click needs, and it is replaced
/// whole rather than patched — muda has no way to edit a menu in place that is cheaper than
/// rebuilding it, and a half-updated menu is worse than a late one.
///
/// `still_wanted` is asked **after** the items are built and immediately before the first
/// setter. Building a menu is one main-thread hop per item, so the world can change underneath
/// it; the caller's answer is what keeps a menu that was already in flight from landing on top
/// of the quitting one (fix round 1, I1). Nothing has been touched when it says no.
pub fn apply(
    app: &AppHandle,
    tray: &TrayIcon,
    model: &TrayMenu,
    still_wanted: impl FnOnce() -> bool,
) -> AppResult<()> {
    let menu = to_menu(app, model).map_err(|e| {
        AppError::internal(msg!(
            "Menü çubuğu menüsü oluşturulamadı",
            "The menu bar menu could not be created"
        ))
        .details(e.to_string())
    })?;
    if !still_wanted() {
        log::debug!("the tray menu built here is already stale; it is dropped, not applied");
        return Ok(());
    }
    tray.set_menu(Some(menu)).map_err(|e| {
        AppError::internal(msg!(
            "Menü çubuğu menüsü uygulanamadı",
            "The menu bar menu could not be applied"
        ))
        .details(e.to_string())
    })?;
    // Both at once, deliberately: `tray-icon`'s plain `set_icon` passes `icon_is_template =
    // false` to its macOS helper and therefore silently clears the template flag, and the glyph
    // would stop inverting with the menu bar. This setter is the atomic, flicker-free form of
    // "set_icon then set_icon_as_template(true)".
    tray.set_icon_with_as_template(Some(image_for(model.health)?), true)
        .map_err(|e| {
            AppError::internal(msg!(
                "Menü çubuğu simgesi uygulanamadı",
                "The menu bar icon could not be applied"
            ))
            .details(e.to_string())
        })?;
    tray.set_tooltip(Some(&model.tooltip)).map_err(|e| {
        AppError::internal(msg!(
            "Menü çubuğu ipucu uygulanamadı",
            "The menu bar tooltip could not be applied"
        ))
        .details(e.to_string())
    })?;
    Ok(())
}

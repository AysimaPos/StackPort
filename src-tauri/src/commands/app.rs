//! Window and lifetime commands the UI needs (show the window, quit).
use crate::core::errors::AppResult;

/// Brings the main window forward (the setup wizard's "open" button, the uninstall's final
/// panel). It cannot fail from the frontend's point of view: every failure inside is logged,
/// because a window that will not come up is nothing the user can act on.
#[tauri::command]
pub async fn app_show_window(app: tauri::AppHandle) -> AppResult<()> {
    crate::app::window::show(&app);
    Ok(())
}

/// The UI's own quit button. It funnels into the one quit path, like the tray's "Çık", the app
/// menu's Quit and Cmd-Q — the window is hidden, the services are stopped, then the app exits.
#[tauri::command]
pub async fn app_quit(app: tauri::AppHandle) -> AppResult<()> {
    crate::app::quit::request_quit(&app);
    Ok(())
}

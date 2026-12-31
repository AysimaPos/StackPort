use tauri::State;

use crate::core::errors::AppResult;
use crate::core::state::AppState;
use crate::installer::catalog::{self, CatalogInfo, CatalogRefresh};
use crate::installer::install::install_package;
use crate::installer::news::dismiss_series;
use crate::installer::remove::{remove_replaced, uninstall_package};
use crate::installer::update::update_package;
use crate::services::registry::CatalogEntry;

#[tauri::command]
pub async fn packages_catalog(state: State<'_, AppState>) -> AppResult<Vec<CatalogEntry>> {
    let rt = state.runtime()?;
    let (registry, manifest) = (state.registry.clone(), state.manifest());
    // Off the runtime: it adds up the size of the versions that can go.
    super::blocking(move || {
        let seen = rt.config.get().seen_series;
        Ok(registry.catalog(&manifest, &rt.paths, seen.as_ref()))
    })
    .await
}

/// Where the active package catalog came from (`bundled` or a validated `remote` one).
#[tauri::command]
pub async fn packages_catalog_info(state: State<'_, AppState>) -> AppResult<CatalogInfo> {
    Ok(catalog::info(&state))
}

/// Fetches the online catalog and, when it is newer, validates, caches and swaps it in. Failure
/// leaves the current catalog untouched.
#[tauri::command]
pub async fn packages_refresh_catalog(state: State<'_, AppState>) -> AppResult<CatalogRefresh> {
    catalog::refresh(&state).await
}

#[tauri::command]
pub async fn packages_install(
    state: State<'_, AppState>,
    id: String,
    version: String,
) -> AppResult<String> {
    install_package(&state, &id, &version)
}

/// Installs a newer version of an installed package and restarts the service that ran the old one.
#[tauri::command]
pub async fn packages_update(
    state: State<'_, AppState>,
    id: String,
    version: String,
) -> AppResult<String> {
    update_package(&state, &id, &version)
}

#[tauri::command]
pub async fn packages_uninstall(
    state: State<'_, AppState>,
    id: String,
    version: String,
    purge_data: bool,
) -> AppResult<()> {
    uninstall_package(&state, &id, &version, purge_data).await
}

/// Removes every installed version a newer one took the place of. Nothing is stopped for it.
#[tauri::command]
pub async fn packages_remove_replaced(state: State<'_, AppState>) -> AppResult<()> {
    remove_replaced(&state).await
}

/// Stops announcing a new series; it can still be installed from the list of versions.
#[tauri::command]
pub async fn packages_dismiss_series(
    state: State<'_, AppState>,
    id: String,
    series: String,
) -> AppResult<()> {
    dismiss_series(&state, &id, &series)
}

use serde::Serialize;
use tauri::State;

use crate::core::errors::{AppError, AppResult};
use crate::core::paths::Paths;
use crate::core::state::AppState;
use crate::php::editing::{
    fpm_path, ini_path, php_binaries, read_files, reset_ini, save_ini, save_pool, save_settings,
    PhpBinaries,
};
use crate::php::ini::{read_settings, PhpIniSettings};
use crate::php::pool::{read_pool, FpmPoolSettings};
use crate::php::validate::php_modules;
use crate::services::configure::reload_php_if_running;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhpConfigView {
    pub series: String,
    pub version: String,
    pub ini_path: String,
    pub fpm_path: String,
    pub ini: String,
    pub settings: PhpIniSettings,
    pub fpm: String,
    pub pool: FpmPoolSettings,
    pub extensions: Vec<String>,
    pub running: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhpSaveResult {
    pub view: PhpConfigView,
    /// The validator's output (empty when PHP had nothing to say).
    pub output: String,
    pub reloaded: bool,
    pub reload_error: Option<AppError>,
}

fn service_id(series: &str) -> String {
    format!("php-{series}")
}

/// Everything the PHP page shows for one series. Blocking (file reads + `php -m`).
pub(crate) fn view(paths: &Paths, series: &str, running: bool) -> AppResult<PhpConfigView> {
    let bins = php_binaries(paths, series)?;
    let files = read_files(paths, series)?;
    Ok(PhpConfigView {
        series: series.to_string(),
        version: bins.version.clone(),
        ini_path: ini_path(paths, series).display().to_string(),
        fpm_path: fpm_path(paths, series).display().to_string(),
        settings: read_settings(&files.ini),
        pool: read_pool(&files.fpm),
        // `php -m` failing must not take the whole page down — and must not turn a save that
        // otherwise succeeded into a reported failure. An empty list is a truthful fallback:
        // the extensions panel just shows nothing until the next successful read.
        extensions: php_modules(&bins.php).unwrap_or_else(|e| {
            log::warn!("php -m failed for {series}: {e}");
            Vec::new()
        }),
        ini: files.ini,
        fpm: files.fpm,
        running,
    })
}

fn is_running(state: &AppState, series: &str) -> bool {
    state
        .supervisor()
        .map(|s| s.is_running(&service_id(series)))
        .unwrap_or(false)
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

/// Runs one save on the blocking pool, reloads a running php-fpm, and returns the fresh view.
async fn save_then_reload(
    state: &AppState,
    series: String,
    save: impl FnOnce(&Paths, &PhpBinaries, &str) -> AppResult<String> + Send + 'static,
) -> AppResult<PhpSaveResult> {
    let paths = state.runtime()?.paths.clone();
    let s = series.clone();
    let p = paths.clone();
    let output = blocking(move || {
        let bins = php_binaries(&p, &s)?;
        save(&p, &bins, &s)
    })
    .await?;
    let (reloaded, reload_error) = match state.supervisor() {
        Ok(sup) => match reload_php_if_running(&sup, &series).await {
            Ok(did) => (did, None),
            Err(e) => {
                log::warn!("php-fpm {series} reload after save failed: {e}");
                (false, Some(e))
            }
        },
        Err(_) => (false, None),
    };
    let running = is_running(state, &series);
    let view = blocking(move || view(&paths, &series, running)).await?;
    Ok(PhpSaveResult {
        view,
        output,
        reloaded,
        reload_error,
    })
}

#[tauri::command]
pub async fn php_get_config(
    state: State<'_, AppState>,
    series: String,
) -> AppResult<PhpConfigView> {
    let paths = state.runtime()?.paths.clone();
    let running = is_running(&state, &series);
    blocking(move || view(&paths, &series, running)).await
}

#[tauri::command]
pub async fn php_save_settings(
    state: State<'_, AppState>,
    series: String,
    settings: PhpIniSettings,
) -> AppResult<PhpSaveResult> {
    save_then_reload(&state, series, move |p, b, s| {
        save_settings(p, b, s, &settings)
    })
    .await
}

#[tauri::command]
pub async fn php_save_ini(
    state: State<'_, AppState>,
    series: String,
    text: String,
) -> AppResult<PhpSaveResult> {
    save_then_reload(&state, series, move |p, b, s| save_ini(p, b, s, &text)).await
}

#[tauri::command]
pub async fn php_save_pool(
    state: State<'_, AppState>,
    series: String,
    pool: FpmPoolSettings,
) -> AppResult<PhpSaveResult> {
    save_then_reload(&state, series, move |p, b, s| save_pool(p, b, s, &pool)).await
}

#[tauri::command]
pub async fn php_reset_ini(state: State<'_, AppState>, series: String) -> AppResult<PhpSaveResult> {
    save_then_reload(&state, series, reset_ini).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::errors::ErrorKind;
    use crate::core::paths::Paths;
    use crate::php::ini::ensure_php_config;
    use crate::services::traits::mark_installed;

    fn root() -> (tempfile::TempDir, Paths) {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path());
        paths.ensure_layout().unwrap();
        let dir = paths.service_dir("php", "8.4.24");
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::create_dir_all(dir.join("sbin")).unwrap();
        std::fs::write(dir.join("bin/php"), "#!/bin/sh\nfor a in \"$@\"; do if [ \"$a\" = \"-m\" ]; then printf '[PHP Modules]\\nmbstring\\nCore\\n\\n'; exit 0; fi; done\nexit 0\n").unwrap();
        std::fs::write(dir.join("sbin/php-fpm"), "#!/bin/sh\nexit 0\n").unwrap();
        crate::core::fsx::set_mode(&dir.join("bin/php"), 0o755).unwrap();
        crate::core::fsx::set_mode(&dir.join("sbin/php-fpm"), 0o755).unwrap();
        mark_installed(&dir).unwrap();
        ensure_php_config(&paths, "8.4", None).unwrap();
        (tmp, paths)
    }

    #[test]
    fn view_collects_files_settings_pool_and_extensions() {
        let (_tmp, paths) = root();
        let v = view(&paths, "8.4", true).unwrap();
        assert_eq!(v.version, "8.4.24");
        assert_eq!(v.settings.memory_limit, "512M");
        assert_eq!(v.pool.max_children, 10);
        assert_eq!(v.extensions, vec!["Core", "mbstring"]);
        assert!(v.running);
        assert!(v.ini.contains("memory_limit = 512M"));
        assert!(v.ini_path.ends_with("config/php/8.4/php.ini"));
        let json = serde_json::to_value(&v).unwrap();
        assert!(
            json["iniPath"].is_string()
                && json["settings"]["memoryLimit"] == "512M"
                && json["pool"]["maxChildren"] == 10
        );
        assert_eq!(
            view(&paths, "8.3", false).unwrap_err().kind,
            ErrorKind::NotInstalled
        );
    }

    #[test]
    fn view_survives_a_failing_php_m_with_empty_extensions() {
        let (_tmp, paths) = root();
        let dir = paths.service_dir("php", "8.4.24");
        std::fs::write(dir.join("bin/php"), "#!/bin/sh\nexit 1\n").unwrap();
        crate::core::fsx::set_mode(&dir.join("bin/php"), 0o755).unwrap();
        let v = view(&paths, "8.4", false).unwrap();
        assert!(v.extensions.is_empty());
        assert_eq!(v.version, "8.4.24");
    }

    #[test]
    fn save_result_serializes_the_reload_error_as_an_app_error() {
        let (_tmp, paths) = root();
        let r = PhpSaveResult {
            view: view(&paths, "8.4", false).unwrap(),
            output: String::new(),
            reloaded: false,
            reload_error: Some(AppError::new(ErrorKind::NotRunning, "php-8.4 çalışmıyor")),
        };
        let json = serde_json::to_value(&r).unwrap();
        assert_eq!(json["reloadError"]["kind"], "notRunning");
        assert_eq!(json["reloaded"], false);
    }
}

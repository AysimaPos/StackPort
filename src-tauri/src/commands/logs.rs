use std::path::PathBuf;

use tauri::{AppHandle, Manager, State};

use super::blocking;
use crate::core::errors::{AppError, AppResult};
use crate::core::logpaths::{clear_log, read_log};
use crate::core::logtail::LogChunk;
use crate::core::state::{AppState, RuntimeCtx};
use crate::core::text::msg;
use crate::services::logsources::{collect, resolve, LogSource};

const DEFAULT_MAX: u64 = 64 * 1024;
const HARD_MAX: u64 = 1024 * 1024;
/// Below this a read cannot make progress (a multi-byte character would never fit), so the
/// command clamps up to it instead of returning an empty chunk forever.
pub const MIN_MAX_BYTES: u64 = 4096;

/// The window one `logs_read` may take: the caller's value, floored at [`MIN_MAX_BYTES`] and
/// capped at [`HARD_MAX`]. `core::logtail::read_tail` trims the leading partial UTF-8 sequence
/// out of whatever it read, so a window smaller than one character yields an empty chunk with an
/// unchanged `next_offset` — and the Logs page's follow loop then polls the same two bytes once a
/// second, forever, with nothing on screen and no error anywhere.
fn effective_max(max_bytes: Option<u64>) -> u64 {
    max_bytes
        .unwrap_or(DEFAULT_MAX)
        .clamp(MIN_MAX_BYTES, HARD_MAX)
}

fn app_log_dir(app: &AppHandle) -> PathBuf {
    app.path().app_log_dir().unwrap_or_else(|_| {
        crate::core::paths::home()
            .join("Library/Logs")
            .join(crate::core::paths::APP_IDENTIFIER)
    })
}

fn app_log(app: &AppHandle) -> PathBuf {
    app_log_dir(app).join("stackport.log")
}

/// The file behind a source id plus the one root it may live under. An id the current list
/// does not carry is a plain `NotFound` — the frontend re-fetches the sources and the stale
/// entry disappears.
fn located(
    rt: &RuntimeCtx,
    app_log: &std::path::Path,
    source: &str,
) -> AppResult<(PathBuf, PathBuf)> {
    resolve(rt, app_log, source).ok_or_else(|| {
        AppError::not_found(msg!("Log kaynağı bulunamadı", "Log source not found")).hint(msg!(
            "Kaynak listesi değişmiş olabilir; sayfayı yenile",
            "The list of sources may have changed; refresh the page"
        ))
    })
}

#[tauri::command]
pub async fn logs_sources(app: AppHandle, state: State<'_, AppState>) -> AppResult<Vec<LogSource>> {
    let rt = state.runtime()?;
    let log = app_log(&app);
    blocking(move || Ok(collect(&rt, &log))).await
}

#[tauri::command]
pub async fn logs_read(
    app: AppHandle,
    state: State<'_, AppState>,
    source: String,
    offset: Option<u64>,
    max_bytes: Option<u64>,
) -> AppResult<LogChunk> {
    let rt = state.runtime()?;
    let log = app_log(&app);
    let max = effective_max(max_bytes);
    blocking(move || {
        let (file, root) = located(&rt, &log, &source)?;
        read_log(&[root], &file, offset, max)
    })
    .await
}

#[tauri::command]
pub async fn logs_clear(
    app: AppHandle,
    state: State<'_, AppState>,
    source: String,
) -> AppResult<()> {
    let rt = state.runtime()?;
    let log = app_log(&app);
    blocking(move || {
        let (file, root) = located(&rt, &log, &source)?;
        clear_log(&[root], &file)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::ConfigStore;
    use crate::core::paths::Paths;
    use std::sync::Arc;

    fn runtime(root: &std::path::Path) -> RuntimeCtx {
        let paths = Paths::new(root);
        paths.ensure_layout().unwrap();
        let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
        RuntimeCtx { paths, config }
    }

    /// A two-byte window can never hold a complete multi-byte character, so `read_tail` returns
    /// an empty chunk with the same `next_offset` and the Logs page's follow loop polls forever
    /// without ever moving. Anything under the floor is raised to it.
    #[test]
    fn a_max_bytes_below_the_minimum_is_clamped() {
        assert_eq!(effective_max(Some(2)), MIN_MAX_BYTES);
        assert_eq!(effective_max(Some(0)), MIN_MAX_BYTES);
        assert_eq!(effective_max(None), DEFAULT_MAX);
        assert_eq!(effective_max(Some(MIN_MAX_BYTES)), MIN_MAX_BYTES);
        assert_eq!(effective_max(Some(128 * 1024)), 128 * 1024);
        assert_eq!(effective_max(Some(u64::MAX)), HARD_MAX);
    }

    /// The application log lives in macOS' own log directory, which `tauri-plugin-log` creates
    /// when it first writes. Before that the confinement root does not exist yet, and a root that
    /// cannot be canonicalised used to be dropped silently — leaving no roots at all, so every
    /// read of that source was refused as "not a StackPort log file".
    #[test]
    fn a_log_whose_directory_has_not_been_created_yet_resolves_to_a_root_that_allows_it() {
        let tmp = tempfile::tempdir().unwrap();
        let rt = runtime(&tmp.path().join("root"));
        let app_log = tmp
            .path()
            .join("Library/Logs/com.stackport.app")
            .join("stackport.log");
        assert!(!app_log.parent().unwrap().exists());

        let (file, root) = located(&rt, &app_log, "app").unwrap();

        assert_eq!(file, app_log);
        let chunk = read_log(&[root], &file, None, MIN_MAX_BYTES).unwrap();
        assert_eq!(chunk.text, "");
        assert_eq!(chunk.size, 0);
    }
}

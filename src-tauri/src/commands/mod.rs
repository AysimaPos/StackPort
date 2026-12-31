pub mod app;
pub mod dns;
pub mod doctor;
pub mod jobs;
pub mod logs;
pub mod mysql;
pub mod nginx;
pub mod packages;
pub mod php;
pub mod services;
pub mod settings;
pub mod setup;
pub mod sites;
pub mod sites_doctor;
pub mod sites_env;
pub mod sites_view;
pub mod ssl;
pub mod ssl_sites;
pub mod system;

use crate::core::errors::{AppError, AppResult};
use crate::core::state::{AppState, SitesLock};
use crate::core::text::msg;
use crate::services::configure::apply_nginx_if_running;

/// Runs a command's filesystem/process work off the async runtime (CLAUDE.md §4.3): every
/// `…_blocking` body is called through here, never directly from a `#[tauri::command]`.
pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| {
        AppError::internal(msg!(
            "İşlem beklenmedik şekilde sonlandı",
            "The operation ended unexpectedly"
        ))
        .details(e.to_string())
    })?
}

/// The one door to `AppState::sites_ops` (review I1).
///
/// `services::configure::configure_all` reads `sites.json` and then writes **and prunes** every
/// site-owned file: it deletes each `20-*.conf` and `<id>.custom/` whose id is not in the list
/// it read. Run unlocked next to a site mutation, it deletes the vhost an add has just written,
/// or re-creates the one a removal just took away — silently, because pruning logs nothing.
/// So everything that re-renders takes this lock for the stretch that reads the list and
/// renders from it: the settings update, the DNS TLD add/remove, the SSL trust/regenerate/
/// Firefox-policy writes, the MySQL password writes, the Nginx form, boot, and both halves of
/// the installer. `sites::service::commit` is the exception that proves the rule — it already
/// runs inside this lock, held by `commands::sites`.
///
/// **Take it exactly once per task.** `tokio::sync::Mutex` is not re-entrant, so a second
/// acquisition on the same task deadlocks in silence rather than panicking; a caller that
/// already holds the guard (`commands::ssl_sites::renew_site`, `commands::sites`) calls the
/// `…_blocking` body through [`blocking`] instead of coming through here.
///
/// `blocking_lock()` is deliberately not used anywhere: it panics on a runtime worker thread.
/// The guard is always taken here, in async context, and held while the blocking body runs.
pub(crate) async fn blocking_under_sites_lock<T: Send + 'static>(
    lock: &SitesLock,
    f: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    let _ops = lock.lock().await;
    blocking(f).await
}

/// Hands the configuration the caller has just rendered to a nginx that is already running, and
/// says in the log what the reload was for. The one copy of a block eight commands used to
/// spell out one at a time.
///
/// **The name is the contract: this reloads and logs, it does not render.** A caller keeps its
/// own `configure_all` — see below for why it cannot be moved in here.
///
/// `Ok(true)` when the reload went through, `Ok(false)` when there was nothing running to
/// reload — no supervisor yet, nginx stopped, or nginx mid start/stop, which
/// [`apply_nginx_if_running`] skips without a warning and without an error. The service status
/// is asked **once**, there, and that one answer decides the whole body. `Err` only when a
/// nginx that *was* running failed to reload; it is logged here as well as returned, so a
/// caller that swallows it still leaves a trace.
///
/// **It does not render.** `services::configure::configure_all` reads `sites.json` and prunes
/// every site-owned file derived from it, so it may only run under `AppState::sites_ops`
/// (review I1) — and the callers disagree about who holds that guard:
/// `commands::settings::update_checked` and `commands::sites` hold it across their own reload,
/// while the DNS and SSL pages release it with the blocking body that did the rendering. A
/// helper that took the guard would deadlock the first group (`tokio::sync::Mutex` is not
/// re-entrant) and one that rendered without it would re-open the race for the second. So the
/// render stays where the guard is — next to the caller's own `configure_all` — and this
/// collapses the half they all spell the same way.
/// `pub` rather than `pub(crate)`: `tests/config_editing_it.rs` asserts the boolean a save
/// reports while nginx is running, and `nginx_save_settings` itself is a `#[tauri::command]`
/// taking a `State<'_, AppState>` that only the Tauri runtime can build (item 7).
pub async fn reload_nginx_and_log(state: &AppState, what: &str) -> AppResult<bool> {
    let Ok(sup) = state.supervisor() else {
        log::debug!("nginx was not reloaded after {what}: there is no supervisor yet");
        return Ok(false);
    };
    match apply_nginx_if_running(&sup).await {
        Ok(true) => {
            log::info!("nginx reloaded after {what}");
            Ok(true)
        }
        Ok(false) => {
            log::debug!("nginx is not running; {what} needs no reload");
            Ok(false)
        }
        Err(e) => {
            log::error!("nginx was not reloaded after {what}: {e}");
            Err(e)
        }
    }
}

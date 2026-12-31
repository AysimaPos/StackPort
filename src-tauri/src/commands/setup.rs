use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

use crate::core::config::{
    pointer_file, save_pointer_to, AppConfig, ConfigStore, SetupState, StepState,
};
use crate::core::errors::{AppError, AppResult};
use crate::core::events::SETTINGS_CHANGED;
use crate::core::paths::{default_root, Paths};
use crate::core::state::{AppState, RuntimeCtx};
use crate::core::text::msg;
use crate::installer::news::see_listed;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupInfo {
    pub configured: bool,
    pub root_path: Option<String>,
    pub default_root: String,
    pub setup: Option<SetupState>,
    /// The first answer the window gets, so nothing is drawn in the wrong language before the
    /// settings themselves arrive.
    pub language: String,
}

pub fn setup_info(state: &AppState) -> SetupInfo {
    let default_root = default_root().display().to_string();
    match state.runtime() {
        Ok(rt) => {
            let config = rt.config.get();
            SetupInfo {
                configured: true,
                root_path: Some(rt.paths.root().display().to_string()),
                default_root,
                setup: Some(config.setup),
                language: config.language,
            }
        }
        Err(_) => SetupInfo {
            configured: false,
            root_path: None,
            default_root,
            setup: None,
            language: AppConfig::default().language,
        },
    }
}

/// Checks a candidate StackPort root and returns it normalised (`.`/`..` collapsed), which
/// is the form every later path check compares against.
pub fn validate_root(path: &str) -> AppResult<PathBuf> {
    let trimmed = path.trim();
    let p = crate::core::paths::normalize(Path::new(trimmed));
    if !p.is_absolute() {
        return Err(AppError::invalid(msg!(
            "Kök klasör mutlak bir yol olmalı (ör. /Applications/StackPort)",
            "The root folder must be an absolute path (e.g. /Applications/StackPort)"
        )));
    }
    if p == Path::new("/") || p.components().count() < 3 {
        return Err(AppError::invalid(msg!(
            "Kök klasör en az iki seviye derin olmalı (ör. /Applications/StackPort)",
            "The root folder must be at least two levels deep (e.g. /Applications/StackPort)"
        )));
    }
    if trimmed.contains(char::is_whitespace) {
        return Err(AppError::invalid(msg!(
            "Kök klasör yolunda boşluk olamaz",
            "The path of the root folder cannot contain spaces"
        ))
        .hint(msg!(
            "Soket ve config yolları boşluk içeremez; /Applications/StackPort gibi bir yol seç",
            "Socket and config paths cannot contain spaces; pick a path like \
             /Applications/StackPort"
        )));
    }
    // Fix round 1, F1(b): the root is pasted into a shell PATH line (`shell::path::block_body`)
    // and into several other shell/templates through `dquote_escape`, which neutralises it there
    // but cannot stop a control character from breaking a single-line file. Refusing every
    // character outside this allow-list up front is cheaper than escaping everywhere it is used.
    // `char::is_alphanumeric()` (not an ASCII range) so a non-ASCII letter, e.g. in
    // `/Users/ayşegül/StackPort`, is still accepted.
    if trimmed.chars().any(|c| {
        !c.is_alphanumeric()
            && !matches!(c, '.' | '_' | '-' | '/' | '+' | '@' | '%' | ':' | ',' | '=')
    }) {
        return Err(AppError::invalid(msg!(
            "Kök klasör yolunda özel karakter olamaz",
            "The path of the root folder cannot contain special characters"
        ))
        .hint(msg!(
            "Yalnızca harf, rakam ve . _ - / + @ kullan; /Applications/StackPort gibi bir yol seç",
            "Use only letters, digits and . _ - / + @; pick a path like /Applications/StackPort"
        )));
    }
    let parent = p
        .parent()
        .ok_or_else(|| AppError::invalid(msg!("Geçersiz yol", "Invalid path")))?;
    if !parent.is_dir() {
        return Err(AppError::invalid(msg!(
            "Üst klasör bulunamadı: {}",
            "Parent folder not found: {}",
            parent.display()
        )));
    }
    Ok(p)
}

#[tauri::command]
pub async fn setup_get_state(state: State<'_, AppState>) -> AppResult<SetupInfo> {
    Ok(setup_info(&state))
}

#[tauri::command]
pub async fn setup_choose_root(app: AppHandle) -> AppResult<Option<String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title(
            msg!(
                "StackPort kök klasörünü seç",
                "Choose the StackPort root folder"
            )
            .to_string(),
        )
        .pick_folder(move |picked| {
            let _ = tx.send(picked);
        });
    let picked = rx.await.map_err(|_| {
        AppError::internal(msg!(
            "Klasör seçici beklenmedik şekilde kapandı",
            "The folder picker closed unexpectedly"
        ))
    })?;
    match picked {
        Some(file) => {
            let path = file.into_path().map_err(|e| {
                AppError::invalid(msg!(
                    "Geçersiz klasör seçildi",
                    "An invalid folder was chosen"
                ))
                .details(e.to_string())
            })?;
            Ok(Some(path.display().to_string()))
        }
        None => Ok(None),
    }
}

/// The testable body of [`setup_create_root`] — a bare `&AppState` can be constructed in a unit
/// test, unlike a `tauri::State`.
/// Idempotent at the door (re-review Important 1). The wizard's "Geri" chain reaches the root
/// step on a configured, **running** app — rerun setup → packages → Geri → system → Geri → root
/// — and `AppState::set_runtime` installs a *fresh* `Supervisor` and `DnsService`, dropping the
/// live ones. Neither has a `Drop` impl and children are spawned `kill_on_drop(false)`, so
/// nginx, php-fpm and mysqld would go on running with their ports held while the app reported
/// them all `Stopped`. So: the root it already has changes nothing, and a different one is
/// refused. The guided uninstall is the one door that clears the runtime; after that a new root
/// may be created normally.
///
/// `pointer` is the app-support pointer file to record the root in. The command passes the real
/// [`pointer_file`]; tests pass a file inside their temp dir, so `cargo test` can never re-point
/// the user's installed app (Plan 07 safety rule: no test reaches `~/Library/Application Support`).
pub(crate) fn create_root_checked(
    state: &AppState,
    path: &str,
    pointer: &Path,
) -> AppResult<SetupInfo> {
    let root = validate_root(path)?;
    if let Ok(rt) = state.runtime() {
        if rt.paths.root() == root {
            return Ok(setup_info(state));
        }
        return Err(AppError::invalid(msg!(
            "Kök klasör kurulumdan sonra değiştirilemez",
            "The root folder cannot be changed after the setup"
        ))
        .hint(msg!(
            "Önce kaldırma sihirbazını kullan",
            "Use the uninstaller first"
        )));
    }
    let paths = Paths::new(&root);
    paths.ensure_layout()?;
    save_pointer_to(pointer, &root)?;
    let config = Arc::new(ConfigStore::load_or_default(&paths)?);
    // `lib.rs` only boots services once, at app startup — a root chosen here (first-run setup,
    // mid-session) needs the same adopt/configure/autostart pass. There is no "already live"
    // case to worry about any more: the guard above means this line is only ever reached with
    // no runtime at all, so there is nothing running to re-adopt or re-autostart on top of.
    state.set_runtime(RuntimeCtx { paths, config });
    state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
    crate::commands::services::spawn_boot_if_configured(state);
    Ok(setup_info(state))
}

#[tauri::command]
pub async fn setup_create_root(state: State<'_, AppState>, path: String) -> AppResult<SetupInfo> {
    create_root_checked(&state, &path, &pointer_file())
}

/// Which `SetupState` slot a skippable step name maps to — `dns`, `ssl`, `path` and
/// `autostart`, the four the wizard offers a "şimdilik atla" button for (spec §3.2 step 4).
/// `packages` is deliberately absent: the install step finishes itself. Shared by the pre-check
/// in [`skip_step`] and the mutation inside it, so both reject the same unknown names with the
/// same message.
fn skippable_slot(step: &str, setup: &SetupState) -> AppResult<StepState> {
    match step {
        "dns" => Ok(setup.dns),
        "ssl" => Ok(setup.ssl),
        "path" => Ok(setup.path),
        "autostart" => Ok(setup.autostart),
        other => Err(AppError::invalid(msg!(
            "Atlanamayan kurulum adımı: {other}",
            "This setup step cannot be skipped: {other}"
        ))),
    }
}

/// Only a [`skippable_slot`] step can be skipped, and only while it is still `Pending`: a
/// step the user has already finished is not undone by the wizard's "skip" button (a double
/// click, or a page left open since before the step was done).
///
/// Returns `true` iff the slot was actually flipped to `Skipped`. A step that is already `Done`
/// or `Skipped` returns `false` **without calling `try_update`** — every `try_update` rotates a
/// config backup and rewrites the file on disk even when the mutation inside it is a no-op, and
/// the wizard calls this with stale state right after a step it just completed itself.
pub(crate) fn skip_step(config: &ConfigStore, step: &str) -> AppResult<bool> {
    if skippable_slot(step, &config.get().setup)? != StepState::Pending {
        return Ok(false);
    }
    config.try_update(|c| {
        let slot = match step {
            "dns" => &mut c.setup.dns,
            "ssl" => &mut c.setup.ssl,
            "path" => &mut c.setup.path,
            "autostart" => &mut c.setup.autostart,
            other => {
                return Err(AppError::invalid(msg!(
                    "Atlanamayan kurulum adımı: {other}",
                    "This setup step cannot be skipped: {other}"
                )))
            }
        };
        // Re-checked under the write lock: the pre-check above reads a snapshot that a
        // concurrent call could have already advanced past `Pending`.
        if *slot == StepState::Pending {
            *slot = StepState::Skipped;
        }
        Ok(())
    })?;
    Ok(true)
}

/// The command's body, factored out so a test can drive it with a real (temp-rooted) `AppState`
/// and inspect what it emits — the `#[tauri::command]` wrapper below is otherwise untestable
/// without a live Tauri app.
async fn skip_step_checked(state: &AppState, step: &str) -> AppResult<SetupInfo> {
    let rt = state.runtime()?;
    if skip_step(&rt.config, step)? {
        state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
    }
    Ok(setup_info(state))
}

#[tauri::command]
pub async fn setup_skip_step(state: State<'_, AppState>, step: String) -> AppResult<SetupInfo> {
    skip_step_checked(&state, &step).await
}

#[tauri::command]
pub async fn setup_complete(state: State<'_, AppState>) -> AppResult<SetupInfo> {
    let rt = state.runtime()?;
    see_listed(&state)?;
    rt.config.update(|c| c.setup.completed = true)?;
    state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
    Ok(setup_info(&state))
}

#[cfg(test)]
#[path = "setup_tests.rs"]
mod tests;

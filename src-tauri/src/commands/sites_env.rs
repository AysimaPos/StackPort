//! Everything StackPort does to a project's `.env` (Plan 05, Task 8): the preview → apply pair
//! the Sites page shows, and the two seams every other caller must go through.
//!
//! The reason this is one module rather than a handful of call sites: a `.env` belongs to the
//! user's repository, and the two rules that protect it — refuse a file Laravel itself could not
//! load, and keep the backup copy out of the project folder — have to hold on **every** path
//! that touches it, the doctor's `appUrl`/`database` fixes included. So [`load_env_for_edit`]
//! and [`write_env`] are the only doors, and there is exactly one of each.
use tauri::State;

use super::blocking;
use super::sites_doctor::{doctor_ctx, lookup, report_for, DoctorReport};
use super::sites_view::mysql_running_blocking;
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::events::SITES_CHANGED;
use crate::core::paths::Paths;
use crate::core::state::AppState;
use crate::core::text::msg;
use crate::installer::steps::InstallCtx;
use crate::sites::doctor;
use crate::sites::envfile::{self, EnvChange};
use crate::sites::model::Site;

/// Reads a project's `.env`, refusing one phpdotenv would reject outright.
///
/// A file with a broken line does not reach Laravel as written: phpdotenv either throws (a value
/// or a name it refuses, junk after a complete value) and nothing loads, or — for a double quote
/// still open at the end — silently drops every key from that quote onwards and boots without
/// them. Either way the values StackPort would read back are not the ones the application sees,
/// so every "fix" derived from them would be guesswork written into the user's repository. Hence
/// "doğru okunamıyor", not "okunamıyor": the file may well load, just not as written. The
/// offending line numbers go into the hint; no content of the file ever leaves this function, in
/// an error or in a log line.
pub(super) fn load_env_for_edit(site: &Site) -> AppResult<String> {
    let text = envfile::read(&site.path)?;
    let broken = envfile::unloadable_lines(&text);
    if !broken.is_empty() {
        return Err(AppError::new(
            ErrorKind::ConfigInvalid,
            msg!(
                ".env Laravel tarafından doğru okunamıyor",
                "Laravel cannot read .env correctly"
            ),
        )
        .hint(msg!(
            "Şu satırları düzelt: {}",
            "Fix these lines: {}",
            broken
                .iter()
                .map(usize::to_string)
                .collect::<Vec<String>>()
                .join(", ")
        )));
    }
    Ok(text)
}

/// Writes a project's `.env`, keeping the backup copy under `<root>/backups/env/<id>` rather
/// than next to the file: a `.env.stackport-backup` inside the project is not covered by
/// Laravel's `.gitignore` and would be one `git add .` away from a repository.
pub(super) fn write_env(paths: &Paths, site: &Site, text: &str) -> AppResult<()> {
    envfile::write_with_backup(&site.path, text, &paths.env_backups_dir(&site.id)).map(|_| ())
}

/// Rewrites only the keys `desired` names; every other byte of the file — comments, order,
/// unrelated keys, the line endings — comes back unchanged.
pub(super) fn rewrite_env(
    paths: &Paths,
    site: &Site,
    desired: &[(String, String)],
) -> AppResult<()> {
    let text = load_env_for_edit(site)?;
    write_env(
        paths,
        site,
        &envfile::apply(&text, &envfile::diff(&text, desired)),
    )
}

pub(crate) fn env_preview_blocking(
    ctx: &InstallCtx,
    id: &str,
    running: bool,
) -> AppResult<Vec<EnvChange>> {
    let (site, config, php_series) = lookup(ctx, id)?;
    let text = load_env_for_edit(&site)?;
    let dctx = doctor_ctx(ctx, &config, &php_series, &site, running);
    Ok(envfile::diff(
        &text,
        &doctor::desired_env(&site, &dctx, &text),
    ))
}

/// Applies a preview the user confirmed. **A change from the webview selects a key; it never
/// supplies a value and never supplies a state.** Three things happen here, in order, all against
/// a desired list recomputed under `sites_ops` from the file as it is right now:
///
/// 1. a key that is not in that list is refused (`InvalidInput`, the key named, no value);
/// 2. a change whose `from` no longer equals the file's current value means the preview is stale —
///    the user edited `.env` in their own editor in between — so nothing at all is written
///    (`Conflict`), rather than silently reverting their edit;
/// 3. what is written for an accepted key is the **backend's** computed value, not `change.to`,
///    so a buggy or hostile webview cannot put an arbitrary value into a managed key.
///
/// Two degenerate lists are handled before any of that: an **empty** one is a no-op — nothing is
/// written, no backup is taken and no rotation runs, the caller just gets a fresh report — and a
/// key sent **twice** is applied once, because `envfile::apply` appends a key it cannot find in
/// the file once per change and would otherwise write two `APP_URL=` lines.
pub(crate) fn env_apply_blocking(
    ctx: &InstallCtx,
    id: &str,
    changes: &[EnvChange],
    running: bool,
) -> AppResult<DoctorReport> {
    let (site, config, php_series) = lookup(ctx, id)?;
    if changes.is_empty() {
        return Ok(report_for(ctx, &config, &php_series, &site, running));
    }
    let text = load_env_for_edit(&site)?;
    let dctx = doctor_ctx(ctx, &config, &php_series, &site, running);
    let desired = doctor::desired_env(&site, &dctx, &text);
    let mut selected: Vec<(String, String)> = Vec::new();
    for change in changes {
        let Some((key, value)) = desired.iter().find(|(key, _)| key == &change.key) else {
            return Err(AppError::invalid(msg!(
                "Değiştirilemeyecek bir anahtar: {}",
                "A key that cannot be changed: {}",
                change.key
            )));
        };
        if change.from != envfile::get(&text, key) {
            return Err(AppError::new(
                ErrorKind::Conflict,
                msg!(".env bu arada değişti", ".env has changed in the meantime"),
            )
            .hint(msg!(
                "Önizlemeyi yenileyip yeniden dene",
                "Refresh the preview and try again"
            )));
        }
        if !selected.iter().any(|(chosen, _)| chosen == key) {
            selected.push((key.clone(), value.clone()));
        }
    }
    write_env(
        &ctx.paths,
        &site,
        &envfile::apply(&text, &envfile::diff(&text, &selected)),
    )?;
    Ok(report_for(ctx, &config, &php_series, &site, running))
}

pub(crate) async fn env_preview(state: &AppState, id: String) -> AppResult<Vec<EnvChange>> {
    let ctx = state.install_ctx()?;
    let sup = state.supervisor().ok();
    blocking(move || {
        let running = mysql_running_blocking(&ctx, sup.as_ref());
        env_preview_blocking(&ctx, &id, running)
    })
    .await
}

pub(crate) async fn env_apply(
    state: &AppState,
    id: String,
    changes: Vec<EnvChange>,
) -> AppResult<DoctorReport> {
    let _ops = state.sites_ops.lock().await;
    let ctx = state.install_ctx()?;
    let sup = state.supervisor().ok();
    let report = blocking(move || {
        let running = mysql_running_blocking(&ctx, sup.as_ref());
        env_apply_blocking(&ctx, &id, &changes, running)
    })
    .await?;
    state.sink.emit(SITES_CHANGED, serde_json::json!({}));
    Ok(report)
}

#[tauri::command]
pub async fn sites_env_preview(
    state: State<'_, AppState>,
    id: String,
) -> AppResult<Vec<EnvChange>> {
    env_preview(&state, id).await
}

#[tauri::command]
pub async fn sites_env_apply(
    state: State<'_, AppState>,
    id: String,
    changes: Vec<EnvChange>,
) -> AppResult<DoctorReport> {
    env_apply(&state, id, changes).await
}

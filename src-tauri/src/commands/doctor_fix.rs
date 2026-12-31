//! The doctor's fix dispatch: one arm per [`FixId`], every one of them a call into code that
//! already exists. Split out of [`super`] so both files stay under the size limit (CLAUDE.md
//! §4.1).
use std::path::Path;

use super::{blocking, blocking_under_sites_lock, DoctorSeed};
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::events::SETTINGS_CHANGED;
use crate::core::state::AppState;
use crate::core::text::msg;
use crate::doctor::{self, FixId};
use crate::services::nginx::NGINX_ID;

/// SIGTERM to a pid the doctor reported as an orphan — re-proved here, at click time.
///
/// The finding the user clicked was rendered some time ago: the process may have exited, the pid
/// may have been recycled, or the supervisor may have adopted it in the meantime. So the facts
/// are gathered again and the signal is only sent while this pid is still an orphan by the
/// doctor's own rule; anything else is a `Conflict` that asks for a rescan (addendum A8).
/// `stop_process` then re-checks the executable itself, which is what actually protects the
/// user's `php artisan queue:work`.
async fn stop_process_fix(seed: DoctorSeed, pid: u32) -> AppResult<()> {
    blocking(move || {
        let inputs = seed.gather();
        let still_orphaned = doctor::gather(&inputs.ctx())
            .orphans
            .iter()
            .any(|orphan| orphan.pid == pid);
        if !still_orphaned {
            return Err(AppError::new(
                ErrorKind::Conflict,
                msg!(
                    "Süreç artık bu durumda değil; yeniden tara",
                    "The process is no longer in this state; run the checks again"
                ),
            ));
        }
        doctor::fixes::stop_process(&inputs.seed.paths, pid)
    })
    .await
}

/// Runs one fix. Async rather than `…_blocking` because three arms are themselves async
/// (`DnsService::start`/`restart`, `Supervisor::restart`) — the `_blocking` suffix keeps meaning
/// "a synchronous body called through [`blocking`]" (audit X13).
///
/// **The sites lock is taken at most once, and only by the two arms that re-render.**
/// `commands::ssl::{trust_ca_blocking, apply_firefox_policy_blocking}` reach `configure_all`
/// internally, so they go through [`blocking_under_sites_lock`] exactly as `ssl_trust_ca` and
/// `ssl_apply_firefox_policy` already do; the guard is dropped before the report is re-gathered.
/// No other arm reaches `configure_all` at all.
pub(super) async fn run_fix(
    state: &AppState,
    fix: FixId,
    key: Option<String>,
    home: &Path,
    resolver_dir: &Path,
    system_root: &Path,
) -> AppResult<()> {
    match fix {
        FixId::InstallResolvers => {
            let ctx = state.install_ctx()?;
            let runner = state.runner.clone();
            let dir = resolver_dir.to_path_buf();
            blocking(move || {
                crate::commands::dns::install_resolvers_blocking(&ctx, runner.as_ref(), &dir)
            })
            .await?;
            state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
        }
        FixId::TrustCa => {
            let ctx = state.install_ctx()?;
            let runner = state.runner.clone();
            let rendered = blocking_under_sites_lock(&state.sites_ops, move || {
                crate::commands::ssl::trust_ca_blocking(&ctx, runner.as_ref())
            })
            .await?;
            reload_if_rendered(state, rendered).await;
            state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
        }
        FixId::ApplyFirefoxPolicy => {
            let ctx = state.install_ctx()?;
            let runner = state.runner.clone();
            let rendered = blocking_under_sites_lock(&state.sites_ops, move || {
                crate::commands::ssl::apply_firefox_policy_blocking(&ctx, runner.as_ref())
            })
            .await?;
            reload_if_rendered(state, rendered).await;
            state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
        }
        FixId::EnablePath => {
            let rt = state.runtime()?;
            let home = home.to_path_buf();
            blocking(move || {
                crate::commands::settings::set_path_integration_blocking(&rt, &home, true)
            })
            .await?;
            state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
        }
        FixId::StartDns => {
            state.dns()?.start().await?;
        }
        FixId::RestartDns => {
            state.dns()?.restart().await?;
        }
        // A restart only re-reads what is already on disk, so this renders nothing and takes no
        // lock.
        FixId::RestartNginx => {
            state.supervisor()?.restart(NGINX_ID).await?;
        }
        // Read-only in the doctor, destructive only here: the sweep removes exactly what the
        // finding listed — `write_atomic` temps whose owning pid is gone and that are older than
        // an hour — from the same directories the facts looked at (addendum A7). Renders
        // nothing, so it takes no lock.
        FixId::SweepStaleTemps => {
            let paths = state.runtime()?.paths.clone();
            let removed = blocking(move || {
                // Re-resolved here, at click time, like every other fix: the finding was
                // rendered some time ago and a site may have been added or removed since.
                let site_paths: Vec<std::path::PathBuf> = crate::sites::store::load_or_log(&paths)
                    .into_iter()
                    .map(|site| site.path)
                    .collect();
                Ok(crate::doctor::facts::temp_dirs(&paths, &site_paths)
                    .iter()
                    .map(|dir| {
                        crate::core::fsx::sweep_stale_temps(
                            dir,
                            crate::doctor::facts::STALE_TEMP_AGE,
                        )
                    })
                    .sum::<usize>())
            })
            .await?;
            log::info!("doctor: swept {removed} stale temp file(s)");
        }
        FixId::StopProcess => {
            let pid = doctor::fixes::parse_pid(key.as_deref())?;
            let seed = DoctorSeed::of(
                state,
                resolver_dir.to_path_buf(),
                home.to_path_buf(),
                system_root.to_path_buf(),
            )?;
            stop_process_fix(seed, pid).await?;
        }
    }
    Ok(())
}

/// A certificate a running nginx never re-reads is not a certificate it serves. The reload is a
/// log line when it fails: the fix itself has already succeeded, and the service card carries
/// the reason.
///
/// The render happened inside the `blocking_under_sites_lock` body above, and the guard is
/// already released here; the shared helper reloads and logs and never renders (addendum A1).
async fn reload_if_rendered(state: &AppState, rendered: bool) {
    if !rendered {
        return;
    }
    let _ = crate::commands::reload_nginx_and_log(state, "a certificate change").await;
}

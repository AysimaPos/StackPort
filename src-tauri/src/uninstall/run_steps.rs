//! The bodies of the individual uninstall steps, and the guards the destructive ones stand
//! behind. Split out of [`super`] so both files stay under the size limit (CLAUDE.md §4.1).
//!
//! Everything here takes owned values or plain references: each of these runs inside a
//! `spawn_blocking` closure, which cannot borrow `AppState`. In particular `home` is always a
//! **parameter** cloned out of `UninstallCtx` — nothing in `uninstall/` may read `$HOME`, so a
//! test can never reach the real home directory through this code.
use std::path::Path;

use super::{StepResult, StepStatus};
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::fsx;
use crate::core::paths::APP_IDENTIFIER;
use crate::core::text::{msg, Text};
use crate::services::runtime::{ServiceState, ServiceStatus};

/// The root removal and its five guards live next door (CLAUDE.md §4.1) and are re-exported
/// here, so `uninstall::run::remove_root_in` stays the path the executor names.
#[path = "run_root.rs"]
mod root;
pub(crate) use root::*;

/// What a step body returns: the status it earned and the line the checklist shows.
pub(crate) type StepOutcome = AppResult<(StepStatus, Text)>;

pub(crate) fn done(message: impl Into<Text>) -> StepOutcome {
    Ok((StepStatus::Done, message.into()))
}

pub(crate) fn skipped(message: impl Into<Text>) -> StepOutcome {
    Ok((StepStatus::Skipped, message.into()))
}

/// `StepResult` carries one line of text, so a hint — often the only actionable half of an
/// `AppError`, e.g. "yeniden deneyebilirsin" — is folded into it rather than dropped.
pub(crate) fn message_with_hint(e: &AppError) -> Text {
    match &e.hint {
        Some(hint) => Text::both(|| format!("{} — {}", e.message, hint)),
        None => e.message.clone(),
    }
}

/// The services that did **not** come to a stop. `Failed` counts as stopped (no process is
/// left); the three in-flight states do not.
pub(crate) fn unstopped(statuses: &[ServiceStatus]) -> Vec<String> {
    statuses
        .iter()
        .filter(|s| {
            matches!(
                s.state,
                ServiceState::Starting | ServiceState::Running | ServiceState::Stopping
            )
        })
        .map(|s| s.id.clone())
        .collect()
}

/// May the root be emptied, given how the stop sweep went? Unlinking binaries, sockets, pidfiles
/// and MySQL data underneath a live daemon leaves orphan processes holding 80/443/3306 with no
/// app left to stop them — so a stop that did not finish cancels the one irreversible step
/// (review I3/I4).
///
/// Keyed on the real outcome, not on `Failed` alone: `Skipped` is what `run::result_of` writes
/// for a step the **user** stopped (a closed dialog), and "the services were not stopped" is
/// the same fact for the root whichever way it happened. [`stop_everything`] cannot produce it
/// today — it returns `Done` or a `ProcessFailed` — so this changes nothing on any path that
/// exists; it just refuses to depend on that staying true.
pub(crate) fn remove_root_allowed(stop: &StepResult) -> Result<(), Text> {
    match stop.status {
        StepStatus::Done => Ok(()),
        StepStatus::Failed | StepStatus::Skipped => Err(msg!(
            "Servisler durdurulamadığı için kök boşaltılmadı",
            "The root was not emptied because the services could not be stopped"
        )),
    }
}

/// The stop step, next door (addendum A7).
#[path = "run_stop_step.rs"]
mod stop_step;
pub(crate) use stop_step::*;

/// Every StackPort CA the keychain still holds — not just the one currently on disk, because an
/// earlier regeneration may have left older anchors behind. The list comes from
/// `ssl::keychain::keychain_fingerprints`, which is the only thing allowed to decide what counts
/// as "a StackPort CA"; this function never assembles a delete list of its own.
pub(crate) fn untrust_every_anchor(runner: &dyn crate::process::cmd::CommandRunner) -> StepOutcome {
    let fingerprints = crate::ssl::keychain::keychain_fingerprints(runner)?;
    if fingerprints.is_empty() {
        return skipped(msg!(
            "Anahtar zincirinde StackPort CA'sı yok",
            "The keychain has no StackPort CA"
        ));
    }
    let mut failed = Vec::new();
    let mut cancelled = None;
    for fingerprint in &fingerprints {
        if let Err(e) = crate::ssl::keychain::untrust(runner, fingerprint) {
            log::warn!("uninstall: anchor {fingerprint} not removed: {e}");
            if cancelled.is_none()
                && matches!(e.kind, ErrorKind::AdminCancelled | ErrorKind::Cancelled)
            {
                cancelled = Some(e.clone());
            }
            failed.push(e.message);
        }
    }
    // A closed keychain dialog is a decision, and `run::result_of` can only read it as one
    // while it still carries its own kind: re-wrapping it as `PermissionDenied` (which this
    // did) made "the user said no" a red step nobody could tell from a broken keychain.
    if let Some(e) = cancelled {
        return Err(e);
    }
    match failed.is_empty() {
        true => done(msg!(
            "{} sertifika kaldırıldı",
            "Certificates removed: {}",
            fingerprints.len()
        )),
        false => Err(AppError::new(
            ErrorKind::PermissionDenied,
            Text::join(&failed, "; "),
        )),
    }
}

/// One of StackPort's own two directories outside the root. Both arrive as bare
/// `UninstallCtx` parameters and are deleted recursively, so each one is vetted by shape first:
/// it must be named after the bundle identifier and sit directly inside the macOS directory it
/// belongs to. A caller that passed a *parent* — `~/Library/Logs`, or the home directory
/// itself — is refused rather than recursed into (review I1).
///
/// What the shape check does **not** catch, stated plainly rather than over-claimed (item 23):
/// a `home` that fell back to `/` (unset `HOME`) yields
/// `/Library/Application Support/<identifier>`, which is named and placed exactly right and so
/// passes. The guard against that is upstream — `UninstallCtx.home` is always a real parameter
/// and `plan_matches_machine` refuses a plan built for another root before any step runs.
///
/// `exists()` follows symlinks on purpose (triage row 80): a *dangling* symlink named after the
/// bundle identifier therefore reads as "Zaten yok" and survives the uninstall. That is the
/// harmless half of the trade — the alternative, `symlink_metadata`, would send
/// `remove_dir_all` at a link whose target is somebody else's directory. A stale link in
/// `~/Library/Logs` is a smaller problem than a deletion that followed one.
pub(crate) fn remove_app_dir(dir: &Path, parent_name: &str, done_message: Text) -> StepOutcome {
    let named_right = dir
        .file_name()
        .map(|n| n == APP_IDENTIFIER)
        .unwrap_or(false);
    let placed_right = dir
        .parent()
        .and_then(|p| p.file_name())
        .map(|n| n == parent_name)
        .unwrap_or(false);
    if !named_right || !placed_right {
        return Err(AppError::new(
            ErrorKind::InvalidInput,
            msg!(
                "{} StackPort'un klasörü değil; silinmedi",
                "{} is not StackPort's folder; it was not deleted",
                dir.display()
            ),
        )
        .hint(msg!(
            "Beklenen: <ev klasörü>/Library/{parent_name}/{APP_IDENTIFIER}",
            "Expected: <home folder>/Library/{parent_name}/{APP_IDENTIFIER}"
        )));
    }
    if !dir.exists() {
        return skipped(msg!("Zaten yok", "Already gone"));
    }
    fsx::remove_dir_if_exists(dir)?;
    done(done_message)
}

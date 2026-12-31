//! How a step's outcome becomes the line the checklist shows, and what the run says about
//! itself once every step has reported.
//!
//! Split out of [`super::run`] so both files stay under the size limit (CLAUDE.md §4.1) and
//! re-exported by it: `uninstall::run::{root_removed, final_note}` stay the paths
//! `commands::settings` uses. The cut is running versus reporting — nothing in here touches the
//! machine.
use std::path::Path;

use super::{message_with_hint, StepOutcome, StepResult, StepStatus};
use crate::core::errors::ErrorKind;
use crate::core::text::{msg, Pair, Text};
use crate::uninstall::plan::{StepId, UninstallStep};

/// What the resolver step says when the user closes the password dialog instead of filling it
/// in. A deliberate choice is not a failure, so this is [`StepStatus::Skipped`] and says what is
/// still on disk and that it can be retried.
const RESOLVER_CANCELLED: Pair = Pair(
    "Yönetici parolası girilmedi; /etc/resolver dosyaları yerinde kaldı — yeniden deneyebilirsin",
    "The administrator password was not entered; the /etc/resolver files are still there, you can \
     try again",
);

/// What `RemoveAppSupport` and `RemoveAppLogs` say when the root removal before them failed
/// (review M5). Nothing was deleted, so this is [`StepStatus::Skipped`] rather than `Done`.
pub(super) const ROOT_FAILED_SKIP: Pair = Pair(
    "kök silinemediği için bırakıldı",
    "left in place because the root could not be deleted",
);

pub(super) fn result_of(step: &UninstallStep, outcome: StepOutcome) -> StepResult {
    let (status, message) = match outcome {
        Ok((status, message)) => (status, message),
        Err(e) if matches!(e.kind, ErrorKind::AdminCancelled | ErrorKind::Cancelled) => {
            log::info!("uninstall step {:?} skipped by the user: {e}", step.id);
            let message = match step.id {
                StepId::RemoveResolvers => RESOLVER_CANCELLED.into(),
                _ => message_with_hint(&e),
            };
            (StepStatus::Skipped, message)
        }
        Err(e) => {
            log::warn!("uninstall step {:?} failed: {e}", step.id);
            (StepStatus::Failed, message_with_hint(&e))
        }
    };
    StepResult {
        id: step.id,
        title: step.title.clone(),
        status,
        message,
    }
}

pub(super) fn skipped_because(step: &UninstallStep, message: impl Into<Text>) -> StepResult {
    let message = message.into();
    log::info!("uninstall step {:?} skipped: {message}", step.id);
    StepResult {
        id: step.id,
        title: step.title.clone(),
        status: StepStatus::Skipped,
        message,
    }
}

pub(super) fn refused(step: &UninstallStep, message: Text) -> StepResult {
    log::warn!("uninstall step {:?} refused: {message}", step.id);
    StepResult {
        id: step.id,
        title: step.title.clone(),
        status: StepStatus::Failed,
        message,
    }
}

/// Is the root folder gone? The `RemoveRoot` step **result** decides it, never
/// [`crate::commands::settings::summary`], which counts every `Skipped` step as a success and
/// would clear the runtime for a run that deleted nothing (review I3). A run that was refused
/// outright has no `RemoveRoot` result at all and answers `false`, which is the truth.
///
/// `Skipped` counts here, and only here: the one thing `remove_root_in` skips is a root that
/// was **already gone** (triage row 80) — it opens no dialog, so `result_of`'s cancelled-step
/// branch cannot produce it — and the folder is then just as absent as after a `Done`. Reading
/// it as "still there" told the user to go and delete a folder that was not there.
pub fn root_removed(results: &[StepResult]) -> bool {
    results.iter().any(|r| {
        r.id == StepId::RemoveRoot && matches!(r.status, StepStatus::Done | StepStatus::Skipped)
    })
}

/// The last line the checklist shows. After a `RemoveRoot` that did not finish, the folder is
/// still on disk — and StackPort's own pointer file was deliberately left alone (review M5), so
/// the app can still find it — which means the note has to name the folder as well as the
/// `.app` (review M5).
pub fn final_note(results: &[StepResult], root: &Path) -> Text {
    match root_removed(results) {
        true => crate::uninstall::FINAL_NOTE.into(),
        false => msg!(
            "{} Ayrıca kalan klasörü elle sil: {}",
            "{} Also delete the remaining folder by hand: {}",
            crate::uninstall::FINAL_NOTE,
            root.display()
        ),
    }
}

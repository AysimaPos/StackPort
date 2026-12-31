//! What a service state *looks like* in the menu: its health rollup, word and glyph.
//!
//! Split out of `model.rs` for the size rule, same as [`super::ids`]. `TrayHealth` re-exports
//! through `tray::model`, so `icon` and `tray` keep spelling it `model::TrayHealth`.
use crate::services::runtime::{ServiceState, ServiceStatus};
use crate::tray::labels::{label, LabelKey, Language};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayHealth {
    AllRunning,
    Partial,
    Stopped,
}

pub fn health(services: &[ServiceStatus]) -> TrayHealth {
    if services.is_empty() {
        return TrayHealth::Stopped;
    }
    let running = services
        .iter()
        .filter(|s| s.state == ServiceState::Running)
        .count();
    if running == services.len() {
        return TrayHealth::AllRunning;
    }
    let busy = services.iter().any(|s| {
        matches!(
            s.state,
            ServiceState::Running | ServiceState::Starting | ServiceState::Stopping
        )
    });
    if busy {
        TrayHealth::Partial
    } else {
        TrayHealth::Stopped
    }
}

pub fn state_label(lang: Language, state: ServiceState) -> &'static str {
    label(
        lang,
        match state {
            ServiceState::Stopped => LabelKey::StateStopped,
            ServiceState::Starting => LabelKey::StateStarting,
            ServiceState::Running => LabelKey::StateRunning,
            ServiceState::Stopping => LabelKey::StateStopping,
            ServiceState::Failed => LabelKey::StateFailed,
        },
    )
}

/// The glyph that leads a service row. It repeats what the state word already says — the word
/// stays (a11y: never the glyph alone), but a menu is scanned, not read, and the eye finds the
/// shape before the word.
pub(super) fn state_dot(state: ServiceState) -> &'static str {
    match state {
        ServiceState::Running => "●",
        ServiceState::Starting | ServiceState::Stopping => "◐",
        ServiceState::Stopped => "○",
        ServiceState::Failed => "✕",
    }
}

pub(super) fn can_start(s: &ServiceStatus) -> bool {
    matches!(s.state, ServiceState::Stopped | ServiceState::Failed)
}

pub(super) fn can_stop(s: &ServiceStatus) -> bool {
    matches!(
        s.state,
        ServiceState::Running | ServiceState::Starting | ServiceState::Failed
    )
}

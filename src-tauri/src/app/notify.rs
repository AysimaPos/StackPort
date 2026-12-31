//! One macOS notification per unexpected service failure — rate limited, never for a stop — and
//! one per new series of an installed package.
//!
//! Three gates decide whether the user is interrupted (spec §4.4): the state is `Failed`, the
//! main window is not on screen, and the app is not quitting. A user-initiated stop never
//! reaches `Failed`, and a failure while the window is open is already on the service card and
//! in a toast — notifying then would be noise.
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Listener};
use tauri_plugin_notification::NotificationExt;

use crate::core::events::SERVICE_STATUS;
use crate::services::runtime::ServiceState;
use crate::tray::labels::{failed_title_key, label, service_name, LabelKey, Language};

/// At most one notice per service per five minutes, so the restart policy's three attempts in
/// two minutes produce one notification rather than four.
pub const COOLDOWN: Duration = Duration::from_secs(300);

/// The part of a `service:status` payload this module needs. It exists because
/// [`crate::services::runtime::ServiceStatus`] derives **`Serialize` only** (so do `AppError`
/// and `ErrorKind`), so the emitted JSON cannot be read back into it. Deriving `Deserialize` on
/// the shared DTO instead would drag it onto the error types too, for no other caller's
/// benefit — this struct is the narrow seam. `#[serde(default)]` on `message` and the absent
/// fields being ignored is what makes it forward compatible with a widened `ServiceStatus`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusEvent {
    pub id: String,
    pub name: String,
    pub state: ServiceState,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
}

/// Which services this session has already seen running.
///
/// `Failed` is where a crash and a failed *start* both land, and the payload carries no previous
/// state to tell them apart — but the notifier sees every transition that goes past, including the
/// `Running` an adopted orphan is announced with, so it can remember. One `HashSet`, owned by the
/// listener, is the whole mechanism.
#[derive(Default)]
pub struct SeenRunning {
    ids: Mutex<HashSet<String>>,
}

impl SeenRunning {
    /// Records a `Running` and answers whether this service has ever been seen running. A
    /// poisoned lock answers "no", which is the more cautious of the two titles.
    pub fn ever_running(&self, event: &StatusEvent) -> bool {
        let Ok(mut ids) = self.ids.lock() else {
            return false;
        };
        match event.state {
            ServiceState::Running => {
                ids.insert(event.id.clone());
                true
            }
            _ => ids.contains(&event.id),
        }
    }
}

/// Only an unexpected failure is worth interrupting the user for. A user-initiated stop never
/// reaches `Failed`, so this predicate is the whole "never for a stop" rule.
///
/// A native notification cannot go through the frontend's `t()`, so its two words come from
/// [`crate::tray::labels`] — the one table the tray and the app menu read as well. The service's
/// own `message` is passed through untranslated: it is the daemon's, not ours. `ever_running` is
/// what picks the title: a service that had been running and died "çalışmıyor", one that never
/// came up "başlatılamadı" ([`failed_title_key`]).
pub fn notice_for(lang: Language, event: &StatusEvent, ever_running: bool) -> Option<Notice> {
    (event.state == ServiceState::Failed).then(|| Notice {
        title: format!(
            "{} {}",
            service_name(lang, &event.id, &event.name),
            label(lang, failed_title_key(ever_running))
        ),
        body: event
            .message
            .clone()
            .unwrap_or_else(|| label(lang, LabelKey::NoticeFailedBody).to_string()),
    })
}

/// The whole "interrupt the user?" rule, with the window probe handed in **lazily**.
///
/// The laziness is the point (fix round 1, I1). `WebviewWindow::is_visible` is a window getter:
/// off the main thread it posts to the event loop and blocks on the answer. Event listeners run
/// inline on the emitting thread, and the `RunEvent::Exit` safety net stops the services with
/// the main thread blocked in `block_on` — so a probe from here would park the supervisor's own
/// task until that whole budget burnt out, which at logout means macOS force-kills the app with
/// mysqld and nginx still holding their ports. Both hop-free answers — is this a failure at all,
/// and are we quitting — are therefore settled before `visible` is ever called.
pub fn should_notify(
    lang: Language,
    quitting: bool,
    visible: impl FnOnce() -> bool,
    event: &StatusEvent,
    ever_running: bool,
) -> Option<Notice> {
    let notice = notice_for(lang, event, ever_running)?;
    // `||` short-circuits, so a quitting app never probes the window.
    if quitting || visible() {
        return None;
    }
    Some(notice)
}

/// The notice for new series of installed packages, e.g. "Node.js 26".
pub fn series_notice(lang: Language, names: &[String]) -> Option<Notice> {
    (!names.is_empty()).then(|| Notice {
        title: format!(
            "{}: {}",
            label(lang, LabelKey::NoticeSeriesTitle),
            names.join(", ")
        ),
        body: label(lang, LabelKey::NoticeSeriesBody).to_string(),
    })
}

/// At most one notice per service per cooldown, so an auto-restart loop cannot spam.
#[derive(Default)]
pub struct NoticeLimiter {
    last: Mutex<HashMap<String, Instant>>,
}

impl NoticeLimiter {
    /// A refused call does **not** refresh the timestamp: the cooldown runs from the notice the
    /// user actually saw, not from the last failure that was swallowed.
    pub fn allow(&self, id: &str, now: Instant, cooldown: Duration) -> bool {
        let Ok(mut last) = self.last.lock() else {
            return false;
        };
        match last.get(id) {
            Some(previous) if now.duration_since(*previous) < cooldown => false,
            _ => {
                last.insert(id.to_string(), now);
                true
            }
        }
    }
}

/// Whether the main window is on screen. No window, or a window whose visibility cannot be
/// read, counts as "not visible": with nothing on screen a notification is the only way to say
/// anything at all (audit 9-C6). **Only [`should_notify`] and [`announce_series`] may call
/// this**, and only after the quit flag says the main thread is still pumping.
fn visible(app: &AppHandle) -> bool {
    crate::app::window::window_of(app)
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(false)
}

/// Listens for `service:status` and posts the notices that pass all three gates.
///
/// A Rust-side `listen` does receive an event emitted from Rust (`manager::emit` calls
/// `listeners.emit(..)` next to `emit_js`), which is how the supervisor's own events arrive
/// here. The limiter is owned by the closure — nothing else needs it.
pub fn install(app: &AppHandle) {
    let handle = app.clone();
    let limiter = NoticeLimiter::default();
    let seen = SeenRunning::default();
    app.listen(SERVICE_STATUS, move |event| {
        let Ok(status) = serde_json::from_str::<StatusEvent>(event.payload()) else {
            log::debug!("a service:status payload the notifier could not read");
            return;
        };
        // Every event, before any early return: a `Running` that went unrecorded here is a crash
        // reported later as "could not start". Lock-free of the event loop, so it breaks none of
        // the ordering below.
        let ever_running = seen.ever_running(&status);
        // The quit flag is read first and the window probe last — see [`should_notify`] for why
        // the order is load-bearing rather than cosmetic. Nothing in this closure may call a
        // window getter before that flag has been consulted.
        let quitting = crate::app::quit::is_quitting(&handle);
        let lang = crate::tray::language_of(&handle);
        let Some(notice) =
            should_notify(lang, quitting, || visible(&handle), &status, ever_running)
        else {
            return;
        };
        if !limiter.allow(&status.id, Instant::now(), COOLDOWN) {
            return;
        }
        show(&handle, notice);
    });
}

/// Tells the user about new series of what they have installed, unless the window is there to do
/// it. The same order as in [`should_notify`]: a quitting app is never asked about its window.
pub fn announce_series(app: &AppHandle, names: &[String]) {
    let Some(notice) = series_notice(crate::tray::language_of(app), names) else {
        return;
    };
    if crate::app::quit::is_quitting(app) || visible(app) {
        return;
    }
    show(app, notice);
}

fn show(app: &AppHandle, notice: Notice) {
    // `notification()` panics when the plugin is unregistered — unlike the autostart one it
    // needs no `try_state` guard, because `lib.rs` registers it unconditionally.
    if let Err(e) = app
        .notification()
        .builder()
        .title(notice.title)
        .body(notice.body)
        .show()
    {
        log::warn!("notification not shown: {e}");
    }
}

#[cfg(test)]
#[path = "notify_tests.rs"]
mod tests;

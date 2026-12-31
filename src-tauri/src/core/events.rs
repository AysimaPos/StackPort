use std::sync::Mutex;

use serde_json::Value;

/// A failure that happened without a command behind it (the boot sequence, an autostart).
/// Payload: the serialized `AppError`. The frontend shows it as a toast.
pub const APP_ERROR: &str = "app:error";
pub const JOB_UPDATE: &str = "job:update";
pub const PACKAGES_CHANGED: &str = "packages:changed";
pub const SETTINGS_CHANGED: &str = "settings:changed";
pub const SITES_CHANGED: &str = "sites:changed";
pub const SERVICE_STATUS: &str = "service:status";
/// One step of a running uninstall finished. Payload: the serialized
/// `uninstall::run::StepResult`.
pub const UNINSTALL_STEP: &str = "uninstall:step";

/// Abstracts Tauri's event emitter so core code and tests never depend on an AppHandle.
pub trait EventSink: Send + Sync {
    fn emit(&self, event: &str, payload: Value);
}

pub struct NullSink;
impl EventSink for NullSink {
    fn emit(&self, _event: &str, _payload: Value) {}
}

#[derive(Default)]
pub struct RecordingSink {
    pub events: Mutex<Vec<(String, Value)>>,
}
impl EventSink for RecordingSink {
    fn emit(&self, event: &str, payload: Value) {
        if let Ok(mut events) = self.events.lock() {
            events.push((event.to_string(), payload));
        }
    }
}

pub struct TauriSink {
    pub app: tauri::AppHandle,
}
impl EventSink for TauriSink {
    fn emit(&self, event: &str, payload: Value) {
        use tauri::Emitter;
        if let Err(e) = self.app.emit(event, payload) {
            log::warn!("event emit failed ({event}): {e}");
        }
    }
}

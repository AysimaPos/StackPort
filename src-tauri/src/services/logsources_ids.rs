//! The vocabulary of a log source: what it is **called** and how it is **addressed**.
//!
//! The id scheme is the security-relevant half of this module — a path is never parsed out of an
//! id, so a forged one simply matches nothing — and it is the half that `logsources.rs`'s
//! enumeration and `resolve`'s equality match both build on. Split out of `logsources.rs`
//! (CLAUDE.md §4.1, fix round 1 M1): that file answers "which log files exist right now", this
//! one "what is each of them called". A pure move; `logsources.rs` re-exports everything here,
//! so every `services::logsources::{LogSource, label_key_for, site_source_id, ...}` path keeps
//! resolving.
use serde::Serialize;

/// The application's own log — the one source with a plain id.
pub const APP_SOURCE_ID: &str = "app";
/// The three kinds of site log, and the last segment of their ids.
pub const SITE_ACCESS: &str = "access";
pub const SITE_ERROR: &str = "error";
pub const SITE_LARAVEL: &str = "laravel";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogSource {
    /// Stable identifier — `runtime:<runtime id>:<file name>`, `site:<site id>:<kind>` or
    /// `app`. Never a path.
    pub id: String,
    /// Fallback text when the frontend has no translation for `label_key`.
    pub label: String,
    pub label_key: String,
    pub series: Option<String>,
    /// Absolute path, for display only; reads and clears go through [`resolve`].
    pub path: String,
    pub group: String,
    /// Set on the three site sources, so the Logs page can group them under their site.
    pub site_id: Option<String>,
}

/// The live application log's file name; every other `stackport_*.log` next to it is a file
/// `tauri-plugin-log` rotated out.
const APP_LOG_FILE: &str = "stackport.log";

pub fn label_key_for(group: &str, file_name: &str) -> String {
    let key = match (group, file_name) {
        ("app", APP_LOG_FILE) => "app",
        ("app", _) => "app.rotated",
        ("nginx", "access.log") => "nginx.access",
        ("nginx", "error.log") => "nginx.error",
        ("nginx", "phpmyadmin.access.log") => "nginx.phpmyadminAccess",
        ("nginx", "phpmyadmin.error.log") => "nginx.phpmyadminError",
        ("php-fpm", "php-fpm.log") => "php.fpm",
        ("php-fpm", "php-error.log") => "php.error",
        ("mysql", "mysql-error.log") => "mysql.error",
        _ if file_name.ends_with(".out.log") => "service.out",
        _ => "unknown",
    };
    key.to_string()
}

pub(super) fn series_of(runtime_id: &str) -> Option<String> {
    runtime_id.strip_prefix("php-").map(str::to_string)
}

/// What a source id starts with — the **only** part of an id anything ever looks at, and only to
/// decide which family to enumerate. Kept next to the builders below so the two cannot drift.
pub(super) const RUNTIME_PREFIX: &str = "runtime:";
pub(super) const SITE_PREFIX: &str = "site:";
pub(super) const APP_PREFIX: &str = "app:";

pub fn runtime_source_id(runtime_id: &str, file_name: &str) -> String {
    format!("{RUNTIME_PREFIX}{runtime_id}:{file_name}")
}

/// `kind` is one of [`SITE_ACCESS`], [`SITE_ERROR`], [`SITE_LARAVEL`].
pub fn site_source_id(site_id: &str, kind: &str) -> String {
    format!("{SITE_PREFIX}{site_id}:{kind}")
}

/// A rotated application log's id. The live one keeps the plain [`APP_SOURCE_ID`].
pub fn app_source_id(file_name: &str) -> String {
    format!("{APP_PREFIX}{file_name}")
}

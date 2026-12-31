//! The `storage/logs/laravel.log` half of the doctor: the bounded tail read, the levels that
//! count as an error, and the one finding built from them. Split out of `doctor.rs` to keep that
//! file under the project's ~300-line guideline (CLAUDE.md §4.1); `doctor.rs` attaches this with
//! `#[path]` and calls [`laravel_log_finding`] from `run`.
use super::{finding, Check, Finding, Severity};
use crate::core::text::msg;
use crate::sites::model::Site;

/// Bytes of `laravel.log` the error scan reads from the end.
const LOG_TAIL_BYTES: u64 = 32 * 1024;
const LOG_LEVELS: [&str; 4] = [".ERROR:", ".CRITICAL:", ".ALERT:", ".EMERGENCY:"];
const DETAIL_MAX: usize = 300;

fn truncate(text: &str) -> String {
    let trimmed = text.trim();
    match trimmed.char_indices().nth(DETAIL_MAX) {
        Some((i, _)) => format!("{}…", &trimmed[..i]),
        None => trimmed.to_string(),
    }
}

/// `None` when the log is missing entirely (nothing to report yet) or holds no recent error
/// line. A symlink, FIFO or directory there is reported but never opened.
pub(super) fn laravel_log_finding(site: &Site) -> Option<Finding> {
    let path = site.path.join("storage/logs/laravel.log");
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => {
            return Some(finding(
                Check::LaravelLog,
                Severity::Info,
                msg!("laravel.log okunamadı", "laravel.log could not be read"),
                msg!(
                    "storage/logs/laravel.log normal bir dosya değil; StackPort açmadı.",
                    "storage/logs/laravel.log is not a regular file; StackPort did not open it."
                ),
            ))
        }
        Err(_) => return None,
    }
    let chunk = crate::core::logtail::read_tail(&path, None, LOG_TAIL_BYTES).ok()?;
    let last = chunk
        .text
        .lines()
        .rfind(|line| LOG_LEVELS.iter().any(|level| line.contains(level)))?;
    Some(finding(
        Check::LaravelLog,
        Severity::Info,
        msg!(
            "storage/logs/laravel.log içinde son hatalar var",
            "storage/logs/laravel.log has recent errors"
        ),
        truncate(last),
    ))
}

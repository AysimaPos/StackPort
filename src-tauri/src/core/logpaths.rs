use std::path::{Path, PathBuf};

use crate::core::errors::{AppError, AppResult};
use crate::core::logtail::{read_tail, LogChunk};
use crate::core::paths::normalize;
use crate::core::text::msg;

/// Confines `path` to one of `roots`, resolving symlinks along the way so a link cannot be
/// used to read or clear a file outside them:
///
/// - relative paths are rejected outright;
/// - `.`/`..` are collapsed lexically first;
/// - the final component is rejected if it exists and is itself a symlink, dangling ones
///   included — this API never follows a symlink to read, clear or reveal its target;
/// - the deepest *existing* ancestor of what remains is canonicalized (which resolves every
///   symlink in the directories above it, e.g. a symlinked parent directory) and must land,
///   component-wise, inside one of `roots` (also canonicalized) — a sibling directory whose
///   name merely starts with a root's name (`logs-evil` vs `logs`) does not count;
/// - a final component that does not exist yet is allowed (the caller sees an empty/missing
///   result rather than an error), since a log a service has not written to yet is legitimate.
pub fn confine_log_path(path: &Path, roots: &[PathBuf]) -> AppResult<PathBuf> {
    let denied = || {
        AppError::invalid(msg!(
            "Bu dosya bir StackPort log dosyası değil",
            "This file is not a StackPort log file"
        ))
    };
    if !path.is_absolute() {
        return Err(denied());
    }
    let normalized = normalize(path);

    if let Ok(meta) = std::fs::symlink_metadata(&normalized) {
        if meta.file_type().is_symlink() {
            return Err(denied());
        }
    }

    // Walk up to the deepest ancestor that actually exists, collecting the components below
    // it (already `..`-free, so re-appending them after the safety check below is sound).
    let mut existing_ancestor: &Path = &normalized;
    let mut remainder: Vec<&std::ffi::OsStr> = Vec::new();
    while !existing_ancestor.exists() {
        let file_name = existing_ancestor.file_name().ok_or_else(denied)?;
        remainder.push(file_name);
        existing_ancestor = existing_ancestor.parent().ok_or_else(denied)?;
    }

    let canonical_ancestor = std::fs::canonicalize(existing_ancestor).map_err(|e| {
        AppError::io(
            msg!(
                "Log yolu çözümlenemedi",
                "The log path could not be resolved"
            ),
            e,
        )
    })?;
    let mut confined = canonical_ancestor;
    for part in remainder.into_iter().rev() {
        confined.push(part);
    }

    // The *reassembled* path is what has to sit under a root, not the existing ancestor it was
    // built from: when the root itself has not been created yet, that ancestor is a directory
    // **above** the root and the old check refused its own log. Nothing is weakened by moving
    // the comparison down — `normalized` is `..`-free, the ancestor is fully resolved, and the
    // components re-appended to it do not exist, so none of them can be a symlink that leads
    // anywhere. A parent that *is* a live symlink is resolved by the canonicalize above and
    // lands outside the root exactly as before.
    let canonical_roots: Vec<PathBuf> = roots.iter().filter_map(|r| canonical_root(r)).collect();
    if !canonical_roots.iter().any(|r| confined.starts_with(r)) {
        return Err(denied());
    }

    // A log is a regular file. Everything above proves *where* the path is; this proves *what*
    // it is. It matters most for the one source whose file lives in the user's own project
    // (`site:<id>:laravel`): a FIFO named `laravel.log` there would be opened by the read and by
    // the clear, and a pipe with no peer blocks the `spawn_blocking` thread that opened it for
    // as long as the application runs. A directory, a socket or a device node are refused for
    // the same reason, with the same wording. A path that does not exist yet is still fine —
    // a service that has not written its log yet is the normal case.
    if std::fs::symlink_metadata(&confined).is_ok_and(|meta| !meta.is_file()) {
        return Err(AppError::invalid(msg!(
            "Bu log kaynağı okunabilir bir dosya değil",
            "This log source is not a readable file"
        ))
        .hint(msg!(
            "Bu yolda normal bir dosya yok; log kaynağını yenile",
            "There is no regular file at this path; refresh the log source"
        )));
    }
    Ok(confined)
}

/// Canonicalises a confinement root, walking up to its deepest **existing** ancestor when the
/// directory has not been created yet and re-appending what is left lexically.
///
/// A plain `canonicalize(..).ok()` dropped such a root silently, and a caller with exactly one
/// root was then left with none — so every read of that source was refused as "not a StackPort
/// log file". The application log directory before `tauri-plugin-log` first writes is precisely
/// that case. Roots come from `services::logsources`, never from the webview, and the remainder
/// is re-appended to an already-canonical ancestor, so nothing here widens the confinement: the
/// path being checked is canonicalised the same way and still has to sit under the result.
fn canonical_root(root: &Path) -> Option<PathBuf> {
    let normalized = normalize(root);
    let mut existing: &Path = &normalized;
    let mut remainder: Vec<&std::ffi::OsStr> = Vec::new();
    while !existing.exists() {
        remainder.push(existing.file_name()?);
        existing = existing.parent()?;
    }
    let mut out = std::fs::canonicalize(existing).ok()?;
    for part in remainder.into_iter().rev() {
        out.push(part);
    }
    Some(out)
}

/// Confined read: validates `path` against `roots` before ever touching the filesystem for
/// its content. Unit-testable without Tauri — the command layer only resolves `roots` and the
/// default/max byte cap.
pub fn read_log(
    roots: &[PathBuf],
    path: &Path,
    offset: Option<u64>,
    max_bytes: u64,
) -> AppResult<LogChunk> {
    let confined = confine_log_path(path, roots)?;
    read_tail(&confined, offset, max_bytes)
}

/// Confined clear: truncates an existing file in place (never creates one — a log nothing has
/// written to should stay absent, not appear as a phantom empty file).
pub fn clear_log(roots: &[PathBuf], path: &Path) -> AppResult<()> {
    let confined = confine_log_path(path, roots)?;
    match std::fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(&confined)
    {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(AppError::io(
            msg!("Log temizlenemedi", "The log could not be cleared"),
            e,
        )),
    }
}

#[cfg(test)]
#[path = "logpaths_tests.rs"]
mod tests;

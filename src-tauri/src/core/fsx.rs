use crate::core::text::msg;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::errors::{AppError, AppResult};

/// Mode of the temp file every atomic write goes through: never world-readable, because
/// configs may hold secrets before the caller gets a chance to tighten permissions.
const TEMP_MODE: u32 = 0o600;

/// Writes via a temp file in the same directory, then renames (atomic on APFS).
/// The result keeps the temp file's `0600`; callers needing something else call
/// [`set_mode`] afterwards (shims do) or use [`write_atomic_with_mode`].
pub fn write_atomic(path: &Path, contents: &[u8]) -> AppResult<()> {
    write_atomic_with_mode(path, contents, TEMP_MODE)
}

/// Like [`write_atomic`], but the file ends up with exactly `mode`.
pub fn write_atomic_with_mode(path: &Path, contents: &[u8], mode: u32) -> AppResult<()> {
    let parent = path.parent().ok_or_else(|| {
        AppError::invalid(msg!("Geçersiz yol: {}", "Invalid path: {}", path.display()))
    })?;
    fs::create_dir_all(parent).map_err(|e| {
        AppError::io(
            msg!("Klasör oluşturulamadı", "The folder could not be created"),
            e,
        )
    })?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = parent.join(format!(".{name}.tmp-{}", std::process::id()));
    // A crashed run with the same pid can leave the temp behind; create_new would then fail
    // forever, so clear it first. `parent` is not always inside the StackPort root any more
    // (fix round 1, M6): `shell::path` calls this for a startup file under `$HOME`, e.g.
    // `~/.zshrc`, so the removed name is always this function's own `.<name>.tmp-<pid>` — never
    // a path an unrelated caller could have chosen.
    let _ = fs::remove_file(&tmp);
    let write = || -> std::io::Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(TEMP_MODE)
            .open(&tmp)?;
        file.write_all(contents)?;
        file.sync_all()
    };
    // Every failure from here on removes the temp before returning — a read-only directory, a
    // full disk or a killed write must not leave a `.<name>.tmp-<pid>` next to the user's file
    // (it lands inside their own project folder for `.env`). The message names the file the user
    // was saving, not the temp they never asked for.
    if let Err(e) = write() {
        let _ = fs::remove_file(&tmp);
        return Err(AppError::io(
            msg!("Yazılamadı: {}", "Could not write: {}", path.display()),
            e,
        ));
    }
    if mode != TEMP_MODE {
        if let Err(e) = set_mode(&tmp, mode) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        AppError::io(
            msg!("Taşınamadı: {}", "Could not move: {}", path.display()),
            e,
        )
    })
}

/// `.php.ini.tmp-1234` -> `Some(1234)`; anything else -> `None`. The exact shape
/// [`write_atomic_with_mode`] builds, so nothing else in a directory can match by accident.
fn temp_owner(name: &str) -> Option<u32> {
    name.strip_prefix('.')?.rsplit_once(".tmp-")?.1.parse().ok()
}

/// The [`write_atomic`] temp files in `dir` that no live process owns and that are older than
/// `older_than`, oldest name first. **Lists; removes nothing.**
///
/// This is the one definition of "leftover" in the application. [`sweep_stale_temps`] removes
/// what it returns, and `doctor::facts::storage::stale_temps` reports the same set without
/// touching it, so the System Doctor can never show a file the fix will not remove — nor the fix
/// remove one the doctor never showed (fix round 1, I3).
///
/// A file whose pid is still running, or that is younger than the cutoff, is a write that may be
/// in flight right now and is never listed. It does not recurse, and it never follows a symlink
/// (`symlink_metadata` + `is_file`), so one call is one directory. Best effort: an unreadable
/// directory yields nothing and is not an error.
///
/// **The caller owns the confinement.** There is none here: any `.<name>.tmp-<digits>` counts,
/// wherever it is. `dir` must therefore be a directory **StackPort itself writes into** — one
/// under the StackPort root, or a registered site's project folder, which is where
/// `sites::envfile_io` leaves `..env.tmp-<pid>`. Never point it at a user-chosen tree at large:
/// the name shape makes a collision unlikely, not impossible, and an unrelated tool's hour-old
/// `.cache.tmp-4711` is not ours to touch.
pub(crate) fn stale_temps_in(dir: &Path, older_than: Duration) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        log::debug!("no temp files to sweep in {}", dir.display());
        return Vec::new();
    };
    let cutoff = SystemTime::now()
        .checked_sub(older_than)
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| is_stale_temp(path, cutoff))
        .collect();
    out.sort();
    out
}

fn is_stale_temp(path: &Path, cutoff: SystemTime) -> bool {
    let Some(pid) = path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(temp_owner)
    else {
        return false;
    };
    if crate::process::pidfile::is_alive(pid) {
        return false;
    }
    // `symlink_metadata`, so a symlink named like a temp file is never followed — and never
    // listed either, since only a regular file can be one of ours.
    fs::symlink_metadata(path)
        .ok()
        .filter(|meta| meta.is_file())
        .and_then(|meta| meta.modified().ok())
        .is_some_and(|modified| modified < cutoff)
}

/// Removes every [`stale_temps_in`] leftover in `dir` and returns how many went.
///
/// A crash between the create and the rename leaves one behind, and the temp is written *next to
/// the target* — which for `sites::envfile_io` means `..env.tmp-<pid>` inside the user's own
/// project folder, where nothing else ever collects it. The selection rule, and the confinement
/// the caller owes, are [`stale_temps_in`]'s.
pub fn sweep_stale_temps(dir: &Path, older_than: Duration) -> usize {
    let mut removed = 0;
    for path in stale_temps_in(dir, older_than) {
        match fs::remove_file(&path) {
            Ok(()) => {
                log::warn!("swept a stale temp file: {}", path.display());
                removed += 1;
            }
            Err(e) => log::debug!("could not sweep {}: {e}", path.display()),
        }
    }
    removed
}

pub fn write_atomic_str(path: &Path, contents: &str) -> AppResult<()> {
    write_atomic(path, contents.as_bytes())
}

/// Copies `path` to `<backups_dir>/<name>.bak-<timestamp>[-n]` and deletes older copies beyond `keep`.
pub fn backup_file(path: &Path, backups_dir: &Path, keep: usize) -> AppResult<Option<PathBuf>> {
    if !path.exists() {
        return Ok(None);
    }
    fs::create_dir_all(backups_dir).map_err(|e| {
        AppError::io(
            msg!(
                "Yedek klasörü oluşturulamadı",
                "The backup folder could not be created"
            ),
            e,
        )
    })?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S%.3f").to_string();
    let mut dest = backups_dir.join(format!("{name}.bak-{stamp}"));
    let mut n = 1;
    while dest.exists() {
        dest = backups_dir.join(format!("{name}.bak-{stamp}-{n}"));
        n += 1;
    }
    fs::copy(path, &dest)
        .map_err(|e| AppError::io(msg!("Yedek alınamadı", "The backup could not be made"), e))?;
    let prefix = format!("{name}.bak-");
    let mut backups: Vec<PathBuf> = fs::read_dir(backups_dir)
        .map_err(|e| {
            AppError::io(
                msg!("Yedekler okunamadı", "The backups could not be read"),
                e,
            )
        })?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .map(|f| f.to_string_lossy().starts_with(&prefix))
                .unwrap_or(false)
        })
        .collect();
    backups.sort();
    while backups.len() > keep {
        if let Some(old) = backups.first().cloned() {
            let _ = fs::remove_file(&old);
            backups.remove(0);
        }
    }
    Ok(Some(dest))
}

pub fn read_string(path: &Path) -> AppResult<String> {
    fs::read_to_string(path).map_err(|e| {
        AppError::io(
            msg!("Okunamadı: {}", "Could not read: {}", path.display()),
            e,
        )
    })
}

pub fn set_mode(path: &Path, mode: u32) -> AppResult<()> {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(|e| {
        AppError::io(
            msg!(
                "İzin ayarlanamadı: {}",
                "Could not set permissions: {}",
                path.display()
            ),
            e,
        )
    })
}

pub fn remove_if_exists(path: &Path) -> AppResult<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(AppError::io(
            msg!("Silinemedi: {}", "Could not delete: {}", path.display()),
            e,
        )),
    }
}

/// The size of everything below `dir`, links not followed. What cannot be read counts as nothing:
/// this is a figure to show, not one to rely on.
pub fn dir_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter_map(|entry| entry.metadata().ok().map(|meta| (entry.path(), meta)))
        .map(|(path, meta)| match meta.is_dir() {
            true => dir_size(&path),
            false => meta.len(),
        })
        .sum()
}

pub fn remove_dir_if_exists(path: &Path) -> AppResult<()> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(AppError::io(
            msg!(
                "Klasör silinemedi: {}",
                "Could not delete the folder: {}",
                path.display()
            ),
            e,
        )),
    }
}

#[cfg(test)]
#[path = "fsx_tests.rs"]
mod tests;

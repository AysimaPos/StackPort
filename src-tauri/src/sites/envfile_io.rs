//! The disk half of a project's `.env`: the bounded read, the backup-then-rewrite and the
//! one-time copy from `.env.example`. Split out so both halves stay small; `envfile` re-exports
//! everything here, so callers still say `envfile::read`.
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};

use super::{env_path, ENV_EXAMPLE};
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::fsx;
use crate::core::text::{msg, Pair, Text};

/// A `.env` is a few kilobytes; past this it is not one, and we refuse to load it into memory.
const MAX_ENV_BYTES: u64 = 1024 * 1024;

/// How many backups a site's `.env` keeps.
const BACKUP_KEEP: usize = 5;

/// What every backup's name starts with, so rotation only ever deletes its own files.
const BACKUP_PREFIX: &str = ".env.bak-";

/// The hint a failed write gets: the two folders involved are the user's own.
const PROJECT_HINT: Pair = Pair(
    "Proje klasörüne yazma izni olduğundan emin ol",
    "Make sure you may write to the project folder",
);
const ROOT_HINT: Pair = Pair(
    "StackPort klasörüne yazma izni olduğundan emin ol",
    "Make sure you may write to the StackPort folder",
);

fn too_large() -> AppError {
    AppError::invalid(msg!(
        ".env dosyası çok büyük (en fazla 1 MB)",
        "The .env file is too large (1 MB at most)"
    ))
    .hint(msg!(
        "Bu boyuttaki bir dosya .env değil; doğru klasörü seçtiğinden emin ol",
        "A file of this size is not .env; make sure you chose the right folder"
    ))
}

/// Replaces a writer error with a fixed sentence: `core::fsx` puts the temp file's path
/// in its own message, and no path of ours belongs in front of the user.
fn write_failed(err: AppError, message: impl Into<Text>, hint: impl Into<Text>) -> AppError {
    let mapped = AppError::new(err.kind, message).hint(hint);
    match err.details {
        Some(details) => mapped.details(details),
        None => mapped,
    }
}

pub fn read(site_path: &Path) -> AppResult<String> {
    let bytes = read_bounded(&env_path(site_path))?;
    String::from_utf8(bytes).map_err(|_| {
        AppError::invalid(msg!(
            ".env dosyası UTF-8 değil",
            "The .env file is not UTF-8"
        ))
        .hint(msg!(
            "Dosyayı UTF-8 olarak kaydedip yeniden dene",
            "Save the file as UTF-8 and try again"
        ))
    })
}

/// Refuses a file over [`MAX_ENV_BYTES`] before reading a byte of it.
fn read_bounded(path: &Path) -> AppResult<Vec<u8>> {
    let meta = std::fs::metadata(path)
        .map_err(|e| AppError::io(msg!(".env okunamadı", ".env could not be read"), e))?;
    if meta.len() > MAX_ENV_BYTES {
        return Err(too_large());
    }
    std::fs::read(path)
        .map_err(|e| AppError::io(msg!(".env okunamadı", ".env could not be read"), e))
}

/// `.env.bak-<timestamp>`, which sorts by time; a counter keeps two backups made inside the same
/// millisecond apart, and still in order. `stamp` is a parameter only so a test can pin the clock
/// and exercise the counter deterministically; [`backup_name`] is the real entry point.
fn backup_name_at(dir: &Path, stamp: &str) -> PathBuf {
    let mut name = dir.join(format!("{BACKUP_PREFIX}{stamp}"));
    let mut nth = 1;
    while name.exists() {
        name = dir.join(format!("{BACKUP_PREFIX}{stamp}-{nth}"));
        nth += 1;
    }
    name
}

fn backup_name(dir: &Path) -> PathBuf {
    backup_name_at(
        dir,
        &chrono::Local::now().format("%Y%m%d-%H%M%S%.3f").to_string(),
    )
}

/// Deletes everything past the newest [`BACKUP_KEEP`] backups in `dir`.
fn rotate(dir: &Path) -> AppResult<()> {
    let mut made: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| {
            AppError::io(
                msg!("Yedekler okunamadı", "The backups could not be read"),
                e,
            )
        })?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().starts_with(BACKUP_PREFIX))
                .unwrap_or(false)
        })
        .collect();
    made.sort();
    for old in made.iter().rev().skip(BACKUP_KEEP) {
        let _ = std::fs::remove_file(old);
    }
    Ok(())
}

/// Writes `bytes` into `backup_dir` as a fresh `0600` file inside a `0700` folder. Deliberately
/// a write and not a copy: a copy on macOS clones the original's mode, its ACLs and its extended
/// attributes, and a `.env` is the last file whose metadata a backup should inherit.
fn make_backup(bytes: &[u8], backup_dir: &Path) -> AppResult<PathBuf> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(backup_dir)
        .map_err(|e| {
            AppError::io(
                msg!(
                    "Yedek klasörü açılamadı",
                    "The backup folder could not be opened"
                ),
                e,
            )
        })?;
    let backup = backup_name(backup_dir);
    fsx::write_atomic_with_mode(&backup, bytes, 0o600)?;
    Ok(backup)
}

/// Backs the current `.env` up into `backup_dir`, then rewrites it atomically with the
/// permission bits it already had (`0644` when there is none yet), and only then prunes the old
/// backups. Returns the backup's path, or `None` when there was nothing to save. The backup
/// deliberately leaves the project: Laravel's `.gitignore` covers `.env`, not a copy of it
/// sitting alongside.
pub fn write_with_backup(
    site_path: &Path,
    text: &str,
    backup_dir: &Path,
) -> AppResult<Option<PathBuf>> {
    let env = env_path(site_path);
    let current = std::fs::symlink_metadata(&env).ok();
    if current.as_ref().is_some_and(|m| m.file_type().is_symlink()) {
        return Err(AppError::invalid(msg!(
            ".env bir sembolik bağlantı; StackPort üzerine yazmaz",
            ".env is a symbolic link; StackPort does not write over it"
        ))
        .hint(msg!(
            "Bağlantıyı kaldırıp gerçek bir .env dosyası koy",
            "Replace the link with a real .env file"
        )));
    }
    let existing = current.filter(std::fs::Metadata::is_file);
    let mode = existing
        .as_ref()
        .map(|meta| meta.permissions().mode() & 0o777)
        .unwrap_or(0o644);
    let mut backup = None;
    if existing.is_some() {
        let bytes = read_bounded(&env)?;
        let made = make_backup(&bytes, backup_dir).map_err(|e| {
            write_failed(
                e,
                msg!(".env yedeği alınamadı", ".env could not be backed up"),
                ROOT_HINT,
            )
        })?;
        backup = Some(made);
    }
    fsx::write_atomic_with_mode(&env, text.as_bytes(), mode).map_err(|e| {
        write_failed(
            e,
            msg!(".env yazılamadı", ".env could not be written"),
            PROJECT_HINT,
        )
    })?;
    // Housekeeping, and deliberately last: the backup and the new `.env` are both already on
    // disk by now, so a failure to prune the old copies must never surface as ".env yedeği
    // alınamadı" — the backup it names exists, and the user's fix would be blocked by tidying.
    if backup.is_some() {
        if let Err(e) = rotate(backup_dir) {
            log::warn!("envfile: could not rotate the .env backups: {e}");
        }
    }
    Ok(backup)
}

/// `.env.example` → `.env`, once, keeping the example's permission bits. Anything already
/// sitting at `.env` — file, folder, live or dangling symlink — stops the copy.
pub fn copy_example(site_path: &Path) -> AppResult<()> {
    let env = env_path(site_path);
    if std::fs::symlink_metadata(&env).is_ok() {
        return Err(AppError::new(
            ErrorKind::Conflict,
            msg!(".env zaten var", ".env already exists"),
        ));
    }
    let example = site_path.join(ENV_EXAMPLE);
    let meta = std::fs::metadata(&example)
        .ok()
        .filter(std::fs::Metadata::is_file)
        .ok_or_else(|| {
            AppError::not_found(msg!(
                ".env.example bulunamadı",
                ".env.example was not found"
            ))
            .hint(msg!(
                "Projede örnek dosya yok; .env dosyasını elle oluştur",
                "The project has no example file; create .env by hand"
            ))
        })?;
    if meta.len() > MAX_ENV_BYTES {
        return Err(too_large());
    }
    let bytes = std::fs::read(&example).map_err(|e| {
        AppError::io(
            msg!(".env.example okunamadı", ".env.example could not be read"),
            e,
        )
    })?;
    fsx::write_atomic_with_mode(&env, &bytes, meta.permissions().mode() & 0o777).map_err(|e| {
        write_failed(
            e,
            msg!(".env oluşturulamadı", ".env could not be created"),
            PROJECT_HINT,
        )
    })
}

#[cfg(test)]
#[path = "envfile_write_tests.rs"]
mod write_tests;

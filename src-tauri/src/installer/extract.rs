use std::fs;
use std::io::BufReader;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use crate::core::errors::{AppError, AppResult};
use crate::core::text::msg;

#[path = "extract_paths.rs"]
mod paths;
pub use paths::ensure_safe_relative;
use paths::{ensure_inside_dest, ensure_link_within, extract_err, hard_link_source, strip};

pub fn extract_tar_gz(archive: &Path, dest: &Path, strip_components: usize) -> AppResult<()> {
    let file = fs::File::open(archive).map_err(|e| {
        AppError::io(
            msg!(
                "Arşiv açılamadı: {}",
                "The archive could not be opened: {}",
                archive.display()
            ),
            e,
        )
    })?;
    let decoder = flate2::read::GzDecoder::new(BufReader::new(file));
    let mut tar = tar::Archive::new(decoder);
    tar.set_preserve_permissions(true);
    fs::create_dir_all(dest).map_err(|e| {
        AppError::io(
            msg!(
                "Hedef klasör oluşturulamadı",
                "The target folder could not be created"
            ),
            e,
        )
    })?;
    let dest_real = dest.canonicalize().map_err(|e| {
        AppError::io(
            msg!(
                "Hedef klasör çözümlenemedi",
                "The target folder could not be resolved"
            ),
            e,
        )
    })?;
    let entries = tar.entries().map_err(|e| {
        extract_err(msg!(
            "Arşiv okunamadı: {e}",
            "The archive could not be read: {e}"
        ))
    })?;
    for entry in entries {
        let mut entry = entry.map_err(|e| {
            extract_err(msg!(
                "Arşiv girdisi okunamadı: {e}",
                "An archive entry could not be read: {e}"
            ))
        })?;
        let raw = entry
            .path()
            .map_err(|e| {
                extract_err(msg!(
                    "Girdi yolu okunamadı: {e}",
                    "The path of an entry could not be read: {e}"
                ))
            })?
            .into_owned();
        ensure_safe_relative(&raw)?;
        let Some(rel) = strip(&raw, strip_components) else {
            continue;
        };
        let target = dest.join(&rel);
        // Before `create_dir_all` below, so a path that reaches outside through a link this
        // archive created cannot even have its parent directories made.
        ensure_inside_dest(&target, &dest_real)?;
        let entry_type = entry.header().entry_type();
        let mut link_source = None;
        if entry_type.is_symlink() {
            let link = entry
                .link_name()
                .map_err(|e| extract_err(e.to_string()))?
                .ok_or_else(|| {
                    extract_err(msg!("Symlink hedefi yok", "The symlink has no target"))
                })?
                .into_owned();
            // A symlink is read by the kernel from the directory it lives in.
            ensure_link_within(target.parent().unwrap_or(dest), &link, dest, "symlink")?;
        } else if entry_type.is_hard_link() {
            link_source = Some(hard_link_source(
                &mut entry,
                dest,
                &dest_real,
                strip_components,
            )?);
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                AppError::io(
                    msg!("Klasör oluşturulamadı", "The folder could not be created"),
                    e,
                )
            })?;
        }
        if let Some(source) = link_source {
            // `Entry::unpack` resolves a hard link against the *process* working directory —
            // it only gets an archive root from `unpack_in`, which this loop does not use — so
            // the link is made here, against the path just validated against `dest`.
            fs::hard_link(&source, &target).map_err(|e| {
                AppError::io(
                    msg!(
                        "Sabit bağlantı kurulamadı: {} -> {}",
                        "The hard link could not be made: {} -> {}",
                        rel.display(),
                        source.display()
                    ),
                    e,
                )
            })?;
            continue;
        }
        entry.unpack(&target).map_err(|e| {
            extract_err(msg!(
                "Açılamadı {}: {e}",
                "Could not unpack {}: {e}",
                rel.display()
            ))
        })?;
    }
    Ok(())
}

pub fn extract_zip(archive: &Path, dest: &Path, strip_components: usize) -> AppResult<()> {
    let file = fs::File::open(archive).map_err(|e| {
        AppError::io(
            msg!(
                "Arşiv açılamadı: {}",
                "The archive could not be opened: {}",
                archive.display()
            ),
            e,
        )
    })?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|e| extract_err(msg!("Zip okunamadı: {e}", "The zip could not be read: {e}")))?;
    fs::create_dir_all(dest).map_err(|e| {
        AppError::io(
            msg!(
                "Hedef klasör oluşturulamadı",
                "The target folder could not be created"
            ),
            e,
        )
    })?;
    let dest_real = dest.canonicalize().map_err(|e| {
        AppError::io(
            msg!(
                "Hedef klasör çözümlenemedi",
                "The target folder could not be resolved"
            ),
            e,
        )
    })?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| {
            extract_err(msg!(
                "Zip girdisi okunamadı: {e}",
                "A zip entry could not be read: {e}"
            ))
        })?;
        let Some(name) = entry.enclosed_name() else {
            return Err(extract_err(msg!(
                "Zip içinde güvensiz yol: {}",
                "Unsafe path in the zip: {}",
                entry.name()
            )));
        };
        let Some(rel) = strip(&name, strip_components) else {
            continue;
        };
        let target = dest.join(rel);
        // A zip extracted by this function never creates a link, so nothing inside the archive can
        // build a path to follow — but the destination may already hold one (a re-extract over a
        // tree an earlier archive made), and the check is one syscall.
        ensure_inside_dest(&target, &dest_real)?;
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(|e| {
                AppError::io(
                    msg!("Klasör oluşturulamadı", "The folder could not be created"),
                    e,
                )
            })?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                AppError::io(
                    msg!("Klasör oluşturulamadı", "The folder could not be created"),
                    e,
                )
            })?;
        }
        let mut out = fs::File::create(&target).map_err(|e| {
            AppError::io(
                msg!("Dosya oluşturulamadı", "The file could not be created"),
                e,
            )
        })?;
        std::io::copy(&mut entry, &mut out).map_err(|e| {
            AppError::io(msg!("Dosya yazılamadı", "The file could not be written"), e)
        })?;
        if let Some(mode) = entry.unix_mode() {
            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(mode & 0o777));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "extract_link_tests.rs"]
mod link_tests;
#[cfg(test)]
#[path = "extract_tests.rs"]
mod tests;

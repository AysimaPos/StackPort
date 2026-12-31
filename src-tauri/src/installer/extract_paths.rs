//! What keeps an archive inside the folder it is unpacked into: every entry path and every link
//! target is refused here before anything is written. Split out of [`super`] (CLAUDE.md §4.1).
use std::path::{Component, Path, PathBuf};

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::paths::normalize;
use crate::core::text::{msg, Text};

pub(super) fn extract_err(msg: impl Into<Text>) -> AppError {
    AppError::new(ErrorKind::ExtractFailed, msg)
}

pub fn ensure_safe_relative(path: &Path) -> AppResult<()> {
    if path.is_absolute() {
        return Err(extract_err(msg!(
            "Arşivde mutlak yol: {}",
            "Absolute path in the archive: {}",
            path.display()
        )));
    }
    let mut depth: i32 = 0;
    for c in path.components() {
        match c {
            Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return Err(extract_err(msg!(
                        "Arşivde güvensiz yol: {}",
                        "Unsafe path in the archive: {}",
                        path.display()
                    )));
                }
            }
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => {
                return Err(extract_err(msg!(
                    "Arşivde güvensiz yol: {}",
                    "Unsafe path in the archive: {}",
                    path.display()
                )))
            }
        }
    }
    Ok(())
}

pub(super) fn strip(path: &Path, n: usize) -> Option<PathBuf> {
    let parts: Vec<_> = path
        .components()
        .filter(|c| !matches!(c, Component::CurDir))
        .collect();
    if parts.len() <= n {
        return None;
    }
    Some(parts[n..].iter().collect())
}

/// Refuses a link whose target leaves `dest`. `base` is the directory the target is resolved
/// against — the entry's own parent for a symlink, the destination root for a hard link, because
/// tar stores a hard-link target as an archive path, not as a path relative to the entry.
/// `what` names the kind in the message.
pub(super) fn ensure_link_within(
    base: &Path,
    target: &Path,
    dest: &Path,
    what: impl Into<Text>,
) -> AppResult<()> {
    let what = what.into();
    if target.is_absolute() {
        return Err(extract_err(msg!(
            "Arşivde mutlak {what}: {}",
            "Absolute {what} in the archive: {}",
            target.display()
        )));
    }
    if !normalize(&base.join(target)).starts_with(normalize(dest)) {
        return Err(extract_err(msg!(
            "Arşivde dışarı çıkan {what}: {}",
            "The {what} leads out of the archive: {}",
            target.display()
        )));
    }
    Ok(())
}

/// Refuses an entry whose path only *looks* contained. [`ensure_safe_relative`] and
/// [`ensure_link_within`] are lexical — [`normalize`] collapses `..` without touching the disk —
/// so a symlink an earlier entry of the same archive created can carry a later entry outside
/// `dest`: `d1/d2/up -> ../..` normalises to `dest` and is accepted, and the next entry,
/// `d1/d2/up/../escape`, never drives the component depth negative, so it is accepted too — while
/// the kernel resolves `up` to `dest` and the remaining `..` lands above it.
///
/// So before anything is created, the deepest ancestor of `target` that already exists is
/// canonicalized — which resolves every link the archive has made so far — and has to still be
/// inside the canonical `dest`. A component that does not exist yet cannot be followed through,
/// which is why walking up to the deepest existing one is enough. This is what tar-rs's own
/// `validate_inside_dst` does for `unpack_in`, which this loop does not use.
pub(super) fn ensure_inside_dest(target: &Path, dest_real: &Path) -> AppResult<()> {
    let mut probe = target.parent();
    while let Some(dir) = probe {
        match dir.canonicalize() {
            Ok(real) if real.starts_with(dest_real) => return Ok(()),
            Ok(real) => {
                return Err(extract_err(msg!(
                    "Arşiv hedef klasörün dışına çıkıyor: {} -> {}",
                    "The archive leads out of the target folder: {} -> {}",
                    target.display(),
                    real.display()
                )))
            }
            Err(_) => probe = dir.parent(),
        }
    }
    Err(extract_err(msg!(
        "Arşiv girdisinin yeri doğrulanamadı: {}",
        "The place of an archive entry could not be verified: {}",
        target.display()
    )))
}

/// Where a tar hard link points inside `dest`, or an error when it points anywhere else.
/// `strip_components` applies to a hard-link target exactly as it does to an entry path: both
/// are archive paths, so a tarball unpacked with `--strip-components=1` has to strip both.
pub(super) fn hard_link_source(
    entry: &mut tar::Entry<'_, impl std::io::Read>,
    dest: &Path,
    dest_real: &Path,
    strip_components: usize,
) -> AppResult<PathBuf> {
    let link = entry
        .link_name()
        .map_err(|e| extract_err(e.to_string()))?
        .ok_or_else(|| {
            extract_err(msg!(
                "Sabit bağlantı hedefi yok",
                "The hard link has no target"
            ))
        })?
        .into_owned();
    // An absolute target is refused as it stands: stripping it first would hide the `/`.
    let rel = match link.is_absolute() {
        true => link.clone(),
        false => strip(&link, strip_components).unwrap_or_else(|| link.clone()),
    };
    ensure_link_within(dest, &rel, dest, msg!("sabit bağlantı", "hard link"))?;
    let source = dest.join(rel);
    // The lexical check above can be walked around through a symlink an earlier entry created, and
    // a hard-link target has to exist already, so it can simply be resolved and re-checked.
    let real = source.canonicalize().map_err(|e| {
        AppError::io(
            msg!(
                "Sabit bağlantı hedefi bulunamadı: {}",
                "The target of the hard link was not found: {}",
                link.display()
            ),
            e,
        )
    })?;
    match real.starts_with(dest_real) {
        true => Ok(source),
        false => Err(extract_err(msg!(
            "Arşivde dışarı çıkan sabit bağlantı: {} -> {}",
            "A hard link leads out of the archive: {} -> {}",
            link.display(),
            real.display()
        ))),
    }
}

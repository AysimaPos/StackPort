//! Staging a certificate set and publishing it all at once.
//!
//! Split out of [`super::ca`] so both files stay under the size limit (CLAUDE.md §4.1) and
//! re-exported by it: `ssl::ca::publish_set` stays the path `ssl::leaf` and the tests name.
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::core::errors::{AppError, AppResult};
use crate::core::fsx;
use crate::core::text::msg;

/// A staging directory next to the files it will become — `<dir>/.tmp-<uuid>/` — removed
/// however its owner leaves the scope. A `.tmp-…` left behind would be globbed by nginx's
/// `include` and read by `leaf::up_to_date`, so the cleanup is not optional and is not the
/// caller's to remember.
pub(crate) struct Staging {
    dir: PathBuf,
}

impl Staging {
    pub(crate) fn new(parent: &Path) -> AppResult<Self> {
        let dir = parent.join(format!(".tmp-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).map_err(|e| {
            AppError::io(
                msg!(
                    "Sertifika geçici klasörü oluşturulamadı",
                    "The temporary certificate folder could not be created"
                ),
                e,
            )
        })?;
        Ok(Self { dir })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.dir
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.dir) {
            if e.kind() != std::io::ErrorKind::NotFound {
                log::warn!(
                    "ssl: staging directory {} was not removed: {e}",
                    self.dir.display()
                );
            }
        }
    }
}

/// Publishes a set of files as one: each `(staged name, target)` pair is renamed out of `tmp`
/// into place with **nothing fallible and nothing awaited in between**, and a rename that fails
/// undoes the ones before it.
///
/// Three `rename(2)` calls are not one atomic operation and POSIX offers no way to make them
/// one: what this buys is that the window in which a reader — nginx reloading,
/// `leaf::up_to_date` — could see a new `key.pem` beside an old `cert.pem` is a few
/// instructions wide instead of spanning two key generations and a signature, and that every
/// *failure* path ends on one complete set rather than a mixture.
///
/// The one case that still ends mixed is a double failure: if a restore rename fails too (the
/// undo is best effort and logged), `issue_for_days` returns before writing the meta, so the
/// **old** `issued.json` sits next to a half-new set. `leaf::up_to_date` recovers from it —
/// it re-derives the SANs from `leaf.pem` and checks the chain rather than trusting the meta —
/// which is the reason the meta is a marker and not the truth.
///
/// The current files are copied aside inside `tmp` first, so they stay readable until the
/// rename that replaces them and there is something to put back afterwards; a target that did
/// not exist before is removed again on the undo path. `tmp` itself belongs to [`Staging`],
/// which removes it on every path.
///
/// `after` is a seam for the tests: it is called with the index of each rename that has just
/// happened, so a failure can be injected *between* two of them. Production passes `None`.
pub(crate) fn publish_set(
    tmp: &Path,
    targets: &[(&str, &Path)],
    after: Option<&dyn Fn(usize)>,
) -> AppResult<()> {
    // Everything that can fail before the first rename fails before it.
    for (name, _) in targets {
        if !tmp.join(name).is_file() {
            return Err(AppError::internal(msg!(
                "Sertifika dosyası hazırlanamadı",
                "The certificate file could not be prepared"
            ))
            .details(format!("missing staged file {name}")));
        }
    }
    let mut backups: Vec<Option<PathBuf>> = Vec::with_capacity(targets.len());
    for (name, target) in targets {
        let kept = tmp.join(format!("{name}.published"));
        match std::fs::read(target) {
            Ok(bytes) => {
                // Read and write, deliberately not `std::fs::copy`: on macOS that copies the
                // source's flags and ACLs as well, and a `uchg` file would then make the
                // staging directory itself un-removable. The mode is carried over by hand, so
                // a restored `key.pem` is still 0600.
                let mode = std::fs::metadata(target)
                    .map(|m| m.permissions().mode() & 0o777)
                    .unwrap_or(0o600);
                fsx::write_atomic_with_mode(&kept, &bytes, mode)?;
                backups.push(Some(kept));
            }
            // Nothing there yet: the first issue for this name.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => backups.push(None),
            Err(e) => {
                return Err(AppError::io(
                    msg!(
                        "Eski sertifika yedeklenemedi",
                        "The old certificate could not be backed up"
                    ),
                    e,
                ))
            }
        }
    }
    for (index, (name, target)) in targets.iter().enumerate() {
        if let Err(e) = std::fs::rename(tmp.join(name), target) {
            undo(&targets[..index], &backups[..index]);
            return Err(AppError::io(
                msg!("Taşınamadı: {}", "Could not move: {}", target.display()),
                e,
            ));
        }
        if let Some(after) = after {
            after(index);
        }
    }
    Ok(())
}

/// Puts the already-published files back. Best effort and logged: the error that made the
/// publish stop is the one the caller reports.
fn undo(published: &[(&str, &Path)], backups: &[Option<PathBuf>]) {
    for ((_, target), backup) in published.iter().zip(backups) {
        let outcome = match backup {
            Some(kept) => std::fs::rename(kept, target),
            None => std::fs::remove_file(target),
        };
        if let Err(e) = outcome {
            log::error!(
                "ssl: {} could not be put back after a failed publish: {e}",
                target.display()
            );
        }
    }
}

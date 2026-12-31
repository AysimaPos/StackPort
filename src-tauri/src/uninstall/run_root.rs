//! The one irreversible step: emptying the root, behind the five guards that each refuse
//! without deleting anything.
//!
//! Split out of [`super::steps`] so both files stay under the size limit (CLAUDE.md §4.1) and
//! re-exported by it — `uninstall::run::remove_root_in` stays the path the executor and the
//! tests use. The guards are the reason this is its own file: they are the whole safety story
//! of the feature, and they read better with nothing else around them.
use std::path::Path;

use super::{done, skipped, StepOutcome};
use crate::core::errors::{AppError, ErrorKind};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::core::text::{msg, Text};
use crate::uninstall::plan::{root_entries_to_remove, UninstallOptions};

fn refuse(message: Text) -> StepOutcome {
    Err(AppError::new(ErrorKind::InvalidInput, message).hint(msg!(
        "Ayarlar'daki kök klasör yolunu kontrol et",
        "Check the path of the root folder in Settings"
    )))
}

/// Are these two paths the same directory? Text cannot answer it: a trailing slash,
/// `/System/Volumes/Data/Users/x` and a home reached through a symlink all spell one directory
/// three ways. `(dev, ino)` answers it exactly.
fn same_directory(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(x), Ok(y)) => x.dev() == y.dev() && x.ino() == y.ino(),
        // Nothing to compare against — the other guards decide.
        _ => false,
    }
}

/// Does this directory actually look like a StackPort root? `config/stackport.json` is the
/// marker, but it is written on the first `ConfigStore::update`, not by `ensure_layout` — so
/// "set up the root, quit, uninstall" has only the layout to show for itself, and that is
/// accepted too. Neither form matches `$HOME`, `/Users/Shared`, `/Volumes/<Disk>` or
/// `~/Documents`, which is the point (review R1).
fn looks_like_stackport(paths: &Paths) -> bool {
    paths.config_file().is_file() || paths.layout_dirs().iter().all(|dir| dir.is_dir())
}

/// Empties the root, entry by entry, behind five guards that each refuse without deleting
/// anything. Entries are unlinked, never followed: `remove_dir_all` lstats first and unlinks a
/// symlink instead of descending, so a project or a folder linked into the root loses its link
/// and nothing else.
pub(crate) fn remove_root_in(
    paths: &Paths,
    home: &Path,
    options: &UninstallOptions,
) -> StepOutcome {
    let root = paths.root().to_path_buf();
    // 1. The typed confirmation, enforced here as well as in the command layer: this is the one
    //    irreversible action in the application and it does not delegate its own gate.
    crate::uninstall::plan::validate_options(options)?;
    // 2. Lexical shape, including "not the home directory and not an ancestor of it".
    if !crate::uninstall::plan::plausible_root(&root, home) {
        return refuse(msg!(
            "{} bir StackPort klasörüne benzemiyor",
            "{} does not look like a StackPort folder",
            root.display()
        ));
    }
    // 3. A symlinked root would be followed by `read_dir`, and every entry path under it would
    //    resolve through the link. Refuse rather than canonicalise: canonicalising would
    //    silently retarget the deletion at a directory the confirm dialog never showed.
    //    A root that is not there at all is not a failure of this step (triage row 80): a
    //    previous run, a crash in between or the user with the Finder already did what it was
    //    asked to do, so it reports what every app directory reports for the same fact.
    let meta = match std::fs::symlink_metadata(&root) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return skipped(msg!("Zaten yok", "Already gone"))
        }
        Err(e) => {
            return Err(AppError::io(
                msg!(
                    "Kök klasör okunamadı: {}",
                    "The root folder could not be read: {}",
                    root.display()
                ),
                e,
            ))
        }
    };
    if meta.file_type().is_symlink() {
        return refuse(msg!(
            "Kök klasör bir sembolik bağ; güvenlik için boşaltılmadı",
            "The root folder is a symbolic link; it was not emptied, to be safe"
        ));
    }
    if !meta.is_dir() {
        return refuse(msg!(
            "Kök klasör bir klasör değil; güvenlik için boşaltılmadı",
            "The root folder is not a folder; it was not emptied, to be safe"
        ));
    }
    // 4. The same directory as home, however it is spelled.
    if same_directory(&root, home) {
        return refuse(msg!(
            "Kök klasör ev klasörünle aynı; boşaltılmadı",
            "The root folder is your home folder; it was not emptied"
        ));
    }
    // 5. And it has to actually be one of ours.
    if !looks_like_stackport(paths) {
        return refuse(msg!(
            "StackPort kökü gibi görünmüyor; boşaltılmadı",
            "It does not look like a StackPort root; it was not emptied"
        ));
    }

    let mut failed = Vec::new();
    for entry in root_entries_to_remove(&root, options.keep_www) {
        let outcome = match entry.is_dir() {
            true => fsx::remove_dir_if_exists(&entry),
            false => fsx::remove_if_exists(&entry),
        };
        if let Err(e) = outcome {
            log::warn!("uninstall: {} not removed: {e}", entry.display());
            failed.push(entry.display().to_string());
        }
    }
    if !options.keep_www && failed.is_empty() {
        if let Err(e) = std::fs::remove_dir(&root) {
            log::warn!("uninstall: root {} not removed: {e}", root.display());
            failed.push(root.display().to_string());
        }
    }
    if failed.is_empty() {
        return match options.keep_www {
            true => done(msg!(
                "Klasör temizlendi; www korundu",
                "The folder was cleaned; www was kept"
            )),
            false => done(msg!(
                "Klasörün tamamı silindi",
                "The whole folder was deleted"
            )),
        };
    }
    Err(AppError::new(
        ErrorKind::Io,
        msg!(
            "Bazı dosyalar silinemedi: {}",
            "Some files could not be deleted: {}",
            failed.join(", ")
        ),
    ))
}

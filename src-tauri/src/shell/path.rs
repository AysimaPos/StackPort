//! The marked StackPort block in the user's shell startup files (spec §4.9).
//!
//! Every function that touches the user's home takes it as a parameter: the tests run against a
//! temp HOME and must never be able to reach the real `~/.zshrc`.
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::fsx;
use crate::core::text::msg;

/// The pure-text half of this module, split out for the size rule (Plan 07). Everything it
/// defines is re-exported here, so `shell::path::state_of` and friends are still the public
/// spelling and nothing outside this file knows there are two.
#[path = "path_block.rs"]
mod block;
pub use block::{
    block_body, block_range, exported_root, state_of, with_block, without_block, BlockRange,
    BlockState, BEGIN, END,
};
use block::{broken_error_named, remove_block, rewrite_block};

const KEEP_BACKUPS: usize = 5;
/// The mode a startup file StackPort creates gets; an existing file keeps its own.
const NEW_FILE_MODE: u32 = 0o644;

/// The startup files StackPort edits. `~/.zshrc` always (zsh is macOS's login shell, and the
/// file is created when missing); `~/.bash_profile` only when the user already has one.
///
/// "Has one" includes a **broken symlink** (review Minor 10): `is_file` follows the link and says
/// no, so such a file used to be invisible — not listed by [`status`], and silently skipped by an
/// `enable` that then reported success while bash got no PATH at all. It is reported as
/// [`BlockState::BrokenLink`] now, and `enable` refuses it by name exactly as it does for a broken
/// `~/.zshrc`, rather than replacing the user's own link with a regular file.
pub fn shell_files(home: &Path) -> Vec<PathBuf> {
    let mut out = vec![home.join(".zshrc")];
    let bash = home.join(".bash_profile");
    if bash.is_file() || is_broken_link(&bash) {
        out.push(bash);
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileStatus {
    pub path: String,
    pub exists: bool,
    pub state: BlockState,
}

/// The label a message uses for `file`: its own name, or the full path if it somehow has none.
fn file_label(file: &Path) -> String {
    file.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| file.display().to_string())
}

fn broken_error(file: &Path) -> AppError {
    broken_error_named(file_label(file))
}

fn read_or_empty(file: &Path) -> AppResult<(String, bool)> {
    match file.is_file() {
        true => Ok((fsx::read_string(file)?, true)),
        false => Ok((String::new(), false)),
    }
}

/// The path a write must actually land on. `fsx::write_atomic_with_mode` writes a temp file
/// next to its target and renames over it, which would turn a symlinked `~/.zshrc` (a dotfiles
/// repo, a very common setup) into a plain file and orphan the real one — so a link is
/// resolved first and the write goes to its target. A **broken** link is refused rather than
/// silently replaced by a regular file, and so — next to it (fix round 1, M6) — is a target that
/// turns out to be a **directory**: `fsx::write_atomic_with_mode` would otherwise fail deep
/// inside with an unexplained `Io` from `fs::rename`.
fn write_target(file: &Path) -> AppResult<PathBuf> {
    let is_link = std::fs::symlink_metadata(file)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false);
    let target = if is_link {
        std::fs::canonicalize(file).map_err(|e| {
            AppError::new(
                ErrorKind::ConfigInvalid,
                msg!(
                    "{} bir sembolik bağlantı ve hedefi bulunamadı",
                    "{} is a symbolic link and its target was not found",
                    file.display()
                ),
            )
            .hint(msg!(
                "Bağlantıyı düzelt ya da kaldır; StackPort kırık bir bağlantının üzerine yazmaz",
                "Fix or remove the link; StackPort does not write over a broken link"
            ))
            .details(e.to_string())
        })?
    } else {
        file.to_path_buf()
    };
    if target.is_dir() {
        return Err(AppError::new(
            ErrorKind::ConfigInvalid,
            msg!(
                "{} bir klasör; StackPort yalnızca dosyaya yazar",
                "{} is a folder; StackPort only writes to a file",
                file.display()
            ),
        ));
    }
    Ok(target)
}

/// A startup file that is a symlink to nothing: `is_file` follows the link and says no, so this
/// is the one case where "there is no file" and "there is nothing here" are different answers.
fn is_broken_link(file: &Path) -> bool {
    std::fs::symlink_metadata(file)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
        && !file.exists()
}

pub fn status(home: &Path, root: &Path) -> Vec<FileStatus> {
    shell_files(home)
        .into_iter()
        .map(|file| {
            if is_broken_link(&file) {
                return FileStatus {
                    path: file.display().to_string(),
                    exists: true,
                    state: BlockState::BrokenLink,
                };
            }
            let (text, exists) = read_or_empty(&file).unwrap_or_else(|e| {
                log::warn!("shell file {} could not be read: {e}", file.display());
                (String::new(), file.is_file())
            });
            FileStatus {
                path: file.display().to_string(),
                exists,
                state: if exists {
                    state_of(&text, root)
                } else {
                    BlockState::Missing
                },
            }
        })
        .collect()
}

/// A write `rewrite_each`'s first pass has already resolved and validated; its second pass only
/// backs up (when `existed`) and writes (fix round 1, F2).
struct Planned {
    file: PathBuf,
    target: PathBuf,
    contents: String,
    mode: u32,
    existed: bool,
}

/// Backs up `plan.target` (if it existed) and writes `plan.contents` to it.
fn write_planned(plan: &Planned, backups: &Path) -> AppResult<()> {
    if plan.existed {
        fsx::backup_file(&plan.target, backups, KEEP_BACKUPS)?;
    }
    fsx::write_atomic_with_mode(&plan.target, plan.contents.as_bytes(), plan.mode)
}

/// `f` decides the new content for a file, given its current text and the root (`None` when the
/// markers are broken); a file whose content would not change is left completely alone (no
/// backup, no write, no new mtime).
///
/// Two passes (fix round 1, F2): the first reads every file, rejects a `Broken` block, resolves
/// symlinks/directories and computes what each file's new content and mode would be — nothing is
/// written here, so an error partway through this pass (e.g. `.bash_profile` is broken) has
/// touched nothing, including files earlier in `shell_files`'s order. The second pass backs up
/// and writes exactly what the first pass planned. A failure inside the *second* pass (disk full
/// while writing the second file, say) can still leave an earlier file in this call already
/// changed; that is accepted, but the returned error then says so by name.
/// Whether a startup file StackPort cannot edit aborts the whole pass.
///
/// `~/.zshrc` is macOS's login shell and the reason PATH integration exists at all: if that file
/// cannot be written, the feature did not happen and the user has to hear it by name.
/// `~/.bash_profile` is a courtesy for a shell they may not even run — and a dangling one (a
/// dotfiles repo whose target is not checked out) used to abort the pass and leave **zsh**
/// without its PATH too (addendum A9). It is warned about in the log and skipped; `status`
/// still reports it as `BrokenLink`/`Broken`, which is what the Settings page shows.
fn is_required(file: &Path) -> bool {
    file.file_name().is_some_and(|name| name == ".zshrc")
}

/// Pass 1 for one file: read it, refuse a broken block, resolve the symlink/directory and work
/// out what would be written. `Ok(None)` means the file already says what it should. Nothing is
/// written here, so an `Err` has touched nothing — including files earlier in the order.
fn plan_for(
    file: &Path,
    root: &Path,
    f: &impl Fn(&str, &Path) -> Option<String>,
) -> AppResult<Option<Planned>> {
    let (text, exists) = read_or_empty(file)?;
    if exists && state_of(&text, root) == BlockState::Broken {
        return Err(broken_error(file));
    }
    let Some(next) = f(&text, root) else {
        return Err(broken_error(file));
    };
    if next == text {
        return Ok(None);
    }
    let target = write_target(file)?;
    let mode = std::fs::metadata(&target)
        .map(|m| m.permissions().mode() & 0o777)
        .unwrap_or(NEW_FILE_MODE);
    Ok(Some(Planned {
        file: file.to_path_buf(),
        target,
        contents: next,
        mode,
        existed: exists,
    }))
}

fn rewrite_each(
    home: &Path,
    root: &Path,
    backups: &Path,
    f: impl Fn(&str, &Path) -> Option<String>,
) -> AppResult<Vec<FileStatus>> {
    let mut plans = Vec::new();
    for file in shell_files(home) {
        match plan_for(&file, root, &f) {
            Ok(Some(plan)) => plans.push(plan),
            // Nothing to change: the file already says what it should, or a `disable` on a home
            // with no `~/.zshrc` read the same empty string it would write.
            Ok(None) => {}
            Err(e) if is_required(&file) => return Err(e),
            Err(e) => log::warn!(
                "shell: {} cannot be edited, skipping it: {e}",
                file.display()
            ),
        }
    }

    let mut done: Vec<&Path> = Vec::new();
    for plan in &plans {
        if let Err(err) = write_planned(plan, backups) {
            return Err(match done.last() {
                Some(prev) => err.hint(msg!(
                    "{} güncellendi, {} güncellenemedi; Ayarlar'dan yeniden dene",
                    "{} was updated, {} could not be updated; try again in Settings",
                    file_label(prev),
                    file_label(&plan.file)
                )),
                None => err,
            });
        }
        done.push(&plan.file);
    }
    Ok(status(home, root))
}

/// `true` when `root` cannot be written on the block's single `export PATH=…` line at all —
/// namely a control character (`\n`/`\r` included). `dquote_escape` only neutralises what a
/// double-quoted shell string would otherwise expand (`\ " $` and a backtick); it cannot turn a
/// raw newline into something that still reads back as one line (fix round 1, F1).
fn root_has_illegal_char(root: &Path) -> bool {
    root.to_string_lossy().chars().any(char::is_control)
}

pub fn enable(home: &Path, root: &Path, backups: &Path) -> AppResult<Vec<FileStatus>> {
    if root_has_illegal_char(root) {
        return Err(AppError::invalid(msg!(
            "Kök klasör yolu kabuk dosyasına yazılamayacak bir karakter içeriyor",
            "The path of the root folder has a character that cannot be written to the shell file"
        )));
    }
    rewrite_each(home, root, backups, rewrite_block)
}

pub fn disable(home: &Path, root: &Path, backups: &Path) -> AppResult<Vec<FileStatus>> {
    rewrite_each(home, root, backups, |text, _| remove_block(text))
}

#[cfg(test)]
#[path = "path_block_tests.rs"]
mod block_tests;
#[cfg(test)]
#[path = "path_errors_tests.rs"]
mod errors_tests;
#[cfg(test)]
#[path = "path_tests.rs"]
mod tests;

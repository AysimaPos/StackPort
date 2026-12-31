//! Doing, as opposed to deciding: the `mkdir -p` + `chmod -R u+rwX` pass that repairs Laravel's
//! writable directories, and the one mode rule behind it.
//!
//! Split out of `fixes.rs` (CLAUDE.md §4.1) along the line the module already had: `fixes.rs`
//! answers "what is wrong with this checkout right now" and never writes; everything that
//! touches the user's project lives here, and only ever runs from an explicit action. It is a
//! child module of `fixes`, so it reads that file's walk and report helpers directly, and
//! `fixes.rs` re-exports `fix_permissions`, so `sites::fixes::fix_permissions` keeps resolving.
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use super::{
    is_effectively_not_writable, push_capped, symlinked_ancestor, walk, writability_with_budget,
    PermissionReport, LARAVEL_CREATE, LARAVEL_WRITABLE, MAX_ENTRIES_PER_ROOT,
};
use crate::core::errors::{AppError, AppResult};
use crate::core::text::msg;

/// The `chmod -R u+rwX` rule: directories and files that already carry any execute bit gain
/// `u+x`; every entry gains `u+rw`. Group/other bits and setuid/sticky are left untouched.
pub(super) fn wanted_mode(is_dir: bool, mode: u32) -> u32 {
    if is_dir || mode & 0o111 != 0 {
        mode | 0o700
    } else {
        mode | 0o600
    }
}

/// `mkdir -p` for Laravel's standard writable directories plus `chmod -R u+rwX` over the two
/// trees. A symlinked root (or an ancestor of a `LARAVEL_CREATE` entry) is never descended into
/// and never created through — `writability`'s re-scan below reports it instead. Entries owned
/// by someone else are left alone (only their owner can change them) and reported instead. A
/// directory that gains its execute bit here is immediately listable again within this same
/// walk, so anything beneath it is repaired in the same pass rather than needing a second run.
/// A `chmod` that fails for some other reason (a locked/immutable file) is recorded and the pass
/// continues rather than aborting and discarding everything already fixed; that failure is only
/// added to the final report when the fresh re-scan below would not already have caught it on
/// its own (a still-missing write bit always would), so one failure is never counted twice.
pub(super) fn fix_permissions_with_budget(
    site_path: &Path,
    budget: usize,
) -> AppResult<PermissionReport> {
    for dir in LARAVEL_CREATE {
        if symlinked_ancestor(site_path, dir).is_some() {
            continue;
        }
        let path = site_path.join(dir);
        if !path.exists() {
            std::fs::create_dir_all(&path).map_err(|e| {
                AppError::io(
                    msg!(
                        "Klasör oluşturulamadı: {}",
                        "Could not create the folder: {}",
                        path.display()
                    ),
                    e,
                )
            })?;
        }
    }

    let uid = nix::unistd::geteuid().as_raw();
    let mut failed: Vec<PathBuf> = Vec::new();
    for rel in LARAVEL_WRITABLE {
        if symlinked_ancestor(site_path, rel).is_some() {
            continue;
        }
        let root = site_path.join(rel);
        if !root.exists() {
            continue;
        }
        let mut remaining = budget;
        walk(&root, &mut remaining, &mut |path, meta| {
            if meta.uid() != uid {
                return;
            }
            let mode = meta.permissions().mode() & 0o7777;
            let wanted = wanted_mode(meta.is_dir(), mode);
            if wanted != mode
                && std::fs::set_permissions(path, std::fs::Permissions::from_mode(wanted)).is_err()
            {
                failed.push(path.to_path_buf());
            }
        });
    }

    let mut report = writability_with_budget(site_path, budget);
    for path in failed {
        // The fresh scan above already re-examined this same path, using exactly the criterion
        // below — `is_effectively_not_writable`, not the narrower write-bit test: an EACCES
        // directory that kept its write bit is counted by that scan too, and adding it again
        // here would double-count it (past IMPORTANT #2's own "honest totals" bar) once there
        // are more than `MAX_REPORTED` of them, where the `not_writable` sample can no longer
        // vouch for it. Only a failure the re-scan would not have caught on its own is new.
        let counted_by_rescan = std::fs::symlink_metadata(&path)
            .map(|m| is_effectively_not_writable(&path, &m))
            .unwrap_or(false);
        if counted_by_rescan {
            continue;
        }
        if !report.not_writable.contains(&path) {
            report.not_writable_total += 1;
            push_capped(&mut report.not_writable, &path);
        }
    }
    Ok(report)
}

pub fn fix_permissions(site_path: &Path) -> AppResult<PermissionReport> {
    fix_permissions_with_budget(site_path, MAX_ENTRIES_PER_ROOT)
}

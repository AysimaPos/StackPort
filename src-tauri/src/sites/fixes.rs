//! Deciding: what is wrong with Laravel's writable directories (`storage/`, `bootstrap/cache/`)
//! right now, and the bounded, symlink-refusing walk that answers it. Nothing here writes.
//!
//! The repair those findings lead to — `mkdir -p` plus `chmod -R u+rwX` over the user's own
//! project — lives in `fixes_apply.rs`, and the command builders the long fixes hand to the jobs
//! drawer in `fixspecs.rs`. Both are re-exported below, so every
//! `sites::fixes::{fix_permissions, chown_command, artisan_spec, composer_install_spec}` path
//! keeps resolving.
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// The two trees Laravel writes into at runtime (spec §3.5).
pub const LARAVEL_WRITABLE: [&str; 2] = ["storage", "bootstrap/cache"];
/// The directories a fresh checkout may be missing entirely; the fix creates them.
pub const LARAVEL_CREATE: [&str; 6] = [
    "storage/app",
    "storage/framework/cache",
    "storage/framework/sessions",
    "storage/framework/views",
    "storage/logs",
    "bootstrap/cache",
];
/// Per-`LARAVEL_WRITABLE`-root cap on entries examined/repaired. 50 000 `lstat`s cost well
/// under a second; a real Laravel `storage/` routinely holds thousands of cache/session/view
/// files, and the old shared-then-halved 5 000 budget made a merely large, perfectly healthy
/// tree render as truncated.
const MAX_ENTRIES_PER_ROOT: usize = 50_000;
const MAX_REPORTED: usize = 10;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PermissionReport {
    /// Entries examined (the walk stops after its root's share of the budget).
    pub checked: usize,
    /// Standard directories that are not there at all (sample, capped at `MAX_REPORTED`).
    pub missing: Vec<PathBuf>,
    pub missing_total: usize,
    /// Ours, but without the owner write bit, or a directory we could not list — `chmod` fixes
    /// these (sample, capped).
    pub not_writable: Vec<PathBuf>,
    pub not_writable_total: usize,
    /// Owned by someone else; only the user's own `sudo chown` can fix these (sample, capped).
    pub foreign: Vec<PathBuf>,
    pub foreign_total: usize,
    /// A `LARAVEL_WRITABLE`/`LARAVEL_CREATE` root that is itself a symlink (or sits beneath
    /// one) — never walked, never chmod-ed, never created through.
    pub symlinked: Vec<PathBuf>,
    /// `true` when a root's budget ran out with genuinely more entries left unvisited — the
    /// report is then necessarily incomplete. A tree examined completely, even one that used
    /// every last unit of budget doing so, is not truncated.
    pub truncated: bool,
}

impl PermissionReport {
    pub fn is_ok(&self) -> bool {
        self.missing.is_empty()
            && self.not_writable.is_empty()
            && self.foreign.is_empty()
            && self.symlinked.is_empty()
            && !self.truncated
    }
}

fn push_capped(list: &mut Vec<PathBuf>, path: &Path) {
    if list.len() < MAX_REPORTED {
        list.push(path.to_path_buf());
    }
}

fn push_unique(list: &mut Vec<PathBuf>, path: &Path) {
    if list.len() < MAX_REPORTED && !list.iter().any(|p| p == path) {
        list.push(path.to_path_buf());
    }
}

/// The shallowest path, from `site_path` down through `rel`'s components, that is itself a
/// symlink — checked with `symlink_metadata` at every step so a link partway down (e.g.
/// `storage` in a shared-hosting/Envoyer layout) is caught even though the final component
/// would resolve to a perfectly normal directory once the link is followed. `None` when no
/// component along the way is a link, including when it (or an ancestor) simply does not exist.
fn symlinked_ancestor(site_path: &Path, rel: &str) -> Option<PathBuf> {
    let mut current = site_path.to_path_buf();
    for component in Path::new(rel).components() {
        current.push(component);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => return Some(current),
            Ok(_) => continue,
            Err(_) => return None,
        }
    }
    None
}

/// What an entry walk found: whether it ran out of budget with genuine work still unvisited,
/// and the largest the pending stack ever grew to (bounded by the budget, not by the tree —
/// exposed only so tests can pin the bound; nothing in this module reads it otherwise).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct WalkOutcome {
    truncated: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    max_stack_len: usize,
}

/// Walk that never follows a symlink and never leaves the tree it started in. Iterative (an
/// explicit stack) so a pathological tree's depth is bounded by `budget`, not the call stack.
///
/// The stack bound holds over the **whole** pending set, not per directory: pushing stops as soon
/// as `stack.len()` reaches the remaining budget, which already counts the siblings an ancestor
/// left pending. Capping each directory's own fan-out instead would let a nested wide tree
/// (`TOP/A/{B1..B10}`, ten files each) accumulate one level's leftovers on top of the next one's
/// children and peak well past the budget. So `max_stack_len <= budget.max(1)` always — the
/// `max(1)` is the root itself, which is on the stack before any budget is spent.
fn walk(
    root: &Path,
    budget: &mut usize,
    visit: &mut impl FnMut(&Path, &std::fs::Metadata),
) -> WalkOutcome {
    let mut stack = vec![root.to_path_buf()];
    let mut outcome = WalkOutcome {
        truncated: false,
        max_stack_len: stack.len(),
    };
    while let Some(path) = stack.pop() {
        if *budget == 0 {
            // Genuine unvisited work remains (`path`, popped but not yet processed).
            outcome.truncated = true;
            break;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        *budget -= 1;
        visit(&path, &meta);
        if !meta.is_dir() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&path) else {
            // Cannot be listed (EACCES, e.g. a directory missing its execute bit): the caller's
            // `visit` — which already ran for this directory itself — is responsible for
            // flagging that; the subtree is simply unreachable from here.
            continue;
        };
        for entry in entries.flatten() {
            if stack.len() >= *budget {
                // The pending set — this directory's children *and* every sibling an ancestor
                // left behind — already holds as much as the remaining budget could ever visit.
                outcome.truncated = true;
                break;
            }
            stack.push(entry.path());
        }
        outcome.max_stack_len = outcome.max_stack_len.max(stack.len());
    }
    outcome
}

/// A directory we own that cannot be listed (missing its execute bit, or some other EACCES) is
/// treated the same as a file missing its write bit: `chmod -R u+rwX` fixes both the same way,
/// and reporting it keeps the doctor from claiming a subtree is fine when it was never actually
/// examined.
fn is_effectively_not_writable(path: &Path, meta: &std::fs::Metadata) -> bool {
    meta.permissions().mode() & 0o200 == 0 || (meta.is_dir() && std::fs::read_dir(path).is_err())
}

/// What is wrong with `storage/` and `bootstrap/cache/` right now. Each `LARAVEL_WRITABLE` root
/// gets its own `budget`, so a huge `storage/` can never crowd out examining `bootstrap/cache/`
/// at all. `budget` is a parameter only so tests can pin truncation behaviour without needing
/// tens of thousands of files; [`writability`] is the real entry point, fixed at
/// `MAX_ENTRIES_PER_ROOT`.
fn writability_with_budget(site_path: &Path, budget: usize) -> PermissionReport {
    let uid = nix::unistd::geteuid().as_raw();
    let mut report = PermissionReport::default();

    for dir in LARAVEL_CREATE {
        if let Some(link) = symlinked_ancestor(site_path, dir) {
            push_unique(&mut report.symlinked, &link);
            continue;
        }
        if !site_path.join(dir).is_dir() {
            report.missing_total += 1;
            push_capped(&mut report.missing, &site_path.join(dir));
        }
    }

    for rel in LARAVEL_WRITABLE {
        if let Some(link) = symlinked_ancestor(site_path, rel) {
            push_unique(&mut report.symlinked, &link);
            continue;
        }
        let root = site_path.join(rel);
        if !root.exists() {
            continue;
        }
        let mut remaining = budget;
        let outcome = walk(&root, &mut remaining, &mut |path, meta| {
            report.checked += 1;
            if meta.uid() != uid {
                report.foreign_total += 1;
                push_capped(&mut report.foreign, path);
            } else if is_effectively_not_writable(path, meta) {
                report.not_writable_total += 1;
                push_capped(&mut report.not_writable, path);
            }
        });
        if outcome.truncated {
            report.truncated = true;
        }
    }
    report
}

pub fn writability(site_path: &Path) -> PermissionReport {
    writability_with_budget(site_path, MAX_ENTRIES_PER_ROOT)
}

/// The repair itself — `mkdir -p` plus `chmod -R u+rwX` over the two writable trees — lives in
/// `fixes_apply.rs` and is re-exported here, so `sites::fixes::fix_permissions` keeps resolving.
/// Deciding stays above; doing is next door.
#[path = "fixes_apply.rs"]
mod apply;
pub use apply::*;

/// The command builders — the `sudo chown` line the doctor shows, and the two `ExecSpec`s a
/// long fix runs — live in `fixspecs.rs` and are re-exported here, so
/// `sites::fixes::{chown_command, artisan_spec, composer_install_spec}` keeps resolving.
#[path = "fixspecs.rs"]
mod specs;
pub use specs::*;

#[cfg(test)]
#[path = "fixes_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "fixes_walk_tests.rs"]
mod walk_tests;

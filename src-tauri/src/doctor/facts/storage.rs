//! What the MySQL error log says about the last shutdown, and the `write_atomic` temp files a
//! crash left behind.
use std::path::PathBuf;
use std::time::Duration;

use crate::core::paths::Paths;

/// InnoDB's own words for "the last shutdown was not clean" (spec §6).
pub const CRASH_MARKERS: [&str; 3] = [
    "Starting crash recovery",
    "Database was not shut down normally",
    "Recovering after a crash",
];

pub fn crash_marker(tail: &str) -> Option<String> {
    tail.lines()
        .rev()
        .find(|line| CRASH_MARKERS.iter().any(|m| line.contains(m)))
        .map(|line| line.trim().to_string())
}

/// How old a leftover has to be before the doctor calls it litter, and the cutoff the fix is
/// then run with. The doctor owns this policy; the rule for *what counts as a leftover* is
/// `core::fsx::stale_temps_in`'s, and both halves ask that one function (fix round 1, I3).
pub const STALE_TEMP_AGE: Duration = Duration::from_secs(3600);

/// The directories a leftover temp file can realistically be found in: StackPort's own `config/`
/// (where `stackport.json` and `sites.json` are written atomically) and every project folder in
/// `site_paths` (where `sites::envfile_io` leaves `..env.tmp-<pid>` inside the user's own
/// checkout).
///
/// Only these: `write_atomic` is used all over the tree, but a temp under `config/nginx/` or
/// `logs/` is inside StackPort's own scratch space and costs nothing, while the one inside a
/// user's project is the one they will see in `git status`. `site_paths` is passed in rather than
/// read here, so the doctor's single pass parses `sites.json` once (`DoctorSeed::gather` already
/// has the list for `cert_names`) and cannot end up describing two different site sets.
pub fn temp_dirs(paths: &Paths, site_paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs = vec![paths.config()];
    dirs.extend(site_paths.iter().cloned());
    dirs
}

/// The leftovers in `dirs`, as `core::fsx::stale_temps_in` defines them — the same rule the fix
/// removes by. **Read-only**: the doctor reports, [`crate::core::fsx::sweep_stale_temps`] removes.
pub fn stale_temps(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = dirs
        .iter()
        .flat_map(|dir| crate::core::fsx::stale_temps_in(dir, STALE_TEMP_AGE))
        .collect();
    out.sort();
    out
}

#[cfg(test)]
#[path = "storage_tests.rs"]
mod tests;

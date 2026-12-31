//! Keeping `basedir` pointed at a MySQL that is actually installed.
//!
//! Split out of `services::mysql` (which is `#[path]`-attached to it) so that file's production
//! half stays inside the ~300-line rule.
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::mysql::cnf::{server_option, with_basedir};
use crate::mysql::editing::save_cnf;
use crate::services::traits::InstalledVersion;

use super::{series_of, MYSQLD_BIN};

/// Item 6: `basedir` must name a directory that is actually there.
///
/// `my.cnf` is written once per series and then belongs to the user, so `basedir` keeps naming
/// whichever patch version was installed when the file was created. Uninstall that one while a
/// sibling of the same series remains — or install an *older* patch next to a newer one — and
/// the live config points at a directory the runtime will never run, which is exactly how a
/// "MySQL will not start after an upgrade" report reaches the user: mysqld refuses with a
/// missing-basedir error nobody connects to an uninstall from last week.
///
/// Every remaining series gets its own newest version (`versions` is already newest-first), and
/// the rewrite goes through the validated-save pipeline (`mysql::editing::save_cnf`: the M3
/// guard → `mysqld --validate-config` on a scratch copy → backup rotation → atomic write),
/// because the file is the user's.
///
/// Called after `pick_active` has decided, on both install and uninstall — including the case
/// an install creates, where an older patch installed next to a newer one must not drag
/// `basedir` backwards.
///
/// Best-effort on purpose: an install or an uninstall is not a failure because a *config* could
/// not be re-validated (a my.cnf broken by hand still has to be uninstallable), so a refusal is
/// logged, not propagated.
pub(super) fn sync_basedirs(paths: &Paths, versions: &[InstalledVersion]) {
    let mut done: Vec<String> = Vec::new();
    for version in versions {
        let series = series_of(&version.version, version.series.as_deref());
        if done.contains(&series) {
            continue; // not the newest of its series
        }
        done.push(series.clone());
        let live = paths.mysql_cnf(&series);
        if !live.exists() {
            continue; // nothing written yet (or the user removed it): nothing to re-point
        }
        let Ok(text) = fsx::read_string(&live) else {
            continue;
        };
        let wanted = version.path.display().to_string();
        if server_option(&text, Some(&series), "basedir").as_deref() == Some(wanted.as_str()) {
            continue;
        }
        let next = with_basedir(&text, &series, &version.path);
        if let Err(e) = save_cnf(paths, &version.path.join(MYSQLD_BIN), &series, &next) {
            log::warn!("mysql {series}: basedir could not be re-pointed at {wanted}: {e}");
        }
    }
}

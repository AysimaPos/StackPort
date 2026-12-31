//! Processes running out of `<root>/services/` that the supervisor does not know about.
use std::path::Path;
use std::time::Duration;

use crate::core::paths::Paths;
use crate::process::cmd::CommandRunner;
use crate::process::pidfile::{exe_of, real_path};
use crate::services::runtime::SUPERVISED_DAEMON_BINARIES;

const PGREP: &str = "/usr/bin/pgrep";
const PGREP_TIMEOUT: Duration = Duration::from_secs(10);

/// True when `exe` is one of the daemons the supervisor starts, and therefore one of the only
/// ones it can lose (fix round 1, I2). The caller still has to check that the executable lives
/// under `<root>/services/`.
///
/// `pgrep -fl "<root>/services/"` matches on the whole command line, and with PATH integration
/// on — the state the doctor itself pushes for — the user's own `php artisan queue:work`,
/// `node`, `composer` or `mysql` client really does run out of `<root>/services/`. Those are
/// not orphans: reporting them would put a one-click SIGTERM next to the user's queue worker.
///
/// The list itself is [`SUPERVISED_DAEMON_BINARIES`], which lives next to the table that
/// registers the runtimes (Plan 07): the copy that used to sit here was hand-kept, so a daemon
/// added later — Redis, Mailpit — would have dropped out of this sweep without a word.
pub(crate) fn is_supervised_daemon(exe: &Path) -> bool {
    exe.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| SUPERVISED_DAEMON_BINARIES.contains(&name))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrphanProcess {
    pub pid: u32,
    pub exe: String,
}

pub fn parse_pgrep_pids(out: &str) -> Vec<u32> {
    out.lines()
        .filter_map(|line| line.split_whitespace().next()?.parse().ok())
        .collect()
}

/// Every supervised daemon running out of `<root>/services/`, whether or not the supervisor knows
/// about it.
///
/// `pgrep` only proposes candidates; the kernel's own answer (`exe_of`) decides, and only a
/// [`SUPERVISED_DAEMON_BINARIES`] binary under `<root>/services/` counts.
///
/// The uninstall's stop step is the second caller (Plan 07, triage row 77) — through
/// [`orphan_processes`], with the supervisor's own pids as `known`, exactly like the doctor. It
/// runs **after** `stop_all`, so everything still standing is unadopted by definition; the pid
/// list is the second guard for one that is mid-stop (review C1), not an admission that there is
/// nothing to exclude.
pub(crate) fn sweep_orphans(paths: &Paths, runner: &dyn CommandRunner) -> Vec<OrphanProcess> {
    let services = real_path(&paths.services());
    let args = vec!["-fl".to_string(), format!("{}/", services.display())];
    let out = match runner.run(PGREP, &args, None, PGREP_TIMEOUT) {
        Ok(out) => out,
        Err(e) => {
            log::debug!("doctor: pgrep could not run: {e}");
            return Vec::new();
        }
    };
    parse_pgrep_pids(&out.stdout)
        .into_iter()
        .filter(|pid| *pid != std::process::id())
        .filter_map(|pid| {
            let exe = real_path(&exe_of(pid)?);
            let ours = exe.starts_with(&services) && is_supervised_daemon(&exe);
            ours.then(|| OrphanProcess {
                pid,
                exe: exe.display().to_string(),
            })
        })
        .collect()
}

/// The doctor's view of [`sweep_orphans`]: the daemons the supervisor is **not** already
/// managing. Anything with a pid the supervisor has on record is supervised, not lost.
pub(crate) fn orphan_processes(
    paths: &Paths,
    runner: &dyn CommandRunner,
    known: &[u32],
) -> Vec<OrphanProcess> {
    sweep_orphans(paths, runner)
        .into_iter()
        .filter(|orphan| !known.contains(&orphan.pid))
        .collect()
}

#[cfg(test)]
#[path = "processes_tests.rs"]
mod tests;

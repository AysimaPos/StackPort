use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::core::errors::{AppError, AppResult};
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::core::text::Text;
use crate::process::child::SpawnSpec;
use crate::process::health::HealthCheck;
use crate::process::signals::Signal;
use crate::services::nginx::{installed_nginx, NginxRuntime};
use crate::services::php::PhpPackage;
use crate::services::php_fpm::PhpFpmRuntime;
use crate::services::series_of;
use crate::services::traits::Package;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceState {
    Stopped,
    Starting,
    Running,
    Stopping,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceStatus {
    pub id: String,
    pub name: String,
    pub kind: String,
    /// The version of the process while there is one; what the next start would run otherwise.
    pub version: Option<String>,
    /// A version installed since this process started, which a restart would switch to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_version: Option<String>,
    pub state: ServiceState,
    pub pid: Option<u32>,
    pub started_at: Option<String>,
    pub message: Option<Text>,
    pub error: Option<AppError>,
    pub autostart: bool,
    pub endpoint: Option<String>,
    pub restarts: u32,
    /// Whether a reload is a thing this service can do at all ([`Runtime::reload_signal`]).
    /// mysqld and the in-process DNS server cannot, and the UI hides a button that could only
    /// ever fail.
    pub supports_reload: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct StopPolicy {
    pub graceful: Signal,
    pub graceful_timeout: Duration,
    pub term_timeout: Duration,
}

/// How long the supervisor waits for a process group to disappear after SIGKILL, the last step
/// of every stop.
pub const SIGKILL_WAIT: Duration = Duration::from_secs(2);

/// The longest a stop following `policy` can take: the graceful signal's wait, SIGTERM's wait
/// and [`SIGKILL_WAIT`], plus 1 s of margin for the polling in between. A stop given this much
/// time always gets to run its whole escalation; mysqld's policy comes to 73 s.
pub fn stop_budget(policy: &StopPolicy) -> Duration {
    policy.graceful_timeout + policy.term_timeout + SIGKILL_WAIT + Duration::from_secs(1)
}

/// A supervised daemon. Everything the supervisor needs to start, watch, reload and stop it.
pub trait Runtime: Send + Sync {
    fn id(&self) -> String;
    fn display_name(&self) -> String;
    fn kind(&self) -> &'static str;
    fn version(&self) -> Option<String>;
    fn endpoint(&self, ctx: &RuntimeCtx) -> Option<String>;
    fn dependencies(&self) -> Vec<String>;
    fn preflight(&self, ctx: &RuntimeCtx) -> AppResult<()>;
    fn spawn_spec(&self, ctx: &RuntimeCtx) -> AppResult<SpawnSpec>;
    /// The check the supervisor polls after spawning. `HealthCheck::PidAlive(0)` is a
    /// documented placeholder: the pid is not known until spawn time, so a `Runtime` that
    /// only cares "is my just-spawned process still alive" returns `PidAlive(0)` here and the
    /// supervisor substitutes the real pid before polling.
    fn health(&self, ctx: &RuntimeCtx) -> HealthCheck;
    fn health_timeout(&self) -> Duration {
        Duration::from_secs(20)
    }
    fn stop_policy(&self) -> StopPolicy {
        StopPolicy {
            graceful: Signal::SIGQUIT,
            graceful_timeout: Duration::from_secs(10),
            term_timeout: Duration::from_secs(5),
        }
    }
    fn reload_signal(&self) -> Option<Signal>;
    /// Has this version's own binary check its configuration, without touching the running
    /// process: before a reload, and before an update stops the old version for this one.
    fn pre_reload(&self, _ctx: &RuntimeCtx) -> AppResult<()> {
        Ok(())
    }
    fn config_files(&self, ctx: &RuntimeCtx) -> Vec<PathBuf>;
    fn log_files(&self, ctx: &RuntimeCtx) -> Vec<PathBuf>;
    /// A daemon that writes its own diagnostics to a file other than its redirected
    /// stdout/stderr (mysqld's `log-error`) names it here, so failure details tail the file
    /// that holds the reason. `None`: the reason lands in the spawn log.
    fn diagnostics_log(&self, _ctx: &RuntimeCtx) -> Option<PathBuf> {
        None
    }
}

/// Every daemon binary [`runtime_instances`] can spawn, by the file name its
/// [`Runtime::spawn_spec`] program ends in.
///
/// It lives here, next to the table that registers the runtimes, because the doctor's orphan
/// sweep kept a copy of its own: a daemon added later (Redis, Mailpit) would have run out of
/// `<root>/services/`, been found by `pgrep`, and then been thrown away again by a filter nobody
/// remembered to widen. `doctor::facts::processes` reads this one instead, and its test walks the
/// real table and fails the moment a registered runtime spawns something this list does not name.
pub const SUPERVISED_DAEMON_BINARIES: &[&str] = &["nginx", "php-fpm", "mysqld"];

/// One php-fpm per installed PHP series (newest version of the series), then nginx, then the
/// newest MySQL — see [`runtime_instances_for`] for which MySQL that is.
pub fn runtime_instances(paths: &Paths) -> Vec<Arc<dyn Runtime>> {
    runtime_instances_for(paths, None)
}

/// The same, with the MySQL series the user picked (`config.mysql.active_version`).
///
/// The supervisor passes its configuration through; callers that have none (a log-source scan)
/// pass `None` and get the newest installed series, exactly as before. Without this the
/// supervisor managed — and started — a different server from the one the shims, phpMyAdmin and
/// every site point at, because those all follow the setting.
pub fn runtime_instances_for(paths: &Paths, mysql_active: Option<&str>) -> Vec<Arc<dyn Runtime>> {
    let mut out: Vec<Arc<dyn Runtime>> = Vec::new();
    let mut series: Vec<String> = Vec::new();
    for v in PhpPackage.installed(paths) {
        let Some(s) = v.series.clone() else {
            continue;
        };
        if series.contains(&s) {
            continue;
        }
        series.push(s.clone());
        out.push(Arc::new(PhpFpmRuntime {
            series: s,
            version: v.version,
            path: v.path,
        }));
    }
    if let Some(n) = installed_nginx(paths) {
        out.push(Arc::new(NginxRuntime {
            version: n.version,
            path: n.path,
            php_series: series,
        }));
    }
    // An empty setting means "not chosen", the same as none at all.
    let wanted = mysql_active.filter(|s| !s.is_empty());
    if let Some(m) = crate::services::mysql::installed_mysql_for(paths, wanted) {
        let series = series_of(&m.version, m.series.as_deref());
        // The setting can name a series that is no longer installed (removed by hand, or an
        // uninstall that lost the race to the config write). Managing the newest installed one
        // instead keeps MySQL manageable at all; this line is what explains the surprise.
        if wanted.is_some_and(|s| s != series) {
            log::warn!(
                "mysql active_version {} is not installed; managing {series} instead",
                wanted.unwrap_or_default()
            );
        }
        out.push(Arc::new(crate::services::mysqld::MysqlRuntime {
            series,
            version: m.version,
            path: m.path,
        }));
    }
    out
}

/// The runtime instance a package version belongs to, if it has one.
pub fn running_runtime_for(
    pkg_id: &str,
    installed: &crate::services::traits::InstalledVersion,
) -> Option<String> {
    match pkg_id {
        "php" => installed.series.as_ref().map(|s| format!("php-{s}")),
        "nginx" => Some("nginx".to_string()),
        "mysql" => installed.series.as_ref().map(|s| format!("mysql-{s}")),
        _ => None,
    }
}

/// Stable topological order: an id appears after every dependency it names.
pub fn order_by_dependencies(ids: &[String], deps: impl Fn(&str) -> Vec<String>) -> Vec<String> {
    let mut ordered: Vec<String> = Vec::new();
    fn visit(
        id: &str,
        ids: &[String],
        deps: &dyn Fn(&str) -> Vec<String>,
        ordered: &mut Vec<String>,
        stack: &mut Vec<String>,
    ) {
        if ordered.iter().any(|o| o == id) || stack.iter().any(|s| s == id) {
            return;
        }
        stack.push(id.to_string());
        for d in deps(id) {
            if ids.contains(&d) {
                visit(&d, ids, deps, ordered, stack);
            }
        }
        stack.pop();
        ordered.push(id.to_string());
    }
    for id in ids {
        visit(id, ids, &deps, &mut ordered, &mut Vec::new());
    }
    ordered
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;

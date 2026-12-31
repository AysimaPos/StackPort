//! The supervised `mysqld` instance of the active MySQL series.
use std::path::PathBuf;
use std::time::Duration;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::fsx;
use crate::core::state::RuntimeCtx;
use crate::core::text::msg;
use crate::mysql::cnf::read_port_in;
use crate::mysql::validate::validate_config;
use crate::process::child::SpawnSpec;
use crate::process::cmd::{SystemRunner, SYSTEM_PATH};
use crate::process::health::HealthCheck;
use crate::process::pidfile::{self, real_path};
use crate::process::ports::ensure_port_free;
use crate::process::signals::Signal;
use crate::services::mysql::MYSQLD_BIN;
use crate::services::runtime::{Runtime, StopPolicy};

pub struct MysqlRuntime {
    pub series: String,
    pub version: String,
    pub path: PathBuf,
}

impl MysqlRuntime {
    /// The port mysqld actually binds (`[mysqld] port` in the live my.cnf), falling back to
    /// `ports.mysql` when the file is missing or unreadable — the two can drift apart after a
    /// raw edit or a save that has not been reloaded yet.
    fn port(&self, ctx: &RuntimeCtx) -> u16 {
        fsx::read_string(&ctx.paths.mysql_cnf(&self.series))
            .ok()
            .and_then(|text| read_port_in(&text, Some(&self.series)))
            .unwrap_or_else(|| ctx.config.get().ports.mysql)
    }

    /// `true` while the password reset's one-shot server is genuinely running.
    ///
    /// `mysql::reset` starts `mysqld --init-file --skip-networking` over **this** data directory
    /// and records its pid in `run/mysql-reset.pid`, removing the file when the reset ends. A
    /// supervised mysqld spawned on top of that dies on `Unable to lock ./ibdata1` — a `Failed`
    /// card nobody connects to the reset they started ten seconds ago.
    ///
    /// The executable is verified exactly as `Supervisor::adopt_orphans` verifies it, and for the
    /// same reason: a pid file that outlived a reboot names a number the kernel has since given
    /// to somebody else, and must never be able to block MySQL from starting again.
    /// `alive_pid_in` deletes a file whose pid is simply gone before it answers.
    fn reset_in_flight(&self, ctx: &RuntimeCtx) -> bool {
        let Some(pid) = pidfile::alive_pid_in(&crate::mysql::reset::reset_pid_file(&ctx.paths))
        else {
            return false;
        };
        let program = real_path(&self.path.join(MYSQLD_BIN));
        let exe = pidfile::exe_of(pid).map(|exe| real_path(&exe));
        if exe.as_deref() != Some(program.as_path()) {
            log::warn!(
                "mysql-{}: reset pid {pid} does not run {}; not treating it as a live reset",
                self.series,
                program.display()
            );
            return false;
        }
        true
    }
}

impl Runtime for MysqlRuntime {
    fn id(&self) -> String {
        format!("mysql-{}", self.series)
    }
    fn display_name(&self) -> String {
        format!("MySQL {}", self.version)
    }
    fn kind(&self) -> &'static str {
        "mysql"
    }
    fn version(&self) -> Option<String> {
        Some(self.version.clone())
    }
    fn endpoint(&self, ctx: &RuntimeCtx) -> Option<String> {
        Some(format!("127.0.0.1:{}", self.port(ctx)))
    }
    fn dependencies(&self) -> Vec<String> {
        Vec::new()
    }
    fn preflight(&self, ctx: &RuntimeCtx) -> AppResult<()> {
        // Before anything else: two mysqld processes over one data directory is the one failure
        // whose real cause is invisible in the log the user is shown (addendum A5).
        if self.reset_in_flight(ctx) {
            return Err(AppError::new(
                ErrorKind::Conflict,
                msg!(
                    "Şifre sıfırlama süreci hâlâ çalışıyor",
                    "The password reset process is still running"
                ),
            )
            .hint(msg!(
                "Sıfırlama bitene kadar bekle, sonra MySQL'i yeniden başlat",
                "Wait for the reset to finish, then restart MySQL"
            )));
        }
        self.pre_reload(ctx)?;
        // The port mysqld is actually about to bind (the live my.cnf's, same as `health`/
        // `endpoint`) — not `ports.mysql`, which can have drifted from it (a raw edit, or a
        // save that has not been reloaded yet). Checking the configured default here would let
        // a start through while the port mysqld really binds is busy, or block one needlessly
        // while the configured default is busy but the actual port is free.
        ensure_port_free(self.port(ctx), "MySQL")
    }
    fn spawn_spec(&self, ctx: &RuntimeCtx) -> AppResult<SpawnSpec> {
        Ok(SpawnSpec {
            program: self.path.join(MYSQLD_BIN),
            args: vec![format!(
                "--defaults-file={}",
                ctx.paths.mysql_cnf(&self.series).display()
            )],
            env: vec![("PATH".into(), SYSTEM_PATH.into())],
            cwd: ctx.paths.root().to_path_buf(),
            log_path: ctx.paths.service_out_log(&self.id()),
        })
    }
    fn health(&self, ctx: &RuntimeCtx) -> HealthCheck {
        HealthCheck::TcpConnect(std::net::SocketAddr::from(([127, 0, 0, 1], self.port(ctx))))
    }
    /// InnoDB crash recovery after an unclean shutdown can take a while on a big data dir.
    fn health_timeout(&self) -> Duration {
        Duration::from_secs(90)
    }
    fn stop_policy(&self) -> StopPolicy {
        StopPolicy {
            graceful: Signal::SIGTERM,
            graceful_timeout: Duration::from_secs(60),
            term_timeout: Duration::from_secs(10),
        }
    }
    fn reload_signal(&self) -> Option<Signal> {
        None
    }
    /// mysqld cannot reload, but an update still asks before it stops the old version.
    fn pre_reload(&self, ctx: &RuntimeCtx) -> AppResult<()> {
        validate_config(
            &SystemRunner,
            &self.path.join(MYSQLD_BIN),
            &ctx.paths.mysql_cnf(&self.series),
        )
        .map(|_| ())
    }
    fn config_files(&self, ctx: &RuntimeCtx) -> Vec<PathBuf> {
        vec![ctx.paths.mysql_cnf(&self.series)]
    }
    fn log_files(&self, ctx: &RuntimeCtx) -> Vec<PathBuf> {
        vec![
            ctx.paths.mysql_error_log(),
            ctx.paths.service_out_log(&self.id()),
        ]
    }
    /// my.cnf's `log-error` (a managed path key): mysqld writes every diagnostic there and
    /// nothing to its redirected stdout/stderr.
    fn diagnostics_log(&self, ctx: &RuntimeCtx) -> Option<PathBuf> {
        Some(ctx.paths.mysql_error_log())
    }
}

#[cfg(test)]
#[path = "mysqld_tests.rs"]
mod tests;

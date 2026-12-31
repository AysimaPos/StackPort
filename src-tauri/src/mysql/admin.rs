//! Admin client for the active MySQL series: database listing/create/drop, root password
//! changes, datadir size and the Laravel `.env` snippet.
//!
//! Every `mysql`/`mysqladmin` invocation goes through a private, `0600` `[client]` defaults
//! file under `tmp/mysql/`, and SQL travels on stdin — passwords and statements never sit on a
//! command line (`ps` would otherwise leak them to any local user).
//!
//! The one-shot `--init-file` password reset (for when the current password is unknown) lives
//! in `mysql::reset`, which reuses `ClientDefaults`/`run_sql`/`socket_and_port`/
//! `change_password_sql` from here; `reset_root_password` is re-exported below so callers can
//! keep using `mysql::admin::reset_root_password`.
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::core::text::msg;
use crate::mysql::cnf::server_option;
use crate::mysql::validate::validate_series;
use crate::process::cmd::{CommandRunner, SystemRunner};

pub use crate::mysql::reset::reset_root_password;
// The SQL half of this module lives next door (`mysql::admin_sql`); it is re-exported here so
// `mysql::admin::escape_sql_literal` and friends keep resolving for every existing caller.
pub(super) use crate::mysql::admin_sql::change_password_sql;
pub use crate::mysql::admin_sql::{
    escape_sql_literal, is_system_db, valid_db_name, DatabaseInfo, SQL_MODE_PREFIX,
};

/// Wall-clock ceiling for every `mysql`/`mysqladmin` client call this module makes.
///
/// A server stuck in InnoDB recovery, or one whose socket is held by a process that never
/// answers, would otherwise keep a `spawn_blocking` worker (and the page that is waiting on it)
/// forever. 20 s is far past a healthy local answer and far short of a user's patience.
pub const CLIENT_TIMEOUT: Duration = Duration::from_secs(20);

/// Refuses `~/.mylogin.cnf`. `--defaults-file` replaces the *option* files but not the login
/// path file, which `mysql`/`mysqladmin` read on top of it; a `[client]` login path on this
/// machine would otherwise silently override the user, password or socket StackPort just wrote.
pub(super) const NO_LOGIN_PATHS: &str = "--no-login-paths";

/// Turns the runner's own timeout into the one message every client call shares. Anything else
/// (the binary is missing, the fork failed) keeps the runner's reason.
pub(super) fn client_error(err: AppError) -> AppError {
    if err.kind != ErrorKind::Timeout {
        return err;
    }
    AppError::new(
        ErrorKind::Timeout,
        msg!("MySQL yanıt vermedi (20 sn)", "MySQL did not answer (20 s)"),
    )
    .hint(msg!(
        "MySQL çalışıyor mu? Loglar ekranındaki MySQL hata logunu kontrol et.",
        "Is MySQL running? Check the MySQL error log on the Logs page."
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MysqlBins {
    pub mysql: PathBuf,
    pub mysqladmin: PathBuf,
    pub mysqld: PathBuf,
}

/// The client/server binaries of an installed MySQL tree (`services/mysql/<version>/`).
pub fn bins_for(installed_path: &Path) -> MysqlBins {
    MysqlBins {
        mysql: installed_path.join("bin/mysql"),
        mysqladmin: installed_path.join("bin/mysqladmin"),
        mysqld: installed_path.join("bin/mysqld"),
    }
}

/// A private (`0600`) `[client]` defaults file under `tmp/mysql/<uuid>/`, removed when dropped.
/// This is how the socket, port and password reach `mysql`/`mysqladmin` without ever appearing
/// on a command line. `pub(super)` — `mysql::reset` builds one too, for its own shutdown call.
pub(super) struct ClientDefaults {
    dir: PathBuf,
    pub(super) file: PathBuf,
}

impl ClientDefaults {
    pub(super) fn new(paths: &Paths, socket: &Path, port: u16, password: &str) -> AppResult<Self> {
        let dir = paths.mysql_tmp_dir().join(uuid::Uuid::new_v4().to_string());
        let file = dir.join("client.cnf");
        // my.cnf string values: double-quoted, with backslash escapes for `\` and `"`.
        let pw = password.replace('\\', "\\\\").replace('"', "\\\"");
        let body = format!(
            "[client]\nsocket = {}\nport = {port}\nuser = root\npassword = \"{pw}\"\nprotocol = SOCKET\n",
            socket.display()
        );
        fsx::write_atomic_with_mode(&file, body.as_bytes(), 0o600)?;
        Ok(Self { dir, file })
    }
}

impl Drop for ClientDefaults {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The socket/port the active `my.cnf` for `series` actually declares, falling back to the
/// layout default (`paths.mysql_sock()` / 3306) when the file or the keys are missing.
///
/// Reads through `cnf::server_option`, which covers what a my.cnf StackPort accepts can hold: a
/// quoted value, a trailing `#` comment, a dashed or `loose-` key spelling, and the
/// `[mysqld]` / `[server]` / `[mysqld-<series>]` groups, repeated or not, last assignment
/// winning. It deliberately does **not** follow `!include`/`!includedir` — `editing::save_cnf`
/// refuses a file carrying one, so a socket set through an included file cannot reach here. An
/// invalid `series` never reaches a path: the layout default stands in, and the call that
/// carries it is refused a moment later anyway.
pub(super) fn socket_and_port(paths: &Paths, series: &str) -> (PathBuf, u16) {
    let cnf = validate_series(series)
        .ok()
        .and_then(|()| fsx::read_string(&paths.mysql_cnf(series)).ok())
        .unwrap_or_default();
    let socket = server_option(&cnf, Some(series), "socket")
        .map(PathBuf::from)
        .unwrap_or_else(|| paths.mysql_sock());
    let port = server_option(&cnf, Some(series), "port")
        .and_then(|v| v.parse().ok())
        .unwrap_or(3306);
    (socket, port)
}

/// Runs `mysql --batch --skip-column-names` against `series`'s socket, feeding `sql` on stdin
/// and returning stdout. The temporary client defaults file is always removed, even on error.
pub(super) fn run_sql(
    bins: &MysqlBins,
    paths: &Paths,
    series: &str,
    password: &str,
    sql: &str,
) -> AppResult<String> {
    run_sql_with(&SystemRunner, bins, paths, series, password, sql)
}

/// The testable body of [`run_sql`]: `runner` is the only thing the unit tests replace.
///
/// `sql` is sent prefixed with [`SQL_MODE_PREFIX`], so the batch is read under a `sql_mode`
/// this code chose rather than whatever `my.cnf` happens to set.
pub(super) fn run_sql_with(
    runner: &dyn CommandRunner,
    bins: &MysqlBins,
    paths: &Paths,
    series: &str,
    password: &str,
    sql: &str,
) -> AppResult<String> {
    validate_series(series)?;
    let (socket, port) = socket_and_port(paths, series);
    let defaults = ClientDefaults::new(paths, &socket, port, password)?;
    // No `-p`, ever: the password travels in the `0600` defaults file. `-p` with an empty value
    // makes the client prompt on a terminal it does not have and hang until the timeout.
    let out = runner
        .run(
            &bins.mysql.display().to_string(),
            &[
                format!("--defaults-file={}", defaults.file.display()),
                // `--defaults-file` replaces the option files, but NOT `~/.mylogin.cnf`: a
                // login path set once with `mysql_config_editor` would inject a
                // user/password/socket into StackPort's own calls, and `SystemRunner` passes
                // `HOME` through. This is the only switch that refuses it.
                NO_LOGIN_PATHS.to_string(),
                "--batch".to_string(),
                "--skip-column-names".to_string(),
            ],
            Some(format!("{SQL_MODE_PREFIX}{sql}").as_bytes()),
            CLIENT_TIMEOUT,
        )
        .map_err(client_error)?;
    if out.success() {
        Ok(out.stdout)
    } else {
        Err(AppError::new(
            ErrorKind::ProcessFailed,
            msg!("MySQL komutu başarısız oldu", "The MySQL command failed"),
        )
        .details(format!("{}{}", out.stdout, out.stderr).trim().to_string())
        .hint(msg!(
            "Root şifresi doğru mu ve servis çalışıyor mu?",
            "Is the root password right and the service running?"
        )))
    }
}

/// `true` when `mysqladmin ping` gets a response from `series`'s socket. This only proves the
/// server is reachable and accepting connections — it does **not** prove `password` is correct:
/// `mysqladmin ping` can exit success even when a real login with that password would fail.
/// Callers that need the password itself verified (the reset flow, `mysql::reset`) run an
/// authenticated query instead. Never panics: a client that cannot even be spawned just means
/// "not reachable".
///
/// No caller inside `src/` — the one caller is `tests/mysql_it.rs`, which asserts a freshly
/// started mysqld answers before it runs anything authenticated against it. Plan 07 Task 11
/// item 8 planned to delete this as dead code on the premise that only its own unit test used
/// it; that premise is false, so it stays.
pub fn ping(bins: &MysqlBins, paths: &Paths, series: &str, password: &str) -> bool {
    ping_with(&SystemRunner, bins, paths, series, password)
}

pub(super) fn ping_with(
    runner: &dyn CommandRunner,
    bins: &MysqlBins,
    paths: &Paths,
    series: &str,
    password: &str,
) -> bool {
    if validate_series(series).is_err() {
        return false;
    }
    let (socket, port) = socket_and_port(paths, series);
    let Ok(defaults) = ClientDefaults::new(paths, &socket, port, password) else {
        return false;
    };
    runner
        .run(
            &bins.mysqladmin.display().to_string(),
            &[
                format!("--defaults-file={}", defaults.file.display()),
                NO_LOGIN_PATHS.to_string(),
                "ping".to_string(),
            ],
            None,
            CLIENT_TIMEOUT,
        )
        .map(|o| o.success())
        .unwrap_or(false)
}

/// The operations themselves, next door (addendum A7).
#[path = "admin_ops.rs"]
mod ops;
pub use ops::*;

#[cfg(test)]
#[path = "admin_password_tests.rs"]
mod password_tests;
#[cfg(test)]
#[path = "admin_sql_tests.rs"]
mod sql_tests;
#[cfg(test)]
#[path = "admin_tests.rs"]
mod tests;

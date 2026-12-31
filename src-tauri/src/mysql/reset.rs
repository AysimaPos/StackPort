//! One-shot `mysqld --init-file --skip-networking` root-password reset, for when the current
//! password is unknown and the normal authenticated `mysql::admin::change_root_password` path
//! cannot be used. Split out of `mysql::admin`, which still owns the client plumbing
//! (`ClientDefaults`, `run_sql`, `socket_and_port`, `change_password_sql`) this module reuses;
//! `reset_root_password` is re-exported from `mysql::admin` so existing callers are unaffected.
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::fsx;
use crate::core::logtail::read_tail;
use crate::core::paths::Paths;
use crate::core::text::{msg, Text};
use crate::mysql::admin::{
    change_password_sql, run_sql, socket_and_port, ClientDefaults, MysqlBins, SQL_MODE_PREFIX,
};
use crate::mysql::redact::{redact_password, redact_text};
use crate::mysql::validate::validate_series;
use crate::process::cmd::{SystemRunner, SYSTEM_PATH};
use crate::process::pidfile;

#[path = "reset_oneshot.rs"]
mod oneshot;
use oneshot::{
    force_stop, shutdown_one_shot, wait_for_exit, wait_ready, ReadyOutcome, RESET_EXIT_TIMEOUT,
};

/// How long a one-shot reset server gets to open its socket and answer an authenticated query.
const RESET_READY_TIMEOUT: Duration = Duration::from_secs(60);
const RESET_POLL_INTERVAL: Duration = Duration::from_millis(200);
const LOG_TAIL_BYTES: u64 = 8192;

/// Scrubs `password` out of `logs/mysql/reset.log`.
///
/// A failing `--init-file` makes mysqld echo the offending statement — `ALTER USER … IDENTIFIED
/// BY '<password>'` — into that file, and the error this run is about to return points the user
/// straight at it (`reset_failed`'s hint). Redacting only the `AppError` copy would leave the
/// password sitting in a file we own and told them to open. Rewritten `0600`, in place, whole:
/// the file is append-only across runs, so a previous run's leak goes with it.
///
/// Best-effort: a log that cannot be rewritten is worth a warning, not a failed reset.
fn redact_reset_log(paths: &Paths, password: &str) {
    let log_path = paths.mysql_log_dir().join("reset.log");
    let Ok(text) = fsx::read_string(&log_path) else {
        return;
    };
    let scrubbed = redact_text(text.clone(), password);
    if scrubbed == text {
        return;
    }
    if let Err(e) = fsx::write_atomic_with_mode(&log_path, scrubbed.as_bytes(), 0o600) {
        log::warn!("mysql::reset: reset.log could not be redacted: {e}");
    }
}

/// `offset` is the reset.log length right after this run's marker was written, so a previous
/// run's output already in the file (Task 5 parked item 3) is never shown as this run's reason.
/// `kind` distinguishes an early exit (`ProcessFailed`) from a readiness timeout (`Timeout`) —
/// Task 5 parked item 2.
///
/// When this run itself wrote more than `LOG_TAIL_BYTES` since the marker, reading from `offset`
/// would return the *start* of the run instead of its end — losing the reason and the shutdown
/// lines `force_stop` writes after a readiness timeout. Same rule as
/// `process::supervisor::failure_logs::LogMark::text_since`: only read from the marker when that
/// stays within the cap, otherwise fall back to the file's last `LOG_TAIL_BYTES` from a line
/// boundary, which — because more than `LOG_TAIL_BYTES` was written after `offset` — always lies
/// after the marker too.
fn reset_failed(log_path: &Path, offset: u64, kind: ErrorKind, message: Text) -> AppError {
    let size = std::fs::metadata(log_path).map(|m| m.len()).unwrap_or(0);
    let read_offset = (size.saturating_sub(offset) <= LOG_TAIL_BYTES).then_some(offset);
    let tail = read_tail(log_path, read_offset, LOG_TAIL_BYTES)
        .map(|c| c.text)
        .unwrap_or_default();
    AppError::new(kind, message).details(tail).hint(msg!(
        "logs/mysql/reset.log dosyasına bakın",
        "See logs/mysql/reset.log"
    ))
}

/// A one-shot `mysqld --init-file=…` that changes the root password without knowing the old
/// one. The caller is responsible for making sure the supervised instance for `series` is
/// stopped first (this reuses the same socket) — Task 6 checks that against the supervisor.
///
/// The temporary server never opens a TCP port (`--skip-networking`); once an *authenticated*
/// `SELECT 1` with the new password succeeds — proving the init file actually ran, not just that
/// something answered — it is asked to shut down and we wait for it to actually exit before
/// returning, so the socket is free for the supervisor's next start.
pub fn reset_root_password(
    bins: &MysqlBins,
    paths: &Paths,
    series: &str,
    new: &str,
) -> AppResult<()> {
    validate_series(series)?;
    // The datadir's own guard. `commands::mysql` asks the supervisor first, but a server can be
    // holding this datadir without a supervisor slot at all (an adopted orphan the app never
    // registered, or a `bin/mysqld` started by hand), and a second `mysqld` on the same datadir
    // is exactly the shape of a corruption report nobody can explain afterwards. `my.cnf`'s
    // `pid-file` is what mysqld itself writes, so this answers from the server, not from our
    // bookkeeping; a stale file (the pid is gone) is removed by `alive_pid_in` and is not a
    // reason to refuse.
    if let Some(pid) = pidfile::alive_pid_in(&paths.mysql_pid()) {
        log::warn!("mysql::reset: refused, a mysqld (pid {pid}) still holds the datadir");
        return Err(AppError::new(
            ErrorKind::Conflict,
            msg!(
                "Önce MySQL servisini durdur",
                "Stop the MySQL service first"
            ),
        )
        .hint(msg!(
            "Servisler sayfasından MySQL'i durdurup şifre sıfırlamayı tekrar dene",
            "Stop MySQL on the Services page and try the password reset again"
        )));
    }
    // A second one-shot would be just as bad as a second server.
    let reset_pid_file = reset_pid_file(paths);
    if let Some(pid) = pidfile::alive_pid_in(&reset_pid_file) {
        log::warn!("mysql::reset: refused, another reset (pid {pid}) is still running");
        return Err(AppError::new(
            ErrorKind::Conflict,
            msg!(
                "Şifre sıfırlama zaten sürüyor",
                "A password reset is already running"
            ),
        ));
    }
    let scratch = paths.mysql_tmp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&scratch).map_err(|e| {
        AppError::io(
            msg!(
                "MySQL geçici klasörü oluşturulamadı",
                "The temporary MySQL folder could not be created"
            ),
            e,
        )
    })?;
    // The reset.log tail an error carries can include the init-file text (Task 5 parked item
    // 1), which carries `new` — redact every error this call returns, not just the SQL-error
    // path.
    let outcome = run_reset(bins, paths, series, new, &scratch);
    if outcome.is_err() {
        // Before the error (whose hint names reset.log) can reach the user.
        redact_reset_log(paths, new);
    }
    let outcome = outcome.map_err(|e| redact_password(e, new));
    let _ = std::fs::remove_dir_all(&scratch);
    // Unconditional: the pid file must not outlive the one-shot on any path out of `run_reset`,
    // or the next reset would refuse against a server that is long gone.
    let _ = pidfile::remove(&reset_pid_file);
    outcome
}

/// The one-shot's own pid file, next to the supervised server's.
///
/// It exists so a crash between the spawn and the shutdown is visible: the boot sequence's
/// orphan sweep reads `run/*.pid`, finds a live `mysqld` whose executable lives under
/// `services/`, and cleans it up on the next start instead of leaving an invisible server
/// sitting on the datadir with no UI anywhere that mentions it.
pub fn reset_pid_file(paths: &Paths) -> std::path::PathBuf {
    paths.run().join("mysql-reset.pid")
}

fn run_reset(
    bins: &MysqlBins,
    paths: &Paths,
    series: &str,
    new: &str,
    scratch: &Path,
) -> AppResult<()> {
    let init_file = scratch.join("reset.sql");
    // The init file runs as one session on the one-shot server, and that server reads the same
    // `my.cnf` a `sql-mode = NO_BACKSLASH_ESCAPES` line could be hiding in — so it is pinned
    // here exactly as `run_sql_with` pins every batch it sends (`admin::SQL_MODE_PREFIX`).
    fsx::write_atomic_with_mode(
        &init_file,
        format!("{SQL_MODE_PREFIX}{}", change_password_sql(new)).as_bytes(),
        0o600,
    )?;

    // `my.cnf` already sets `log-error`, so without an explicit override here mysqld's own
    // startup errors would go to the *live* error log, not this one-shot's `reset.log` —
    // leaving `reset_failed`'s tail empty exactly when it matters most. A command-line
    // `--log-error` always wins over the one in the defaults file.
    let log_path = paths.mysql_log_dir().join("reset.log");
    if let Some(parent) = log_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            AppError::io(
                msg!(
                    "Log klasörü oluşturulamadı",
                    "The log folder could not be created"
                ),
                e,
            )
        })?;
    }
    let mut log_out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|e| AppError::io(msg!("Log açılamadı", "The log could not be opened"), e))?;
    // A per-run marker, so a failure only ever tails this run's own output — never a previous
    // run's, which could still be sitting in the file (Task 5 parked item 3).
    let marker = format!(
        "=== StackPort root password reset {} ===\n",
        chrono::Local::now().to_rfc3339()
    );
    log_out
        .write_all(marker.as_bytes())
        .map_err(|e| AppError::io(msg!("Log açılamadı", "The log could not be opened"), e))?;
    log_out
        .flush()
        .map_err(|e| AppError::io(msg!("Log açılamadı", "The log could not be opened"), e))?;
    let offset = std::fs::metadata(&log_path).map(|m| m.len()).map_err(|e| {
        AppError::io(
            msg!(
                "Log boyutu okunamadı",
                "The size of the log could not be read"
            ),
            e,
        )
    })?;
    let log_err = log_out
        .try_clone()
        .map_err(|e| AppError::io(msg!("Log açılamadı", "The log could not be opened"), e))?;

    let (socket, port) = socket_and_port(paths, series);
    let mut child = Command::new(&bins.mysqld)
        .arg(format!(
            "--defaults-file={}",
            paths.mysql_cnf(series).display()
        ))
        .arg(format!("--log-error={}", log_path.display()))
        .arg(format!("--init-file={}", init_file.display()))
        .arg("--skip-networking")
        .current_dir(paths.root())
        .env_clear()
        .env("PATH", SYSTEM_PATH)
        .stdin(Stdio::null())
        .stdout(log_out)
        .stderr(log_err)
        .process_group(0)
        .spawn()
        .map_err(|e| AppError::io(msg!("mysqld başlatılamadı", "mysqld could not start"), e))?;
    // Written the moment the child exists and removed by `reset_root_password` on every path
    // out of here. A pid file that cannot be written is not worth failing a reset over — it
    // only costs the next boot its orphan sweep — so it is logged, not propagated.
    if let Err(e) = pidfile::write_pid(&reset_pid_file(paths), child.id()) {
        log::warn!("mysql::reset: could not write the one-shot's pid file: {e}");
    }

    let outcome = wait_ready(&mut child, RESET_READY_TIMEOUT, RESET_POLL_INTERVAL, || {
        socket.exists() && run_sql(bins, paths, series, new, "SELECT 1;").is_ok()
    });
    match outcome {
        ReadyOutcome::Ready => {}
        ReadyOutcome::ChildExited => {
            return Err(reset_failed(
                &log_path,
                offset,
                ErrorKind::ProcessFailed,
                msg!(
                    "MySQL kök şifresi sıfırlanamadı: sunucu beklenmedik şekilde kapandı",
                    "The MySQL root password could not be reset: the server closed unexpectedly"
                ),
            ));
        }
        ReadyOutcome::TimedOut => {
            force_stop(&mut child);
            return Err(reset_failed(
                &log_path,
                offset,
                ErrorKind::Timeout,
                msg!(
                    "MySQL kök şifresi sıfırlanamadı: sunucu zamanında yanıt vermedi",
                    "The MySQL root password could not be reset: the server did not answer in time"
                ),
            ));
        }
    }

    match ClientDefaults::new(paths, &socket, port, new) {
        Ok(defaults) => shutdown_one_shot(
            &SystemRunner,
            &bins.mysqladmin,
            &defaults.file,
            RESET_EXIT_TIMEOUT,
        ),
        Err(e) => log::warn!("mysql::reset: could not write a client defaults file to shut down the one-shot server: {e}"),
    }

    if !wait_for_exit(&mut child, RESET_EXIT_TIMEOUT) {
        force_stop(&mut child);
    }
    Ok(())
}

#[cfg(test)]
#[path = "reset_log_tests.rs"]
mod log_tests;
#[cfg(test)]
#[path = "reset_tests.rs"]
mod tests;

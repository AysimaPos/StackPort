//! First-time data directory creation (an install phase) and its bootstrap SQL.
use std::path::{Path, PathBuf};

use crate::core::errors::{AppError, AppResult};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::core::text::{msg, Pair};
use crate::installer::steps::CommandPhase;
use crate::process::cmd::SYSTEM_PATH;
use crate::templates;

pub const INIT_LABEL: Pair = Pair(
    "MySQL veri dizini hazırlanıyor",
    "Preparing the MySQL data directory",
);

/// The last file 8.4.0+'s `--initialize-insecure` writes. Its absence next to `mysql.ibd` can
/// mean the previous attempt was interrupted (Jobs cancel, disk full, crash) — `mysql.ibd` alone
/// is written early and is not proof of a working data directory. But a data directory copied in
/// from a real MySQL 8.0 install also lacks this file (the history table is 8.4.0+ only) while
/// still being complete, so `datadir_state` accepts a `sys` schema directory as an alternate
/// signal (review ruling P7, round 2).
const COMPLETION_SENTINEL: &str = "mysql_upgrade_history";

pub fn write_bootstrap_sql(paths: &Paths, series: &str) -> AppResult<PathBuf> {
    let dir = paths.mysql_config_dir(series);
    std::fs::create_dir_all(&dir).map_err(|e| {
        AppError::io(
            msg!(
                "MySQL ayar klasörü oluşturulamadı",
                "The MySQL config folder could not be created"
            ),
            e,
        )
    })?;
    let path = paths.mysql_bootstrap_sql(series);
    fsx::write_atomic_str(
        &path,
        &templates::render("mysql-bootstrap", minijinja::context! {})?,
    )?;
    Ok(path)
}

/// Where a MySQL data directory stands relative to `--initialize-insecure`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatadirState {
    /// Missing or empty: initializing directly is safe.
    Empty,
    /// Has files but never finished initializing (cancelled, crashed, disk full) — there is no
    /// user data worth keeping, so it must be wiped before retrying.
    Partial,
    /// `mysql.ibd` is present, plus either `mysql_upgrade_history` (written by 8.4.0+'s
    /// initialization) or a `sys` schema directory (present on any working install, including
    /// one copied in from MySQL 8.0, which never writes the history table): a completed
    /// initialization either way.
    Complete,
}

pub fn datadir_state(datadir: &Path) -> DatadirState {
    let complete = datadir.join("mysql.ibd").is_file()
        && (datadir.join(COMPLETION_SENTINEL).is_file() || datadir.join("sys").is_dir());
    if complete {
        return DatadirState::Complete;
    }
    let has_entries = std::fs::read_dir(datadir)
        .map(|mut entries| entries.next().is_some())
        .unwrap_or(false);
    if has_entries {
        DatadirState::Partial
    } else {
        DatadirState::Empty
    }
}

/// `--log-error` is deliberately omitted: mysqld then logs to stderr, which `run_streaming`
/// captures into the job log and the error's `details` tail (review ruling P7) — a file under
/// `--log-error` was silently unreachable from a failed job.
pub fn initialize_phase(basedir: &Path, datadir: &Path, bootstrap_sql: &Path) -> CommandPhase {
    CommandPhase {
        label: INIT_LABEL.into(),
        program: basedir.join("bin/mysqld"),
        args: vec![
            "--no-defaults".into(),
            "--initialize-insecure".into(),
            format!("--basedir={}", basedir.display()),
            format!("--datadir={}", datadir.display()),
            format!("--init-file={}", bootstrap_sql.display()),
        ],
        cwd: basedir.to_path_buf(),
        env: vec![("PATH".into(), SYSTEM_PATH.into())],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::paths::Paths;

    #[test]
    fn bootstrap_sql_creates_the_tcp_root_account() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path());
        paths.ensure_layout().unwrap();
        let sql = write_bootstrap_sql(&paths, "8.4").unwrap();
        let text = std::fs::read_to_string(&sql).unwrap();
        assert!(text.contains("CREATE USER IF NOT EXISTS 'root'@'127.0.0.1' IDENTIFIED BY '';"));
        assert!(
            text.contains("GRANT ALL PRIVILEGES ON *.* TO 'root'@'127.0.0.1' WITH GRANT OPTION;")
        );
        assert_eq!(sql, paths.mysql_bootstrap_sql("8.4"));
    }

    #[test]
    fn datadir_state_distinguishes_empty_partial_and_complete() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(
            datadir_state(&tmp.path().join("missing")),
            DatadirState::Empty
        );
        std::fs::create_dir_all(tmp.path().join("empty")).unwrap();
        assert_eq!(
            datadir_state(&tmp.path().join("empty")),
            DatadirState::Empty
        );

        // mysql.ibd alone: initialize-insecure was interrupted before it finished
        std::fs::create_dir_all(tmp.path().join("partial")).unwrap();
        std::fs::write(tmp.path().join("partial/mysql.ibd"), b"x").unwrap();
        assert_eq!(
            datadir_state(&tmp.path().join("partial")),
            DatadirState::Partial
        );

        // files present but not even mysql.ibd written yet: still an interrupted attempt
        std::fs::create_dir_all(tmp.path().join("partial-no-ibd")).unwrap();
        std::fs::write(tmp.path().join("partial-no-ibd/ib_logfile0"), b"x").unwrap();
        assert_eq!(
            datadir_state(&tmp.path().join("partial-no-ibd")),
            DatadirState::Partial
        );

        std::fs::create_dir_all(tmp.path().join("complete")).unwrap();
        std::fs::write(tmp.path().join("complete/mysql.ibd"), b"x").unwrap();
        std::fs::write(tmp.path().join("complete/mysql_upgrade_history"), b"x").unwrap();
        assert_eq!(
            datadir_state(&tmp.path().join("complete")),
            DatadirState::Complete
        );

        // a data directory copied in from a real MySQL 8.0 install: mysql.ibd + sys/, no
        // history file (that table is 8.4.0+ only) — still a working, complete data directory.
        std::fs::create_dir_all(tmp.path().join("copied-8-0/sys")).unwrap();
        std::fs::write(tmp.path().join("copied-8-0/mysql.ibd"), b"x").unwrap();
        assert_eq!(
            datadir_state(&tmp.path().join("copied-8-0")),
            DatadirState::Complete
        );
    }

    #[test]
    fn initialize_phase_uses_the_exact_argv_without_log_error_and_a_clean_env() {
        let phase = initialize_phase(
            Path::new("/b"),
            Path::new("/d"),
            Path::new("/c/bootstrap.sql"),
        );
        assert_eq!(phase.program, PathBuf::from("/b/bin/mysqld"));
        assert_eq!(
            phase.args,
            vec![
                "--no-defaults",
                "--initialize-insecure",
                "--basedir=/b",
                "--datadir=/d",
                "--init-file=/c/bootstrap.sql"
            ]
        );
        assert_eq!(
            phase.env,
            vec![(
                "PATH".to_string(),
                "/usr/bin:/bin:/usr/sbin:/sbin".to_string()
            )]
        );
        assert_eq!(phase.cwd, PathBuf::from("/b"));
        assert_eq!(phase.label, "MySQL veri dizini hazırlanıyor");
    }
}

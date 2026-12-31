//! The SQL side of the admin client: what a statement looks like, how a value is escaped, and
//! how a result is read back. Nothing here runs a process or touches the filesystem — the
//! client plumbing (`ClientDefaults`, `run_sql`, the runner seam) stays in `mysql::admin`,
//! which re-exports the public names below so every existing `mysql::admin::…` path keeps
//! working.
use serde::Serialize;

use crate::core::errors::{AppError, AppResult};
use crate::core::text::{msg, Text};

const SYSTEM_DBS: [&str; 4] = ["mysql", "information_schema", "performance_schema", "sys"];

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseInfo {
    pub name: String,
    pub size_mb: f64,
    pub system: bool,
}

/// MySQL identifiers: letters, digits and underscore, 1-64 bytes — deliberately stricter than
/// what the server itself allows, so a name is always safe to interpolate inside backticks.
pub fn valid_db_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub fn is_system_db(name: &str) -> bool {
    SYSTEM_DBS.contains(&name)
}

/// Every batch this module sends is prefixed so a server-side `NO_BACKSLASH_ESCAPES` cannot
/// change how [`escape_sql_literal`] is read back.
///
/// `sql_mode` is a *server* setting: a `sql-mode = NO_BACKSLASH_ESCAPES` line in `my.cnf` (the
/// user's file — StackPort never writes that key, but it cannot stop one being added) turns
/// `\'` from "an escaped quote" into "a backslash followed by the end of the literal". The
/// password batch would then either fail with a syntax error that echoes the password back, or
/// — worse — set a *different* password than the one the user typed. Pinning the session's
/// `sql_mode` as the first statement of every batch makes the escaping mean what it says
/// whatever the file holds.
pub const SQL_MODE_PREFIX: &str = "SET SESSION sql_mode = 'STRICT_ALL_TABLES';\n";

/// Escapes a value for a single-quoted SQL literal. Order matters: backslashes are doubled
/// first, so the backslash introduced to escape a quote is never itself re-escaped. Only sound
/// while the session's `sql_mode` excludes `NO_BACKSLASH_ESCAPES`, which is what
/// [`SQL_MODE_PREFIX`] guarantees.
pub fn escape_sql_literal(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "\\'")
}

pub(super) fn guard_db_name(name: &str, system_db_message: Text) -> AppResult<()> {
    if !valid_db_name(name) {
        return Err(AppError::invalid(msg!(
            "Veritabanı adı geçersiz",
            "The database name is not valid"
        ))
        .hint(msg!(
            "Sadece harf, rakam ve alt çizgi; 1-64 karakter",
            "Only letters, digits and underscores; 1-64 characters"
        )));
    }
    if is_system_db(name) {
        return Err(AppError::invalid(system_db_message));
    }
    Ok(())
}

/// `information_schema_stats_expiry` (86400s by default in MySQL 8.x) can leave `tables.data_length`
/// / `index_length` up to a day stale after an import; forcing it to 0 for this session makes the
/// SELECT below read fresh numbers. Both statements travel in the same stdin batch — `SET`
/// prints nothing under `--batch`, so it does not disturb the tab-parsed output.
pub(super) const DATABASES_SQL: &str = "SET SESSION information_schema_stats_expiry = 0; SELECT s.schema_name, COALESCE(ROUND(SUM(t.data_length + t.index_length) / 1048576, 1), 0) FROM information_schema.schemata s LEFT JOIN information_schema.tables t ON t.table_schema = s.schema_name GROUP BY s.schema_name ORDER BY s.schema_name;";

/// Every schema with its on-disk size, tab-parsed from a `--batch --skip-column-names` result.
/// A line that is not two tab-separated fields is dropped rather than guessed at.
pub(super) fn parse_databases(out: &str) -> Vec<DatabaseInfo> {
    out.lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| {
            let (name, size) = line.split_once('\t')?;
            let name = name.to_string();
            let size_mb = size.trim().parse().unwrap_or(0.0);
            Some(DatabaseInfo {
                system: is_system_db(&name),
                name,
                size_mb,
            })
        })
        .collect()
}

/// `name` is already through `guard_db_name`, so it is `[A-Za-z0-9_]{1,64}` and safe inside
/// backticks.
pub(super) fn create_database_sql(name: &str) -> String {
    format!("CREATE DATABASE `{name}` CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci;")
}

pub(super) fn drop_database_sql(name: &str) -> String {
    format!("DROP DATABASE `{name}`;")
}

/// The statements that make sure both root accounts end up with `new`'s password, in one stdin
/// batch (shared by `change_root_password` and `mysql::reset`'s `--init-file`).
///
/// `'root'@'127.0.0.1'` may not exist yet — a datadir our own bootstrap SQL never initialized
/// (e.g. one inherited from outside StackPort) only has `'root'@'localhost'` by default. Running
/// `mysql --batch` stops at the first error, so an `ALTER USER` against a missing account would
/// silently leave `'root'@'localhost'` already changed and everything after it un-run. The
/// `CREATE USER IF NOT EXISTS` + `GRANT` make the 127.0.0.1 account exist (and be usable) before
/// either `ALTER USER` runs, so this always fully applies or — if a real server error happens —
/// fails before touching either password.
pub(super) fn change_password_sql(new: &str) -> String {
    let escaped = escape_sql_literal(new);
    format!(
        "CREATE USER IF NOT EXISTS 'root'@'127.0.0.1' IDENTIFIED BY '{escaped}';\nGRANT ALL PRIVILEGES ON *.* TO 'root'@'127.0.0.1' WITH GRANT OPTION;\nALTER USER 'root'@'localhost' IDENTIFIED BY '{escaped}';\nALTER USER 'root'@'127.0.0.1' IDENTIFIED BY '{escaped}';\nFLUSH PRIVILEGES;\n"
    )
}

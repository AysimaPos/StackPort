//! What the mysql client is actually asked to do — schemas, the root password — plus the two
//! answers that need no client at all (a data directory's size on disk, the `.env` block a site
//! is handed). A pure split out of `admin.rs` (addendum A7), which keeps the client plumbing:
//! the `--defaults-file`, the timeout and the `--no-login-paths` rule.
use std::path::Path;

use super::{run_sql, MysqlBins};
use crate::core::errors::AppResult;
use crate::core::paths::Paths;
use crate::core::text::msg;
use crate::mysql::admin_sql::{
    change_password_sql, create_database_sql, drop_database_sql, guard_db_name, parse_databases,
    DatabaseInfo, DATABASES_SQL,
};
use crate::mysql::redact::redact_password;
use crate::mysql::validate::validate_series;

/// Every schema with its on-disk size (`admin_sql::DATABASES_SQL` /
/// `admin_sql::parse_databases`).
pub fn databases(
    bins: &MysqlBins,
    paths: &Paths,
    series: &str,
    password: &str,
) -> AppResult<Vec<DatabaseInfo>> {
    let out = run_sql(bins, paths, series, password, DATABASES_SQL)?;
    Ok(parse_databases(&out))
}

pub fn create_database(
    bins: &MysqlBins,
    paths: &Paths,
    series: &str,
    password: &str,
    name: &str,
) -> AppResult<()> {
    guard_db_name(
        name,
        msg!(
            "Sistem veritabanı adı kullanılamaz",
            "The name of a system database cannot be used"
        ),
    )?;
    run_sql(bins, paths, series, password, &create_database_sql(name))?;
    Ok(())
}

pub fn drop_database(
    bins: &MysqlBins,
    paths: &Paths,
    series: &str,
    password: &str,
    name: &str,
) -> AppResult<()> {
    guard_db_name(
        name,
        msg!(
            "Sistem veritabanları silinemez",
            "System databases cannot be deleted"
        ),
    )?;
    run_sql(bins, paths, series, password, &drop_database_sql(name))?;
    Ok(())
}

pub fn change_root_password(
    bins: &MysqlBins,
    paths: &Paths,
    series: &str,
    current: &str,
    new: &str,
) -> AppResult<()> {
    // A syntax error in the batch echoes the failing statement (`near '...'`) into `details`,
    // and for this batch that statement carries `new` — redact it before the error can reach
    // the UI (Task 5 parked item 1).
    run_sql(bins, paths, series, current, &change_password_sql(new))
        .map_err(|e| redact_password(e, new))?;
    Ok(())
}

pub fn datadir_size(paths: &Paths, series: &str) -> u64 {
    if validate_series(series).is_err() {
        return 0;
    }
    dir_size(&paths.mysql_data_dir(series))
}

/// Sums file sizes recursively. Uses `symlink_metadata` (never follows a symlink): a symlinked
/// directory is skipped rather than recursed into, so a cycle (or a link pointing well outside
/// the datadir) can't cause an infinite loop or count data that isn't really there.
fn dir_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| {
            let path = entry.path();
            match std::fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_dir() => dir_size(&path),
                Ok(meta) if meta.is_file() => meta.len(),
                _ => 0,
            }
        })
        .sum()
}

/// The six-line Laravel `.env` block for a locally running MySQL on `port`. `password` is
/// double-quoted (escaping `\` and `"` inside) when it contains whitespace, `#`, `"` or `'` —
/// left unquoted, any of those would be misread by a `.env` parser: `#` starts a comment,
/// whitespace ends the value early, and a stray quote would break the surrounding syntax.
pub fn env_snippet(port: u16, password: &str) -> String {
    format!(
        "DB_CONNECTION=mysql\nDB_HOST=127.0.0.1\nDB_PORT={port}\nDB_DATABASE=laravel\nDB_USERNAME=root\nDB_PASSWORD={}\n",
        quote_env_value(password)
    )
}

fn quote_env_value(value: &str) -> String {
    let needs_quotes = value
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '#' | '"' | '\''));
    if !needs_quotes {
        return value.to_string();
    }
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

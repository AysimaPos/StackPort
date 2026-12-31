//! my.cnf: rendered once from the template, then edited key by key (form) or as raw text.
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::core::config::valid_size;
use crate::core::errors::{AppError, AppResult};
use crate::core::fsx;
use crate::core::kvfile::rewrite_keys_last;
use crate::core::paths::Paths;
use crate::core::text::msg;
use crate::mysql::validate::validate_series;
use crate::templates;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MysqlSettings {
    pub innodb_buffer_pool_size: String,
    pub max_connections: u32,
    pub innodb_flush_log_at_trx_commit: u8,
    pub performance_schema: bool,
}

impl Default for MysqlSettings {
    fn default() -> Self {
        Self {
            innodb_buffer_pool_size: "256M".into(),
            max_connections: 50,
            innodb_flush_log_at_trx_commit: 2,
            performance_schema: false,
        }
    }
}

impl MysqlSettings {
    pub fn validate(&self) -> AppResult<()> {
        if !valid_size(&self.innodb_buffer_pool_size) {
            return Err(AppError::invalid(msg!(
                "innodb_buffer_pool_size geçersiz",
                "innodb_buffer_pool_size is not valid"
            ))
            .hint(msg!("Örnek: 256M, 1G", "Example: 256M, 1G")));
        }
        if !(10..=1000).contains(&self.max_connections) {
            return Err(AppError::invalid(msg!(
                "max_connections 10 ile 1000 arasında olmalı",
                "max_connections must be between 10 and 1000"
            )));
        }
        if self.innodb_flush_log_at_trx_commit > 2 {
            return Err(AppError::invalid(msg!(
                "innodb_flush_log_at_trx_commit 0, 1 ya da 2 olabilir",
                "innodb_flush_log_at_trx_commit can be 0, 1 or 2"
            )));
        }
        Ok(())
    }
}

fn pairs(port: u16, s: &MysqlSettings) -> Vec<(&'static str, String)> {
    vec![
        ("port", port.to_string()),
        ("innodb_buffer_pool_size", s.innodb_buffer_pool_size.clone()),
        ("max_connections", s.max_connections.to_string()),
        (
            "innodb_flush_log_at_trx_commit",
            s.innodb_flush_log_at_trx_commit.to_string(),
        ),
        (
            "performance_schema",
            if s.performance_schema { "ON" } else { "OFF" }.to_string(),
        ),
    ]
}

pub fn render_my_cnf(
    paths: &Paths,
    series: &str,
    basedir: &Path,
    port: u16,
    settings: &MysqlSettings,
) -> AppResult<String> {
    validate_series(series)?;
    templates::render(
        "my.cnf",
        minijinja::context! {
            basedir => basedir.display().to_string(),
            datadir => paths.mysql_data_dir(series).display().to_string(),
            socket => paths.mysql_sock().display().to_string(),
            pid_file => paths.mysql_pid().display().to_string(),
            log_error => paths.mysql_error_log().display().to_string(),
            port => port,
            s => minijinja::context! {
                innodb_buffer_pool_size => settings.innodb_buffer_pool_size.clone(),
                max_connections => settings.max_connections,
                innodb_flush_log_at_trx_commit => settings.innodb_flush_log_at_trx_commit,
                performance_schema => settings.performance_schema,
            },
        },
    )
}

fn truthy(v: &str) -> bool {
    matches!(v.to_ascii_uppercase().as_str(), "ON" | "1" | "TRUE" | "YES")
}

#[path = "cnf_parse.rs"]
mod parse;
pub use parse::{
    has_include_directive, normalize_option_key, option_value, option_values, server_groups,
    server_option,
};

/// `series` widens the read to `[mysqld-<series>]`; pass `None` when the caller does not know
/// which series the text belongs to.
pub fn read_settings(cnf: &str, series: Option<&str>) -> MysqlSettings {
    let d = MysqlSettings::default();
    let groups = server_groups(series);
    let read = |key: &str| option_value(cnf, &groups, key);
    MysqlSettings {
        innodb_buffer_pool_size: read("innodb_buffer_pool_size")
            .unwrap_or(d.innodb_buffer_pool_size),
        max_connections: read("max_connections")
            .and_then(|v| v.parse().ok())
            .unwrap_or(d.max_connections),
        innodb_flush_log_at_trx_commit: read("innodb_flush_log_at_trx_commit")
            .and_then(|v| v.parse().ok())
            .unwrap_or(d.innodb_flush_log_at_trx_commit),
        performance_schema: read("performance_schema")
            .map(|v| truthy(&v))
            .unwrap_or(d.performance_schema),
    }
}

/// Rewrites the managed keys in the server group mysqld honours and the port in `[client]`;
/// everything else is kept.
///
/// The write goes to the **last** matching group ([`rewrite_keys_last`]), because that is the
/// one [`server_option`] — and mysqld — reads. Writing into the first `[mysqld]` of a file that
/// opens the group twice would store a value nothing ever reads back, and the user's save would
/// look silently lost.
pub fn apply_settings(cnf: &str, series: &str, port: u16, settings: &MysqlSettings) -> String {
    let groups = server_groups(Some(series));
    let names: Vec<&str> = groups.iter().map(String::as_str).collect();
    let with_server = rewrite_keys_last(cnf, &names, &pairs(port, settings));
    rewrite_keys_last(&with_server, &["client"], &[("port", port.to_string())])
}

/// `my.cnf.default` is refreshed every time; `my.cnf` is written only when missing (user file).
pub fn ensure_my_cnf(paths: &Paths, series: &str, basedir: &Path, port: u16) -> AppResult<()> {
    validate_series(series)?;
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
    let text = render_my_cnf(paths, series, basedir, port, &MysqlSettings::default())?;
    fsx::write_atomic_str(&dir.join("my.cnf.default"), &text)?;
    let live = paths.mysql_cnf(series);
    if !live.exists() {
        fsx::write_atomic_str(&live, &text)?;
    }
    Ok(())
}

/// Rewrites the StackPort-managed path keys of the live `my.cnf` in place — `[mysqld]`:
/// `basedir`, `datadir`, `socket`, `pid-file`, `log-error`; `[client]`: `socket` — leaving every
/// tuning key (and comments, and unknown keys) untouched. `ensure_my_cnf` only writes `my.cnf`
/// when it is missing, so installing a new patch version next to an existing one otherwise
/// leaves `basedir` pointing at a version directory an uninstall can remove out from under a
/// running server (review ruling P7). Returns whether the file changed; a missing live file is
/// not an error (nothing to sync yet).
pub fn sync_managed_paths(paths: &Paths, series: &str, basedir: &Path) -> AppResult<bool> {
    validate_series(series)?;
    let live = paths.mysql_cnf(series);
    if !live.exists() {
        return Ok(false);
    }
    let text = fsx::read_string(&live)?;
    let mysqld_pairs: Vec<(&str, String)> = vec![
        ("basedir", basedir.display().to_string()),
        (
            "datadir",
            paths.mysql_data_dir(series).display().to_string(),
        ),
        ("socket", paths.mysql_sock().display().to_string()),
        ("pid-file", paths.mysql_pid().display().to_string()),
        ("log-error", paths.mysql_error_log().display().to_string()),
    ];
    let groups = server_groups(Some(series));
    let names: Vec<&str> = groups.iter().map(String::as_str).collect();
    let with_server = rewrite_keys_last(&text, &names, &mysqld_pairs);
    let out = rewrite_keys_last(
        &with_server,
        &["client"],
        &[("socket", paths.mysql_sock().display().to_string())],
    );
    if out == text {
        return Ok(false);
    }
    fsx::write_atomic_str(&live, &out)?;
    Ok(true)
}

/// Rewrites `[mysqld] port` and `[client] port` in the live `my.cnf`, leaving every other key,
/// comment and unknown section alone — the same shape and the same reasoning as
/// [`sync_managed_paths`]: the live file is the user's, so only the managed key is touched.
/// Returns whether the file changed; a missing live file is not an error (there is nothing to
/// sync yet).
///
/// **The documented exception (spec §4.7, controller ruling A2-3):** unlike every other write to
/// this user-editable file, this one rotates **no backup** and runs **no**
/// `mysqld --validate-config`. That is deliberate, not an oversight — the only value written
/// here is a port the app computed itself (a `u16` from `config.ports.mysql`, on boot, into a
/// key the app owns); a hand-edited file is never the source, so there is nothing to validate
/// and nothing worth rotating a backup for. Do not "close" this: a `mysqld` round trip and a
/// backup rotation on every boot would be cost with no failure mode behind it.
pub fn sync_port(paths: &Paths, series: &str, port: u16) -> AppResult<bool> {
    validate_series(series)?;
    let live = paths.mysql_cnf(series);
    if !live.exists() {
        return Ok(false);
    }
    let text = fsx::read_string(&live)?;
    let groups = server_groups(Some(series));
    let names: Vec<&str> = groups.iter().map(String::as_str).collect();
    let with_server = rewrite_keys_last(&text, &names, &[("port", port.to_string())]);
    let out = rewrite_keys_last(&with_server, &["client"], &[("port", port.to_string())]);
    if out == text {
        return Ok(false);
    }
    fsx::write_atomic_str(&live, &out)?;
    Ok(true)
}

/// `text` with `basedir` re-pointed at `basedir` in the server group mysqld honours, and
/// nothing else touched.
///
/// Only the key is rewritten (`kvfile::rewrite_keys_last`), so comments, tuning keys and
/// unknown sections survive — the live file is the user's. Kept here, with the rest of the
/// my.cnf syntax, so `services::mysql` never has to know what an option file looks like.
pub fn with_basedir(text: &str, series: &str, basedir: &Path) -> String {
    let groups = server_groups(Some(series));
    let names: Vec<&str> = groups.iter().map(String::as_str).collect();
    rewrite_keys_last(text, &names, &[("basedir", basedir.display().to_string())])
}

/// The port the live my.cnf actually binds (`[mysqld] port`), read straight from its text.
/// A runtime trusts this over `ports.mysql` since the two can drift apart (a raw edit, or a
/// save that changed the port but has not reloaded yet).
pub fn read_port(cnf: &str) -> Option<u16> {
    read_port_in(cnf, None)
}

/// [`read_port`] for a caller that knows which series the file belongs to, so the
/// version-suffixed `[mysqld-<series>]` group is read too.
pub fn read_port_in(cnf: &str, series: Option<&str>) -> Option<u16> {
    server_option(cnf, series, "port")?.parse().ok()
}

#[cfg(test)]
#[path = "cnf_option_tests.rs"]
mod option_tests;
#[cfg(test)]
#[path = "cnf_read_tests.rs"]
mod read_tests;
#[cfg(test)]
#[path = "cnf_sync_tests.rs"]
mod sync_tests;
#[cfg(test)]
#[path = "cnf_tests.rs"]
mod tests;

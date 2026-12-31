use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::core::errors::AppResult;
use crate::core::fsx;
use crate::core::kvfile;
use crate::core::paths::Paths;
use crate::core::text::Pair;
use crate::templates;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PhpIniSettings {
    pub memory_limit: String,
    pub upload_max_filesize: String,
    pub post_max_size: String,
    pub max_execution_time: u32,
    pub max_input_vars: u32,
    pub display_errors: bool,
    pub error_reporting: String,
    pub timezone: String,
    pub opcache_enable: bool,
    pub opcache_validate_timestamps: bool,
}

impl Default for PhpIniSettings {
    fn default() -> Self {
        Self {
            memory_limit: "512M".into(),
            upload_max_filesize: "256M".into(),
            post_max_size: "256M".into(),
            max_execution_time: 300,
            max_input_vars: 5000,
            display_errors: true,
            error_reporting: "E_ALL".into(),
            timezone: system_timezone(),
            opcache_enable: true,
            opcache_validate_timestamps: true,
        }
    }
}

/// Reads the macOS timezone from the /etc/localtime symlink (".../zoneinfo/Europe/Istanbul").
pub fn system_timezone() -> String {
    std::fs::read_link("/etc/localtime")
        .ok()
        .and_then(|p| {
            p.to_str()
                .and_then(|s| s.split("zoneinfo/").nth(1))
                .map(str::to_string)
        })
        .unwrap_or_else(|| "UTC".to_string())
}

pub fn render_php_ini(
    settings: &PhpIniSettings,
    paths: &Paths,
    series: &str,
    cacert: Option<&Path>,
) -> AppResult<String> {
    // Built field-by-field (not `s => settings`) because `PhpIniSettings` derives
    // `#[serde(rename_all = "camelCase")]` for its JSON/TS side (see CLAUDE.md 4.4): passing the
    // struct straight through would serialize it into the template with camelCase keys
    // (e.g. `memoryLimit`), while the template reads the original snake_case field names.
    let s = minijinja::context! {
        memory_limit => settings.memory_limit.clone(),
        upload_max_filesize => settings.upload_max_filesize.clone(),
        post_max_size => settings.post_max_size.clone(),
        max_execution_time => settings.max_execution_time,
        max_input_vars => settings.max_input_vars,
        display_errors => settings.display_errors,
        error_reporting => settings.error_reporting.clone(),
        timezone => settings.timezone.clone(),
        opcache_enable => settings.opcache_enable,
        opcache_validate_timestamps => settings.opcache_validate_timestamps,
    };
    templates::render(
        "php.ini",
        minijinja::context! {
            s => s,
            series => series,
            logs => paths.logs().display().to_string(),
            tmp => paths.tmp().display().to_string(),
            cacert => cacert.map(|c| c.display().to_string()),
            mysql_sock => paths.mysql_sock().display().to_string(),
        },
    )
}

pub fn render_php_fpm_conf(paths: &Paths, series: &str) -> AppResult<String> {
    templates::render(
        "php-fpm.conf",
        minijinja::context! {
            series => series,
            run => paths.run().display().to_string(),
            logs => paths.logs().display().to_string(),
            bin => paths.bin().display().to_string(),
        },
    )
}

fn on_off(value: bool) -> &'static str {
    if value {
        "On"
    } else {
        "Off"
    }
}
fn one_zero(value: bool) -> &'static str {
    if value {
        "1"
    } else {
        "0"
    }
}
fn is_truthy(v: &str) -> bool {
    matches!(
        v.trim().trim_matches('"').to_ascii_lowercase().as_str(),
        "1" | "on" | "true" | "yes"
    )
}

/// Key/value pairs the settings form manages, in output order.
fn pairs(s: &PhpIniSettings) -> Vec<(&'static str, String)> {
    vec![
        ("memory_limit", s.memory_limit.clone()),
        ("upload_max_filesize", s.upload_max_filesize.clone()),
        ("post_max_size", s.post_max_size.clone()),
        ("max_execution_time", s.max_execution_time.to_string()),
        ("max_input_vars", s.max_input_vars.to_string()),
        ("display_errors", on_off(s.display_errors).to_string()),
        ("error_reporting", s.error_reporting.clone()),
        ("date.timezone", s.timezone.clone()),
        ("opcache.enable", one_zero(s.opcache_enable).to_string()),
        (
            "opcache.validate_timestamps",
            one_zero(s.opcache_validate_timestamps).to_string(),
        ),
    ]
}

pub fn read_settings(ini: &str) -> PhpIniSettings {
    let d = PhpIniSettings::default();
    let lines: Vec<String> = ini.lines().map(str::to_string).collect();
    let range = (0, lines.len());
    let lookup = |key: &str| kvfile::lookup(&lines, range, key);
    PhpIniSettings {
        memory_limit: lookup("memory_limit").unwrap_or(d.memory_limit),
        upload_max_filesize: lookup("upload_max_filesize").unwrap_or(d.upload_max_filesize),
        post_max_size: lookup("post_max_size").unwrap_or(d.post_max_size),
        max_execution_time: lookup("max_execution_time")
            .and_then(|v| v.parse().ok())
            .unwrap_or(d.max_execution_time),
        max_input_vars: lookup("max_input_vars")
            .and_then(|v| v.parse().ok())
            .unwrap_or(d.max_input_vars),
        display_errors: lookup("display_errors")
            .map(|v| is_truthy(&v))
            .unwrap_or(d.display_errors),
        error_reporting: lookup("error_reporting").unwrap_or(d.error_reporting),
        timezone: lookup("date.timezone")
            .map(|v| v.trim_matches('"').to_string())
            .unwrap_or(d.timezone),
        opcache_enable: lookup("opcache.enable")
            .map(|v| is_truthy(&v))
            .unwrap_or(d.opcache_enable),
        opcache_validate_timestamps: lookup("opcache.validate_timestamps")
            .map(|v| is_truthy(&v))
            .unwrap_or(d.opcache_validate_timestamps),
    }
}

pub(crate) const ADDED_COMMENT: Pair =
    Pair("; StackPort tarafından eklendi", "; Added by StackPort");

/// Rewrites managed keys in place (first active occurrence) and appends the ones that are missing.
pub fn apply_settings(ini: &str, settings: &PhpIniSettings) -> String {
    let mut lines: Vec<String> = ini.lines().map(str::to_string).collect();
    let mut missing: Vec<(&str, String)> = Vec::new();
    for (key, value) in pairs(settings) {
        let pos = lines
            .iter()
            .position(|line| kvfile::is_active_key(line, key));
        match pos {
            Some(i) => lines[i] = format!("{key} = {value}"),
            None => missing.push((key, value)),
        }
    }
    if !missing.is_empty() {
        lines.push(String::new());
        lines.push(ADDED_COMMENT.to_string());
        for (key, value) in missing {
            lines.push(format!("{key} = {value}"));
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Creates config/log/tmp dirs and default files for a PHP series. Existing php.ini / php-fpm.conf are kept.
pub fn ensure_php_config(paths: &Paths, series: &str, cacert: Option<&Path>) -> AppResult<()> {
    let cfg = paths.php_config_dir(series);
    for dir in [
        cfg.join("conf.d"),
        paths.php_log_dir(series),
        paths.php_tmp_dir(series).join("sessions"),
        paths.php_tmp_dir(series).join("upload"),
        paths.run(),
    ] {
        std::fs::create_dir_all(&dir)?;
    }
    let ini = render_php_ini(&PhpIniSettings::default(), paths, series, cacert)?;
    fsx::write_atomic_str(&cfg.join("php.ini.default"), &ini)?;
    if !cfg.join("php.ini").exists() {
        fsx::write_atomic_str(&cfg.join("php.ini"), &ini)?;
    } else {
        // I5: an already-installed php.ini is kept as-is, not re-rendered — but the two MySQL
        // socket keys are StackPort-owned paths (like my.cnf's managed keys), not user
        // preferences, so they still need to reach an existing file. Best effort: this runs
        // inside `post_install`, where an error rolls the whole PHP install back, and
        // `configure_all` retries the sync on every pass anyway.
        if let Err(e) = sync_managed_sockets(paths, series) {
            log::error!("php {series}: the managed MySQL socket keys could not be synced: {e}");
        }
    }
    let fpm = render_php_fpm_conf(paths, series)?;
    fsx::write_atomic_str(&cfg.join("php-fpm.conf.default"), &fpm)?;
    if !cfg.join("php-fpm.conf").exists() {
        fsx::write_atomic_str(&cfg.join("php-fpm.conf"), &fpm)?;
    }
    Ok(())
}

// The managed MySQL socket keys live in their own file (the ~300-line rule); the public path
// `php::ini::sync_managed_sockets` stays.
#[path = "ini_sockets.rs"]
mod sockets;
pub use sockets::sync_managed_sockets;
pub(crate) use sockets::SOCKET_SYNC_COMMENT;

#[cfg(test)]
#[path = "ini_render_tests.rs"]
mod render_tests;
#[cfg(test)]
#[path = "ini_sync_format_tests.rs"]
mod sync_format_tests;
#[cfg(test)]
#[path = "ini_sync_tests.rs"]
mod sync_tests;

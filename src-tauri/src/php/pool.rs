//! The `[www]` pool values the PHP page edits as a form, read from and written into
//! `php-fpm.conf` key by key so the rest of the user's file survives untouched.
use serde::{Deserialize, Serialize};

use crate::core::errors::{AppError, AppResult};
use crate::core::kvfile;
use crate::core::text::msg;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FpmPoolSettings {
    pub pm: String,
    pub max_children: u32,
    pub start_servers: u32,
    pub min_spare_servers: u32,
    pub max_spare_servers: u32,
    pub max_requests: u32,
    pub request_terminate_timeout: u32,
}

impl Default for FpmPoolSettings {
    fn default() -> Self {
        Self {
            pm: "dynamic".into(),
            max_children: 10,
            start_servers: 2,
            min_spare_servers: 1,
            max_spare_servers: 3,
            max_requests: 500,
            request_terminate_timeout: 300,
        }
    }
}

/// Key/value pairs the form manages, in output order.
fn pairs(p: &FpmPoolSettings) -> Vec<(&'static str, String)> {
    vec![
        ("pm", p.pm.clone()),
        ("pm.max_children", p.max_children.to_string()),
        ("pm.start_servers", p.start_servers.to_string()),
        ("pm.min_spare_servers", p.min_spare_servers.to_string()),
        ("pm.max_spare_servers", p.max_spare_servers.to_string()),
        ("pm.max_requests", p.max_requests.to_string()),
        (
            "request_terminate_timeout",
            p.request_terminate_timeout.to_string(),
        ),
    ]
}

fn number(lines: &[String], range: (usize, usize), key: &str, default: u32) -> u32 {
    kvfile::lookup(lines, range, key)
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

pub fn read_pool(conf: &str) -> FpmPoolSettings {
    let d = FpmPoolSettings::default();
    let lines: Vec<String> = conf.lines().map(str::to_string).collect();
    let Some(range) = kvfile::section_range(&lines, "www") else {
        return d;
    };
    FpmPoolSettings {
        pm: kvfile::lookup(&lines, range, "pm").unwrap_or(d.pm),
        max_children: number(&lines, range, "pm.max_children", d.max_children),
        start_servers: number(&lines, range, "pm.start_servers", d.start_servers),
        min_spare_servers: number(&lines, range, "pm.min_spare_servers", d.min_spare_servers),
        max_spare_servers: number(&lines, range, "pm.max_spare_servers", d.max_spare_servers),
        max_requests: number(&lines, range, "pm.max_requests", d.max_requests),
        request_terminate_timeout: number(
            &lines,
            range,
            "request_terminate_timeout",
            d.request_terminate_timeout,
        ),
    }
}

/// Rewrites the managed keys of the `[www]` section in place (first active occurrence) and
/// inserts the missing ones at the end of that section; creates the section when absent.
pub fn apply_pool(conf: &str, pool: &FpmPoolSettings) -> String {
    let pairs = pairs(pool);
    kvfile::rewrite_keys(conf, Some("www"), &pairs)
}

/// The rules php-fpm itself enforces at startup, checked before the binary runs.
pub fn validate_pool(p: &FpmPoolSettings) -> AppResult<()> {
    if !matches!(p.pm.as_str(), "dynamic" | "static" | "ondemand") {
        return Err(AppError::invalid(msg!(
            "pm yalnızca dynamic, static ya da ondemand olabilir",
            "pm can only be dynamic, static or ondemand"
        )));
    }
    if p.max_children == 0 {
        return Err(AppError::invalid(msg!(
            "pm.max_children en az 1 olmalı",
            "pm.max_children must be at least 1"
        )));
    }
    if p.pm == "dynamic" {
        if p.min_spare_servers > p.max_spare_servers {
            return Err(AppError::invalid(msg!(
                "pm.min_spare_servers, pm.max_spare_servers değerinden büyük olamaz",
                "pm.min_spare_servers cannot be greater than pm.max_spare_servers"
            )));
        }
        if p.start_servers < p.min_spare_servers || p.start_servers > p.max_spare_servers {
            return Err(AppError::invalid(msg!(
                "pm.start_servers, min ve max spare değerleri arasında olmalı",
                "pm.start_servers must be between the min and max spare values"
            )));
        }
        if p.max_spare_servers > p.max_children {
            return Err(AppError::invalid(msg!(
                "pm.max_spare_servers, pm.max_children değerini aşamaz",
                "pm.max_spare_servers cannot be greater than pm.max_children"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::paths::Paths;
    use crate::php::ini::render_php_fpm_conf;

    #[test]
    fn the_default_template_reads_back_as_the_default_pool() {
        let conf = render_php_fpm_conf(&Paths::new("/Applications/StackPort"), "8.4").unwrap();
        assert_eq!(read_pool(&conf), FpmPoolSettings::default());
        assert_eq!(FpmPoolSettings::default().max_children, 10);
        assert_eq!(FpmPoolSettings::default().pm, "dynamic");
    }

    #[test]
    fn apply_pool_rewrites_keys_inside_www_and_adds_missing_ones_there() {
        let conf = "[global]\npid = /x/run/php-8.4.pid\n\n[www]\nlisten = /x/run/php-8.4.sock\npm = dynamic\n; pm.max_children = 99\npm.max_children = 10\n\n[other]\npm.max_children = 1\n";
        let pool = FpmPoolSettings {
            pm: "static".into(),
            max_children: 4,
            max_requests: 100,
            ..FpmPoolSettings::default()
        };
        let out = apply_pool(conf, &pool);
        let www: Vec<&str> = out
            .lines()
            .skip_while(|l| l.trim() != "[www]")
            .take_while(|l| l.trim() != "[other]")
            .collect();
        assert!(www.contains(&"pm = static"));
        assert!(www.contains(&"pm.max_children = 4"));
        assert!(www.contains(&"; pm.max_children = 99"), "comments are kept");
        assert!(
            www.contains(&"pm.max_requests = 100"),
            "missing keys land inside [www]"
        );
        assert!(www.contains(&"request_terminate_timeout = 300"));
        assert!(
            out.ends_with("[other]\npm.max_children = 1\n"),
            "other sections untouched"
        );
        assert!(out.contains("pid = /x/run/php-8.4.pid"));
        assert_eq!(read_pool(&out), pool);
    }

    #[test]
    fn apply_pool_creates_a_www_section_when_there_is_none() {
        let out = apply_pool("[global]\npid = /x\n", &FpmPoolSettings::default());
        assert!(out.contains("\n[www]\npm = dynamic\n"));
        assert_eq!(read_pool(&out), FpmPoolSettings::default());
    }

    #[test]
    fn validate_pool_enforces_php_fpm_rules() {
        let bad_pm = FpmPoolSettings {
            pm: "magic".into(),
            ..FpmPoolSettings::default()
        };
        assert_eq!(
            validate_pool(&bad_pm).unwrap_err().kind,
            crate::core::errors::ErrorKind::InvalidInput
        );
        let zero = FpmPoolSettings {
            max_children: 0,
            ..FpmPoolSettings::default()
        };
        assert!(validate_pool(&zero).is_err());
        let spare = FpmPoolSettings {
            min_spare_servers: 5,
            max_spare_servers: 3,
            ..FpmPoolSettings::default()
        };
        assert!(validate_pool(&spare).is_err());
        let start = FpmPoolSettings {
            start_servers: 9,
            ..FpmPoolSettings::default()
        };
        assert!(validate_pool(&start).is_err());
        let over = FpmPoolSettings {
            max_spare_servers: 20,
            start_servers: 20,
            min_spare_servers: 20,
            ..FpmPoolSettings::default()
        };
        assert!(validate_pool(&over).is_err());
        let static_pool = FpmPoolSettings {
            pm: "static".into(),
            start_servers: 9,
            ..FpmPoolSettings::default()
        };
        assert!(
            validate_pool(&static_pool).is_ok(),
            "spare rules only apply to dynamic"
        );
        assert!(validate_pool(&FpmPoolSettings::default()).is_ok());
    }
}

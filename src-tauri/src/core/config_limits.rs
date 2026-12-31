//! The rules that decide whether a configuration value is usable, and what to do with one that
//! is not: [`NginxSettings::validate`] refuses, [`repair_in_place`] fixes.
//!
//! Split out of [`super::config`] (CLAUDE.md §4.1) and re-exported by it, so every caller keeps
//! saying `core::config::…`. The two belong together: they are the only places that know what
//! range a value has to sit in, and a limit that drifted between them would mean a file the
//! repair pass "fixed" into something validation still refuses.
use super::config::{AppConfig, NginxSettings};
use super::errors::{AppError, AppResult};
use crate::core::text::msg;

/// The configured TLDs without `localhost` (macOS resolves `*.localhost` itself, so it never
/// gets a resolver file and must never appear as a certificate SAN either), deduplicated with
/// the first occurrence kept. Shared by `nginx::conf` (phpMyAdmin's `server_name`) and
/// `ssl::leaf::default_sans` (the `_default` certificate's SANs) so the two can never drift
/// apart — a certificate missing a SAN that nginx already routes would fail TLS verification.
pub fn routable_tlds(tlds: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tld in tlds {
        if tld != "localhost" && !out.contains(tld) {
            out.push(tld.clone());
        }
    }
    out
}

/// `<digits>[kKmMgG]?` — the nginx size syntax the form accepts. The byte count has to stay
/// within nginx's own ceiling (`NGX_MAX_OFF_T_VALUE`, `i64::MAX`): `ngx_parse_offset` rejects a
/// number that overflows it, so a twenty-digit value would pass the shape rule and then make
/// `nginx -t` fail on the generated config.
pub fn valid_size(value: &str) -> bool {
    let digits = value.chars().take_while(|c| c.is_ascii_digit()).count();
    let rest = &value[digits..];
    let shape_ok = digits > 0 && (rest.is_empty() || (rest.len() == 1 && "kKmMgG".contains(rest)));
    if !shape_ok {
        return false;
    }
    let Ok(bytes) = value[..digits].parse::<u64>() else {
        return false;
    };
    let Some(total) = bytes.checked_mul(unit_multiplier(rest)) else {
        return false;
    };
    total <= i64::MAX as u64
}

fn unit_multiplier(unit: &str) -> u64 {
    match unit.chars().next().map(|c| c.to_ascii_lowercase()) {
        Some('k') => 1024,
        Some('m') => 1024 * 1024,
        Some('g') => 1024 * 1024 * 1024,
        _ => 1,
    }
}

impl NginxSettings {
    pub fn validate(&self) -> AppResult<()> {
        let n = self;
        if !(1..=16).contains(&n.worker_processes) {
            return Err(AppError::invalid(msg!(
                "worker_processes 1 ile 16 arasında olmalı",
                "worker_processes must be between 1 and 16"
            )));
        }
        if !valid_size(&n.client_max_body_size) {
            return Err(AppError::invalid(msg!(
                "client_max_body_size geçersiz",
                "client_max_body_size is not valid"
            ))
            .hint(msg!("Örnek: 256m, 1g, 512k", "Example: 256m, 1g, 512k")));
        }
        if !valid_size(&n.php_my_admin_client_max_body_size) {
            return Err(AppError::invalid(msg!(
                "phpMyAdmin yükleme sınırı geçersiz",
                "The phpMyAdmin upload limit is not valid"
            ))
            .hint(msg!("Örnek: 256m, 1g, 512k", "Example: 256m, 1g, 512k")));
        }
        if n.keepalive_timeout > 3600 {
            return Err(AppError::invalid(msg!(
                "keepalive_timeout en fazla 3600 saniye olabilir",
                "keepalive_timeout can be at most 3600 seconds"
            )));
        }
        Ok(())
    }
}

/// A `max_restarts` beyond this is a typo, not a policy: the supervisor would spend minutes
/// restarting a service that cannot start. `window_seconds` below ten seconds turns every
/// restart into the first one of a fresh window, which disables the limiter entirely.
const MAX_RESTARTS_RANGE: std::ops::RangeInclusive<u32> = 0..=20;
const WINDOW_SECONDS_RANGE: std::ops::RangeInclusive<u32> = 10..=3600;

/// Repairs what a hand edit can break without losing the file: TLDs are lower-cased,
/// de-duplicated and dropped when invalid, and every repair is logged. Returns the number of
/// repairs so the caller can decide whether to persist.
///
/// It exists because `config/stackport.json` is a file the user is invited to edit, and the one
/// defect that used to be silently fatal — an upper-case TLD — produced a certificate and a vhost
/// for a suffix nothing ever matched (`ssl::leaf::default_sans` and `nginx::conf` both compare
/// lower-case names), so HTTPS stopped working for it with no message anywhere.
pub fn repair_in_place(value: &mut AppConfig) -> usize {
    let mut repairs = 0;
    let mut kept: Vec<String> = Vec::with_capacity(value.tlds.len());
    for tld in value.tlds.clone() {
        let lower = tld.to_ascii_lowercase();
        if !crate::dns::resolver::valid_tld(&lower) {
            log::warn!("config repair: tlds — dropping invalid entry {tld:?}");
            repairs += 1;
            continue;
        }
        if kept.contains(&lower) {
            log::warn!("config repair: tlds — dropping duplicate {tld:?}, {lower:?} is already in the list");
            repairs += 1;
            continue;
        }
        if lower != tld {
            log::warn!("config repair: tlds — {tld:?} -> {lower:?}");
            repairs += 1;
        }
        kept.push(lower);
    }
    // A repair pass that emptied the list is a defect of its own: the user loses `.test` and the
    // Sites page is left offering only the built-in `localhost`, silently. A list the user
    // emptied *on purpose* is not — `dns_remove_tld` lets the last suffix go — so the fallback
    // fires only when there was something here before.
    if kept.is_empty() && !value.tlds.is_empty() {
        let fallback = AppConfig::default().tlds;
        log::warn!("config repair: tlds — every entry was invalid; falling back to {fallback:?}");
        kept = fallback;
        repairs += 1;
    }
    value.tlds = kept;
    repairs += clamp_u32(
        "restartPolicy.maxRestarts",
        &mut value.restart_policy.max_restarts,
        MAX_RESTARTS_RANGE,
    );
    repairs += clamp_u32(
        "restartPolicy.windowSeconds",
        &mut value.restart_policy.window_seconds,
        WINDOW_SECONDS_RANGE,
    );
    let defaults = NginxSettings::default();
    repairs += repair_size(
        "nginx.clientMaxBodySize",
        &mut value.nginx.client_max_body_size,
        &defaults.client_max_body_size,
    );
    repairs += repair_size(
        "nginx.phpMyAdminClientMaxBodySize",
        &mut value.nginx.php_my_admin_client_max_body_size,
        &defaults.php_my_admin_client_max_body_size,
    );
    repairs
}

/// A size both nginx templates paste verbatim into a config file. An invalid one makes
/// `nginx -t` (and every start) fail, so load replaces it with the default and logs both values.
fn repair_size(key: &str, value: &mut String, default: &str) -> usize {
    if valid_size(value) {
        return 0;
    }
    log::warn!("config repair: {key} {value:?} -> {default:?}");
    *value = default.to_string();
    1
}

/// One repair, one `log::warn!` line naming the key and both values.
fn clamp_u32(key: &str, value: &mut u32, range: std::ops::RangeInclusive<u32>) -> usize {
    let clamped = (*value).clamp(*range.start(), *range.end());
    if clamped == *value {
        return 0;
    }
    log::warn!("config repair: {key} {value} -> {clamped}");
    *value = clamped;
    1
}

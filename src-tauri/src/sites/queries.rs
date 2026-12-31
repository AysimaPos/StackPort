//! The read-only questions asked about a site list: the URLs a site answers on, and the guards
//! that decide whether a PHP version or a TLD may go away. Split out of
//! [`crate::sites::service`], which re-exports all of it, so the add/update/remove pipeline
//! stays one file; nothing here writes anything.
use crate::core::config::AppConfig;
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::paths::Paths;
use crate::core::text::msg;
use crate::sites::model::Site;

fn with_port(scheme: &str, domain: &str, port: u16, default: u16) -> String {
    if port == default {
        format!("{scheme}://{domain}")
    } else {
        format!("{scheme}://{domain}:{port}")
    }
}

pub fn site_http_url(config: &AppConfig, site: &Site) -> String {
    with_port("http", &site.domain, config.ports.http, 80)
}

/// `Some` only when the site wants SSL and its certificate is actually on disk — the same
/// condition `nginx::sites::site_https` renders the 443 listeners on.
pub fn site_https_url(paths: &Paths, config: &AppConfig, site: &Site) -> Option<String> {
    let usable = site.ssl
        && paths.ssl_site_cert(&site.domain).is_file()
        && paths.ssl_site_key(&site.domain).is_file();
    usable.then(|| with_port("https", &site.domain, config.ports.https, 443))
}

/// What the "open in browser" button uses: HTTPS when it can, HTTP otherwise.
pub fn site_url(paths: &Paths, config: &AppConfig, site: &Site) -> String {
    site_https_url(paths, config, site).unwrap_or_else(|| site_http_url(config, site))
}

/// The domains whose *declared* `php` is `series` — deliberately not `model::effective_series`.
/// Effective series would need the installed list and the configured fallback, turning the
/// uninstall guard into a signature that depends on the installer's state; and the declared
/// value is the one the guard exists to protect, because a site only ever falls back when the
/// series it asked for is already gone. The residue is narrow and benign: a site whose declared
/// series is not installed is already running on a fallback and already shows up in the doctor,
/// and uninstalling *that* fallback drops it to `PhpHandling::Unavailable` (a visible 503)
/// rather than to a silently wrong PHP.
pub fn sites_using_series(sites: &[Site], series: &str) -> Vec<String> {
    sites
        .iter()
        .filter(|s| s.php.as_deref() == Some(series))
        .map(|s| s.domain.clone())
        .collect()
}

/// Sites whose domain or any alias lives under `.<tld>`.
pub fn sites_using_tld(sites: &[Site], tld: &str) -> Vec<String> {
    let suffix = format!(".{tld}");
    sites
        .iter()
        .filter(|s| {
            std::iter::once(&s.domain)
                .chain(s.aliases.iter())
                .any(|name| name.ends_with(&suffix))
        })
        .map(|s| s.domain.clone())
        .collect()
}

/// Spec §6: uninstalling a PHP version some site uses is blocked, unless another installed
/// version of the same series would still serve them.
pub fn guard_php_uninstall(
    sites: &[Site],
    series: &str,
    another_version_remains: bool,
) -> AppResult<()> {
    if another_version_remains {
        return Ok(());
    }
    let users = sites_using_series(sites, series);
    if users.is_empty() {
        return Ok(());
    }
    Err(AppError::new(
        ErrorKind::Conflict,
        msg!(
            "PHP {series} şu siteler tarafından kullanılıyor: {}",
            "These sites use PHP {series}: {}",
            users.join(", ")
        ),
    )
    .hint(msg!(
        "Siteler ekranından bu siteleri başka bir PHP sürümüne taşı",
        "Move these sites to another PHP version on the Sites page"
    )))
}

#[cfg(test)]
#[path = "queries_tests.rs"]
mod tests;

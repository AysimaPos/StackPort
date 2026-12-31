//! The local CA, whether macOS and Firefox trust it, and how long every certificate has left.
use crate::ssl::firefox::FirefoxPolicy;
use crate::ssl::leaf::DEFAULT_CERT;

use super::DoctorCtx;

/// The bundle's name, joined onto [`DoctorCtx::firefox_app`]'s parent in production and onto a
/// scratch `home` in tests.
pub(super) const FIREFOX_APP_NAME: &str = "Firefox.app";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertFact {
    pub name: String,
    pub days_left: Option<i64>,
}

/// Firefox's system-wide bundle under `system_root`: `/Applications/Firefox.app` in production,
/// a path under a temp directory in tests (review I5).
pub fn firefox_app_in(system_root: &std::path::Path) -> std::path::PathBuf {
    system_root.join("Applications").join(FIREFOX_APP_NAME)
}

/// The trust half of [`super::Facts`], gathered in one pass because every answer starts from
/// the same CA file.
pub(crate) struct TrustFacts {
    pub ca_present: bool,
    pub ca_trusted: bool,
    pub ca_days_left: Option<i64>,
    pub firefox_installed: bool,
    pub firefox_ca_installed: bool,
    pub certificates: Vec<CertFact>,
}

pub(crate) fn trust_facts(ctx: &DoctorCtx) -> TrustFacts {
    let ca_path = ctx.paths.ssl_ca_cert();
    let leaf_path = ctx.paths.ssl_site_leaf(DEFAULT_CERT);
    let ca_info = crate::ssl::ca::read_cert_info(&ca_path).ok();
    let ca_present = ca_path.is_file();
    // `verify-cert` needs a leaf to build a chain from; without one there is nothing to ask.
    let ca_trusted = match (ca_present, leaf_path.is_file()) {
        (true, true) => {
            crate::ssl::keychain::is_trusted(ctx.runner, &leaf_path, &ca_path, "localhost")
                .unwrap_or_else(|e| {
                    log::debug!("doctor: CA trust could not be verified: {e}");
                    false
                })
        }
        _ => false,
    };
    // Both places Firefox can be installed, and both are parameters (review I5):
    // `ctx.firefox_app` is `/Applications/Firefox.app` in production and a temp path in tests,
    // and `ctx.home` is already a scratch directory there. This is the value `read_policy` is
    // *given* now (item 24) — it used to compute one of its own off the real filesystem, which
    // this then had to override.
    let firefox_installed = ctx.firefox_app.exists()
        || ctx
            .home
            .join("Applications")
            .join(FIREFOX_APP_NAME)
            .exists();
    // `FirefoxPolicy` derives only Debug/Clone/PartialEq/Eq/Serialize — there is no `Default`,
    // so the fallback is spelled out. Fields verified against `src-tauri/src/ssl/firefox.rs`:
    // `installed`, `enterprise_enabled`, `ca_installed`.
    let firefox = crate::ssl::firefox::read_policy(ctx.runner, &ca_path, firefox_installed)
        .unwrap_or_else(|e| {
            log::debug!("doctor: Firefox policy could not be read: {e}");
            FirefoxPolicy {
                installed: firefox_installed,
                enterprise_enabled: false,
                ca_installed: false,
            }
        });
    let certificates = ctx
        .cert_names
        .iter()
        .map(|name| CertFact {
            name: name.clone(),
            days_left: crate::ssl::ca::read_cert_info(&ctx.paths.ssl_site_leaf(name))
                .ok()
                .map(|info| info.days_left),
        })
        .collect();
    TrustFacts {
        ca_present,
        ca_trusted,
        ca_days_left: ca_info.map(|info| info.days_left),
        firefox_installed,
        firefox_ca_installed: firefox.ca_installed,
        certificates,
    }
}

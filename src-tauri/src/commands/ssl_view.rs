//! The SSL page's read model: what one view carries, and how it is read off the disk and the
//! keychain.
//!
//! Split out of [`super::ssl`] so both files stay under the size limit (CLAUDE.md §4.1), and
//! re-exported by it — `commands::ssl::SslView` stays the path everything else uses. The cut is
//! the same one the DNS page makes: building the view versus changing the world. Nothing in
//! here creates a certificate, writes a policy or asks for a password.
use std::path::Path;

use serde::Serialize;

use crate::commands::blocking;
use crate::commands::ssl_sites::{site_certs, SiteCert};
use crate::core::errors::AppResult;
use crate::core::state::AppState;
use crate::installer::steps::InstallCtx;
use crate::nginx::conf::https_layout;
use crate::process::cmd::CommandRunner;
use crate::ssl::ca::{read_cert_info, CertInfo};
use crate::ssl::firefox::{read_policy, FirefoxPolicy};
use crate::ssl::keychain::is_trusted;
use crate::ssl::leaf::DEFAULT_CERT;

/// The name the trust check verifies the built-in certificate for: `localhost` is the one SAN
/// every `_default` certificate carries, whatever the TLD list looks like.
const TRUST_CHECK_NAME: &str = "localhost";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SslView {
    pub ca: Option<CertInfo>,
    pub ca_path: String,
    pub trusted: bool,
    pub default_cert: Option<CertInfo>,
    pub firefox: FirefoxPolicy,
    pub https_port: u16,
    pub https_active: bool,
    pub site_certs: Vec<SiteCert>,
}

/// A certificate that has not been issued yet is simply `None`; one that cannot be parsed is
/// logged and treated the same way, so a damaged file leaves the page usable — and its
/// "regenerate" button able to repair it — instead of failing the whole view.
pub(crate) fn cert_info(path: &Path) -> Option<CertInfo> {
    if !path.is_file() {
        return None;
    }
    match read_cert_info(path) {
        Ok(info) => Some(info),
        Err(e) => {
            log::warn!("ssl: {} could not be read: {e}", path.display());
            None
        }
    }
}

/// Read-only: nothing is created, and `security` is only asked about a CA that exists.
pub(crate) fn view_blocking(ctx: &InstallCtx, runner: &dyn CommandRunner) -> AppResult<SslView> {
    let config = ctx.config.get();
    let ca_path = ctx.paths.ssl_ca_cert();
    let leaf_path = ctx.paths.ssl_site_leaf(DEFAULT_CERT);
    let ca = cert_info(&ca_path);
    let default_cert = cert_info(&leaf_path);
    // Without both files there is nothing to verify — and no reason to run `security` on a Mac
    // that has never been asked to trust anything.
    let trusted = match (&ca, &default_cert) {
        (Some(_), Some(_)) => is_trusted(runner, &leaf_path, &ca_path, TRUST_CHECK_NAME)?,
        _ => false,
    };
    Ok(SslView {
        ca,
        ca_path: ca_path.display().to_string(),
        trusted,
        default_cert,
        firefox: read_policy(runner, &ca_path, crate::ssl::firefox::firefox_installed())?,
        https_port: config.ports.https,
        https_active: https_layout(&ctx.paths, config.ports.https).is_some(),
        site_certs: site_certs(&ctx.paths),
    })
}

pub(crate) async fn current_view(state: &AppState) -> AppResult<SslView> {
    let ctx = state.install_ctx()?;
    let runner = state.runner.clone();
    blocking(move || view_blocking(&ctx, runner.as_ref())).await
}

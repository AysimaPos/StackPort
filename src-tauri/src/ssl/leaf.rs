//! Leaf certificates signed by the local CA: one directory per certificate under `ssl/sites/`.
use std::collections::HashSet;
use std::net::IpAddr;
use std::path::Path;

use rcgen::{CertificateParams, DnType, ExtendedKeyUsagePurpose, Issuer, KeyPair, KeyUsagePurpose};
use serde::{Deserialize, Serialize};

use super::ca::{
    ensure_ca, fingerprint_from_pem, key_matches_cert, publish_set, ssl_error, validity, Staging,
};
use crate::core::config::routable_tlds;
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::core::text::msg;
use crate::dns::resolver::valid_hostname;

/// The built-in certificate: the default server and phpMyAdmin.
pub const DEFAULT_CERT: &str = "_default";
/// 398 days is the longest lifetime Apple's TLS policy accepts for a leaf.
const LEAF_VALID_DAYS: i64 = 398;
pub const RENEW_BEFORE_DAYS: i64 = 30;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IssuedMeta {
    ca_fingerprint: String,
    sans: Vec<String>,
}

/// Keeps the first occurrence of each string, in order — used so a repeated TLD or a caller
/// passing the same SAN twice never produces a duplicate SAN entry (the first entry is always
/// the certificate's CN, so which one survives matters).
fn dedup_preserve_order(items: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    items
        .iter()
        .filter(|s| seen.insert(s.as_str()))
        .cloned()
        .collect()
}

pub fn default_sans(tlds: &[String]) -> Vec<String> {
    let mut sans = vec!["localhost".to_string(), "phpmyadmin.localhost".to_string()];
    sans.extend(
        routable_tlds(tlds)
            .into_iter()
            .map(|tld| format!("phpmyadmin.{tld}")),
    );
    sans.push("127.0.0.1".to_string());
    sans.push("::1".to_string());
    dedup_preserve_order(&sans)
}

/// A SAN must be a host name, a `*.` wildcard over one, or a parseable IP address — anything
/// else could never have ended up embedded in a certificate StackPort issued.
fn valid_san(san: &str) -> AppResult<()> {
    let ok = san.parse::<IpAddr>().is_ok()
        || valid_hostname(san)
        || san.strip_prefix("*.").is_some_and(valid_hostname);
    if ok {
        Ok(())
    } else {
        Err(AppError::invalid(msg!(
            "Geçersiz alan adı: {san}",
            "Invalid host name: {san}"
        )))
    }
}

/// `symlink_metadata` (not `metadata`) so a symlink itself is seen, not whatever it points at —
/// a certificate directory must never be one, or writes would land wherever it points.
fn is_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

/// `_default`, or a lower-case host name — never anything that could leave `ssl/sites/`.
pub fn valid_cert_name(name: &str) -> bool {
    if name == DEFAULT_CERT {
        return true;
    }
    !name.is_empty()
        && name.len() <= 253
        && !name.starts_with('.')
        && !name.contains("..")
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
}

pub fn issue(paths: &Paths, name: &str, sans: &[String]) -> AppResult<()> {
    issue_for_days(paths, name, sans, LEAF_VALID_DAYS)
}

/// **The three files are one set; the meta is not.** `key.pem`, `leaf.pem` and `cert.pem` are
/// written into a staging directory in full and then published together
/// ([`crate::ssl::ca::publish_set`]), so a nginx reload can never read a new key against the
/// old certificate. `issued.json` is written **afterwards**, on its own: a crash between the
/// two leaves a consistent certificate set with no meta, which [`ensure`] reads as "not issued
/// yet" and issues again. Folding the meta into the published set would take that away — the
/// crash would then leave a meta that says a set is current when only part of it was written.
pub(crate) fn issue_for_days(
    paths: &Paths,
    name: &str,
    sans: &[String],
    days: i64,
) -> AppResult<()> {
    if !valid_cert_name(name) {
        return Err(AppError::invalid(msg!(
            "Geçersiz sertifika adı: {name}",
            "Invalid certificate name: {name}"
        )));
    }
    for san in sans {
        valid_san(san)?;
    }
    if is_symlink(&paths.ssl_site_dir(name)) {
        return Err(AppError::invalid(msg!(
            "'{name}' bir sembolik bağlantı, sertifika yazılamaz",
            "'{name}' is a symbolic link, the certificate cannot be written"
        )));
    }
    let sans = dedup_preserve_order(sans);
    let Some(primary) = sans.first() else {
        return Err(AppError::invalid(msg!(
            "Sertifika için en az bir alan adı gerekli",
            "A certificate needs at least one host name"
        )));
    };
    let ca_pem = fsx::read_string(&paths.ssl_ca_cert())?;
    let ca_key = KeyPair::from_pem(&fsx::read_string(&paths.ssl_ca_key())?).map_err(|e| {
        ssl_error(
            msg!("CA anahtarı okunamadı", "The CA key could not be read"),
            e,
        )
    })?;
    // `Issuer::from_ca_cert_pem` performs no such check itself and signs happily with whatever
    // key it is given — a crossed pair would sign a leaf that fails verification forever.
    if !key_matches_cert(&ca_key, &ca_pem)? {
        return Err(AppError::new(
            ErrorKind::ConfigInvalid,
            msg!(
                "CA anahtarı ve sertifikası birbiriyle eşleşmiyor",
                "The CA key and its certificate do not match"
            ),
        )
        .hint(msg!(
            "SSL sayfasından CA'yı yeniden üret",
            "Regenerate the CA on the SSL page"
        )));
    }
    let issuer = Issuer::from_ca_cert_pem(&ca_pem, ca_key).map_err(|e| {
        ssl_error(
            msg!(
                "CA sertifikası okunamadı",
                "The CA certificate could not be read"
            ),
            e,
        )
    })?;

    let mut params = CertificateParams::new(sans.clone()).map_err(|e| {
        ssl_error(
            msg!(
                "Sertifika alan adları geçersiz",
                "The host names of the certificate are not valid"
            ),
            e,
        )
    })?;
    (params.not_before, params.not_after) = validity(days);
    params
        .distinguished_name
        .push(DnType::CommonName, primary.as_str());
    params.use_authority_key_identifier_extension = true;
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let key = KeyPair::generate().map_err(|e| {
        ssl_error(
            msg!(
                "Sertifika anahtarı üretilemedi",
                "The key of the certificate could not be created"
            ),
            e,
        )
    })?;
    let cert = params.signed_by(&key, &issuer).map_err(|e| {
        ssl_error(
            msg!(
                "Sertifika imzalanamadı",
                "The certificate could not be signed"
            ),
            e,
        )
    })?;

    let dir = paths.ssl_site_dir(name);
    std::fs::create_dir_all(&dir).map_err(|e| {
        AppError::io(
            msg!(
                "Sertifika klasörü oluşturulamadı",
                "The certificate folder could not be created"
            ),
            e,
        )
    })?;
    let leaf_pem = cert.pem();
    // Staged with their final modes, then renamed into place as one set. The staging directory
    // goes away however this function leaves, including the error path between the renames.
    let staging = Staging::new(&dir)?;
    fsx::write_atomic_with_mode(
        &staging.path().join("key.pem"),
        key.serialize_pem().as_bytes(),
        0o600,
    )?;
    fsx::write_atomic_with_mode(&staging.path().join("leaf.pem"), leaf_pem.as_bytes(), 0o644)?;
    fsx::write_atomic_with_mode(
        &staging.path().join("cert.pem"),
        format!("{leaf_pem}{ca_pem}").as_bytes(),
        0o644,
    )?;
    publish_set(
        staging.path(),
        &[
            ("key.pem", &paths.ssl_site_key(name)),
            ("leaf.pem", &paths.ssl_site_leaf(name)),
            ("cert.pem", &paths.ssl_site_cert(name)),
        ],
        None,
    )?;
    let meta = IssuedMeta {
        // From the CA text already in hand (the one actually used to sign, above) — not a
        // fresh disk read, which a regeneration racing with this call could have replaced.
        ca_fingerprint: fingerprint_from_pem(&ca_pem)?,
        sans: sans.clone(),
    };
    // Written last: a crash before this line leaves no meta, so `ensure` issues again.
    fsx::write_atomic_with_mode(
        &paths.ssl_site_meta(name),
        serde_json::to_string_pretty(&meta)?.as_bytes(),
        0o644,
    )?;
    Ok(())
}

/// The four freshness questions `ensure` asks, next door (addendum A7).
#[path = "leaf_freshness.rs"]
mod freshness;
use freshness::up_to_date;

/// Issues `name` when it is missing, close to expiry, issued for other names or signed by a
/// CA that is no longer the current one. `true` = a new certificate was written (nginx needs
/// a reload).
pub fn ensure(paths: &Paths, name: &str, sans: &[String]) -> AppResult<bool> {
    if up_to_date(paths, name, sans) {
        return Ok(false);
    }
    issue(paths, name, sans)?;
    Ok(true)
}

/// What `ensure_default` actually did, so a caller can tell "created the CA" apart from
/// "reissued the default certificate" instead of a single collapsed bool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnsureOutcome {
    pub ca_created: bool,
    pub leaf_issued: bool,
}

impl EnsureOutcome {
    pub fn changed(&self) -> bool {
        self.ca_created || self.leaf_issued
    }
}

/// The CA plus the `_default` certificate.
pub fn ensure_default(paths: &Paths, tlds: &[String]) -> AppResult<EnsureOutcome> {
    let ca_created = ensure_ca(paths)?;
    let leaf_issued = ensure(paths, DEFAULT_CERT, &default_sans(tlds))?;
    Ok(EnsureOutcome {
        ca_created,
        leaf_issued,
    })
}

#[cfg(test)]
#[path = "leaf_store_tests.rs"]
mod store_tests;
#[cfg(test)]
#[path = "leaf_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "leaf_write_tests.rs"]
mod write_tests;

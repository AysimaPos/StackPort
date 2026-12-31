//! StackPort's local certificate authority: one ECDSA P-256 root under `ssl/ca/`.
use std::net::IpAddr;
use std::path::Path;

use rcgen::{
    BasicConstraints, CertificateParams, DnType, IsCa, KeyPair, KeyUsagePurpose, PublicKeyData,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};
use x509_parser::extensions::GeneralName;
use x509_parser::pem::parse_x509_pem;

use crate::core::errors::{AppError, AppResult};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::core::text::{msg, Text};

/// The staging directory and the all-or-nothing publish live next door (CLAUDE.md §4.1) and
/// are re-exported here: `ssl::ca::{Staging, publish_set}` stay the paths `ssl::leaf` uses.
#[path = "ca_publish.rs"]
mod publish;
pub(crate) use publish::*;

pub const CA_COMMON_NAME: &str = "StackPort Local CA";
pub(crate) const CA_ORGANIZATION: &str = "StackPort";
const CA_VALID_DAYS: i64 = 3650;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CertInfo {
    pub subject: String,
    /// RFC 3339, UTC.
    pub not_after: String,
    pub days_left: i64,
    /// SHA-256 of the DER bytes, upper-case hex without separators — the form
    /// `security find-certificate -Z` prints and `delete-certificate -Z` takes.
    pub fingerprint: String,
    pub sans: Vec<String>,
}

pub(crate) fn ssl_error(message: Text, cause: impl std::fmt::Display) -> AppError {
    AppError::internal(message).details(cause.to_string())
}

/// Backdated by a day so a clock that is a little behind does not see "not yet valid"; the
/// span from `not_before` to `not_after` is exactly `days` long.
pub(crate) fn validity(days: i64) -> (OffsetDateTime, OffsetDateTime) {
    let not_before = OffsetDateTime::now_utc() - Duration::days(1);
    (not_before, not_before + Duration::days(days))
}

pub fn generate_ca(paths: &Paths) -> AppResult<()> {
    let mut params = CertificateParams::new(Vec::<String>::new()).map_err(|e| {
        ssl_error(
            msg!(
                "CA parametreleri oluşturulamadı",
                "The CA parameters could not be created"
            ),
            e,
        )
    })?;
    (params.not_before, params.not_after) = validity(CA_VALID_DAYS);
    // pathlen:0 — this CA only ever signs leaf certificates.
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params
        .distinguished_name
        .push(DnType::CommonName, CA_COMMON_NAME);
    params
        .distinguished_name
        .push(DnType::OrganizationName, CA_ORGANIZATION);
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let key = KeyPair::generate().map_err(|e| {
        ssl_error(
            msg!("CA anahtarı üretilemedi", "The CA key could not be created"),
            e,
        )
    })?;
    let cert = params.self_signed(&key).map_err(|e| {
        ssl_error(
            msg!(
                "CA sertifikası üretilemedi",
                "The CA certificate could not be created"
            ),
            e,
        )
    })?;
    let dir = paths.ssl_ca_dir();
    std::fs::create_dir_all(&dir).map_err(|e| {
        AppError::io(
            msg!(
                "CA klasörü oluşturulamadı",
                "The CA folder could not be created"
            ),
            e,
        )
    })?;
    // The key and the certificate are a pair: published together, so `ca_usable` (and every
    // `Issuer::from_ca_cert_pem`) can never find a new key next to the old certificate, which
    // is what `ensure_ca` would otherwise have to repair by regenerating everything again.
    let staging = Staging::new(&dir)?;
    let (key_name, cert_name) = ("stackport-ca.key", "stackport-ca.pem");
    fsx::write_atomic_with_mode(
        &staging.path().join(key_name),
        key.serialize_pem().as_bytes(),
        0o600,
    )?;
    fsx::write_atomic_with_mode(
        &staging.path().join(cert_name),
        cert.pem().as_bytes(),
        0o644,
    )?;
    publish_set(
        staging.path(),
        &[
            (key_name, &paths.ssl_ca_key()),
            (cert_name, &paths.ssl_ca_cert()),
        ],
        None,
    )
}

/// Shared PEM-armor decoding step: every fingerprint/pairing check below starts here.
fn parse_pem_bytes(bytes: &[u8]) -> AppResult<(&[u8], x509_parser::pem::Pem)> {
    parse_x509_pem(bytes).map_err(|e| {
        ssl_error(
            msg!(
                "Sertifika çözümlenemedi",
                "The certificate could not be parsed"
            ),
            e,
        )
    })
}

/// The one way StackPort spells a certificate's fingerprint: SHA-256 of its DER bytes as
/// upper-case hex without separators — exactly what `security find-certificate -Z` prints and
/// what `delete-certificate -Z` takes.
pub(crate) fn fingerprint_of_der(der: &[u8]) -> String {
    hex::encode_upper(Sha256::digest(der))
}

/// SHA-256 of the first PEM block's DER bytes, upper-case hex without separators.
pub(crate) fn fingerprint_from_pem(pem_text: &str) -> AppResult<String> {
    let (_, pem) = parse_pem_bytes(pem_text.as_bytes())?;
    Ok(fingerprint_of_der(&pem.contents))
}

/// The fingerprints of the first two concatenated PEM blocks, in order. A `cert.pem` chain file
/// is always exactly leaf + CA, so this is what `leaf::up_to_date` checks it against, instead of
/// trusting that the file on disk still contains what was written.
pub(crate) fn chain_fingerprints(pem_text: &str) -> AppResult<(String, String)> {
    let (rest, first) = parse_pem_bytes(pem_text.as_bytes())?;
    let (_, second) = parse_pem_bytes(rest)?;
    Ok((
        fingerprint_of_der(&first.contents),
        fingerprint_of_der(&second.contents),
    ))
}

/// `true` when `key`'s public key matches the certificate embedded in `cert_pem` — i.e. they
/// are genuinely a pair, not two files a crash mid-regeneration (or two racing calls) left
/// mismatched. `Issuer::from_ca_cert_pem` performs no such check itself and signs happily with
/// whatever key it is given.
pub(crate) fn key_matches_cert(key: &KeyPair, cert_pem: &str) -> AppResult<bool> {
    let (_, pem) = parse_pem_bytes(cert_pem.as_bytes())?;
    let cert = pem.parse_x509().map_err(|e| {
        ssl_error(
            msg!(
                "Sertifika çözümlenemedi",
                "The certificate could not be parsed"
            ),
            e,
        )
    })?;
    Ok(key.subject_public_key_info().as_slice() == cert.public_key().raw)
}

fn ca_usable(paths: &Paths) -> bool {
    let Ok(key_pem) = fsx::read_string(&paths.ssl_ca_key()) else {
        return false;
    };
    let Ok(key) = KeyPair::from_pem(&key_pem) else {
        return false;
    };
    let Ok(cert_pem) = fsx::read_string(&paths.ssl_ca_cert()) else {
        return false;
    };
    key_matches_cert(&key, &cert_pem).unwrap_or(false)
}

/// `true` when a CA had to be created (none yet, or the files on disk are unusable).
pub fn ensure_ca(paths: &Paths) -> AppResult<bool> {
    if ca_usable(paths) {
        return Ok(false);
    }
    if paths.ssl_ca_cert().exists() || paths.ssl_ca_key().exists() {
        log::warn!("ssl: the CA on disk is unusable; generating a new one");
    }
    generate_ca(paths)?;
    Ok(true)
}

fn ip_from_bytes(bytes: &[u8]) -> Option<String> {
    match bytes.len() {
        4 => <[u8; 4]>::try_from(bytes)
            .ok()
            .map(|b| IpAddr::from(b).to_string()),
        16 => <[u8; 16]>::try_from(bytes)
            .ok()
            .map(|b| IpAddr::from(b).to_string()),
        _ => None,
    }
}

/// RFC 3339 for a Unix timestamp; an error (not an empty string) when it is out of chrono's
/// representable range, so a malformed certificate never reads back as an oddly-empty date.
fn rfc3339(timestamp: i64) -> AppResult<String> {
    chrono::DateTime::from_timestamp(timestamp, 0)
        .map(|t| t.to_rfc3339())
        .ok_or_else(|| {
            ssl_error(
                msg!(
                    "Sertifika geçerlilik tarihi okunamadı",
                    "The expiry date of the certificate could not be read"
                ),
                "not_after out of range",
            )
        })
}

pub fn read_cert_info(pem_path: &Path) -> AppResult<CertInfo> {
    let bytes = std::fs::read(pem_path).map_err(|e| {
        AppError::io(
            msg!("Sertifika okunamadı", "The certificate could not be read"),
            e,
        )
    })?;
    let (_, pem) = parse_pem_bytes(&bytes)?;
    let cert = pem.parse_x509().map_err(|e| {
        ssl_error(
            msg!(
                "Sertifika çözümlenemedi",
                "The certificate could not be parsed"
            ),
            e,
        )
    })?;
    let not_after = cert.validity().not_after.timestamp();
    let sans = match cert.subject_alternative_name() {
        Ok(Some(ext)) => ext
            .value
            .general_names
            .iter()
            .filter_map(|name| match name {
                GeneralName::DNSName(dns) => Some((*dns).to_string()),
                GeneralName::IPAddress(ip) => ip_from_bytes(ip),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    Ok(CertInfo {
        subject: cert.subject().to_string(),
        not_after: rfc3339(not_after)?,
        days_left: (not_after - chrono::Utc::now().timestamp()).div_euclid(86_400),
        fingerprint: fingerprint_of_der(&pem.contents),
        sans,
    })
}

#[cfg(test)]
#[path = "ca_tests.rs"]
mod tests;

//! "Is the certificate on disk still the right one?" — the four questions `ensure` asks before
//! it decides to reissue: the SAN list, the expiry, the key/certificate pair and the chain back
//! to the current CA. A pure split out of `leaf.rs` (addendum A7), which keeps the issuing.
use rcgen::KeyPair;

use super::{IssuedMeta, RENEW_BEFORE_DAYS};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::ssl::ca::{chain_fingerprints, fingerprint_from_pem, key_matches_cert, read_cert_info};

/// Order-insensitive, duplicate-insensitive comparison — a TLD list that only got reordered
/// (or a caller passing the same SAN twice) must not look like a change.
fn same_sans(a: &[String], b: &[String]) -> bool {
    let sort = |items: &[String]| {
        let mut v = items.to_vec();
        v.sort();
        v.dedup();
        v
    };
    sort(a) == sort(b)
}

/// `cert.pem` really is `leaf.pem` followed by the current CA, and `key.pem` really is
/// `leaf.pem`'s key — guards against a crash mid-write, a stray hand-edited file, or a symlink
/// swap, not just "the files exist".
fn chain_is_consistent(paths: &Paths, name: &str, leaf_pem: &str, ca_fingerprint: &str) -> bool {
    let Ok(leaf_fp) = fingerprint_from_pem(leaf_pem) else {
        return false;
    };
    let Ok(cert_text) = fsx::read_string(&paths.ssl_site_cert(name)) else {
        return false;
    };
    let Ok((chain_leaf_fp, chain_ca_fp)) = chain_fingerprints(&cert_text) else {
        return false;
    };
    if chain_leaf_fp != leaf_fp || chain_ca_fp != ca_fingerprint {
        return false;
    }
    let Ok(key_pem) = fsx::read_string(&paths.ssl_site_key(name)) else {
        return false;
    };
    let Ok(key) = KeyPair::from_pem(&key_pem) else {
        return false;
    };
    key_matches_cert(&key, leaf_pem).unwrap_or(false)
}

pub(super) fn up_to_date(paths: &Paths, name: &str, sans: &[String]) -> bool {
    if !paths.ssl_site_cert(name).is_file() || !paths.ssl_site_key(name).is_file() {
        return false;
    }
    let Some(meta) = fsx::read_string(&paths.ssl_site_meta(name))
        .ok()
        .and_then(|text| serde_json::from_str::<IssuedMeta>(&text).ok())
    else {
        return false;
    };
    let (Ok(ca), Ok(leaf), Ok(leaf_pem)) = (
        read_cert_info(&paths.ssl_ca_cert()),
        read_cert_info(&paths.ssl_site_leaf(name)),
        fsx::read_string(&paths.ssl_site_leaf(name)),
    ) else {
        return false;
    };
    // The SANs actually embedded in `leaf.pem` decide this, not `issued.json`'s copy: a
    // hand-edited (or otherwise stale) meta file must never be able to mask a certificate that
    // does not really cover what was requested.
    same_sans(&leaf.sans, sans)
        && meta.ca_fingerprint == ca.fingerprint
        && leaf.days_left >= RENEW_BEFORE_DAYS
        && chain_is_consistent(paths, name, &leaf_pem, &ca.fingerprint)
}

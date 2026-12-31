//! Tests for [`super::ca`]: the ten-year root, the fingerprint spellings, the pairing check and
//! the all-or-nothing publish every certificate set goes through.
//!
//! In a file of their own (CLAUDE.md §4.1): `publish_set` and its staging guard pushed the
//! module past the size limit with the tests inline.
use super::*;
use std::os::unix::fs::PermissionsExt;
use x509_parser::pem::parse_x509_pem;

fn root() -> (tempfile::TempDir, Paths) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    (tmp, paths)
}

fn mode(path: &std::path::Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn generates_a_ten_year_p256_ca_with_a_private_key_only_the_user_can_read() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    assert_eq!(mode(&paths.ssl_ca_key()), 0o600);
    assert_eq!(mode(&paths.ssl_ca_cert()), 0o644);
    let info = read_cert_info(&paths.ssl_ca_cert()).unwrap();
    assert!(
        info.subject.contains("CN=StackPort Local CA"),
        "{}",
        info.subject
    );
    assert!(info.subject.contains("O=StackPort"), "{}", info.subject);
    assert!(
        (3647..=3649).contains(&info.days_left),
        "{}",
        info.days_left
    );
    assert_eq!(info.fingerprint.len(), 64);
    assert!(info
        .fingerprint
        .chars()
        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase()));
    assert!(info.not_after.contains('T'), "RFC 3339: {}", info.not_after);

    let bytes = std::fs::read(paths.ssl_ca_cert()).unwrap();
    let (_, pem) = parse_x509_pem(&bytes).unwrap();
    let cert = pem.parse_x509().unwrap();
    let constraints = cert.basic_constraints().unwrap().unwrap().value;
    assert!(constraints.ca);
    assert_eq!(constraints.path_len_constraint, Some(0));
    let usage = cert.key_usage().unwrap().unwrap().value;
    assert!(usage.key_cert_sign() && usage.crl_sign());
    assert!(std::fs::read_to_string(paths.ssl_ca_key())
        .unwrap()
        .contains("PRIVATE KEY"));
}

#[test]
fn ensure_creates_once_keeps_a_good_ca_and_replaces_a_broken_one() {
    let (_tmp, paths) = root();
    assert!(ensure_ca(&paths).unwrap());
    let first = read_cert_info(&paths.ssl_ca_cert()).unwrap().fingerprint;
    assert!(!ensure_ca(&paths).unwrap());
    assert_eq!(
        read_cert_info(&paths.ssl_ca_cert()).unwrap().fingerprint,
        first
    );
    std::fs::write(paths.ssl_ca_key(), "not a key").unwrap();
    assert!(ensure_ca(&paths).unwrap(), "an unusable key means a new CA");
    assert_ne!(
        read_cert_info(&paths.ssl_ca_cert()).unwrap().fingerprint,
        first
    );
    std::fs::remove_file(paths.ssl_ca_cert()).unwrap();
    assert!(ensure_ca(&paths).unwrap(), "a missing certificate too");
}

#[test]
fn reading_a_missing_or_garbage_certificate_is_an_error() {
    let (tmp, _paths) = root();
    assert!(read_cert_info(&tmp.path().join("nope.pem")).is_err());
    std::fs::write(tmp.path().join("junk.pem"), "junk").unwrap();
    assert!(read_cert_info(&tmp.path().join("junk.pem")).is_err());
}

#[test]
fn an_out_of_range_not_after_is_an_error_not_an_empty_string() {
    assert!(rfc3339(i64::MAX).is_err());
}

#[test]
fn validity_spans_exactly_the_requested_number_of_days() {
    let (not_before, not_after) = validity(10);
    assert_eq!(not_after - not_before, Duration::days(10));
}

#[test]
fn ensure_ca_regenerates_when_the_key_and_certificate_are_not_a_pair() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    let cert_a = std::fs::read_to_string(paths.ssl_ca_cert()).unwrap();
    generate_ca(&paths).unwrap(); // key B + cert B now on disk
    std::fs::write(paths.ssl_ca_cert(), &cert_a).unwrap(); // A's cert next to B's key
    assert!(
        ensure_ca(&paths).unwrap(),
        "a crossed key/cert pair must be treated as unusable"
    );
    assert!(
        !ensure_ca(&paths).unwrap(),
        "the freshly generated pair must itself be usable"
    );
}

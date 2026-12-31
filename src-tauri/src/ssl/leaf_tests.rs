use super::*;
use crate::ssl::ca::{generate_ca, read_cert_info};
use std::os::unix::fs::PermissionsExt;
use x509_parser::pem::parse_x509_pem;

pub(super) fn root() -> (tempfile::TempDir, Paths) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    (tmp, paths)
}

pub(super) fn sans() -> Vec<String> {
    [
        "acmestore.test",
        "*.acmestore.test",
        "pos.test",
        "127.0.0.1",
        "::1",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

pub(super) fn pem_blocks(path: &std::path::Path) -> usize {
    std::fs::read_to_string(path)
        .unwrap()
        .matches("-----BEGIN CERTIFICATE-----")
        .count()
}

#[test]
fn default_sans_cover_localhost_phpmyadmin_every_tld_and_the_loopback_addresses() {
    assert_eq!(
        default_sans(&["test".into(), "localhost".into(), "localdev".into()]),
        [
            "localhost",
            "phpmyadmin.localhost",
            "phpmyadmin.test",
            "phpmyadmin.localdev",
            "127.0.0.1",
            "::1"
        ]
    );
}

#[test]
fn certificate_names_cannot_escape_the_sites_directory() {
    for good in ["_default", "acmestore.test", "a-b.c.test"] {
        assert!(valid_cert_name(good), "{good}");
    }
    for bad in ["", "..", "../ca", "a/b", "a b", "UPPER.test", ".hidden"] {
        assert!(!valid_cert_name(bad), "{bad}");
    }
}

fn mode(path: &std::path::Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn issues_a_398_day_server_certificate_signed_by_the_ca() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    issue(&paths, "acmestore.test", &sans()).unwrap();

    let info = read_cert_info(&paths.ssl_site_leaf("acmestore.test")).unwrap();
    assert_eq!(info.sans, sans());
    assert!(
        info.subject.contains("CN=acmestore.test"),
        "{}",
        info.subject
    );
    assert!((395..=397).contains(&info.days_left), "{}", info.days_left);

    let bytes = std::fs::read(paths.ssl_site_leaf("acmestore.test")).unwrap();
    let (_, pem) = parse_x509_pem(&bytes).unwrap();
    let cert = pem.parse_x509().unwrap();
    assert!(
        cert.extended_key_usage()
            .unwrap()
            .unwrap()
            .value
            .server_auth
    );
    assert!(cert.key_usage().unwrap().unwrap().value.digital_signature());
    assert!(cert.issuer().to_string().contains("CN=StackPort Local CA"));
    assert!(!cert.is_ca());

    assert_eq!(
        pem_blocks(&paths.ssl_site_cert("acmestore.test")),
        2,
        "leaf + CA for nginx"
    );
    assert_eq!(pem_blocks(&paths.ssl_site_leaf("acmestore.test")), 1);
    assert_eq!(mode(&paths.ssl_site_key("acmestore.test")), 0o600);
    assert_eq!(mode(&paths.ssl_site_cert("acmestore.test")), 0o644);
    assert_eq!(mode(&paths.ssl_site_leaf("acmestore.test")), 0o644);
    assert_eq!(mode(&paths.ssl_site_meta("acmestore.test")), 0o644);
}

#[test]
fn cert_pem_chain_is_byte_identical_to_leaf_plus_current_ca() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    issue(&paths, "acmestore.test", &sans()).unwrap();
    let chain = std::fs::read_to_string(paths.ssl_site_cert("acmestore.test")).unwrap();
    let leaf = std::fs::read_to_string(paths.ssl_site_leaf("acmestore.test")).unwrap();
    let ca = std::fs::read_to_string(paths.ssl_ca_cert()).unwrap();
    assert_eq!(chain, format!("{leaf}{ca}"));
}

#[test]
fn the_leaf_carries_an_authority_key_identifier() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    issue(&paths, "acmestore.test", &sans()).unwrap();
    let bytes = std::fs::read(paths.ssl_site_leaf("acmestore.test")).unwrap();
    let (_, pem) = parse_x509_pem(&bytes).unwrap();
    let cert = pem.parse_x509().unwrap();
    assert!(cert.iter_extensions().any(|e| matches!(
        e.parsed_extension(),
        x509_parser::extensions::ParsedExtension::AuthorityKeyIdentifier(_)
    )));
}

#[test]
fn issue_deduplicates_sans_while_keeping_the_first_as_the_common_name() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    let dupped = vec![
        "acmestore.test".to_string(),
        "pos.test".to_string(),
        "acmestore.test".to_string(),
    ];
    issue(&paths, "acmestore.test", &dupped).unwrap();
    let info = read_cert_info(&paths.ssl_site_leaf("acmestore.test")).unwrap();
    assert_eq!(info.sans, ["acmestore.test", "pos.test"]);
    assert!(
        info.subject.contains("CN=acmestore.test"),
        "{}",
        info.subject
    );
}

#[test]
fn default_sans_never_duplicates_a_repeated_tld() {
    let sans = default_sans(&["test".into(), "test".into()]);
    assert_eq!(sans.iter().filter(|s| *s == "phpmyadmin.test").count(), 1);
}

#[test]
fn every_san_must_be_a_host_name_a_wildcard_or_an_ip_address() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    for bad in ["bad name", "a.*.test", ""] {
        assert!(
            issue(&paths, "acmestore.test", &[bad.to_string()]).is_err(),
            "{bad}"
        );
    }
    assert!(!paths.ssl_site_dir("acmestore.test").exists());
}

/// macOS's own TLS policy (read-only; the CA is handed over with `-r`, no keychain involved).
#[test]
fn the_leaf_passes_the_macos_tls_policy_for_its_names_only() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    issue(&paths, "acmestore.test", &sans()).unwrap();
    let verify = |name: &str| {
        std::process::Command::new("/usr/bin/security")
            .args(["verify-cert", "-c"])
            .arg(paths.ssl_site_leaf("acmestore.test"))
            .arg("-r")
            .arg(paths.ssl_ca_cert())
            .args(["-p", "ssl", "-n", name])
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(verify("acmestore.test"));
    assert!(verify("api.acmestore.test"), "wildcard");
    assert!(verify("pos.test"), "alias");
    assert!(!verify("other.test"), "a name it was not issued for");
}

#[test]
fn ensure_default_creates_the_ca_and_the_default_certificate_in_one_go() {
    let (_tmp, paths) = root();
    let outcome = ensure_default(&paths, &["test".into()]).unwrap();
    assert!(outcome.ca_created && outcome.leaf_issued);
    assert!(paths.ssl_ca_cert().is_file());
    let info = read_cert_info(&paths.ssl_site_leaf(DEFAULT_CERT)).unwrap();
    assert!(info.sans.contains(&"phpmyadmin.test".to_string()));

    let unchanged = ensure_default(&paths, &["test".into()]).unwrap();
    assert!(!unchanged.changed());

    let tld_added = ensure_default(&paths, &["test".into(), "localdev".into()]).unwrap();
    assert!(
        tld_added.leaf_issued && !tld_added.ca_created,
        "a new TLD changes the SANs but not the CA"
    );
}

#[test]
fn issue_refuses_to_sign_when_the_ca_key_and_certificate_are_not_a_pair() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    let cert_a = std::fs::read_to_string(paths.ssl_ca_cert()).unwrap();
    generate_ca(&paths).unwrap(); // key B + cert B now on disk
    std::fs::write(paths.ssl_ca_cert(), &cert_a).unwrap(); // A's cert next to B's key

    let err = issue(&paths, "acmestore.test", &sans()).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert!(
        !paths.ssl_site_dir("acmestore.test").exists(),
        "a mismatched CA pair must not sign or write anything"
    );
}

#[test]
fn bad_input_is_refused_before_anything_is_written() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    assert!(issue(&paths, "../ca", &sans()).is_err());
    assert!(issue(&paths, "acmestore.test", &[]).is_err());
    assert!(!paths
        .ssl_sites_dir()
        .join("..")
        .join("ca")
        .join("cert.pem")
        .exists());
}

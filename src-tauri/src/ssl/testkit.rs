//! Test-only builders for what `security find-certificate -a -Z -p` prints and for the
//! certificates a label substring match can drag into that listing. Shared by
//! [`super::keychain`]'s tests and [`crate::commands::ssl`]'s, which script the very same
//! command.
use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};

use super::ca::{fingerprint_from_pem, generate_ca, CA_COMMON_NAME, CA_ORGANIZATION};
use crate::core::paths::Paths;

/// A genuine StackPort CA, produced by the very code that writes the real one — the only kind
/// of certificate a keychain listing is allowed to hand back.
pub(crate) fn genuine_ca() -> String {
    let tmp = tempfile::tempdir().expect("a temp dir");
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().expect("the StackPort layout");
    generate_ca(&paths).expect("a CA");
    std::fs::read_to_string(paths.ssl_ca_cert()).expect("the CA certificate")
}

/// The fingerprint in StackPort's own spelling, for a PEM a test built.
pub(crate) fn fingerprint(pem: &str) -> String {
    fingerprint_from_pem(pem).expect("a PEM certificate")
}

/// A SHA-1 line is printed between the SHA-256 one and the PEM block; nothing reads it, so a
/// fixed stand-in is enough — it only has to be there.
const SHA1_STANDIN: &str = "0000000000000000000000000000000000000000";

/// One certificate in the shape the real command prints it: `SHA-256 hash:`, `SHA-1 hash:`,
/// then the PEM block.
pub(crate) fn listed(pem: &str) -> String {
    format!(
        "SHA-256 hash: {}\nSHA-1 hash: {SHA1_STANDIN}\n{pem}",
        fingerprint_from_pem(pem).expect("a PEM certificate")
    )
}

/// A whole `-a` listing, certificates in the given order.
pub(crate) fn listing(pems: &[&str]) -> String {
    pems.iter().map(|pem| listed(pem)).collect()
}

/// Same shape, but the printed SHA-256 line is not the certificate's own — the case where
/// `security` and StackPort would disagree about a fingerprint.
pub(crate) fn listed_with_hash(pem: &str, hash: &str) -> String {
    format!("SHA-256 hash: {hash}\nSHA-1 hash: {SHA1_STANDIN}\n{pem}")
}

fn subject(common_name: &str, organization: &str) -> CertificateParams {
    let mut params =
        CertificateParams::new(Vec::<String>::new()).expect("empty SAN list is always valid");
    params
        .distinguished_name
        .push(DnType::CommonName, common_name);
    params
        .distinguished_name
        .push(DnType::OrganizationName, organization);
    params
}

/// A self-signed certificate with the given subject, `CA:TRUE, pathlen:0` — the shape of
/// StackPort's own root, so the only thing a filter can tell apart is the name itself.
pub(crate) fn self_signed_ca(common_name: &str, organization: &str) -> String {
    let mut params = subject(common_name, organization);
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    let key = KeyPair::generate().expect("a P-256 key pair");
    params
        .self_signed(&key)
        .expect("a self-signed certificate")
        .pem()
}

/// `CN=My StackPort Local CA Backup`: a certificate that `find-certificate -c` returns because
/// the match is a case-insensitive substring, and that StackPort must never delete.
pub(crate) fn look_alike_name() -> String {
    self_signed_ca("My StackPort Local CA Backup", CA_ORGANIZATION)
}

/// StackPort's exact common name under somebody else's organization.
pub(crate) fn look_alike_org() -> String {
    self_signed_ca(CA_COMMON_NAME, "Not StackPort")
}

/// StackPort's exact subject, but an end-entity certificate signed by another CA: neither
/// `CA:TRUE` nor self-signed.
pub(crate) fn look_alike_leaf() -> String {
    let issuer_key = KeyPair::generate().expect("a P-256 key pair");
    let mut issuer_params = subject("Somebody Else's CA", "Not StackPort");
    issuer_params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    let issuer_pem = issuer_params
        .self_signed(&issuer_key)
        .expect("a self-signed certificate")
        .pem();
    let issuer = Issuer::from_ca_cert_pem(&issuer_pem, issuer_key).expect("a usable issuer");
    let key = KeyPair::generate().expect("a P-256 key pair");
    subject(CA_COMMON_NAME, CA_ORGANIZATION)
        .signed_by(&key, &issuer)
        .expect("a signed certificate")
        .pem()
}

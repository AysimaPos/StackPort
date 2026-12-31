//! Tests for [`super::keychain`]: what the login-keychain listing is allowed to return, and
//! what may therefore reach `security delete-certificate`.
use super::*;
use crate::process::cmd::fake::{fail, ok, FakeRunner};
use crate::ssl::testkit::{
    fingerprint, genuine_ca, listed_with_hash, listing, look_alike_leaf, look_alike_name,
    look_alike_org,
};
use std::path::Path;

/// A block with the PEM armor but nothing decodable inside it.
const NOT_BASE64: &str =
    "-----BEGIN CERTIFICATE-----\nnot base64 at all!!!\n-----END CERTIFICATE-----\n";
/// Valid base64 ("hello"), so it decodes — and then is not a certificate.
const NOT_A_CERTIFICATE: &str =
    "-----BEGIN CERTIFICATE-----\naGVsbG8=\n-----END CERTIFICATE-----\n";

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn is_trusted_runs_verify_cert_with_leaf_then_ca_and_no_anchor_flag() {
    let fake = FakeRunner::new(vec![ok(""), fail(1, "CSSMERR_TP_NOT_TRUSTED")]);
    let leaf = Path::new("/r/ssl/sites/acmestore.test/leaf.pem");
    let ca = Path::new("/r/ssl/ca/stackport-ca.pem");

    assert!(is_trusted(&fake, leaf, ca, "acmestore.test").unwrap());
    assert!(!is_trusted(&fake, leaf, ca, "acmestore.test").unwrap());

    let calls = fake.calls();
    assert_eq!(calls.len(), 2);
    for call in &calls {
        assert_eq!(call.program, "/usr/bin/security");
        assert_eq!(
            call.args,
            args(&[
                "verify-cert",
                "-c",
                "/r/ssl/sites/acmestore.test/leaf.pem",
                "-c",
                "/r/ssl/ca/stackport-ca.pem",
                "-p",
                "ssl",
                "-n",
                "acmestore.test",
            ])
        );
        assert!(!call.args.iter().any(|a| a == "-r" || a == "-d"));
    }
}

#[test]
fn trust_adds_to_the_login_keychain_in_the_user_domain() {
    let fake = FakeRunner::new(vec![ok("")]);
    let ca = Path::new("/r/ssl/ca/stackport-ca.pem");
    trust(&fake, ca).unwrap();

    let calls = fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].program, "/usr/bin/security");
    let keychain = login_keychain().to_string_lossy().into_owned();
    assert_eq!(
        calls[0].args,
        args(&[
            "add-trusted-cert",
            "-r",
            "trustRoot",
            "-p",
            "ssl",
            "-k",
            keychain.as_str(),
            "/r/ssl/ca/stackport-ca.pem",
        ])
    );
    assert!(!calls[0].args.iter().any(|a| a == "-d"));
}

#[test]
fn a_cancelled_dialog_is_cancelled_and_other_failures_carry_stderr() {
    let fake = FakeRunner::new(vec![
        fail(
            1,
            "SecTrustSettingsSetTrustSettings: The authorization was canceled by the user.",
        ),
        fail(1, "some other failure"),
    ]);
    let ca = Path::new("/r/ssl/ca/stackport-ca.pem");

    let cancelled = trust(&fake, ca).unwrap_err();
    assert_eq!(cancelled.kind, ErrorKind::Cancelled);
    assert_eq!(cancelled.message, "Keychain güven adımı iptal edildi");
    assert!(cancelled.hint.is_some());

    let failed = trust(&fake, ca).unwrap_err();
    assert_eq!(failed.kind, ErrorKind::ProcessFailed);
    assert_eq!(failed.message, "CA keychain'e eklenemedi");
    assert_eq!(failed.details.as_deref(), Some("some other failure"));
}

/// `-c` is a case-insensitive SUBSTRING match on the label, so the listing is a set of
/// candidates: everything that is not StackPort's own self-signed CA has to be filtered out
/// here, or it would end up on `delete-certificate`'s command line.
#[test]
fn only_a_real_stackport_ca_survives_the_listing() {
    let ca = genuine_ca();
    let by_name = look_alike_name();
    let by_org = look_alike_org();
    let leaf = look_alike_leaf();
    let fake = FakeRunner::new(vec![ok(&listing(&[&by_name, &ca, &by_org, &leaf])), ok("")]);

    assert_eq!(
        keychain_fingerprints(&fake).unwrap(),
        vec![fingerprint(&ca)]
    );
    assert_eq!(keychain_fingerprints(&fake).unwrap(), Vec::<String>::new());

    let keychain = login_keychain().to_string_lossy().into_owned();
    assert_eq!(
        fake.calls()[0].args,
        args(&[
            "find-certificate",
            "-c",
            "StackPort Local CA",
            "-a",
            "-Z",
            "-p",
            keychain.as_str(),
        ]),
        "-p is what makes the certificates themselves available to filter on"
    );
}

/// A damaged entry is the keychain's problem, not a reason to stop looking at the rest — and
/// certainly not a reason to fail a regeneration.
#[test]
fn a_block_that_does_not_parse_does_not_hide_the_rest() {
    let first = genuine_ca();
    let second = genuine_ca();
    let stdout = format!(
        "{}{}{}{}",
        listing(&[&first]),
        listed_with_hash(NOT_BASE64, "DEADBEEF"),
        listed_with_hash(NOT_A_CERTIFICATE, "CAFEBABE"),
        listing(&[&second]),
    );
    let fake = FakeRunner::new(vec![ok(&stdout)]);

    assert_eq!(
        keychain_fingerprints(&fake).unwrap(),
        vec![fingerprint(&first), fingerprint(&second)]
    );
}

/// Nothing `security` did not print itself may reach `delete-certificate`: if the two tools
/// ever disagreed about a certificate's fingerprint, StackPort deletes nothing.
#[test]
fn a_fingerprint_the_keychain_did_not_print_is_never_returned() {
    let ca = genuine_ca();
    let fake = FakeRunner::new(vec![ok(&listed_with_hash(&ca, "0123456789ABCDEF"))]);

    assert_eq!(keychain_fingerprints(&fake).unwrap(), Vec::<String>::new());
}

#[test]
fn untrust_deletes_by_fingerprint_with_trust_settings_only_when_present() {
    let ca = genuine_ca();
    let fingerprint = fingerprint(&ca);
    let fake = FakeRunner::new(vec![ok(&listing(&[&ca])), ok("")]);

    untrust(&fake, &fingerprint).unwrap();

    let calls = fake.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].args[0], "find-certificate");
    let keychain = login_keychain().to_string_lossy().into_owned();
    assert_eq!(
        calls[1].args,
        args(&[
            "delete-certificate",
            "-Z",
            fingerprint.as_str(),
            "-t",
            keychain.as_str(),
        ])
    );

    let fake_absent = FakeRunner::new(vec![ok("")]);
    untrust(&fake_absent, &fingerprint).unwrap();
    assert_eq!(fake_absent.calls().len(), 1);
}

/// The whole point of the filter: a certificate the keychain returned because its label
/// *contains* "StackPort Local CA" is not ours, so asking to untrust it deletes nothing.
#[test]
fn untrust_never_deletes_a_look_alike_the_substring_match_dragged_in() {
    let ca = genuine_ca();
    let by_name = look_alike_name();
    let by_org = look_alike_org();

    for look_alike in [&by_name, &by_org] {
        let fake = FakeRunner::new(vec![ok(&listing(&[&by_name, &ca, &by_org]))]);

        untrust(&fake, &fingerprint(look_alike)).unwrap();

        let calls = fake.calls();
        assert_eq!(
            calls.len(),
            1,
            "only the listing; no delete-certificate: {calls:?}"
        );
        assert_eq!(calls[0].args[0], "find-certificate");
    }
}

#[test]
fn untrust_matches_case_insensitively_and_deletes_using_the_parsed_upper_case_form() {
    let ca = genuine_ca();
    let fingerprint = fingerprint(&ca);
    let fake = FakeRunner::new(vec![ok(&listing(&[&ca])), ok("")]);

    untrust(&fake, &fingerprint.to_lowercase()).unwrap();

    let calls = fake.calls();
    assert_eq!(calls.len(), 2);
    let keychain = login_keychain().to_string_lossy().into_owned();
    assert_eq!(
        calls[1].args,
        args(&[
            "delete-certificate",
            "-Z",
            fingerprint.as_str(),
            "-t",
            keychain.as_str(),
        ])
    );
}

#[test]
fn untrust_classifies_a_cancelled_dialog_like_trust() {
    let ca = genuine_ca();
    let fake = FakeRunner::new(vec![ok(&listing(&[&ca])), fail(1, "some other failure")]);

    let failed = untrust(&fake, &fingerprint(&ca)).unwrap_err();

    assert_eq!(failed.kind, ErrorKind::ProcessFailed);
    assert_eq!(failed.message, "CA keychain'den kaldırılamadı");
    assert_eq!(failed.details.as_deref(), Some("some other failure"));
}

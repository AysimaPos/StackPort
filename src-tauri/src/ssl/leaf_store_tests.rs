use super::tests::{root, sans};
use super::*;
use crate::ssl::ca::{generate_ca, read_cert_info};

#[test]
fn issued_json_records_the_fingerprint_of_the_ca_actually_embedded_in_cert_pem() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    issue(&paths, "acmestore.test", &sans()).unwrap();
    let meta: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(paths.ssl_site_meta("acmestore.test")).unwrap(),
    )
    .unwrap();
    let chain = std::fs::read_to_string(paths.ssl_site_cert("acmestore.test")).unwrap();
    let (_, ca_fingerprint_in_chain) = crate::ssl::ca::chain_fingerprints(&chain).unwrap();
    assert_eq!(meta["caFingerprint"], ca_fingerprint_in_chain);
    assert_eq!(meta["sans"], serde_json::json!(sans()));
}

#[test]
fn reordering_the_same_san_list_does_not_trigger_a_reissue() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    assert!(ensure(&paths, "acmestore.test", &sans()).unwrap());
    let mut reordered = sans();
    reordered.reverse();
    assert!(
        !ensure(&paths, "acmestore.test", &reordered).unwrap(),
        "the same SANs in a different order must not reissue"
    );
}

#[test]
fn a_truncated_cert_pem_is_reissued() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    assert!(ensure(&paths, "acmestore.test", &sans()).unwrap());
    let mut chain = std::fs::read_to_string(paths.ssl_site_cert("acmestore.test")).unwrap();
    chain.truncate(chain.len() / 2);
    std::fs::write(paths.ssl_site_cert("acmestore.test"), chain).unwrap();
    assert!(
        ensure(&paths, "acmestore.test", &sans()).unwrap(),
        "a truncated chain file must be reissued"
    );
}

#[test]
fn a_key_that_does_not_match_the_leaf_is_reissued() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    assert!(ensure(&paths, "acmestore.test", &sans()).unwrap());
    let other = KeyPair::generate().unwrap();
    std::fs::write(paths.ssl_site_key("acmestore.test"), other.serialize_pem()).unwrap();
    assert!(
        ensure(&paths, "acmestore.test", &sans()).unwrap(),
        "a key that does not match the leaf must be reissued"
    );
}

#[test]
fn an_already_expired_certificate_is_reissued() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    issue_for_days(&paths, "acmestore.test", &sans(), 0).unwrap();
    assert!(
        read_cert_info(&paths.ssl_site_leaf("acmestore.test"))
            .unwrap()
            .days_left
            < 0
    );
    assert!(ensure(&paths, "acmestore.test", &sans()).unwrap());
    assert!(
        read_cert_info(&paths.ssl_site_leaf("acmestore.test"))
            .unwrap()
            .days_left
            > 390
    );
}

#[test]
fn ensure_reissues_only_when_something_changed() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    assert!(
        ensure(&paths, "acmestore.test", &sans()).unwrap(),
        "first issue"
    );
    let first = read_cert_info(&paths.ssl_site_leaf("acmestore.test"))
        .unwrap()
        .fingerprint;
    assert!(
        !ensure(&paths, "acmestore.test", &sans()).unwrap(),
        "nothing changed"
    );
    assert_eq!(
        read_cert_info(&paths.ssl_site_leaf("acmestore.test"))
            .unwrap()
            .fingerprint,
        first
    );

    let mut more = sans();
    more.push("shop.test".into());
    assert!(
        ensure(&paths, "acmestore.test", &more).unwrap(),
        "SAN list changed"
    );

    generate_ca(&paths).unwrap();
    assert!(
        ensure(&paths, "acmestore.test", &more).unwrap(),
        "issued by a CA that is gone"
    );

    std::fs::remove_file(paths.ssl_site_key("acmestore.test")).unwrap();
    assert!(
        ensure(&paths, "acmestore.test", &more).unwrap(),
        "a file is missing"
    );
}

#[test]
fn a_certificate_close_to_expiry_is_renewed() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    issue_for_days(&paths, "acmestore.test", &sans(), RENEW_BEFORE_DAYS - 1).unwrap();
    assert!(ensure(&paths, "acmestore.test", &sans()).unwrap());
    assert!(
        read_cert_info(&paths.ssl_site_leaf("acmestore.test"))
            .unwrap()
            .days_left
            > 390
    );
}

#[test]
fn a_hand_edited_issued_json_claiming_the_requested_sans_cannot_mask_a_stale_leaf() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    issue(&paths, "acmestore.test", &["acmestore.test".to_string()]).unwrap();

    // The leaf on disk only covers "acmestore.test"; hand-edit issued.json to claim it already
    // covers the wider SAN list about to be requested.
    let meta_path = paths.ssl_site_meta("acmestore.test");
    let mut meta: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&meta_path).unwrap()).unwrap();
    meta["sans"] = serde_json::json!(["acmestore.test", "pos.test"]);
    std::fs::write(&meta_path, serde_json::to_string_pretty(&meta).unwrap()).unwrap();

    assert!(
        ensure(
            &paths,
            "acmestore.test",
            &["acmestore.test".to_string(), "pos.test".to_string()]
        )
        .unwrap(),
        "the leaf itself only covers acmestore.test; a hand-edited meta must not mask that"
    );
}

#[test]
fn a_correct_leaf_is_kept_even_with_a_wrong_meta_sans_list() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    issue(&paths, "acmestore.test", &sans()).unwrap();

    let meta_path = paths.ssl_site_meta("acmestore.test");
    let mut meta: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&meta_path).unwrap()).unwrap();
    meta["sans"] = serde_json::json!(["totally-wrong.test"]);
    std::fs::write(&meta_path, serde_json::to_string_pretty(&meta).unwrap()).unwrap();
    let before = read_cert_info(&paths.ssl_site_leaf("acmestore.test"))
        .unwrap()
        .fingerprint;

    assert!(
        !ensure(&paths, "acmestore.test", &sans()).unwrap(),
        "the leaf's real SANs still match the request; a wrong meta must not force a reissue"
    );
    assert_eq!(
        read_cert_info(&paths.ssl_site_leaf("acmestore.test"))
            .unwrap()
            .fingerprint,
        before
    );
}

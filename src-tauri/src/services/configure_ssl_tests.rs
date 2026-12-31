use super::tests::{ctx, fake_nginx, fake_php};
use super::*;
use crate::ssl::leaf::DEFAULT_CERT;
use std::path::PathBuf;

#[test]
fn configure_all_prepares_the_ca_and_default_certificate_and_renders_https() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    fake_php(&c.paths, "8.4.24");
    fake_nginx(&c.paths);

    configure_all(&c).unwrap();

    assert!(c.paths.ssl_ca_cert().is_file());
    assert!(c.paths.ssl_site_cert(DEFAULT_CERT).is_file());
    assert!(c.paths.ssl_site_key(DEFAULT_CERT).is_file());
    let site =
        std::fs::read_to_string(c.paths.nginx_config_dir().join("sites/00-default.conf")).unwrap();
    assert!(site.contains("ssl_certificate"), "{site}");
}

#[test]
fn a_certificate_failure_keeps_nginx_on_http() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    fake_php(&c.paths, "8.4.24");
    fake_nginx(&c.paths);
    // A regular file where the CA directory belongs makes `ensure_ca`'s
    // `create_dir_all` fail — the shape of failure a corrupted install could produce.
    std::fs::write(c.paths.ssl_ca_dir(), b"not a directory").unwrap();

    configure_all(&c).unwrap();

    let site =
        std::fs::read_to_string(c.paths.nginx_config_dir().join("sites/00-default.conf")).unwrap();
    assert!(
        !site.contains("ssl"),
        "a certificate failure must leave nginx on HTTP only: {site}"
    );
}

#[test]
fn a_new_tld_reissues_the_default_certificate() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    fake_php(&c.paths, "8.4.24");
    fake_nginx(&c.paths);
    configure_all(&c).unwrap();

    c.config
        .update(|cfg| cfg.tlds.push("localdev".into()))
        .unwrap();
    configure_all(&c).unwrap();

    let leaf = crate::ssl::ca::read_cert_info(&c.paths.ssl_site_leaf(DEFAULT_CERT)).unwrap();
    assert!(
        leaf.sans.contains(&"phpmyadmin.localdev".to_string()),
        "{:?}",
        leaf.sans
    );
}

/// A site that asks for HTTPS. Its project folder does not have to exist: `render_all_sites`
/// writes the vhost from the record, and the certificate is minted from the names alone.
fn ssl_site(id: &str, domain: &str) -> crate::sites::model::Site {
    crate::sites::model::Site {
        id: id.into(),
        name: id.into(),
        domain: domain.into(),
        aliases: Vec::new(),
        path: PathBuf::from("/projects").join(id),
        public_path: "public".into(),
        kind: crate::sites::model::SiteKind::Laravel,
        php: Some("8.4".into()),
        ssl: true,
        force_https: false,
        max_body_size: "256m".into(),
        created_at: "2026-09-17T10:00:00+03:00".into(),
    }
}

/// Review forward-look: `ensure_site_certificates` already returned "something was issued", but
/// `configure_all` dropped it — so a pass that really did reissue a certificate looked exactly
/// like one that did nothing, and a nginx that is already running would keep serving the file
/// that had just been replaced. The outcome now carries it to the command layer.
#[test]
fn configure_all_reports_whether_it_issued_a_site_certificate() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    fake_php(&c.paths, "8.4.24");
    fake_nginx(&c.paths);
    crate::sites::store::save(&c.paths, &[ssl_site("shop", "shop.test")]).unwrap();

    let first = configure_all(&c).unwrap();
    assert!(
        first.site_certs_issued,
        "the site had no certificate at all before this pass"
    );
    assert!(c.paths.ssl_site_leaf("shop.test").is_file());

    let second = configure_all(&c).unwrap();
    assert!(
        !second.site_certs_issued,
        "an unchanged pass reissues nothing, so nothing has to be reloaded for it"
    );
}

/// The two passes that cannot issue anything: no site wants SSL, and the site list could not be
/// parsed (there is nothing to renew from, so the pass must not claim a reload either).
#[test]
fn configure_all_reports_no_certificate_without_sites_or_with_an_unreadable_list() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    fake_php(&c.paths, "8.4.24");
    fake_nginx(&c.paths);

    assert!(!configure_all(&c).unwrap().site_certs_issued);

    std::fs::write(c.paths.sites_file(), "{ not json").unwrap();
    assert!(!configure_all(&c).unwrap().site_certs_issued);
}

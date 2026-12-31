use super::*;
use crate::sites::model::{Site, SiteKind};

fn site(id: &str, domain: &str) -> Site {
    Site {
        id: id.into(),
        name: domain.into(),
        domain: domain.into(),
        aliases: Vec::new(),
        path: "/tmp/x".into(),
        public_path: "public".into(),
        kind: SiteKind::Laravel,
        php: Some("8.4".into()),
        ssl: true,
        force_https: true,
        max_body_size: "256m".into(),
        created_at: "2026-09-17T10:00:00+03:00".into(),
    }
}

#[test]
fn slug_and_id_follow_the_domain() {
    assert_eq!(slug("  AcmeStore Shop  "), "acmestore-shop");
    assert_eq!(slug("çok_güzel!!"), "ok-g-zel");
    assert_eq!(slug("---"), "");
    let allowed = vec!["test".to_string(), "localhost".to_string()];
    assert_eq!(site_id("acmestore.test", &allowed, &[]), "acmestore");
    assert_eq!(
        site_id("shop.acmestore.test", &allowed, &[]),
        "shop-acmestore"
    );
    assert_eq!(site_id("api.localhost", &allowed, &[]), "api");
    assert_eq!(
        site_id("acmestore.test", &allowed, &["acmestore".to_string()]),
        "acmestore-2"
    );
    assert_eq!(
        site_id(
            "acmestore.test",
            &allowed,
            &["acmestore".to_string(), "acmestore-2".to_string()]
        ),
        "acmestore-3"
    );
}

#[test]
fn unique_domain_suffixes_the_first_label() {
    let existing = vec![site("shop", "shop.test")];
    assert_eq!(unique_domain("other.test", &existing), "other.test");
    assert_eq!(unique_domain("shop.test", &existing), "shop-2.test");
}

/// One `localhost`, not two: `dns::resolver` owns the constant (it decides which TLDs get a
/// resolver file) and this module re-exports it, so a rename can never leave the site rules
/// allowing a suffix the resolver no longer knows.
#[test]
fn the_built_in_tld_is_the_resolvers_own_constant() {
    assert_eq!(BUILTIN_TLD, crate::dns::resolver::BUILTIN_TLD);
    assert_eq!(BUILTIN_TLD, "localhost");
    let config = crate::core::config::AppConfig {
        tlds: vec!["test".into()],
        ..crate::core::config::AppConfig::default()
    };
    assert!(allowed_tlds(&config).contains(&BUILTIN_TLD.to_string()));
    assert!(reserved_hostnames(&config).contains(&format!("phpmyadmin.{BUILTIN_TLD}")));
}

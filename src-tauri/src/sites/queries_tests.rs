//! The read-only questions: the URLs a site answers on, and the guards that name the sites
//! blocking a PHP uninstall or a TLD removal. They ask about a real site on disk, so they build
//! it with the sites pipeline's own fixture.
use super::*;
use crate::sites::service::add_blocking;
use crate::sites::service::testkit::*;

#[test]
fn urls_follow_the_ports_and_whether_a_certificate_exists() {
    let f = fixture(Some(FAKE_NGINX_OK));
    let site = add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap();
    let config = f.ctx.config.get();

    assert_eq!(site_http_url(&config, &site), "http://shop.test");
    assert_eq!(
        site_https_url(&f.ctx.paths, &config, &site).as_deref(),
        Some("https://shop.test")
    );
    assert_eq!(site_url(&f.ctx.paths, &config, &site), "https://shop.test");

    f.ctx
        .config
        .update(|c| {
            c.ports.http = 8080;
            c.ports.https = 8443;
        })
        .unwrap();
    let config = f.ctx.config.get();
    assert_eq!(site_http_url(&config, &site), "http://shop.test:8080");
    assert_eq!(
        site_https_url(&f.ctx.paths, &config, &site).as_deref(),
        Some("https://shop.test:8443")
    );

    std::fs::remove_dir_all(f.ctx.paths.ssl_site_dir("shop.test")).unwrap();
    assert_eq!(site_https_url(&f.ctx.paths, &config, &site), None);
    assert_eq!(
        site_url(&f.ctx.paths, &config, &site),
        "http://shop.test:8080"
    );
}

#[test]
fn the_guards_name_the_sites_that_block_an_uninstall_or_a_tld_removal() {
    let f = fixture(Some(FAKE_NGINX_OK));
    let mut with_alias = form(&f, "shop.test");
    with_alias.aliases = vec!["shop.localhost".into()];
    let site = add_blocking(&f.ctx, &with_alias).unwrap();
    let sites = vec![site];

    assert_eq!(
        sites_using_series(&sites, "8.4"),
        vec!["shop.test".to_string()]
    );
    assert!(sites_using_series(&sites, "8.3").is_empty());
    assert_eq!(
        sites_using_tld(&sites, "test"),
        vec!["shop.test".to_string()]
    );
    assert_eq!(
        sites_using_tld(&sites, "localhost"),
        vec!["shop.test".to_string()],
        "an alias counts as much as the domain"
    );
    assert!(sites_using_tld(&sites, "localdev").is_empty());

    let err = guard_php_uninstall(&sites, "8.4", false).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::Conflict);
    assert!(err.message.contains("shop.test"), "{}", err.message);
    assert!(err.hint.is_some());
    assert!(
        guard_php_uninstall(&sites, "8.4", true).is_ok(),
        "another 8.4.x is still installed, so nothing breaks"
    );
    assert!(guard_php_uninstall(&sites, "8.3", false).is_ok());
}

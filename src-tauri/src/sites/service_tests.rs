//! Adding and updating a site: what a save writes, what a rejected candidate takes back with
//! it, and what a "saved but not applied" pass still has to say. Removal and the render passes
//! live in `service_removal_tests.rs`, the read-only helpers in `queries_tests.rs`.
use super::testkit::*;
use super::*;

#[test]
fn adding_a_site_persists_it_renders_the_vhost_and_sorts_out_permissions() {
    let f = fixture(Some(FAKE_NGINX_OK));
    let site = add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap();

    assert_eq!(site.id, "shop");
    assert_eq!(store::load(&f.ctx.paths).unwrap().len(), 1);
    assert!(f.ctx.paths.nginx_site_conf("shop").is_file());
    assert!(f.ctx.paths.ssl_site_cert("shop.test").is_file());
    assert!(f.ctx.paths.nginx_site_custom_dir("shop").is_dir());
    for dir in crate::sites::fixes::LARAVEL_CREATE {
        assert!(f.project.join(dir).is_dir(), "{dir}");
    }
    let vhost = std::fs::read_to_string(f.ctx.paths.nginx_site_conf("shop")).unwrap();
    assert!(vhost.contains("server_name shop.test *.shop.test;"));
    assert!(vhost.contains("return 301 https://$host$request_uri;"));
}

#[test]
fn a_rejected_candidate_persists_nothing_and_retires_the_certificate_it_minted() {
    let f = fixture(Some(FAKE_NGINX_BAD));
    let err = add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert!(store::load(&f.ctx.paths).unwrap().is_empty());
    assert!(!f.ctx.paths.nginx_site_conf("shop").exists());
    assert!(!f.ctx.paths.sites_file().exists());
    assert!(
        !f.ctx.paths.ssl_site_dir("shop.test").exists(),
        "no certificate survives for a site that was never saved"
    );
    // The candidate tree had to create the site's include directory so nginx could resolve its
    // `include` line. That one is left on purpose: it is empty StackPort scaffolding and the
    // next `render_all_sites` prunes it because no site claims it — unlike the certificate,
    // which nothing else in the tree ever collects.
    assert!(
        f.ctx.paths.nginx_site_custom_dir("shop").is_dir(),
        "the empty include directory is left for the next render to prune"
    );
    assert!(
        f.ctx
            .paths
            .ssl_site_dir(crate::ssl::leaf::DEFAULT_CERT)
            .is_dir(),
        "the built-in certificate is never a candidate's"
    );
}

#[test]
fn a_rejected_update_retires_the_new_certificate_and_keeps_the_old_one() {
    let f = fixture(Some(FAKE_NGINX_OK));
    let site = add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap();
    f.set_nginx(FAKE_NGINX_BAD);

    let err = update_blocking(&f.ctx, &site.id, &form(&f, "acmestore.test")).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert!(
        !f.ctx.paths.ssl_site_dir("acmestore.test").exists(),
        "a domain that was never saved keeps no certificate"
    );
    assert!(
        f.ctx.paths.ssl_site_cert("shop.test").is_file(),
        "the domain still in sites.json keeps its certificate"
    );
    assert_eq!(store::load(&f.ctx.paths).unwrap()[0].domain, "shop.test");
}

#[test]
fn without_nginx_a_site_is_still_saved_and_rendered_later() {
    let f = fixture(None);
    add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap();
    assert_eq!(store::load(&f.ctx.paths).unwrap().len(), 1);
    assert!(
        !f.ctx.paths.nginx_site_conf("shop").exists(),
        "nothing to render into yet"
    );
}

#[test]
fn a_duplicate_domain_is_refused() {
    let f = fixture(Some(FAKE_NGINX_OK));
    add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap();
    let err = add_blocking(&f.ctx, &form(&f, "SHOP.test")).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::Conflict);
    assert_eq!(store::load(&f.ctx.paths).unwrap().len(), 1);
}

#[test]
fn updating_keeps_the_id_and_retires_the_old_certificate() {
    let f = fixture(Some(FAKE_NGINX_OK));
    let site = add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap();
    assert!(f.ctx.paths.ssl_site_dir("shop.test").is_dir());

    let mut next = form(&f, "acmestore.test");
    next.force_https = false;
    let updated = update_blocking(&f.ctx, &site.id, &next).unwrap();

    assert_eq!(updated.id, "shop", "the id never follows the domain");
    assert_eq!(updated.created_at, site.created_at);
    assert!(f.ctx.paths.ssl_site_dir("acmestore.test").is_dir());
    assert!(!f.ctx.paths.ssl_site_dir("shop.test").exists());
    let vhost = std::fs::read_to_string(f.ctx.paths.nginx_site_conf("shop")).unwrap();
    assert!(vhost.contains("server_name acmestore.test *.acmestore.test;"));
    assert!(!vhost.contains("return 301"));
}

#[test]
fn an_ordinary_update_keeps_the_domain_and_applies_the_new_settings() {
    let f = fixture(Some(FAKE_NGINX_OK));
    let site = add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap();
    assert!(f.ctx.paths.ssl_site_cert("shop.test").is_file());

    let mut next = form(&f, "shop.test");
    next.name = "Shop v2".into();
    next.ssl = false;
    // force_https follows the SSL switch, so asking for it here must not survive validation
    next.force_https = true;
    next.max_body_size = "512m".into();
    let updated = update_blocking(&f.ctx, &site.id, &next).unwrap();

    assert_eq!(updated.id, site.id);
    assert_eq!(updated.created_at, site.created_at);
    assert_eq!(updated.name, "Shop v2");
    assert!(!updated.ssl && !updated.force_https);
    assert!(
        f.ctx.paths.ssl_site_dir("shop.test").is_dir(),
        "the domain did not change, so nothing retires its certificate"
    );
    let vhost = std::fs::read_to_string(f.ctx.paths.nginx_site_conf("shop")).unwrap();
    assert!(vhost.contains("client_max_body_size 512m;"), "{vhost}");
    assert!(
        !vhost.contains("ssl_certificate"),
        "SSL was switched off: {vhost}"
    );
}

#[test]
fn an_unknown_id_is_not_found_and_says_what_to_do_about_it() {
    let f = fixture(Some(FAKE_NGINX_OK));
    for err in [
        remove_blocking(&f.ctx, "nope").unwrap_err(),
        update_blocking(&f.ctx, "nope", &form(&f, "shop.test")).unwrap_err(),
    ] {
        assert_eq!(err.kind, crate::core::errors::ErrorKind::NotFound);
        assert!(err.message.contains("nope"), "{}", err.message);
        assert!(
            err.hint.is_some(),
            "the page's error state needs a way forward"
        );
    }
    assert!(
        !f.ctx.paths.sites_file().exists(),
        "a lookup that found nothing saves nothing"
    );
}

#[test]
fn adding_a_site_fails_and_leaves_a_broken_sites_json_untouched() {
    let f = fixture(Some(FAKE_NGINX_OK));
    add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap();
    let vhost_before = std::fs::read_to_string(f.ctx.paths.nginx_site_conf("shop")).unwrap();
    std::fs::write(f.ctx.paths.sites_file(), "{ not json").unwrap();

    let mut second = form(&f, "blog.test");
    second.name = "Blog".into();
    let err = add_blocking(&f.ctx, &second).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert_eq!(
        std::fs::read_to_string(f.ctx.paths.sites_file()).unwrap(),
        "{ not json",
        "a file we could not parse is never overwritten"
    );
    assert!(!f.ctx.paths.nginx_site_conf("blog").exists());
    assert_eq!(
        std::fs::read_to_string(f.ctx.paths.nginx_site_conf("shop")).unwrap(),
        vhost_before,
        "the site already on disk keeps serving"
    );
    for id in ["blog", "shop"] {
        assert!(update_blocking(&f.ctx, id, &second).is_err());
        assert!(remove_blocking(&f.ctx, id).is_err());
    }
}

#[test]
fn a_site_saved_but_not_applied_says_so_instead_of_looking_like_a_failed_add() {
    let f = fixture(Some(FAKE_NGINX_OK));
    // `configure_all` copies nginx's factory files on its first pass; with them missing from the
    // installation it fails — but only *after* the candidate check (our fake nginx answers ok
    // whatever it is given) and after the atomic save. That is exactly the window where the site
    // is in sites.json and not yet served.
    std::fs::remove_file(f.nginx_dir().join("conf/mime.types")).unwrap();

    let err = add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap_err();

    assert!(
        err.hint
            .as_deref()
            .is_some_and(|h| h.contains("Site kaydedildi ama yapılandırma uygulanamadı")),
        "{:?}",
        err.hint
    );
    assert_eq!(
        store::load(&f.ctx.paths).unwrap().len(),
        1,
        "the save had already gone through, and the message has to admit it"
    );
}

#[test]
fn a_save_that_cannot_be_written_retires_the_certificate_it_minted_and_keeps_the_others() {
    let f = fixture(Some(FAKE_NGINX_OK));
    add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap();

    // The candidate passes `nginx -t`, so the certificate for it is already on disk — and only
    // then does the write fail. A read-only `config/` stands in for the full disk or the stray
    // permission that would do it in real life.
    let config_dir = f.ctx.paths.config();
    crate::core::fsx::set_mode(&config_dir, 0o555).unwrap();
    let err = add_blocking(&f.ctx, &form(&f, "blog.test")).unwrap_err();
    crate::core::fsx::set_mode(&config_dir, 0o755).unwrap();

    assert!(
        err.message.contains("sites.json"),
        "the save is what failed: {}",
        err.message
    );
    assert_eq!(
        store::load(&f.ctx.paths).unwrap().len(),
        1,
        "nothing was added"
    );
    assert!(
        !f.ctx.paths.ssl_site_dir("blog.test").exists(),
        "a certificate for a list that was never written belongs to nobody"
    );
    assert!(
        f.ctx.paths.ssl_site_cert("shop.test").is_file(),
        "the site already in sites.json keeps its certificate"
    );
}

#[test]
fn an_update_saved_but_not_applied_still_retires_the_certificate_of_the_old_domain() {
    let f = fixture(Some(FAKE_NGINX_OK));
    let site = add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap();
    assert!(f.ctx.paths.ssl_site_dir("shop.test").is_dir());

    // The save goes through and the render pass behind it does not: `configure_all` rewrites
    // `config/nginx/nginx.conf`, and that directory is read-only from here on.
    let nginx_conf_dir = f.ctx.paths.nginx_config_dir();
    crate::core::fsx::set_mode(&nginx_conf_dir, 0o555).unwrap();
    let err = update_blocking(&f.ctx, &site.id, &form(&f, "acmestore.test")).unwrap_err();
    crate::core::fsx::set_mode(&nginx_conf_dir, 0o755).unwrap();

    assert!(
        err.hint
            .as_deref()
            .is_some_and(|h| h.contains("yapılandırma uygulanamadı")),
        "{:?}",
        err.hint
    );
    assert_eq!(
        store::load(&f.ctx.paths).unwrap()[0].domain,
        "acmestore.test"
    );
    assert!(
        !f.ctx.paths.ssl_site_dir("shop.test").exists(),
        "the old domain left sites.json, so its certificate goes with it"
    );
}

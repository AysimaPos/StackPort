//! Removing a site — what goes with it, what is never touched — and the passes that run with no
//! form behind them: `configure_all` against a site list it may or may not be able to read.
//! Split from `service_tests.rs`, which keeps the add/update half.
use super::testkit::*;
use super::*;

/// Seeds the two kinds of residue a live site leaves in the StackPort root: verbatim `.env`
/// copies (the project's database password in plain text) and the nginx logs written for it.
fn seed_site_residue(f: &Fixture, id: &str) -> std::path::PathBuf {
    let backups = f.ctx.paths.env_backups_dir(id);
    std::fs::create_dir_all(&backups).unwrap();
    std::fs::write(
        backups.join(".env.bak-20260917-101500"),
        b"DB_PASSWORD=s3cret",
    )
    .unwrap();
    std::fs::create_dir_all(f.ctx.paths.site_log_dir()).unwrap();
    std::fs::write(f.ctx.paths.site_access_log(id), b"GET / 200\n").unwrap();
    std::fs::write(f.ctx.paths.site_error_log(id), b"[error] boom\n").unwrap();
    backups
}

#[test]
fn removing_a_site_takes_only_what_stackport_created() {
    let f = fixture(Some(FAKE_NGINX_OK));
    let site = add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap();
    std::fs::write(f.project.join("IMPORTANT.txt"), b"my code").unwrap();

    let removed = remove_blocking(&f.ctx, &site.id).unwrap();

    assert_eq!(removed.domain, "shop.test");
    assert!(store::load(&f.ctx.paths).unwrap().is_empty());
    assert!(!f.ctx.paths.nginx_site_conf("shop").exists());
    assert!(!f.ctx.paths.nginx_site_custom_dir("shop").exists());
    assert!(!f.ctx.paths.ssl_site_dir("shop.test").exists());
    assert!(f.project.is_dir(), "the project folder is never touched");
    assert_eq!(
        std::fs::read_to_string(f.project.join("IMPORTANT.txt")).unwrap(),
        "my code"
    );
    assert!(
        f.ctx
            .paths
            .ssl_site_dir(crate::ssl::leaf::DEFAULT_CERT)
            .is_dir(),
        "the built-in certificate is not a site's"
    );
}

#[test]
fn removing_a_site_takes_its_env_backups_and_its_log_files_with_it() {
    let f = fixture(Some(FAKE_NGINX_OK));
    let site = add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap();
    let backups = seed_site_residue(&f, &site.id);
    std::fs::write(f.project.join("IMPORTANT.txt"), b"my code").unwrap();

    remove_blocking(&f.ctx, &site.id).unwrap();

    assert!(
        !backups.exists(),
        "the .env backups are plaintext credentials — they go with the site"
    );
    assert!(!f.ctx.paths.site_access_log("shop").exists());
    assert!(!f.ctx.paths.site_error_log("shop").exists());
    assert!(f.project.is_dir(), "the project folder is never touched");
    assert_eq!(
        std::fs::read_to_string(f.project.join("IMPORTANT.txt")).unwrap(),
        "my code"
    );
}

#[test]
fn a_new_site_reusing_a_removed_ones_id_inherits_none_of_its_files() {
    let f = fixture(Some(FAKE_NGINX_OK));
    let first = add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap();
    seed_site_residue(&f, &first.id);
    remove_blocking(&f.ctx, &first.id).unwrap();

    // `naming::site_id` only numbers against the ids currently in the list, so the id really is
    // handed to the next `shop.test` — a different project, with different credentials.
    let second = add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap();
    assert_eq!(second.id, first.id, "the id is re-used");
    assert!(
        !f.ctx.paths.env_backups_dir(&second.id).exists(),
        "a fresh site starts with no .env backups of its own"
    );
    assert!(!f.ctx.paths.site_access_log(&second.id).exists());
    assert!(!f.ctx.paths.site_error_log(&second.id).exists());
}

#[test]
fn a_removal_that_cannot_clean_up_still_removes_the_entry() {
    // Without nginx `configure_all` skips its whole block, so `remove_site_files` is the only
    // thing that would delete the vhost — and the only thing that can fail here.
    let f = fixture(None);
    let site = add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap();
    // A directory where the vhost file belongs: deleting it as a file fails, the shape a
    // permission problem or a stray folder would have.
    let conf = f.ctx.paths.nginx_site_conf("shop");
    std::fs::create_dir_all(&conf).unwrap();
    std::fs::write(conf.join("keep.txt"), b"x").unwrap();

    let removed = remove_blocking(&f.ctx, &site.id).unwrap();

    assert_eq!(removed.domain, "shop.test");
    assert!(
        store::load(&f.ctx.paths).unwrap().is_empty(),
        "the entry is gone either way — the next configure_all prunes the file"
    );
    assert!(
        !f.ctx.paths.ssl_site_dir("shop.test").exists(),
        "and the cleanup after it still ran"
    );
}

#[test]
fn configure_all_survives_a_broken_sites_json_and_prunes_nothing() {
    let f = fixture(Some(FAKE_NGINX_OK));
    add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap();
    let vhost_before = std::fs::read_to_string(f.ctx.paths.nginx_site_conf("shop")).unwrap();
    std::fs::write(f.ctx.paths.sites_file(), r#"{"version":9,"sites":[]}"#).unwrap();

    // App start must not fail because of this file.
    crate::services::configure::configure_all(&f.ctx).unwrap();

    assert_eq!(
        std::fs::read_to_string(f.ctx.paths.nginx_site_conf("shop")).unwrap(),
        vhost_before
    );
    assert!(f.ctx.paths.nginx_site_custom_dir("shop").is_dir());
    assert!(f.ctx.paths.ssl_site_cert("shop.test").is_file());
    assert!(
        f.ctx.paths.nginx_config_dir().join("nginx.conf").is_file(),
        "the core files are still rendered"
    );
    assert!(f
        .ctx
        .paths
        .nginx_config_dir()
        .join("sites/00-default.conf")
        .is_file());
}

#[test]
fn an_unknown_site_list_skips_the_site_certificates_too() {
    let f = fixture(Some(FAKE_NGINX_OK));
    add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap();
    std::fs::remove_dir_all(f.ctx.paths.ssl_site_dir("shop.test")).unwrap();
    std::fs::write(f.ctx.paths.sites_file(), r#"{"version":9,"sites":[]}"#).unwrap();

    crate::services::configure::configure_all(&f.ctx).unwrap();

    // The mirror image of `configure_all_renders_every_site_and_refreshes_its_certificate`:
    // with the list unknown there is nothing to renew from, so the certificate that the same
    // call would otherwise have re-issued stays missing.
    assert!(
        !f.ctx.paths.ssl_site_dir("shop.test").exists(),
        "no list, no renewal"
    );
    assert!(
        f.ctx
            .paths
            .ssl_site_cert(crate::ssl::leaf::DEFAULT_CERT)
            .is_file(),
        "the built-in certificate does not depend on the site list"
    );
}

#[test]
fn configure_all_renders_every_site_and_refreshes_its_certificate() {
    let f = fixture(Some(FAKE_NGINX_OK));
    add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap();
    std::fs::remove_dir_all(f.ctx.paths.ssl_site_dir("shop.test")).unwrap();
    std::fs::remove_file(f.ctx.paths.nginx_site_conf("shop")).unwrap();

    crate::services::configure::configure_all(&f.ctx).unwrap();

    assert!(f.ctx.paths.ssl_site_cert("shop.test").is_file());
    assert!(f.ctx.paths.nginx_site_conf("shop").is_file());
}

#[test]
fn a_removal_saved_but_not_applied_still_collects_the_sites_own_files() {
    let f = fixture(Some(FAKE_NGINX_OK));
    let site = add_blocking(&f.ctx, &form(&f, "shop.test")).unwrap();
    let backups = seed_site_residue(&f, &site.id);

    // The entry leaves `sites.json` and the render pass behind it fails (a read-only
    // `config/nginx/`). Nothing will look for this site again, so its files go now.
    let nginx_conf_dir = f.ctx.paths.nginx_config_dir();
    crate::core::fsx::set_mode(&nginx_conf_dir, 0o555).unwrap();
    let err = remove_blocking(&f.ctx, &site.id).unwrap_err();
    crate::core::fsx::set_mode(&nginx_conf_dir, 0o755).unwrap();

    assert!(
        err.hint
            .as_deref()
            .is_some_and(|h| h.contains("yapılandırma uygulanamadı")),
        "{:?}",
        err.hint
    );
    assert!(store::load(&f.ctx.paths).unwrap().is_empty());
    assert!(!backups.exists(), "the credentials go with the entry");
    assert!(!f.ctx.paths.site_access_log("shop").exists());
    assert!(!f.ctx.paths.ssl_site_dir("shop.test").exists());
}

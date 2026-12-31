use super::*;
use crate::commands::ssl::{regenerate_ca_blocking, view_blocking};
use crate::core::config::ConfigStore;
use crate::installer::manifest::Manifest;
use crate::process::cmd::fake::{fail, ok, FakeRunner};
use crate::process::cmd::CmdOutput;
use crate::services::traits::mark_installed;
use crate::sites::model::{Site, SiteKind};
use crate::ssl::ca::read_cert_info;
use std::sync::Arc;

pub(super) fn ctx() -> (tempfile::TempDir, InstallCtx) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let ctx = InstallCtx {
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
        manifest: Arc::new(Manifest::bundled().unwrap()),
        http: crate::installer::download::http_client().unwrap(),
        paths,
    };
    (tmp, ctx)
}

/// A site in `sites.json`, with a project folder that does not have to exist: nothing on this
/// page reads it — only the certificate under `ssl/sites/<domain>/`.
pub(super) fn site(id: &str, domain: &str) -> Site {
    Site {
        id: id.into(),
        name: domain.into(),
        domain: domain.into(),
        aliases: vec![format!("www.{domain}")],
        path: std::path::PathBuf::from("/projects").join(id),
        public_path: "public".into(),
        kind: SiteKind::Laravel,
        php: Some("8.4".into()),
        ssl: true,
        force_https: true,
        max_body_size: "256m".into(),
        created_at: "2026-09-17T10:00:00+03:00".into(),
    }
}

/// Saves the list and issues every certificate it asks for (the CA included).
pub(super) fn with_sites(ctx: &InstallCtx, sites: &[Site]) {
    crate::sites::store::save(&ctx.paths, sites).unwrap();
    crate::sites::service::ensure_site_certificates(&ctx.paths, sites);
}

/// The fake nginx `configure_all` needs before it renders a vhost (and therefore re-issues site
/// certificates) at all — `installed_nginx` gates that whole branch.
fn with_fake_nginx(ctx: &InstallCtx) {
    let dir = ctx.paths.service_dir("nginx", "1.30.5");
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::create_dir_all(dir.join("conf")).unwrap();
    std::fs::write(
        dir.join("bin/nginx"),
        "#!/bin/sh\necho 'syntax is ok' >&2\n",
    )
    .unwrap();
    crate::core::fsx::set_mode(&dir.join("bin/nginx"), 0o755).unwrap();
    std::fs::write(dir.join("conf/mime.types"), "types {}\n").unwrap();
    std::fs::write(dir.join("conf/fastcgi_params"), "fastcgi_param X y;\n").unwrap();
    mark_installed(&dir).unwrap();
}

pub(super) fn leaf_fingerprint(ctx: &InstallCtx, domain: &str) -> String {
    read_cert_info(&ctx.paths.ssl_site_leaf(domain))
        .unwrap()
        .fingerprint
}

/// The three reads `firefox::read_policy` makes on a Mac that has never seen the policy.
fn firefox_reads_nothing() -> Vec<AppResult<CmdOutput>> {
    vec![
        fail(1, "does not exist"),
        ok("<plist><dict></dict></plist>"),
        fail(1, "No value at that key path"),
    ]
}

#[test]
fn the_status_lists_a_certificate_for_every_site() {
    let (_tmp, ctx) = ctx();
    with_sites(
        &ctx,
        &[site("shop", "shop.test"), site("blog", "blog.test")],
    );
    // No `_default` certificate here, so the keychain is never consulted: only Firefox's three
    // reads are scripted.
    let fake = FakeRunner::new(firefox_reads_nothing());

    let view = view_blocking(&ctx, &fake).unwrap();

    assert_eq!(
        view.site_certs
            .iter()
            .map(|c| c.site_id.as_str())
            .collect::<Vec<&str>>(),
        vec!["shop", "blog"],
        "sites.json order is kept"
    );
    for cert in &view.site_certs {
        assert!(cert.days_left > 0, "{cert:?}");
        assert!(cert.sans.contains(&cert.domain), "{cert:?}");
        assert!(
            cert.sans.contains(&format!("*.{}", cert.domain)),
            "{cert:?}"
        );
        assert!(!cert.not_after.is_empty());
    }

    let json = serde_json::to_value(&view).unwrap();
    assert_eq!(json["siteCerts"][0]["siteId"], "shop");
    assert_eq!(json["siteCerts"][0]["domain"], "shop.test");
    assert!(json["siteCerts"][0]["daysLeft"].is_number());
    assert!(json["siteCerts"][0]["notAfter"].is_string());
}

#[test]
fn a_failed_reissue_re_renders_so_no_vhost_points_at_a_certificate_that_is_gone() {
    let (_tmp, ctx) = ctx();
    with_fake_nginx(&ctx);
    with_sites(&ctx, &[site("shop", "shop.test")]);
    crate::services::configure::configure_all(&ctx).unwrap();
    let vhost = ctx.paths.nginx_site_conf("shop");
    assert!(
        std::fs::read_to_string(&vhost)
            .unwrap()
            .contains("ssl_certificate"),
        "fixture sanity: the site starts out on HTTPS"
    );

    // The cheapest seam that fails the reissue *after* the delete: the CA key is gone and its
    // directory cannot be written, so `ensure_ca`'s regeneration fails.
    std::fs::remove_file(ctx.paths.ssl_ca_key()).unwrap();
    crate::core::fsx::set_mode(&ctx.paths.ssl_ca_dir(), 0o500).unwrap();
    if std::fs::write(ctx.paths.ssl_ca_dir().join(".probe"), b"x").is_ok() {
        // A sandbox that ignores the mode (root, or an unusual filesystem): nothing to prove.
        crate::core::fsx::set_mode(&ctx.paths.ssl_ca_dir(), 0o700).unwrap();
        return;
    }

    let err = renew_site_blocking(&ctx, "shop").unwrap_err();

    crate::core::fsx::set_mode(&ctx.paths.ssl_ca_dir(), 0o700).unwrap();
    assert!(!err.message.is_empty());
    assert!(
        !ctx.paths.ssl_site_cert("shop.test").exists(),
        "the old certificate is gone — which is exactly why the vhost must not still name it"
    );
    assert!(
        !std::fs::read_to_string(&vhost)
            .unwrap()
            .contains("ssl_certificate"),
        "the failed renewal re-rendered the site back to HTTP: {}",
        std::fs::read_to_string(&vhost).unwrap()
    );
}

#[test]
fn regenerating_the_ca_reissues_every_site_certificate() {
    let (_tmp, ctx) = ctx();
    with_fake_nginx(&ctx);
    with_sites(&ctx, &[site("shop", "shop.test")]);
    let before_leaf = leaf_fingerprint(&ctx, "shop.test");
    let before_ca = read_cert_info(&ctx.paths.ssl_ca_cert())
        .unwrap()
        .fingerprint;

    let fake = FakeRunner::new(vec![
        ok(""), // untrust(old CA): find-certificate — the keychain holds nothing
        ok(""), // stale-anchor sweep: find-certificate — still nothing
    ]);
    regenerate_ca_blocking(&ctx, &fake).unwrap();

    let new_ca = read_cert_info(&ctx.paths.ssl_ca_cert())
        .unwrap()
        .fingerprint;
    assert_ne!(new_ca, before_ca);
    assert_ne!(
        leaf_fingerprint(&ctx, "shop.test"),
        before_leaf,
        "spec §4.8: a new CA reissues every site certificate too"
    );
    let meta: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(ctx.paths.ssl_site_meta("shop.test")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        meta["caFingerprint"], new_ca,
        "the site certificate is signed by the CA that is on disk now"
    );
}

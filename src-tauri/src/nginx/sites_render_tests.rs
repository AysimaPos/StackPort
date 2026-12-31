use super::*;
use crate::core::paths::Paths;
use crate::nginx::testkit::{layout, site};
use crate::sites::model::{Site, SiteKind};
use crate::ssl::leaf::DEFAULT_CERT;

/// The first site of a layout built by `layout(..)`, which always carries a known list.
fn first(l: &NginxLayout) -> &Site {
    &l.sites.as_ref().expect("a known site list")[0]
}

/// Puts a usable certificate on disk for `domain`, which is what `site_https` looks for.
fn cert_files(paths: &Paths, domain: &str) {
    std::fs::create_dir_all(paths.ssl_site_dir(domain)).unwrap();
    std::fs::write(paths.ssl_site_cert(domain), "cert").unwrap();
    std::fs::write(paths.ssl_site_key(domain), "key").unwrap();
}

pub(super) fn root() -> (tempfile::TempDir, Paths) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::create_dir_all(paths.nginx_sites_dir()).unwrap();
    (tmp, paths)
}

#[test]
fn a_laravel_vhost_matches_the_spec_template() {
    let (_tmp, paths) = root();
    cert_files(&paths, DEFAULT_CERT);
    cert_files(&paths, "acmestore.test");
    let l = layout(&paths, vec![site(SiteKind::Laravel)], true);
    let text = render_site(&vhost_for(&paths, &l, first(&l))).unwrap();

    assert!(text.contains("server_name acmestore.test *.acmestore.test www.acmestore.test;"));
    assert!(text.contains(r#"root "/Applications/StackPort/www/acmestore/public";"#));
    assert!(text.contains("index index.php index.html;"));
    assert!(text.contains("client_max_body_size 512m;"));
    assert!(text.contains("try_files $uri $uri/ /index.php?$query_string;"));
    assert!(text.contains("error_page 404 /index.php;"));
    assert!(text.contains("location = /favicon.ico"));
    assert!(text.contains("location = /robots.txt"));
    assert!(text.contains(r"location ~ /\.(?!well-known).* {"));
    assert!(text.contains(&format!(
        "include {}/snippets/php-8.4.conf;",
        paths.nginx_config_dir().display()
    )));
    assert!(text.contains(&format!(
        "include {}/*.conf;",
        paths.nginx_site_custom_dir("acmestore").display()
    )));
    assert!(text.contains(&format!(
        "access_log {};",
        paths.site_access_log("acmestore").display()
    )));
    assert!(text.contains(&format!(
        "error_log {};",
        paths.site_error_log("acmestore").display()
    )));
    // no address on any listener — 127.0.0.1:443 would need root
    assert!(!text.contains("127.0.0.1:"));
}

#[test]
fn ssl_adds_the_443_block_and_force_https_adds_a_separate_redirect_server() {
    let (_tmp, paths) = root();
    cert_files(&paths, DEFAULT_CERT);
    cert_files(&paths, "acmestore.test");
    let l = layout(&paths, vec![site(SiteKind::Laravel)], true);
    let text = render_site(&vhost_for(&paths, &l, first(&l))).unwrap();

    assert!(text.contains("listen 443 ssl;") && text.contains("listen [::]:443 ssl;"));
    assert!(text.contains("http2 on;"));
    assert!(text.contains(&format!(
        "ssl_certificate {};",
        paths.ssl_site_cert("acmestore.test").display()
    )));
    assert!(text.contains(&format!(
        "ssl_certificate_key {};",
        paths.ssl_site_key("acmestore.test").display()
    )));
    assert!(text.contains("return 301 https://$host$request_uri;"));
    assert_eq!(
        text.matches("listen 80;").count(),
        1,
        "only the redirect server listens on 80"
    );
    assert_eq!(text.matches("server {").count(), 2);
    assert!(
        !text.contains("default_server"),
        "only the default server may claim that"
    );
}

#[test]
fn without_force_https_the_same_server_answers_on_both_ports() {
    let (_tmp, paths) = root();
    cert_files(&paths, DEFAULT_CERT);
    cert_files(&paths, "acmestore.test");
    let mut s = site(SiteKind::Laravel);
    s.force_https = false;
    let l = layout(&paths, vec![s], true);
    let text = render_site(&vhost_for(&paths, &l, first(&l))).unwrap();
    assert_eq!(text.matches("server {").count(), 1);
    assert!(text.contains("listen 80;") && text.contains("listen 443 ssl;"));
    assert!(!text.contains("return 301"));
}

#[test]
fn a_site_without_a_usable_certificate_stays_on_http_even_when_force_https_is_on() {
    let (_tmp, paths) = root();
    cert_files(&paths, DEFAULT_CERT); // HTTPS is active for StackPort…
    let l = layout(&paths, vec![site(SiteKind::Laravel)], true); // …but this site has no cert
    let vhost = vhost_for(&paths, &l, first(&l));
    assert!(vhost.https.is_none() && !vhost.force_https);
    let text = render_site(&vhost).unwrap();
    assert!(text.contains("listen 80;"));
    assert!(!text.contains("listen 443"));
    assert!(!text.contains("ssl_certificate"));
    assert!(!text.contains("return 301"));

    // and when StackPort has no HTTPS at all, a site certificate alone changes nothing
    cert_files(&paths, "acmestore.test");
    let http_only = layout(&paths, vec![site(SiteKind::Laravel)], false);
    assert!(site_https(&paths, &http_only, first(&http_only)).is_none());
}

#[test]
fn a_static_site_has_no_php_location_and_serves_html_indexes() {
    let (_tmp, paths) = root();
    let l = layout(&paths, vec![site(SiteKind::Static)], false);
    let text = render_site(&vhost_for(&paths, &l, first(&l))).unwrap();
    assert!(text.contains("index index.html index.htm;"));
    assert!(text.contains("try_files $uri $uri/ =404;"));
    assert!(!text.contains(r"location ~ \.php$"));
    assert!(!text.contains("error_page 404"));
}

/// Controller ruling of 2026-09-17: a front-controller PHP app (WordPress and friends) works
/// out of the box, so a `php` site routes unknown paths to `index.php` exactly like Laravel —
/// but only Laravel gets the extra `error_page 404 /index.php;` that hands 404s to its router.
#[test]
fn a_plain_php_site_gets_the_front_controller_but_not_the_laravel_error_page() {
    let (_tmp, paths) = root();
    let l = layout(&paths, vec![site(SiteKind::Php)], false);
    let text = render_site(&vhost_for(&paths, &l, first(&l))).unwrap();
    assert!(text.contains(r"location ~ \.php$"));
    assert!(text.contains("try_files $uri $uri/ /index.php?$query_string;"));
    assert!(!text.contains("error_page 404"));
}

#[test]
fn an_uninstalled_series_falls_back_and_no_php_at_all_answers_503() {
    let (_tmp, paths) = root();
    let mut s = site(SiteKind::Laravel);
    s.php = Some("8.2".into());

    let mut l = layout(&paths, vec![s.clone()], false); // only 8.4 installed
    assert_eq!(
        vhost_for(&paths, &l, first(&l)).php,
        PhpHandling::Fpm {
            series: "8.4".into()
        }
    );

    l.php_series.clear();
    l.fallback_php = None;
    let text = render_site(&vhost_for(&paths, &l, first(&l))).unwrap();
    assert!(text.contains("return 503;"));
    assert!(!text.contains("snippets/php-"));
}

/// macOS folder names may hold a space, so `root <path>;` would be an nginx syntax error
/// ("invalid number of arguments"). The renderer is the only layer that knows nginx's grammar.
#[test]
fn a_project_folder_with_a_space_renders_a_quoted_root() {
    let (_tmp, paths) = root();
    let mut s = site(SiteKind::Laravel);
    s.path = "/tmp/x/my project".into();
    let l = layout(&paths, vec![s], false);
    let text = render_site(&vhost_for(&paths, &l, first(&l))).unwrap();
    assert!(
        text.contains(r#"root "/tmp/x/my project/public";"#),
        "{text}"
    );
}

/// An apostrophe is harmless inside a double-quoted token and plausible in a macOS folder
/// name, so it is rendered as-is.
#[test]
fn an_apostrophe_in_the_folder_name_is_accepted() {
    let (_tmp, paths) = root();
    let mut s = site(SiteKind::Laravel);
    s.path = "/tmp/x/my project's site".into();
    let l = layout(&paths, vec![s], false);
    let text = render_site(&vhost_for(&paths, &l, first(&l))).unwrap();
    assert!(
        text.contains("root \"/tmp/x/my project's site/public\";"),
        "{text}"
    );
}

/// A quoted token makes a space, a `;` or an apostrophe literal, but `root` still expands
/// variables and a `"`/`\` would end or re-open the token — those cannot be represented at
/// all, so they are refused rather than escaped into something else.
#[test]
fn a_root_nginx_could_not_represent_is_refused_as_invalid_input() {
    let (_tmp, paths) = root();
    for bad in ["pub\"; }", "pub$host", "pub\\x", "pub\nlisten 80;"] {
        let mut s = site(SiteKind::Laravel);
        s.public_path = bad.into();
        let l = layout(&paths, vec![s], false);
        let err = render_site(&vhost_for(&paths, &l, first(&l))).unwrap_err();
        assert_eq!(
            err.kind,
            crate::core::errors::ErrorKind::InvalidInput,
            "{bad:?}"
        );
        assert!(err.hint.unwrap().contains("yeniden adlandır"));
    }
}

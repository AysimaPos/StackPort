//! Test-only fixtures shared by the nginx tests — the same shape as `dns/testkit.rs` and
//! `ssl/testkit.rs`.
//!
//! `NginxLayout` and `Site` are wide structs that every nginx test needs one of, and four test
//! files each built their own literal by hand: adding a field to either meant editing four
//! files, and a fixture that drifted made two files disagree about what "the" site looks like.
use crate::core::config::NginxSettings;
use crate::core::paths::Paths;
use crate::nginx::conf::{HttpsLayout, NginxLayout, PhpMyAdminSite};
use crate::sites::model::{Site, SiteKind};
use crate::ssl::leaf::DEFAULT_CERT;

/// The reference site: a Laravel project with an alias, TLS and forced HTTPS. `SiteKind::Static`
/// drops the PHP series, the way a real static site has none.
pub(crate) fn site(kind: SiteKind) -> Site {
    Site {
        id: "acmestore".into(),
        name: "AcmeStore".into(),
        domain: "acmestore.test".into(),
        aliases: vec!["www.acmestore.test".into()],
        path: "/Applications/StackPort/www/acmestore".into(),
        public_path: "public".into(),
        kind,
        php: (kind != SiteKind::Static).then(|| "8.4".to_string()),
        ssl: true,
        force_https: true,
        max_body_size: "512m".into(),
        created_at: "2026-09-17T10:00:00+03:00".into(),
    }
}

/// A layout whose site list is known. [`layout_unknown`] is the `sites: None` variant —
/// "sites.json could not be parsed", which must leave every site file alone.
pub(crate) fn layout(paths: &Paths, sites: Vec<Site>, https: bool) -> NginxLayout {
    NginxLayout {
        http_port: 80,
        php_series: vec!["8.4".into()],
        phpmyadmin: None,
        nginx: NginxSettings::default(),
        https: https.then(|| HttpsLayout {
            port: 443,
            cert: paths.ssl_site_cert(DEFAULT_CERT),
            key: paths.ssl_site_key(DEFAULT_CERT),
        }),
        tlds: vec!["test".into()],
        sites: Some(sites),
        fallback_php: Some("8.4".into()),
    }
}

/// The same layout with an unknown site list.
pub(crate) fn layout_unknown(paths: &Paths, https: bool) -> NginxLayout {
    NginxLayout {
        sites: None,
        ..layout(paths, Vec::new(), https)
    }
}

/// What `conf.rs`'s tests need instead: a non-default http port (so a hard-coded 80 in a
/// template shows up), one PHP pool per `series`, optional phpMyAdmin and no sites at all.
pub(crate) fn conf_layout(series: &[&str], pma: bool) -> NginxLayout {
    NginxLayout {
        http_port: 8080,
        php_series: series.iter().map(|s| s.to_string()).collect(),
        phpmyadmin: pma.then(|| PhpMyAdminSite {
            root: "/Applications/StackPort/services/phpmyadmin/5.2.3".into(),
            php_series: "8.4".into(),
            max_body_size: NginxSettings::default().php_my_admin_client_max_body_size,
        }),
        nginx: NginxSettings::default(),
        https: None,
        tlds: vec!["test".to_string()],
        sites: Some(Vec::new()),
        fallback_php: Some("8.4".into()),
    }
}

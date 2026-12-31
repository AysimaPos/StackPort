use std::path::{Path, PathBuf};

use crate::core::config::{routable_tlds, NginxSettings};
use crate::core::errors::{AppError, AppResult};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::core::text::{msg, Pair};
use crate::ssl::leaf::DEFAULT_CERT;
use crate::templates;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpMyAdminSite {
    pub root: PathBuf,
    pub php_series: String,
    /// The vhost's own upload cap. A server-level `client_max_body_size` overrides the `http`
    /// block's, so a value hard-coded here would silently beat the nginx form's setting.
    pub max_body_size: String,
}

/// Where nginx's HTTPS listeners point: the port plus the built-in `_default` certificate's
/// files. Built only once both files exist — see [`https_layout`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpsLayout {
    pub port: u16,
    pub cert: PathBuf,
    pub key: PathBuf,
}

/// `Some` iff the built-in `_default` certificate is on disk (both `cert.pem` and `key.pem`).
/// `configure_all` issues that certificate before ever rendering with `https: Some(..)`, but a
/// certificate that failed to issue (or was never issued yet) must fall back to HTTP-only
/// instead of pointing nginx's `ssl_certificate` at files that do not exist.
pub fn https_layout(paths: &Paths, port: u16) -> Option<HttpsLayout> {
    let cert = paths.ssl_site_cert(DEFAULT_CERT);
    let key = paths.ssl_site_key(DEFAULT_CERT);
    (cert.is_file() && key.is_file()).then_some(HttpsLayout { port, cert, key })
}

/// The template value for `https`: `None` renders as falsy (`{% if https %}` skips), `Some`
/// exposes `.port`, `.cert` and `.key`.
fn https_context(https: Option<&HttpsLayout>) -> Option<minijinja::Value> {
    https.map(|h| {
        minijinja::context! {
            port => h.port,
            cert => h.cert.display().to_string(),
            key => h.key.display().to_string(),
        }
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NginxLayout {
    pub http_port: u16,
    pub php_series: Vec<String>,
    pub phpmyadmin: Option<PhpMyAdminSite>,
    pub nginx: NginxSettings,
    pub https: Option<HttpsLayout>,
    pub tlds: Vec<String>,
    /// The sites from `config/sites.json`. `Some(list)` — even `Some(vec![])` — is a list we
    /// know, and `render_all` regenerates it and prunes what is no longer in it. `None` means
    /// the list is **unknown** because `sites.json` could not be parsed: the core files are
    /// still rendered, but nothing that belongs to a site is written, pruned or deleted, so
    /// nginx keeps serving what is already on disk (controller ruling of 2026-09-17).
    pub sites: Option<Vec<crate::sites::model::Site>>,
    /// The series a site whose own PHP version is gone falls back to (the same rule
    /// phpMyAdmin uses: the default series when installed, else the newest).
    pub fallback_php: Option<String>,
}

pub(crate) const CUSTOM_HTTP_HEADER: Pair = Pair(
    "# StackPort: bu dosya senin; http bloğunun içine dahil edilir ve asla üzerine yazılmaz.\n",
    "# StackPort: this file is yours; it is included in the http block and never overwritten.\n",
);
/// The generated servers that share `config/nginx/sites/` with the per-site vhosts; named here
/// once so the candidate tree cannot drift from the generator (`nginx::candidate`).
pub(crate) const PHPMYADMIN_SITE: &str = "10-phpmyadmin.conf";
pub(crate) const DEFAULT_SITE: &str = "00-default.conf";

pub fn render_nginx_conf(
    paths: &Paths,
    settings: &NginxSettings,
    https: bool,
) -> AppResult<String> {
    render_nginx_conf_at(
        paths,
        settings,
        &paths.nginx_config_dir().join("custom/http.conf"),
        &paths.nginx_sites_dir(),
        https,
    )
}

/// `custom_http` is the file included inside the `http` block and `sites_dir` the directory
/// whose `*.conf` files are included after it — the real ones, or a candidate tree written to a
/// temp dir while an edit or a site change is being validated. `https` only decides whether the
/// shared `ssl_protocols`/session-cache lines are emitted; it does not need the certificate
/// paths themselves (those live on the per-server blocks).
pub fn render_nginx_conf_at(
    paths: &Paths,
    settings: &NginxSettings,
    custom_http: &Path,
    sites_dir: &Path,
    https: bool,
) -> AppResult<String> {
    templates::render(
        "nginx.conf",
        minijinja::context! {
            conf => paths.nginx_config_dir().display().to_string(),
            logs => paths.logs().display().to_string(),
            tmp => paths.tmp().display().to_string(),
            run => paths.run().display().to_string(),
            custom_http => custom_http.display().to_string(),
            sites => sites_dir.display().to_string(),
            https => https,
            n => minijinja::context! {
                worker_processes => settings.worker_processes,
                client_max_body_size => settings.client_max_body_size.clone(),
                gzip => settings.gzip,
                keepalive_timeout => settings.keepalive_timeout,
            },
        },
    )
}

pub fn render_php_snippet(paths: &Paths, series: &str) -> AppResult<String> {
    templates::render(
        "nginx-php-snippet",
        minijinja::context! {
            conf => paths.nginx_config_dir().display().to_string(),
            series => series,
            sock => paths.php_sock(series).display().to_string(),
        },
    )
}

pub fn render_default_server(
    paths: &Paths,
    http_port: u16,
    https: Option<&HttpsLayout>,
) -> AppResult<String> {
    templates::render(
        "nginx-default-server",
        minijinja::context! {
            conf => paths.nginx_config_dir().display().to_string(),
            http_port => http_port,
            https => https_context(https),
        },
    )
}

pub fn render_phpmyadmin_site(
    paths: &Paths,
    http_port: u16,
    site: &PhpMyAdminSite,
    https: Option<&HttpsLayout>,
    tlds: &[String],
) -> AppResult<String> {
    templates::render(
        "nginx-phpmyadmin",
        minijinja::context! {
            conf => paths.nginx_config_dir().display().to_string(),
            logs => paths.logs().display().to_string(),
            http_port => http_port,
            root => site.root.display().to_string(),
            php_series => site.php_series.clone(),
            max_body_size => site.max_body_size.clone(),
            https => https_context(https),
            tlds => routable_tlds(tlds),
        },
    )
}

/// Creates `custom/http.conf` with the StackPort header if it does not already exist yet.
///
/// The rendered `nginx.conf` always `include`s this file, so it has to exist on disk before
/// `nginx -t` (or a real start) ever sees it — both the first [`render_all`] and a
/// settings-only validation that may run before that (`nginx::editing::validate_settings`)
/// call this rather than duplicating the bootstrap.
pub fn ensure_custom_http(paths: &Paths) -> AppResult<PathBuf> {
    let custom = paths.nginx_config_dir().join("custom").join("http.conf");
    if !custom.exists() {
        fsx::write_atomic_str(&custom, &CUSTOM_HTTP_HEADER.to_string())?;
    }
    Ok(custom)
}

fn render_index_html(http_port: u16) -> AppResult<String> {
    let port_suffix = if http_port == 80 {
        String::new()
    } else {
        format!(":{http_port}")
    };
    templates::render(
        "nginx-index-html",
        minijinja::context! { port_suffix => port_suffix },
    )
}

/// Writes every generated nginx file for `layout`; user-owned files are created once and never overwritten.
pub fn render_all(paths: &Paths, layout: &NginxLayout) -> AppResult<()> {
    let conf = paths.nginx_config_dir();
    let snippets = conf.join("snippets");
    let sites = conf.join("sites");
    let mut dirs = vec![
        snippets.clone(),
        sites.clone(),
        conf.join("custom"),
        conf.join("html"),
        paths.nginx_log_dir(),
    ];
    for d in ["client_body", "proxy", "fastcgi", "uwsgi", "scgi"] {
        dirs.push(paths.nginx_tmp_dir().join(d));
    }
    for dir in dirs {
        std::fs::create_dir_all(&dir).map_err(|e| {
            AppError::io(
                msg!(
                    "Klasör oluşturulamadı: {}",
                    "Could not create the folder: {}",
                    dir.display()
                ),
                e,
            )
        })?;
    }
    fsx::write_atomic_str(
        &conf.join("nginx.conf"),
        &render_nginx_conf(paths, &layout.nginx, layout.https.is_some())?,
    )?;

    // PHP snippets: one per installed series, stale ones removed.
    let wanted: Vec<String> = layout
        .php_series
        .iter()
        .map(|s| format!("php-{s}.conf"))
        .collect();
    match std::fs::read_dir(&snippets) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with("php-") && name.ends_with(".conf") && !wanted.contains(&name) {
                    fsx::remove_if_exists(&entry.path())?;
                }
            }
        }
        // Every wanted snippet is still written below, so a prune that could not even list the
        // directory must not throw the render away — but it is a real symptom (a permission
        // change, a moved root) and silence is how it becomes a mystery weeks later. Same shape
        // as `nginx::sites::render_all_sites`' own prune.
        Err(e) => log::warn!(
            "nginx: could not list {} to prune stale php snippets: {e}",
            snippets.display()
        ),
    }
    for series in &layout.php_series {
        fsx::write_atomic_str(
            &snippets.join(format!("php-{series}.conf")),
            &render_php_snippet(paths, series)?,
        )?;
    }

    fsx::write_atomic_str(
        &sites.join(DEFAULT_SITE),
        &render_default_server(paths, layout.http_port, layout.https.as_ref())?,
    )?;
    match &layout.phpmyadmin {
        Some(site) => fsx::write_atomic_str(
            &sites.join(PHPMYADMIN_SITE),
            &render_phpmyadmin_site(
                paths,
                layout.http_port,
                site,
                layout.https.as_ref(),
                &layout.tlds,
            )?,
        )?,
        None => fsx::remove_if_exists(&sites.join(PHPMYADMIN_SITE))?,
    }
    fsx::write_atomic_str(
        &conf.join("html/index.html"),
        &render_index_html(layout.http_port)?,
    )?;
    crate::nginx::sites::render_all_sites(paths, layout)?;
    ensure_custom_http(paths)?;
    Ok(())
}

/// Copies nginx's own `mime.types` and `fastcgi_params` from the build prefix into the config dir.
pub fn copy_factory_files(paths: &Paths, nginx_install_dir: &Path) -> AppResult<()> {
    let conf = paths.nginx_config_dir();
    std::fs::create_dir_all(&conf).map_err(|e| {
        AppError::io(
            msg!(
                "Nginx config klasörü oluşturulamadı",
                "The Nginx config folder could not be created"
            ),
            e,
        )
    })?;
    for name in ["mime.types", "fastcgi_params"] {
        let src = nginx_install_dir.join("conf").join(name);
        let text = fsx::read_string(&src)?;
        fsx::write_atomic_str(&conf.join(name), &text)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "conf_https_tests.rs"]
mod https_tests;
#[cfg(test)]
#[path = "conf_tests.rs"]
mod tests;

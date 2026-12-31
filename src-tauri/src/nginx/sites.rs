//! Per-site nginx vhosts: `Site` → `SiteVhost` → text → `config/nginx/sites/20-<id>.conf`,
//! and keeping that directory in step with `sites.json` (spec §4.7). Validating a candidate
//! set with `nginx -t` before anything on disk changes is [`crate::nginx::candidate`].
use std::path::{Path, PathBuf};

use crate::core::errors::{AppError, AppResult};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::core::text::{msg, Pair};
use crate::nginx::conf::NginxLayout;
use crate::sites::model::{effective_series, Site, SiteKind};
use crate::templates;

// Task 7 was promised `nginx::sites::validate_candidate(..)` and `..::write_candidate_tree(..)`.
// The pre-write `nginx -t` half now lives in its own module; keep the paths it was told to use.
pub use super::candidate::{validate_candidate, write_candidate_tree};

pub(super) const CONF_PREFIX: &str = "20-";
const CUSTOM_SUFFIX: &str = ".custom";
pub(crate) const CUSTOM_README: &str = "README.txt";
pub(crate) const CUSTOM_README_TEXT: Pair = Pair(
    "Bu klasör senin. Buraya koyduğun *.conf dosyaları bu sitenin\n\
    server bloğunun içine dahil edilir ve StackPort tarafından asla değiştirilmez.\n\
    Site silinirken bu klasör yalnızca boşsa kaldırılır. Hiçbir siteye ait olmayan boş bir\n\
    .custom klasörünü de StackPort kendi temizliğinde kaldırır.\n",
    "This folder is yours. The *.conf files you put here are included in the server block\n\
    of this site, and StackPort never changes them.\n\
    When the site is removed, this folder is removed only if it is empty. StackPort also\n\
    cleans up an empty .custom folder that belongs to no site.\n",
);

/// The certificate a site's HTTPS listeners point at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteHttps {
    pub port: u16,
    pub cert: PathBuf,
    pub key: PathBuf,
}

/// What the generated `location ~ \.php$` block does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhpHandling {
    /// A static site: no PHP location at all.
    None,
    /// FastCGI through the series' snippet.
    Fpm { series: String },
    /// A PHP site with no installed PHP left: 503, so the failure is visible instead of nginx
    /// handing the raw source to the browser.
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteVhost {
    pub id: String,
    pub domain: String,
    pub server_names: Vec<String>,
    pub root: PathBuf,
    pub http_port: u16,
    pub https: Option<SiteHttps>,
    pub force_https: bool,
    /// Route unknown paths to `index.php` — every front-controller PHP app, not just Laravel.
    pub front_controller: bool,
    /// Laravel's extra `error_page 404 /index.php;`, so its router renders the 404 view.
    pub error_page_index: bool,
    pub max_body_size: String,
    pub php: PhpHandling,
    pub access_log: PathBuf,
    pub error_log: PathBuf,
    pub custom_dir: PathBuf,
    pub snippet_dir: PathBuf,
}

/// A site gets HTTPS only when StackPort's HTTPS is active at all (the built-in `_default`
/// certificate exists, which is what puts the shared `ssl_*` settings into `nginx.conf`) and
/// the site's own certificate and key are both on disk.
pub fn site_https(paths: &Paths, layout: &NginxLayout, site: &Site) -> Option<SiteHttps> {
    let port = layout.https.as_ref()?.port;
    let cert = paths.ssl_site_cert(&site.domain);
    let key = paths.ssl_site_key(&site.domain);
    (site.ssl && cert.is_file() && key.is_file()).then_some(SiteHttps { port, cert, key })
}

pub fn vhost_for(paths: &Paths, layout: &NginxLayout, site: &Site) -> SiteVhost {
    let https = site_https(paths, layout, site);
    // `effective_series` is the single definition of "which PHP does this site really run on":
    // its own series while installed, else the fallback, else the newest. With none left there
    // is nothing to proxy to, and a PHP site must answer 503 rather than hand out its source.
    let php = match (
        site.kind.runs_php(),
        effective_series(site, &layout.php_series, layout.fallback_php.as_deref()),
    ) {
        (false, _) => PhpHandling::None,
        (true, Some(series)) => PhpHandling::Fpm { series },
        (true, None) => PhpHandling::Unavailable,
    };
    SiteVhost {
        id: site.id.clone(),
        domain: site.domain.clone(),
        server_names: site.server_names(),
        root: site.document_root(),
        http_port: layout.http_port,
        force_https: site.force_https && https.is_some(),
        https,
        front_controller: site.kind.runs_php(),
        error_page_index: site.kind == SiteKind::Laravel,
        max_body_size: site.max_body_size.clone(),
        php,
        access_log: paths.site_access_log(&site.id),
        error_log: paths.site_error_log(&site.id),
        custom_dir: paths.nginx_site_custom_dir(&site.id),
        snippet_dir: paths.nginx_config_dir().join("snippets"),
    }
}

/// nginx takes a double-quoted token literally, which is how a folder name with a space, an
/// apostrophe, a `;` or a `{` survives a `root` directive. But `root` also expands variables, so
/// a literal `$` can never be represented — nor can a `"` or a `\`, which end or re-open the
/// token, nor a control character. Those are refused rather than escaped into something nginx
/// would read differently than the user meant. `sites::validate` refuses them on the form too;
/// this is the renderer's own guard, because `sites.json` can be hand-edited.
fn nginx_quoted(value: &str) -> AppResult<String> {
    // One definition of "unrepresentable", shared with the form rules — a path that got here
    // anyway came out of a hand-edited `sites.json`, and the user should read the same sentence
    // whichever side refused it.
    if crate::sites::pathrules::has_nginx_unsafe_char(value) {
        return Err(
            AppError::invalid(crate::sites::pathrules::NGINX_UNSAFE_MESSAGE)
                .hint(crate::sites::pathrules::NGINX_UNSAFE_HINT),
        );
    }
    Ok(format!("\"{value}\""))
}

pub fn render_site(v: &SiteVhost) -> AppResult<String> {
    let php = match &v.php {
        PhpHandling::None => None,
        PhpHandling::Fpm { series } => Some(minijinja::context! {
            snippet => Some(v.snippet_dir.join(format!("php-{series}.conf")).display().to_string()),
        }),
        PhpHandling::Unavailable => Some(minijinja::context! {
            snippet => Option::<String>::None,
        }),
    };
    let https = v.https.as_ref().map(|h| {
        minijinja::context! {
            port => h.port,
            cert => h.cert.display().to_string(),
            key => h.key.display().to_string(),
        }
    });
    templates::render(
        "nginx-site",
        minijinja::context! {
            id => v.id.clone(),
            domain => v.domain.clone(),
            server_names => v.server_names.join(" "),
            root => nginx_quoted(&v.root.display().to_string())?,
            http_port => v.http_port,
            https => https,
            force_https => v.force_https,
            front_controller => v.front_controller,
            error_page_index => v.error_page_index,
            max_body_size => v.max_body_size.clone(),
            php => php,
            access_log => v.access_log.display().to_string(),
            error_log => v.error_log.display().to_string(),
            custom_dir => v.custom_dir.display().to_string(),
        },
    )
}

/// The site's user-include directory (with its explanatory README) and the shared site log
/// directory. Idempotent; never rewrites anything that is already there.
pub fn ensure_site_dirs(paths: &Paths, id: &str) -> AppResult<()> {
    for dir in [paths.site_log_dir(), paths.nginx_site_custom_dir(id)] {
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
    let readme = paths.nginx_site_custom_dir(id).join(CUSTOM_README);
    if !readme.exists() {
        fsx::write_atomic_with_mode(&readme, CUSTOM_README_TEXT.to_string().as_bytes(), 0o644)?;
    }
    Ok(())
}

/// `true` when the custom directory holds nothing but StackPort's own README. This guards a
/// delete, so it fails closed: a directory that cannot be listed — or a single entry inside it
/// that cannot be read — counts as "the user has something in there".
fn custom_dir_is_pristine(dir: &Path) -> bool {
    match std::fs::read_dir(dir) {
        Ok(mut entries) => entries.all(|e| e.is_ok_and(|e| e.file_name() == CUSTOM_README)),
        Err(_) => false,
    }
}

/// Removes what StackPort generated for a site. The project folder is never touched, and a
/// custom directory the user has written into is kept.
pub fn remove_site_files(paths: &Paths, id: &str) -> AppResult<()> {
    fsx::remove_if_exists(&paths.nginx_site_conf(id))?;
    let custom = paths.nginx_site_custom_dir(id);
    // One guarded call rather than "delete the README, then try the directory": if the removal
    // fails halfway there is no state where the folder survives without its explanation.
    if custom.is_dir() && custom_dir_is_pristine(&custom) {
        fsx::remove_dir_if_exists(&custom)?;
    }
    Ok(())
}

/// The generated vhost's file name. The `20-<id>.conf` rule itself is
/// [`Paths::nginx_site_conf`]; this is that rule for the one writer that puts the file somewhere
/// else — the candidate tree — and for reading an id back out in [`id_of_conf`].
pub(super) fn conf_name(id: &str) -> String {
    format!("{CONF_PREFIX}{id}.conf")
}

pub(super) fn id_of_conf(name: &str) -> Option<&str> {
    name.strip_prefix(CONF_PREFIX)?.strip_suffix(".conf")
}

/// Lists `config/nginx/sites/`. A directory that is not there genuinely holds no vhosts, so
/// that is an empty listing; every other failure is returned, because neither caller may
/// mistake "I could not look" for "there is nothing".
pub(super) fn read_sites_dir(dir: &Path) -> AppResult<Vec<std::fs::DirEntry>> {
    let unreadable = |e: std::io::Error| {
        AppError::io(
            msg!(
                "Klasör okunamadı: {}",
                "Could not read the folder: {}",
                dir.display()
            ),
            e,
        )
    };
    match std::fs::read_dir(dir) {
        Ok(entries) => entries.collect::<Result<Vec<_>, _>>().map_err(unreadable),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(unreadable(e)),
    }
}

/// Writes every site's vhost and removes what belongs to sites that are gone. Called from
/// `nginx::conf::render_all`, so a site file is regenerated by exactly the same pass that
/// regenerates the default server and phpMyAdmin.
///
/// `layout.sites == None` means the list is **unknown** (`sites.json` could not be parsed).
/// Then this is a no-op: nothing is rendered and, above all, nothing is pruned — nginx keeps
/// serving the vhosts already on disk until the user has repaired the file. Controller ruling
/// of 2026-09-17: never act on a file you could not parse. A *known* empty list (`Some(vec![])`)
/// is the genuine "there are no sites" answer and does prune.
pub fn render_all_sites(paths: &Paths, layout: &NginxLayout) -> AppResult<()> {
    let Some(sites) = layout.sites.as_ref() else {
        log::warn!("sites: the site list is unknown, leaving config/nginx/sites untouched");
        return Ok(());
    };
    let dir = paths.nginx_sites_dir();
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
    let wanted: Vec<&str> = sites.iter().map(|s| s.id.as_str()).collect();
    for site in sites {
        ensure_site_dirs(paths, &site.id)?;
        fsx::write_atomic_with_mode(
            &paths.nginx_site_conf(&site.id),
            render_site(&vhost_for(paths, layout, site))?.as_bytes(),
            0o644,
        )?;
    }
    match read_sites_dir(&dir) {
        Ok(entries) => {
            for entry in entries {
                let name = entry.file_name().to_string_lossy().into_owned();
                if let Some(id) = id_of_conf(&name) {
                    if !wanted.contains(&id) {
                        fsx::remove_if_exists(&entry.path())?;
                    }
                } else if let Some(id) = name.strip_suffix(CUSTOM_SUFFIX) {
                    if !wanted.contains(&id) && entry.path().is_dir() {
                        remove_site_files(paths, id)?;
                    }
                }
            }
        }
        // Every wanted vhost is already written; a prune we could not even list must not throw
        // that away, so it is reported and retried by the next pass.
        Err(e) => log::warn!(
            "sites: could not list {} to prune stale files: {e}",
            dir.display()
        ),
    }
    Ok(())
}

#[cfg(test)]
#[path = "sites_files_tests.rs"]
mod files_tests;
#[cfg(test)]
#[path = "sites_render_tests.rs"]
mod render_tests;

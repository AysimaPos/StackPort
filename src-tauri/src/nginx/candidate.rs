//! The pre-write `nginx -t`: a throwaway copy of the whole nginx configuration in a temp
//! directory, so a site change is judged by nginx itself before a single live file is touched
//! (spec §4.7). Rendering the live files is [`crate::nginx::sites`].
use std::path::Path;

use crate::core::errors::{AppError, AppResult};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::core::text::msg;
use crate::nginx::conf::{
    ensure_custom_http, render_nginx_conf_at, NginxLayout, DEFAULT_SITE, PHPMYADMIN_SITE,
};
use crate::nginx::sites::{
    conf_name, ensure_site_dirs, id_of_conf, read_sites_dir, render_site, vhost_for,
};
use crate::nginx::validate::{nginx_test_conf, validate_dir};

/// Every write the candidate tree makes, behind a trait.
///
/// Not an abstraction for its own sake: `fsx::write_atomic_with_mode` cannot be made to fail
/// from a test without root or a read-only filesystem, so "a write blew up halfway through"
/// — the one path that never reaches nginx and therefore has no output to judge — had no
/// coverage at all. [`RealCandidateIo`] is what production uses.
pub(crate) trait CandidateIo {
    fn write(&self, path: &Path, bytes: &[u8]) -> AppResult<()>;
}

/// The real thing: an atomic `0644` write, the mode nginx expects of a config file.
pub(crate) struct RealCandidateIo;

impl CandidateIo for RealCandidateIo {
    fn write(&self, path: &Path, bytes: &[u8]) -> AppResult<()> {
        fsx::write_atomic_with_mode(path, bytes, 0o644)
    }
}

/// Copies one generated file from the live sites directory into the candidate one.
fn copy_live_conf(io: &dyn CandidateIo, paths: &Paths, sites: &Path, name: &str) -> AppResult<()> {
    let src = paths.nginx_sites_dir().join(name);
    if src.is_file() {
        io.write(&sites.join(name), fsx::read_string(&src)?.as_bytes())?;
    }
    Ok(())
}

/// Renders a throwaway copy of the whole nginx configuration into `dir`: the candidate site
/// set plus the generated servers that already exist, and an `nginx.conf` whose site include
/// points at `dir/sites`. The `include …custom/*.conf` lines keep pointing at the live
/// directories on purpose, so the user's own files are validated too.
///
/// With `layout.sites == Some(..)` the candidate `20-*.conf` files are *rendered* from that
/// list. With `None` (the site list is unknown) every live `20-*.conf` is *copied* instead, so
/// `nginx -t` still judges the real set that nginx is serving rather than an empty one — and a
/// sites directory that cannot be listed is an error, never a silently empty set.
pub fn write_candidate_tree(paths: &Paths, dir: &Path, layout: &NginxLayout) -> AppResult<()> {
    write_candidate_tree_with(&RealCandidateIo, paths, dir, layout)
}

/// [`write_candidate_tree`] with its writes behind the [`CandidateIo`] seam.
pub(crate) fn write_candidate_tree_with(
    io: &dyn CandidateIo,
    paths: &Paths,
    dir: &Path,
    layout: &NginxLayout,
) -> AppResult<()> {
    let sites = dir.join("sites");
    std::fs::create_dir_all(&sites).map_err(|e| {
        AppError::io(
            msg!(
                "Doğrulama klasörü oluşturulamadı",
                "The folder for the validation could not be created"
            ),
            e,
        )
    })?;
    for name in [DEFAULT_SITE, PHPMYADMIN_SITE] {
        copy_live_conf(io, paths, &sites, name)?;
    }
    let Some(list) = layout.sites.as_ref() else {
        for entry in read_sites_dir(&paths.nginx_sites_dir())? {
            let name = entry.file_name().to_string_lossy().into_owned();
            if id_of_conf(&name).is_some() {
                copy_live_conf(io, paths, &sites, &name)?;
            }
        }
        return write_candidate_conf(io, paths, dir, &sites, layout);
    };
    for site in list {
        // The custom directory has to exist before nginx reads the include, and creating it is
        // idempotent; a rejected candidate can leave one empty directory behind, which the next
        // `render_all_sites` removes because no site claims it.
        ensure_site_dirs(paths, &site.id)?;
        io.write(
            &sites.join(conf_name(&site.id)),
            render_site(&vhost_for(paths, layout, site))?.as_bytes(),
        )?;
    }
    write_candidate_conf(io, paths, dir, &sites, layout)
}

/// The candidate `nginx.conf` whose site include points at the candidate `sites` directory.
fn write_candidate_conf(
    io: &dyn CandidateIo,
    paths: &Paths,
    dir: &Path,
    sites: &Path,
    layout: &NginxLayout,
) -> AppResult<()> {
    let custom_http = ensure_custom_http(paths)?;
    io.write(
        &dir.join("nginx.conf"),
        render_nginx_conf_at(
            paths,
            &layout.nginx,
            &custom_http,
            sites,
            layout.https.is_some(),
        )?
        .as_bytes(),
    )
}

/// `nginx -t` against the candidate site set. The scratch directory is always removed, whether
/// or not nginx liked what it found.
///
/// The candidate `20-*.conf` files never reach `config/nginx/sites` — that is the whole point —
/// but two live files are bootstrapped on the way: a candidate site's `<id>.custom/` (so its
/// `include` resolves during the test) and `config/nginx/custom/http.conf`. Both are empty
/// StackPort scaffolding, and an `<id>.custom/` left behind by a rejected candidate is removed
/// by the next `render_all_sites`, which finds no site claiming it.
pub fn validate_candidate(paths: &Paths, bin: &Path, layout: &NginxLayout) -> AppResult<String> {
    validate_candidate_with(&RealCandidateIo, paths, bin, layout)
}

/// [`validate_candidate`] with its writes behind the [`CandidateIo`] seam.
pub(crate) fn validate_candidate_with(
    io: &dyn CandidateIo,
    paths: &Paths,
    bin: &Path,
    layout: &NginxLayout,
) -> AppResult<String> {
    let dir = validate_dir(paths)?;
    let result = write_candidate_tree_with(io, paths, &dir, layout)
        .and_then(|()| nginx_test_conf(paths, bin, &dir.join("nginx.conf")));
    let _ = std::fs::remove_dir_all(&dir);
    result
}

#[cfg(test)]
#[path = "candidate_tests.rs"]
mod tests;

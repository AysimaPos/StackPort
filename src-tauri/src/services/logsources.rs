//! The log files the Logs page offers, each addressed by a **stable id** and carrying the root
//! it has to stay confined to.
//!
//! The id used to be the absolute path, which made the frontend hold a filesystem path and
//! hand it back for every read. Since a site's `laravel.log` lives in the user's project —
//! outside the StackPort root — that design would have had to widen the confinement of every
//! read. Instead a source is named (`runtime:php-8.4:php-fpm.log`, `site:shop:laravel`, `app`)
//! and [`resolve`] rebuilds this very list to look the name up: a path is never parsed out of
//! an id, so a forged one simply matches nothing.
use std::path::{Path, PathBuf};

use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::services::runtime::runtime_instances_for;
use crate::sites::model::{Site, SiteKind};

/// What a source is called and how it is addressed — the id scheme, the label keys and the
/// `LogSource` wire type — lives next door and is re-exported here, so every
/// `services::logsources::{LogSource, label_key_for, site_source_id, ...}` path keeps resolving.
#[path = "logsources_ids.rs"]
mod ids;
pub use ids::*;

/// A source together with the directory `core::logpaths` must confine it to. Private: the root
/// only ever leaves this module through [`resolve`], next to the file it belongs to.
struct Entry {
    source: LogSource,
    file: PathBuf,
    root: PathBuf,
}

fn site_entry(paths: &Paths, site: &Site, kind: &str) -> Entry {
    // `storage/logs/laravel.log` is inside the user's project, so its root is the project
    // folder itself — the one place where the confinement leaves the StackPort root, and only
    // for this single, registered file.
    let (file, root) = match kind {
        SITE_LARAVEL => (
            site.path.join("storage/logs/laravel.log"),
            site.path.clone(),
        ),
        SITE_ERROR => (paths.site_error_log(&site.id), paths.logs()),
        SITE_ACCESS => (paths.site_access_log(&site.id), paths.logs()),
        // Only [`entries`] builds these, with the three constants above, so this is
        // unreachable — but a silent fallback to the access log would turn a future typo into a
        // source pointing at the wrong file, which is precisely the class of bug the id scheme
        // exists to prevent. Say so, loudly, and pick the harmless one.
        other => {
            log::error!("logsources: unknown site log kind {other:?}; using the access log");
            (paths.site_access_log(&site.id), paths.logs())
        }
    };
    Entry {
        source: LogSource {
            id: site_source_id(&site.id, kind),
            label: site.domain.clone(),
            label_key: format!("site.{kind}"),
            series: None,
            path: file.display().to_string(),
            group: "site".to_string(),
            site_id: Some(site.id.clone()),
        },
        file,
        root,
    }
}

/// Runtimes, then sites, then the application log — the one order both [`collect`] and
/// [`resolve`] see. [`resolve`] enumerates only the one family an id's prefix names; `collect`
/// concatenates all three, in this order.
fn entries(rt: &RuntimeCtx, app_log: &Path) -> Vec<Entry> {
    let mut out = runtime_entries(rt);
    out.extend(site_entries(rt));
    out.extend(app_entries(app_log));
    out
}

/// One entry per log file of every installed runtime. This is the expensive half — a `read_dir`
/// over `services/php` to find the installed series — which is why an id that cannot belong here
/// never asks for it.
fn runtime_entries(rt: &RuntimeCtx) -> Vec<Entry> {
    let mut out = Vec::new();
    // The active series, not simply the newest (review Minor 9): the supervisor manages the one
    // `config.mysql.active_version` names, and a Logs page listing the other one offers
    // `logs/mysql-<other>.out.log`, a file nothing writes.
    for runtime in runtime_instances_for(&rt.paths, rt.config.get().mysql.active_version.as_deref())
    {
        let id = runtime.id();
        for file in runtime.log_files(rt) {
            let name = file
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let label_key = label_key_for(runtime.kind(), &name);
            out.push(Entry {
                source: LogSource {
                    id: runtime_source_id(&id, &name),
                    // `logs.source.service.out` is itself `{name} — süreç çıktısı`, so a label
                    // that already carried `— <file>` rendered two em dashes and named the file
                    // twice. Every other runtime key spells the file out in its own words and
                    // never interpolates `{name}`, so they keep it.
                    label: match label_key.as_str() {
                        "service.out" => runtime.display_name(),
                        _ => format!("{} — {name}", runtime.display_name()),
                    },
                    label_key,
                    series: series_of(&id),
                    path: file.display().to_string(),
                    group: runtime.kind().to_string(),
                    site_id: None,
                },
                file,
                root: rt.paths.logs(),
            });
        }
    }
    out
}

/// The site sources: a full `sites.json` read, parse and per-row validation. A file that cannot
/// be parsed contributes **no** site sources and is logged once — the runtimes and the
/// application log still list and still tail, so one broken file never takes the whole page down
/// (controller ruling of 2026-09-17).
fn site_entries(rt: &RuntimeCtx) -> Vec<Entry> {
    let mut out = Vec::new();
    for site in crate::sites::store::load_or_log(&rt.paths) {
        out.push(site_entry(&rt.paths, &site, SITE_ACCESS));
        out.push(site_entry(&rt.paths, &site, SITE_ERROR));
        if site.kind == SiteKind::Laravel {
            out.push(site_entry(&rt.paths, &site, SITE_LARAVEL));
        }
    }
    out
}

/// The live application log — the one source that costs nothing to build, which is why
/// [`resolve`] answers its plain id from here rather than from [`app_entries`].
fn live_app_entry(app_log: &Path) -> Entry {
    let name = app_log
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    Entry {
        source: LogSource {
            id: APP_SOURCE_ID.to_string(),
            label: "StackPort".into(),
            label_key: label_key_for("app", &name),
            series: None,
            path: app_log.display().to_string(),
            group: "app".into(),
            site_id: None,
        },
        file: app_log.to_path_buf(),
        // The application log lives in macOS' own log directory, not under the root.
        root: app_log
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| app_log.to_path_buf()),
    }
}

/// StackPort's own logs: the live one first, then every file `tauri-plugin-log` has rotated out
/// next to it, newest first (the names are date-stamped, so a descending sort by name is exactly
/// that). A directory that happens to be called `stackport_x.log` is skipped — `core::logpaths`
/// refuses anything but a regular file at read time, so it must not become a source in the first
/// place. A `read_dir` that fails contributes nothing: the live log still has to list.
///
/// This one **does** cost a `read_dir`, so [`resolve`] only calls it for an `app:` id.
fn app_entries(app_log: &Path) -> Vec<Entry> {
    let live = live_app_entry(app_log);
    let name = live
        .file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let root = live.root.clone();
    let mut out = vec![live];
    let mut rotated: Vec<String> = match std::fs::read_dir(&root) {
        Ok(entries) => entries
            .flatten()
            .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| *n != name && n.starts_with("stackport_") && n.ends_with(".log"))
            .collect(),
        Err(e) => {
            log::debug!("logsources: the application log directory could not be listed: {e}");
            Vec::new()
        }
    };
    rotated.sort_by(|a, b| b.cmp(a));
    out.extend(rotated.into_iter().map(|file_name| Entry {
        source: LogSource {
            id: app_source_id(&file_name),
            label: file_name.clone(),
            label_key: label_key_for("app", &file_name),
            series: None,
            path: root.join(&file_name).display().to_string(),
            group: "app".into(),
            site_id: None,
        },
        file: root.join(&file_name),
        root: root.clone(),
    }));
    out
}

pub fn collect(rt: &RuntimeCtx, app_log: &Path) -> Vec<LogSource> {
    entries(rt, app_log).into_iter().map(|e| e.source).collect()
}

/// The file behind `id` and the single root it must stay under, or `None` when nothing in the
/// current list carries that id.
///
/// **No path is ever parsed out of `id`.** The matching list is rebuilt and matched by *equality*,
/// which is what makes `site:ghost:laravel`, `/etc/passwd` and
/// `runtime:nginx:../../config/stackport.json` unreachable by construction rather than by a
/// string check somebody could out-think.
///
/// Only the id's **prefix** is read, and only to pick which of the three families to enumerate —
/// never to build a path, and never as a substitute for the equality match that follows. The
/// Logs page polls this once a second while following (M6), and a `site:` id has no business
/// triggering a `read_dir` over the installed runtimes, nor a `runtime:` id a full `sites.json`
/// parse.
pub fn resolve(rt: &RuntimeCtx, app_log: &Path, id: &str) -> Option<(PathBuf, PathBuf)> {
    let family: Vec<Entry> = if id == APP_SOURCE_ID {
        // The live log is the one source that still costs nothing to build: enumerating the
        // rotated family for it would put a `read_dir` on the Logs page's once-a-second poll.
        vec![live_app_entry(app_log)]
    } else if id.starts_with(APP_PREFIX) {
        app_entries(app_log)
    } else if id.starts_with(RUNTIME_PREFIX) {
        runtime_entries(rt)
    } else if id.starts_with(SITE_PREFIX) {
        site_entries(rt)
    } else {
        return None;
    };
    family
        .into_iter()
        .find(|e| e.source.id == id)
        .map(|e| (e.file, e.root))
}

#[cfg(test)]
#[path = "logsources_app_tests.rs"]
mod app_tests;
#[cfg(test)]
#[path = "logsources_catalog_tests.rs"]
mod catalog_tests;
#[cfg(test)]
#[path = "logsources_resolve_tests.rs"]
mod resolve_tests;

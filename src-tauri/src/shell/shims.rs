use std::collections::BTreeSet;
use std::path::Path;

use crate::core::config::AppConfig;
use crate::core::errors::{AppError, AppResult};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::core::shellquote::shell_quote;
use crate::core::text::msg;
use crate::services::traits::InstalledVersion;
use crate::templates;

/// "8.4" -> "84"
pub fn series_tag(series: &str) -> String {
    series.chars().filter(|c| c.is_ascii_digit()).collect()
}

/// Escapes `path` for splicing into a shell word the template already wraps in `"…"`
/// (`mysql-client.sh.j2`, `php-version.sh.j2`, `php.sh.j2`): backslash, double quote, `$` and a
/// backtick are the four characters POSIX still expands inside double quotes, so each gets a
/// `\` in front; nothing else changes. Kept separate from `shell_quote` (which instead drops
/// the surrounding quotes) so those three templates need no edit — StackPort's own root only
/// refuses whitespace (`setup::validate_root`), not `$` or a backtick, and a user's
/// `COMPOSER_HOME` refuses neither (review M5).
///
/// `pub(crate)` (Task 2 fix round 1, F1): `shell::path::block_body` reuses this exact helper
/// rather than duplicating the same four-character escape a second time.
pub(crate) fn dquote_escape(path: &Path) -> String {
    let text = path.display().to_string();
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '"' | '$' | '`') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Removes `bin/php<digits>` shims whose tag is not in `keep_tags` (e.g. after a series is
/// uninstalled). Only touches files that look like a versioned PHP shim; `bin/php` itself
/// (the dispatcher) is handled separately by the caller.
fn remove_stale_shims(paths: &Paths, keep_tags: &BTreeSet<String>) -> AppResult<()> {
    let Ok(entries) = std::fs::read_dir(paths.bin()) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(tag) = name.strip_prefix("php") else {
            continue;
        };
        if tag.is_empty() || !tag.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if !keep_tags.contains(tag) {
            fsx::remove_if_exists(&entry.path())?;
        }
    }
    Ok(())
}

/// Writes `bin/php<xy>` for every installed PHP and the dispatching `bin/php`.
pub fn render_shims(
    paths: &Paths,
    config: &AppConfig,
    installed: &[InstalledVersion],
) -> AppResult<()> {
    std::fs::create_dir_all(paths.bin())?;
    let root = dquote_escape(paths.root());
    let mut php_versions: Vec<&InstalledVersion> =
        installed.iter().filter(|v| v.id == "php").collect();
    // newest per series wins (installed() already sorts newest first)
    let mut seen = std::collections::BTreeSet::new();
    php_versions.retain(|v| {
        v.series
            .as_ref()
            .map(|s| seen.insert(s.clone()))
            .unwrap_or(false)
    });

    let keep_tags: BTreeSet<String> = php_versions
        .iter()
        .filter_map(|v| v.series.as_ref())
        .map(|s| series_tag(s))
        .collect();
    remove_stale_shims(paths, &keep_tags)?;

    let mut entries: Vec<minijinja::Value> = Vec::new();
    for v in &php_versions {
        let series = v.series.clone().unwrap_or_default();
        let tag = series_tag(&series);
        let script = templates::render(
            "shim-php-version",
            minijinja::context! { root => root.clone(), series => series.clone(), version => v.version.clone() },
        )?;
        let path = paths.bin().join(format!("php{tag}"));
        fsx::write_atomic_str(&path, &script)?;
        fsx::set_mode(&path, 0o755)?;
        entries.push(minijinja::context! { series => series, tag => tag });
    }

    let default_series = config
        .default_php
        .clone()
        .filter(|s| {
            php_versions
                .iter()
                .any(|v| v.series.as_deref() == Some(s.as_str()))
        })
        .or_else(|| php_versions.first().and_then(|v| v.series.clone()));
    let php_shim = paths.bin().join("php");
    match default_series {
        Some(series) => {
            let script = templates::render(
                "shim-php",
                minijinja::context! { root => root, versions => entries, default_tag => series_tag(&series) },
            )?;
            fsx::write_atomic_str(&php_shim, &script)?;
            fsx::set_mode(&php_shim, 0o755)
        }
        None => fsx::remove_if_exists(&php_shim),
    }
}

const MYSQL_TOOLS: [&str; 3] = ["mysql", "mysqldump", "mysqladmin"];

/// `bin/mysql`, `bin/mysqldump` and `bin/mysqladmin` for the active MySQL version — so `mysql`,
/// `mysqldump` and `mysqladmin` connect as root over StackPort's socket from any terminal
/// (spec §4.9; the `[client]` defaults file behind these shims sets `user = root`).
pub fn render_mysql_shims(paths: &Paths, basedir: &Path, cnf: &Path) -> AppResult<()> {
    std::fs::create_dir_all(paths.bin()).map_err(|e| {
        AppError::io(
            msg!(
                "bin klasörü oluşturulamadı",
                "The bin folder could not be created"
            ),
            e,
        )
    })?;
    let basedir = dquote_escape(basedir);
    let cnf = dquote_escape(cnf);
    for tool in MYSQL_TOOLS {
        let body = templates::render(
            "shim-mysql-client",
            minijinja::context! { basedir => basedir.clone(), cnf => cnf.clone(), tool => tool },
        )?;
        let path = paths.bin().join(tool);
        fsx::write_atomic_str(&path, &body)?;
        fsx::set_mode(&path, 0o755)?;
    }
    Ok(())
}

pub fn remove_mysql_shims(paths: &Paths) -> AppResult<()> {
    for tool in MYSQL_TOOLS {
        fsx::remove_if_exists(&paths.bin().join(tool))?;
    }
    Ok(())
}

pub(crate) const COMPOSER_SHIM: &str = "composer";

/// `bin/composer` (spec §4.9): `exec "$PHP" "$PHAR" "$@"` through `bin/php`, so a project's
/// `.php-version` decides which PHP Composer runs on. `composer_home` is a plain parameter —
/// same shape as `render_mysql_shims`'s `basedir`/`cnf` — so this module has no dependency on
/// `services::composer`; the caller resolves the `COMPOSER_HOME` rule and passes the result in.
/// `root`/`phar`/`composer_home` all go through `shell_quote` (review M5): `composer_home` can
/// be the user's own `$HOME/.composer`, which StackPort never validated, and a `"`, `\`, `$` or
/// backtick there must not corrupt or hijack the generated shell script.
pub fn render_composer_shim(paths: &Paths, phar: &Path, composer_home: &Path) -> AppResult<()> {
    std::fs::create_dir_all(paths.bin()).map_err(|e| {
        AppError::io(
            msg!(
                "bin klasörü oluşturulamadı",
                "The bin folder could not be created"
            ),
            e,
        )
    })?;
    let body = templates::render(
        "shim-composer",
        minijinja::context! {
            root => shell_quote(paths.root()),
            phar => shell_quote(phar),
            composer_home => shell_quote(composer_home),
        },
    )?;
    let path = paths.bin().join(COMPOSER_SHIM);
    fsx::write_atomic_str(&path, &body)?;
    fsx::set_mode(&path, 0o755)
}

pub fn remove_composer_shim(paths: &Paths) -> AppResult<()> {
    fsx::remove_if_exists(&paths.bin().join(COMPOSER_SHIM))
}

/// `(shim name, the CLI script inside the Node install)`. `pub(crate)` so `services::node`'s
/// own tests can name the same table instead of keeping a second copy.
pub(crate) const NODE_TOOLS: [(&str, &str); 3] = [
    ("npm", "lib/node_modules/npm/bin/npm-cli.js"),
    ("npx", "lib/node_modules/npm/bin/npx-cli.js"),
    ("corepack", "lib/node_modules/corepack/dist/corepack.js"),
];

/// `bin/node` plus `bin/{npm,npx,corepack}` for the installed Node (spec §4.9). Both templates
/// interpolate inside `"…"`, so every path goes through [`dquote_escape`] — the same rule as
/// `render_mysql_shims`.
pub fn render_node_shims(paths: &Paths, install_dir: &Path) -> AppResult<()> {
    std::fs::create_dir_all(paths.bin()).map_err(|e| {
        AppError::io(
            msg!(
                "bin klasörü oluşturulamadı",
                "The bin folder could not be created"
            ),
            e,
        )
    })?;
    let node = dquote_escape(&install_dir.join("bin/node"));
    let body = templates::render("shim-node", minijinja::context! { node => node.clone() })?;
    let path = paths.bin().join("node");
    fsx::write_atomic_str(&path, &body)?;
    fsx::set_mode(&path, 0o755)?;
    for (tool, script) in NODE_TOOLS {
        let body = templates::render(
            "shim-node-tool",
            minijinja::context! { node => node.clone(), script => dquote_escape(&install_dir.join(script)) },
        )?;
        let path = paths.bin().join(tool);
        fsx::write_atomic_str(&path, &body)?;
        fsx::set_mode(&path, 0o755)?;
    }
    Ok(())
}

pub fn remove_node_shims(paths: &Paths) -> AppResult<()> {
    fsx::remove_if_exists(&paths.bin().join("node"))?;
    for (tool, _) in NODE_TOOLS {
        fsx::remove_if_exists(&paths.bin().join(tool))?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "shims_quote_tests.rs"]
mod quote_tests;
#[cfg(test)]
#[path = "shims_render_tests.rs"]
mod render_tests;

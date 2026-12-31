//! What a chosen folder is: Laravel, plain PHP or static, with the name/domain/PHP the add
//! form should start from (spec §3.4 step 2).
use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use serde::Serialize;

use crate::core::config::AppConfig;
use crate::core::errors::AppResult;
use crate::core::paths::Paths;
use crate::sites::model::{Site, SiteKind};
use crate::sites::pathrules::canonical_site_path;
use crate::sites::validate::{allowed_tlds, slug, unique_domain, BUILTIN_TLD};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detection {
    /// The canonicalised folder — what the form must post back as `path`.
    pub path: String,
    pub kind: SiteKind,
    pub public_path: String,
    pub suggested_name: String,
    pub suggested_domain: String,
    /// `require.php` from `composer.json`, verbatim, when there is one.
    pub php_constraint: Option<String>,
    pub suggested_php: Option<String>,
    pub has_env: bool,
    pub has_env_example: bool,
    pub has_vendor: bool,
}

/// The value of `require.php` in a `composer.json`, if the file parses and has one.
pub fn composer_php_constraint(composer_json: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(composer_json)
        .ok()?
        .get("require")?
        .get("php")?
        .as_str()
        .map(str::to_string)
}

/// The lowest `major.minor` a Composer PHP constraint names as a *lower* bound. A token
/// immediately preceded by `<` or `<=` is a ceiling, not a floor, and is skipped: `>=8.1 <8.4`
/// reads `8.1`, and an upper-bound-only constraint (`<8.3`, or `<=8.2` alone) reads `None` — no
/// lower bound is stated at all, so there is nothing to suggest. Every other operator (`^`,
/// `~`, `>=`, `>`, a bare version, an `|` alternative, a `.*` wildcard) is a lower-bound
/// candidate; when several are found, the smallest wins, matching how an `|`-separated list of
/// alternatives is satisfied by the lowest one that matches. This is a suggestion for the add
/// form only, never a hard requirement — guessing an upper bound wrong would nag the user about
/// a perfectly working site, which is the asymmetry this avoids.
pub fn constraint_min_series(constraint: &str) -> Option<String> {
    let mut best: Option<(u32, u32)> = None;
    let chars: Vec<char> = constraint.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
        let major: u32 = chars[start..i].iter().collect::<String>().parse().ok()?;
        let mut minor = 0;
        if i < chars.len() && chars[i] == '.' {
            let mut j = i + 1;
            let ms = j;
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
            if j > ms {
                minor = chars[ms..j].iter().collect::<String>().parse().unwrap_or(0);
            }
            i = j;
            // skip a trailing ".patch" or ".*" so it is not read as another version
            if i < chars.len() && chars[i] == '.' {
                i += 1;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '*') {
                    i += 1;
                }
            }
        }
        // `<8.3`, `< 8.3`, `<=8.2` or `<= 8.2`: the operator governing this token names a
        // ceiling, so the token is not a candidate minimum at all. Composer allows whitespace
        // between an operator and its version, so the scan skips back over it first —
        // otherwise `< 8.3` would be read as "at least 8.3", the exact inversion of the bound.
        let mut op = start;
        while op > 0 && chars[op - 1].is_whitespace() {
            op -= 1;
        }
        let is_upper_bound = (op >= 1 && chars[op - 1] == '<')
            || (op >= 2 && chars[op - 1] == '=' && chars[op - 2] == '<');
        if !is_upper_bound {
            best = Some(match best {
                Some(current) if current <= (major, minor) => current,
                _ => (major, minor),
            });
        }
    }
    best.map(|(major, minor)| format!("{major}.{minor}"))
}

fn parse_series(series: &str) -> Option<(u32, u32)> {
    let (major, minor) = series.split_once('.')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// `series` is at least `minimum`, both in `major.minor` form.
pub fn series_at_least(series: &str, minimum: &str) -> bool {
    match (parse_series(series), parse_series(minimum)) {
        (Some(a), Some(b)) => a >= b,
        _ => false,
    }
}

/// True when `path` names a regular file — following symlinks, deliberately (see `detect`'s
/// doc comment for why). `std::fs::metadata` resolves the symlink chain and
/// `file_type().is_file()` is false for anything that is not a plain file once resolved: a
/// directory, a FIFO, a device such as `/dev/zero`, a socket. Every content check below goes
/// through this first, so a symlink swapped in for one of these paths can at worst misdetect a
/// project — never make StackPort open something that blocks forever or streams unbounded data.
fn is_regular_file(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|m| m.file_type().is_file())
        .unwrap_or(false)
}

/// A real `composer.json` is a few KiB; this is generous headroom, not a realistic size.
const MAX_COMPOSER_JSON_BYTES: u64 = 1_048_576; // 1 MiB

/// Reads `composer.json` bounded to [`MAX_COMPOSER_JSON_BYTES`]. Never a hard error for the
/// caller — this is best-effort detection of a file the user did not ask StackPort to trust.
/// Missing, not a regular file (a directory, a FIFO, a device — `is_regular_file` follows the
/// symlink to find out, same reasoning as above) or unreadable all return `None` silently;
/// larger than the bound also returns `None`, but with one warning, since a real
/// `composer.json` is never this big and reading further would risk unbounded memory/time for
/// no benefit.
fn read_composer_json(path: &Path) -> Option<String> {
    if !is_regular_file(path) {
        return None;
    }
    let mut buf = String::new();
    File::open(path)
        .ok()?
        .take(MAX_COMPOSER_JSON_BYTES + 1)
        .read_to_string(&mut buf)
        .ok()?;
    if buf.len() as u64 > MAX_COMPOSER_JSON_BYTES {
        log::warn!(
            "composer.json at {} is larger than {MAX_COMPOSER_JSON_BYTES} bytes; skipping PHP constraint detection",
            path.display()
        );
        return None;
    }
    Some(buf)
}

fn suggest_php(
    kind: SiteKind,
    constraint: Option<&str>,
    installed: &[String],
    default_php: Option<&str>,
) -> Option<String> {
    if !kind.runs_php() || installed.is_empty() {
        return None;
    }
    let minimum = constraint.and_then(constraint_min_series);
    let fits = |series: &str| match &minimum {
        Some(min) => series_at_least(series, min),
        None => true,
    };
    default_php
        .filter(|d| installed.iter().any(|s| s == d) && fits(d))
        .map(str::to_string)
        // `installed` is newest first (`installed_php_series`), so this is the newest match.
        .or_else(|| installed.iter().find(|s| fits(s)).cloned())
        .or_else(|| {
            default_php
                .filter(|d| installed.iter().any(|s| s == d))
                .map(str::to_string)
        })
        .or_else(|| installed.first().cloned())
}

/// Detects what a chosen folder is (Laravel, plain PHP or static) and suggests a name, domain
/// and PHP series for the add form. The folder has to pass
/// [`crate::sites::pathrules::canonical_site_path`] first, so a path the form would refuse on
/// Save is refused here instead, with the same message.
///
/// The content checks below deliberately follow symlinks
/// (`is_regular_file`, `read_composer_json`): real deploy tooling (Envoyer/Deployer-style
/// "current" release directories, a shared `vendor/`) legitimately symlinks exactly the paths
/// checked here, and refusing to follow would misdetect those projects as empty. This is safe
/// because `detect` only ever *reads*, to build a suggestion the user reviews before saving —
/// contrast `sites::doctor`'s permission walk (Task 6), which never follows symlinks, because it
/// *writes* `chmod` changes and a symlink swapped in between the check and the write could
/// redirect that write anywhere. Every check still goes through `is_regular_file` first, so a
/// FIFO or a device file is never opened even though the path that names it is followed.
pub fn detect(
    paths: &Paths,
    path: &Path,
    config: &AppConfig,
    installed_php: &[String],
    existing: &[Site],
) -> AppResult<Detection> {
    // The form's own rule, applied here rather than only on Save (M11): picking the StackPort
    // root, `www/` itself or a folder nginx could not name filled the whole add form and failed
    // only when the user pressed Kaydet. `canonical_site_path` is the one definition of all of
    // that — including "exists", "is a directory" and the canonicalisation this used to do
    // itself — so the refusal and its wording are identical at both doors.
    let canonical = canonical_site_path(paths, &path.display().to_string())?;

    let has_artisan = is_regular_file(&canonical.join("artisan"));
    let public_index = is_regular_file(&canonical.join("public/index.php"));
    let root_index = is_regular_file(&canonical.join("index.php"));
    let (kind, public_path) = match (has_artisan && public_index, public_index, root_index) {
        (true, _, _) => (SiteKind::Laravel, "public"),
        (_, true, _) => (SiteKind::Php, "public"),
        (_, _, true) => (SiteKind::Php, ""),
        _ => (SiteKind::Static, ""),
    };

    let php_constraint = read_composer_json(&canonical.join("composer.json"))
        .and_then(|text| composer_php_constraint(&text));

    let folder = canonical
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "site".to_string());
    let tld = allowed_tlds(config)
        .into_iter()
        .next()
        .unwrap_or_else(|| BUILTIN_TLD.to_string());
    let stem = {
        let s = slug(&folder);
        if s.is_empty() {
            "site".to_string()
        } else {
            s
        }
    };

    Ok(Detection {
        path: canonical.display().to_string(),
        kind,
        public_path: public_path.to_string(),
        suggested_name: folder,
        suggested_domain: unique_domain(&format!("{stem}.{tld}"), existing),
        suggested_php: suggest_php(
            kind,
            php_constraint.as_deref(),
            installed_php,
            config.default_php.as_deref(),
        ),
        php_constraint,
        has_env: is_regular_file(&canonical.join(".env")),
        has_env_example: is_regular_file(&canonical.join(".env.example")),
        has_vendor: is_regular_file(&canonical.join("vendor/autoload.php")),
    })
}

#[cfg(test)]
#[path = "detect_kind_tests.rs"]
mod kind_tests;
#[cfg(test)]
#[path = "detect_paths_tests.rs"]
mod paths_tests;

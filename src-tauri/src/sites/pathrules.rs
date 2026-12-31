//! What a site's folder and public path are allowed to be: the lexical rules, the
//! canonicalisation, and the one definition of "a character nginx could not represent".
//! Split out of [`crate::sites::validate`] so the form rules and the path rules can grow
//! apart; `validate` re-exports everything here, so its callers see no difference.
use std::path::{Path, PathBuf};

use crate::core::errors::{AppError, AppResult};
use crate::core::paths::{normalize, Paths};
use crate::core::text::{msg, Pair};

/// The single spelling of the "this path is not representable in nginx" error. Shared with
/// `nginx::sites::nginx_quoted`, which is the last line of defence when such a path reaches
/// the renderer anyway (a hand-edited `sites.json`), so the user reads one message wherever
/// the path is refused.
pub const NGINX_UNSAFE_MESSAGE: Pair = Pair(
    "Klasör yolu nginx'in kabul etmediği bir karakter içeriyor",
    "The folder path has a character nginx does not accept",
);
pub const NGINX_UNSAFE_HINT: Pair = Pair(
    "Yolda \" \\ $ ve satır sonu kullanılamaz — klasörü yeniden adlandır",
    "\" \\ $ and line breaks cannot be used in the path; rename the folder",
);

/// nginx renders `root`/`alias` values inside a double-quoted token, so almost anything survives
/// verbatim — spaces, `'`, `;`, `{`, `}`, `#`, non-ASCII letters (a Turkish folder name) all pass
/// straight through. Four things do not: `"` and `\` would end the quoted token early or escape
/// into it, `$` starts an nginx variable, and a raw control character (newline, tab, …) breaks
/// the config file's line structure.
pub fn has_nginx_unsafe_char(value: &str) -> bool {
    value
        .chars()
        .any(|c| matches!(c, '"' | '\\' | '$') || c.is_control())
}

/// Relative, no leading separator, no `.`/`..` components — so `path.join(public_path)` can
/// never leave the project folder.
pub fn valid_public_path(value: &str) -> bool {
    if value.is_empty() {
        return true;
    }
    let p = Path::new(value);
    p.is_relative()
        && p.components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// Where a path sits relative to StackPort's own tree. Two of the three answers are refusals,
/// in the form ([`canonical_site_path`]) and on load ([`crate::sites::validate::validate_stored`])
/// alike: `root "<the StackPort root>";` lets nginx serve `config/stackport.json` — the MySQL
/// root password — and the CA key to every process on this machine, and `www/` is the container
/// projects live in, never a site itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootPlacement {
    /// Outside the StackPort root, or a project folder under `www/`.
    Allowed,
    /// The `www/` folder itself.
    WwwItself,
    /// Inside the StackPort root but not under `www/`.
    InsideRoot,
}

/// [`RootPlacement`] for a path that may or may not exist. Canonical forms when it does — which
/// is what also catches a project folder that is a *symlink* to the StackPort root — and
/// lexically normalised ones when it does not, so a moved or unmounted project folder is still
/// judged (and, living outside the root, still allowed): its absence is a doctor finding, never
/// a reason to refuse the whole `sites.json`.
pub fn placement(paths: &Paths, path: &Path) -> RootPlacement {
    let (candidate, root, www) = match std::fs::canonicalize(path) {
        Ok(real) => {
            let root =
                std::fs::canonicalize(paths.root()).unwrap_or_else(|_| normalize(paths.root()));
            let www = std::fs::canonicalize(paths.www()).unwrap_or_else(|_| root.join("www"));
            (real, root, www)
        }
        Err(_) => (
            normalize(path),
            normalize(paths.root()),
            normalize(&paths.www()),
        ),
    };
    // `starts_with` on `Path` is component-wise, so `logs-evil` never matches `logs`.
    if candidate == www {
        RootPlacement::WwwItself
    } else if candidate.starts_with(&root) && !candidate.starts_with(&www) {
        RootPlacement::InsideRoot
    } else {
        RootPlacement::Allowed
    }
}

/// The stored-row form of the rule: `Ok` when `path` may be a site's document root, otherwise
/// the English reason [`crate::sites::validate::validate_stored`] reports for its `path` field.
/// The wording lives here, next to the rule it explains, rather than in the caller.
pub fn check_stored_path(paths: &Paths, path: &Path) -> Result<(), String> {
    match placement(paths, path) {
        RootPlacement::Allowed => Ok(()),
        RootPlacement::WwwItself => Err("the www folder itself is not a site".to_string()),
        RootPlacement::InsideRoot => Err(format!(
            "inside the StackPort root but not under www/: {}",
            path.display()
        )),
    }
}

/// Canonicalises a user-chosen project folder and refuses anything that would let nginx serve
/// StackPort's own files, or that nginx could not even parse as a `root` value. A site may live
/// anywhere on disk (spec §4.10) — except inside the StackPort root, where only `www/` is a
/// legitimate home for projects, and `www/` itself is a container, never a site.
pub fn canonical_site_path(paths: &Paths, raw: &str) -> AppResult<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid(msg!(
            "Klasör yolu boş olamaz",
            "The folder path cannot be empty"
        )));
    }
    let given = Path::new(trimmed);
    if !given.is_absolute() {
        return Err(AppError::invalid(msg!(
            "Klasör yolu mutlak olmalı",
            "The folder path must be absolute"
        )));
    }
    let canonical = std::fs::canonicalize(given).map_err(|e| {
        AppError::io(
            msg!(
                "Klasör bulunamadı: {}",
                "Folder not found: {}",
                given.display()
            ),
            e,
        )
    })?;
    if !canonical.is_dir() {
        return Err(AppError::invalid(msg!(
            "Bu bir klasör değil: {}",
            "This is not a folder: {}",
            canonical.display()
        )));
    }
    match placement(paths, &canonical) {
        RootPlacement::WwwItself => {
            return Err(AppError::invalid(msg!(
                "Site yolu www klasörünün kendisi olamaz",
                "The www folder itself cannot be a site"
            ))
            .hint(msg!(
                "www klasörünün içinden bir proje klasörü seç",
                "Pick a project folder inside the www folder"
            )))
        }
        RootPlacement::InsideRoot => {
            return Err(AppError::invalid(msg!(
                "StackPort klasörünün içindeki bu yol site olamaz",
                "This path inside the StackPort folder cannot be a site"
            ))
            .hint(msg!(
                "Projeni www klasörüne ya da StackPort dışındaki bir klasöre koy",
                "Put your project in the www folder or in a folder outside StackPort"
            )))
        }
        RootPlacement::Allowed => {}
    }
    if has_nginx_unsafe_char(&canonical.to_string_lossy()) {
        return Err(AppError::invalid(NGINX_UNSAFE_MESSAGE).hint(NGINX_UNSAFE_HINT));
    }
    Ok(canonical)
}

#[cfg(test)]
#[path = "pathrules_tests.rs"]
mod tests;

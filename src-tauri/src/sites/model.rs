//! The site record persisted in `config/sites.json` (spec §5.3) and the form the UI posts.
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SiteKind {
    Laravel,
    Php,
    Static,
}

impl SiteKind {
    /// Laravel and plain PHP sites get a `location ~ \.php$`; a static one never does.
    pub fn runs_php(self) -> bool {
        !matches!(self, SiteKind::Static)
    }
}

pub const DEFAULT_MAX_BODY_SIZE: &str = "256m";

fn default_true() -> bool {
    true
}
fn default_max_body_size() -> String {
    DEFAULT_MAX_BODY_SIZE.to_string()
}

/// One entry of `config/sites.json`. `id` is assigned once, at creation, and never changes:
/// it names the vhost file, the log files and the nginx include directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Site {
    pub id: String,
    pub name: String,
    pub domain: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub path: PathBuf,
    /// Relative to `path`; empty means the folder itself is the document root.
    #[serde(default)]
    pub public_path: String,
    pub kind: SiteKind,
    /// The PHP series (`"8.4"`); `None` for a static site.
    #[serde(default)]
    pub php: Option<String>,
    #[serde(default = "default_true")]
    pub ssl: bool,
    #[serde(default = "default_true")]
    pub force_https: bool,
    #[serde(default = "default_max_body_size")]
    pub max_body_size: String,
    pub created_at: String,
}

impl Site {
    /// The document root nginx serves: `path` plus `public_path` when there is one.
    pub fn document_root(&self) -> PathBuf {
        if self.public_path.is_empty() {
            self.path.clone()
        } else {
            self.path.join(&self.public_path)
        }
    }
    /// Every name the vhost answers to, primary first: `domain`, `*.domain`, then the aliases.
    pub fn server_names(&self) -> Vec<String> {
        let mut names = vec![self.domain.clone(), format!("*.{}", self.domain)];
        names.extend(self.aliases.iter().cloned());
        names
    }
    /// The SAN list of the site's certificate (spec §4.8): the names plus loopback.
    pub fn certificate_sans(&self) -> Vec<String> {
        let mut sans = self.server_names();
        sans.push("127.0.0.1".to_string());
        sans
    }
}

/// The PHP series a site actually runs on: its own when that series is still installed, else
/// `fallback` (the configured default series) when that one is, else the newest installed
/// series, else `None` — no PHP is left at all. One definition, used by the vhost renderer and
/// by the doctor's `php artisan` / `composer` runs, so they can never disagree.
pub fn effective_series(
    site: &Site,
    installed: &[String],
    fallback: Option<&str>,
) -> Option<String> {
    if !site.kind.runs_php() {
        return None;
    }
    let is_installed = |series: &str| installed.iter().any(|s| s == series);
    site.php
        .as_deref()
        .filter(|s| is_installed(s))
        .map(str::to_string)
        .or_else(|| fallback.filter(|s| is_installed(s)).map(str::to_string))
        .or_else(|| installed.first().cloned())
}

/// What the Sites form posts. `id` and `created_at` are not in it — they belong to the model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteForm {
    #[serde(default)]
    pub name: String,
    pub domain: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub path: String,
    #[serde(default)]
    pub public_path: String,
    pub kind: SiteKind,
    #[serde(default)]
    pub php: Option<String>,
    pub ssl: bool,
    pub force_https: bool,
    #[serde(default = "default_max_body_size")]
    pub max_body_size: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(kind: SiteKind, php: Option<&str>) -> Site {
        Site {
            id: "shop".into(),
            name: "Shop".into(),
            domain: "shop.test".into(),
            aliases: vec!["www.shop.test".into()],
            path: "/projects/shop".into(),
            public_path: "public".into(),
            kind,
            php: php.map(str::to_string),
            ssl: true,
            force_https: true,
            max_body_size: "256m".into(),
            created_at: "2026-09-17T10:00:00+03:00".into(),
        }
    }

    #[test]
    fn the_document_root_appends_the_public_folder_only_when_there_is_one() {
        assert_eq!(
            site(SiteKind::Laravel, Some("8.4")).document_root(),
            std::path::PathBuf::from("/projects/shop/public")
        );
        let mut flat = site(SiteKind::Php, Some("8.4"));
        flat.public_path = String::new();
        assert_eq!(
            flat.document_root(),
            std::path::PathBuf::from("/projects/shop")
        );
    }

    #[test]
    fn server_names_and_certificate_sans_follow_the_spec() {
        let s = site(SiteKind::Laravel, Some("8.4"));
        assert_eq!(
            s.server_names(),
            vec!["shop.test", "*.shop.test", "www.shop.test"]
        );
        assert_eq!(
            s.certificate_sans(),
            vec!["shop.test", "*.shop.test", "www.shop.test", "127.0.0.1"]
        );
    }

    #[test]
    fn effective_series_falls_back_from_its_own_series_to_the_default_to_the_newest() {
        let installed = vec!["8.5".to_string(), "8.4".to_string()];
        let s = site(SiteKind::Laravel, Some("8.4"));
        assert_eq!(
            effective_series(&s, &installed, Some("8.5")).as_deref(),
            Some("8.4")
        );

        let gone = site(SiteKind::Laravel, Some("8.2"));
        assert_eq!(
            effective_series(&gone, &installed, Some("8.4")).as_deref(),
            Some("8.4")
        );
        assert_eq!(
            effective_series(&gone, &installed, Some("8.1")).as_deref(),
            Some("8.5"),
            "an uninstalled fallback is skipped for the newest installed series"
        );
        assert_eq!(effective_series(&gone, &[], Some("8.4")), None);
        assert_eq!(
            effective_series(&site(SiteKind::Static, None), &installed, Some("8.4")),
            None
        );
    }
}

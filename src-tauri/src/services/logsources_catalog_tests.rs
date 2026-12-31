use super::*;
use crate::core::config::ConfigStore;
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::services::traits::mark_installed;
use crate::sites::model::{Site, SiteKind};
use std::path::PathBuf;
use std::sync::Arc;

pub(super) struct Fixture {
    pub(super) _tmp: tempfile::TempDir,
    pub(super) rt: RuntimeCtx,
    pub(super) app_log: PathBuf,
    pub(super) projects: PathBuf,
}

impl Fixture {
    /// A site whose project folder (with Laravel's log directory) really exists on disk.
    pub(super) fn site(&self, id: &str, domain: &str, kind: SiteKind) -> Site {
        let path = self.projects.join(id);
        std::fs::create_dir_all(path.join("storage/logs")).unwrap();
        Site {
            id: id.into(),
            name: domain.into(),
            domain: domain.into(),
            aliases: Vec::new(),
            path,
            public_path: "public".into(),
            kind,
            php: kind.runs_php().then(|| "8.4".to_string()),
            ssl: true,
            force_https: true,
            max_body_size: "256m".into(),
            created_at: "2026-09-17T10:00:00+03:00".into(),
        }
    }

    pub(super) fn save_sites(&self, sites: &[Site]) {
        crate::sites::store::save(&self.rt.paths, sites).unwrap();
    }

    pub(super) fn sources(&self) -> Vec<LogSource> {
        collect(&self.rt, &self.app_log)
    }

    pub(super) fn ids(&self) -> Vec<String> {
        self.sources().into_iter().map(|s| s.id).collect()
    }
}

/// A StackPort root with one installed PHP series and an application log outside it — the two
/// kinds of source that already existed before sites joined the list.
pub(super) fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("root"));
    paths.ensure_layout().unwrap();
    let php = paths.service_dir("php", "8.4.24");
    std::fs::create_dir_all(php.join("sbin")).unwrap();
    std::fs::write(php.join("sbin/php-fpm"), b"").unwrap();
    mark_installed(&php).unwrap();
    let app_log = tmp.path().join("applogs/stackport.log");
    std::fs::create_dir_all(app_log.parent().unwrap()).unwrap();
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    Fixture {
        rt: RuntimeCtx { paths, config },
        app_log,
        projects: tmp.path().join("projects"),
        _tmp: tmp,
    }
}

#[test]
fn label_keys_map_known_files_and_fall_back_sanely() {
    assert_eq!(label_key_for("nginx", "access.log"), "nginx.access");
    assert_eq!(label_key_for("nginx", "error.log"), "nginx.error");
    assert_eq!(
        label_key_for("nginx", "phpmyadmin.access.log"),
        "nginx.phpmyadminAccess"
    );
    assert_eq!(
        label_key_for("nginx", "phpmyadmin.error.log"),
        "nginx.phpmyadminError"
    );
    assert_eq!(label_key_for("php-fpm", "php-fpm.log"), "php.fpm");
    assert_eq!(label_key_for("php-fpm", "php-error.log"), "php.error");
    assert_eq!(label_key_for("php-fpm", "php-8.4.out.log"), "service.out");
    assert_eq!(label_key_for("nginx", "nginx.out.log"), "service.out");
    assert_eq!(label_key_for("app", "stackport.log"), "app");
    assert_eq!(label_key_for("mysql", "mysql-error.log"), "mysql.error");
    assert_eq!(label_key_for("mysql", "mysql-8.4.out.log"), "service.out");
}

#[test]
fn existing_ids_become_stable_non_path_identifiers() {
    let f = fixture();
    let sources = f.sources();

    assert!(
        sources
            .iter()
            .any(|s| s.id == "runtime:php-8.4:php-fpm.log"),
        "{:?}",
        f.ids()
    );
    assert_eq!(
        sources.last().map(|s| s.id.as_str()),
        Some(APP_SOURCE_ID),
        "{:?}",
        f.ids()
    );
    assert!(
        sources.iter().all(|s| !s.id.starts_with('/')),
        "an id is an identifier, never a path: {:?}",
        f.ids()
    );
    assert!(
        sources.iter().all(|s| s.path.starts_with('/')),
        "the absolute path is still carried, for display only"
    );
    assert_eq!(
        runtime_source_id("php-8.4", "php-fpm.log"),
        "runtime:php-8.4:php-fpm.log"
    );
    assert_eq!(site_source_id("shop", SITE_ACCESS), "site:shop:access");
}

#[test]
fn site_sources_are_listed_for_every_site_with_the_site_group() {
    let f = fixture();
    let laravel = f.site("shop", "shop.test", SiteKind::Laravel);
    let statik = f.site("docs", "docs.test", SiteKind::Static);
    f.save_sites(&[laravel, statik]);

    let sources = f.sources();
    let of = |site_id: &str| -> Vec<LogSource> {
        sources
            .iter()
            .filter(|s| s.site_id.as_deref() == Some(site_id))
            .cloned()
            .collect()
    };
    let shop = of("shop");
    let docs = of("docs");

    assert_eq!(
        shop.iter().map(|s| s.id.clone()).collect::<Vec<String>>(),
        vec!["site:shop:access", "site:shop:error", "site:shop:laravel"]
    );
    assert_eq!(
        docs.iter().map(|s| s.id.clone()).collect::<Vec<String>>(),
        vec!["site:docs:access", "site:docs:error"],
        "a static site has no laravel.log"
    );
    assert!(shop
        .iter()
        .all(|s| s.group == "site" && s.label == "shop.test"));
    assert!(docs
        .iter()
        .all(|s| s.group == "site" && s.label == "docs.test"));
    assert_eq!(
        shop.iter()
            .map(|s| s.label_key.clone())
            .collect::<Vec<String>>(),
        vec!["site.access", "site.error", "site.laravel"]
    );
    assert_eq!(
        shop[0].path,
        f.rt.paths.site_access_log("shop").display().to_string()
    );

    let json = serde_json::to_value(&shop[2]).unwrap();
    assert_eq!(json["siteId"], "shop");
    assert_eq!(json["labelKey"], "site.laravel");
    assert!(json["series"].is_null());
}

/// Review Minor 9: the supervisor honours `config.mysql.active_version`, so the Logs page has to
/// as well — with 8.0 selected and 8.4 also installed it labelled the group "MySQL 8.4.11" and
/// listed `logs/mysql-8.4.out.log`, a file nothing writes.
#[test]
fn the_mysql_group_follows_the_active_version_not_the_newest() {
    let f = fixture();
    for version in ["8.0.40", "8.4.11"] {
        let dir = f.rt.paths.service_dir("mysql", version);
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::write(dir.join("bin/mysqld"), b"").unwrap();
        mark_installed(&dir).unwrap();
    }
    f.rt.config
        .update(|c| c.mysql.active_version = Some("8.0".into()))
        .unwrap();

    let ids: Vec<String> = f
        .sources()
        .into_iter()
        .filter(|s| s.group == "mysql")
        .map(|s| s.id)
        .collect();

    assert!(!ids.is_empty(), "the installed MySQL has log sources");
    assert!(
        ids.iter().all(|id| !id.starts_with("runtime:mysql-8.4:")),
        "the series nobody selected has no log sources: {ids:?}"
    );
    assert!(
        ids.iter().any(|id| id.starts_with("runtime:mysql-8.0:")),
        "and the active one does: {ids:?}"
    );
}

/// `logs.source.service.out` reads `{name} — süreç çıktısı`, and `{name}` is this label. A label
/// that already ended in `— php-8.4.out.log` therefore rendered two em dashes and the file name
/// twice over. The file name is what that key adds itself, so the label is just the service.
#[test]
fn the_process_output_source_does_not_repeat_the_file_name_in_its_label() {
    let f = fixture();
    let out = f
        .sources()
        .into_iter()
        .find(|s| s.label_key == "service.out")
        .expect("every runtime offers its redirected stdout");

    assert_eq!(out.label, "PHP-FPM 8.4");
    assert!(
        !out.label.contains('—'),
        "the translation supplies the dash: {}",
        out.label
    );
    // Every other runtime source keeps the file name, because its own key has no {name}.
    let fpm = f
        .sources()
        .into_iter()
        .find(|s| s.label_key == "php.fpm")
        .unwrap();
    assert_eq!(fpm.label, "PHP-FPM 8.4 — php-fpm.log");
}

use super::catalog_tests::fixture;
use super::*;
use crate::sites::model::SiteKind;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

#[test]
fn resolve_returns_the_file_and_the_root_it_must_stay_under() {
    let f = fixture();
    let shop = f.site("shop", "shop.test", SiteKind::Laravel);
    f.save_sites(std::slice::from_ref(&shop));

    let logs = f.rt.paths.logs();
    assert_eq!(
        resolve(&f.rt, &f.app_log, "runtime:php-8.4:php-fpm.log"),
        Some((
            f.rt.paths.php_log_dir("8.4").join("php-fpm.log"),
            logs.clone()
        ))
    );
    assert_eq!(
        resolve(&f.rt, &f.app_log, "site:shop:access"),
        Some((f.rt.paths.site_access_log("shop"), logs.clone()))
    );
    assert_eq!(
        resolve(&f.rt, &f.app_log, "site:shop:error"),
        Some((f.rt.paths.site_error_log("shop"), logs))
    );
    assert_eq!(
        resolve(&f.rt, &f.app_log, "site:shop:laravel"),
        Some((shop.path.join("storage/logs/laravel.log"), shop.path)),
        "a project outside the StackPort root is confined to its own folder, nothing wider"
    );
    assert_eq!(
        resolve(&f.rt, &f.app_log, APP_SOURCE_ID),
        Some((
            f.app_log.clone(),
            f.app_log.parent().map(Path::to_path_buf).unwrap()
        ))
    );
}

#[test]
fn an_unknown_or_forged_source_id_resolves_to_nothing() {
    let f = fixture();
    f.save_sites(&[f.site("shop", "shop.test", SiteKind::Laravel)]);

    for id in [
        "site:ghost:laravel",
        "/etc/passwd",
        "runtime:nginx:../../config/stackport.json",
        "runtime:php-8.4:../../config/stackport.json",
        "site:shop:../../../../etc/passwd",
        "site:shop:secrets",
        "app:",
        "app:nope.log",
        "app:../../config/stackport.json",
        "app:/etc/passwd",
        "",
    ] {
        assert!(
            resolve(&f.rt, &f.app_log, id).is_none(),
            "{id} must not resolve to anything"
        );
    }
}

// ---- final fix wave, M6: `resolve` enumerates one family, not all three ----

#[test]
fn every_listed_source_resolves_to_exactly_the_file_it_advertised() {
    let f = fixture();
    f.save_sites(&[
        f.site("shop", "shop.test", SiteKind::Laravel),
        f.site("docs", "docs.test", SiteKind::Static),
    ]);

    let sources = f.sources();
    assert!(sources.len() >= 8, "{:?}", f.ids());
    for source in &sources {
        let (file, _root) = resolve(&f.rt, &f.app_log, &source.id)
            .unwrap_or_else(|| panic!("{} is listed but does not resolve", source.id));
        assert_eq!(
            file.display().to_string(),
            source.path,
            "{} resolved to another family's file",
            source.id
        );
    }
}

#[test]
fn a_site_id_never_goes_near_the_runtime_directories() {
    let f = fixture();
    let shop = f.site("shop", "shop.test", SiteKind::Laravel);
    f.save_sites(std::slice::from_ref(&shop));
    // The runtime family is made unusable: `services/php` cannot be listed, so enumerating the
    // runtimes yields nothing at all — visible in `collect`, which does enumerate them.
    let php_root = f.rt.paths.service_root("php");
    std::fs::set_permissions(&php_root, std::fs::Permissions::from_mode(0o000)).unwrap();

    let listed = collect(&f.rt, &f.app_log);
    let site_resolved = resolve(&f.rt, &f.app_log, "site:shop:laravel");
    let runtime_resolved = resolve(&f.rt, &f.app_log, "runtime:php-8.4:php-fpm.log");

    std::fs::set_permissions(&php_root, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        listed.iter().all(|s| !s.id.starts_with("runtime:")),
        "the fixture has to really break the runtime family: {:?}",
        listed.iter().map(|s| s.id.clone()).collect::<Vec<String>>()
    );
    assert_eq!(
        site_resolved,
        Some((shop.path.join("storage/logs/laravel.log"), shop.path)),
        "a site id answers from the site family alone"
    );
    assert_eq!(
        runtime_resolved, None,
        "and a runtime id is looked for only where runtimes live"
    );
}

#[test]
fn a_runtime_id_answers_even_when_sites_json_is_unusable() {
    let f = fixture();
    std::fs::write(f.rt.paths.sites_file(), b"{ not json").unwrap();

    assert_eq!(
        resolve(&f.rt, &f.app_log, "runtime:php-8.4:php-fpm.log"),
        Some((
            f.rt.paths.php_log_dir("8.4").join("php-fpm.log"),
            f.rt.paths.logs()
        ))
    );
    assert_eq!(
        resolve(&f.rt, &f.app_log, "site:shop:access"),
        None,
        "and the site family, which is the broken one, simply has nothing to offer"
    );
}

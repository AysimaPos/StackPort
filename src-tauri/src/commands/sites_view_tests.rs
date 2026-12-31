use super::testkit::fixture;
use super::*;
use crate::commands::sites_doctor::doctor;
use crate::core::errors::ErrorKind;
use crate::process::cmd::fake::{fail, ok, FakeRunner};
use crate::sites::doctor::Check;
use crate::sites::model::SiteKind;

#[tokio::test(flavor = "multi_thread")]
async fn the_view_lists_every_site_with_its_urls_log_ids_and_folder_state() {
    let f = fixture();
    let shop = f.project("shop", SiteKind::Laravel);
    let blog = f.project("blog", SiteKind::Laravel);
    add(&f.state, f.form("shop.test", &shop, SiteKind::Laravel))
        .await
        .unwrap();
    add(&f.state, f.form("blog.test", &blog, SiteKind::Laravel))
        .await
        .unwrap();

    let view = list(&f.state).await.unwrap();
    assert_eq!(view.sites.len(), 2);

    let json = serde_json::to_value(&view).unwrap();
    let first = &json["sites"][0];
    assert_eq!(first["site"]["id"], "shop");
    assert_eq!(first["url"], "https://shop.test");
    assert_eq!(first["httpUrl"], "http://shop.test");
    assert_eq!(first["httpsUrl"], "https://shop.test");
    assert_eq!(first["accessLogId"], "site:shop:access");
    assert_eq!(first["errorLogId"], "site:shop:error");
    assert_eq!(first["laravelLogId"], "site:shop:laravel");
    assert_eq!(first["folderExists"], true);
    assert_eq!(first["phpInstalled"], true);
    assert_eq!(first["phpEffective"], "8.4");
    assert!(
        first["certDaysLeft"].as_i64().unwrap_or(0) > 390,
        "{first:?}"
    );
    let conf_path = first["confPath"].as_str().unwrap();
    assert!(conf_path.ends_with("20-shop.conf"), "{conf_path}");
    assert!(first["customDir"]
        .as_str()
        .unwrap()
        .ends_with("shop.custom"));

    assert_eq!(json["sites"][1]["site"]["id"], "blog");
    assert_eq!(json["tlds"], serde_json::json!(["test"]));
    assert_eq!(json["phpSeries"], serde_json::json!(["8.4"]));
    assert_eq!(json["defaultPhp"], "8.4");
    assert_eq!(json["wwwDir"], f.ctx.paths.www().display().to_string());
    assert_eq!(json["nginxInstalled"], true);
    assert_eq!(json["nginxRunning"], false);
    assert_eq!(json["mysqlRunning"], false);
    assert_eq!(json["composerInstalled"], false);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_moved_folder_is_reported_without_breaking_the_view() {
    let f = fixture();
    let project = f.with_shop().await;
    std::fs::remove_dir_all(&project).unwrap();

    let view = list(&f.state).await.unwrap();
    assert_eq!(view.sites.len(), 1);
    assert!(!view.sites[0].folder_exists);
    assert_eq!(view.sites[0].url, "https://shop.test");

    let report = doctor(&f.state, "shop".into()).await.unwrap();
    assert_eq!(report.site_id, "shop");
    assert_eq!(report.findings.len(), 1, "{:?}", report.findings);
    assert_eq!(report.findings[0].check, Check::Folder);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_static_site_has_no_laravel_log_and_counts_as_php_installed() {
    let f = fixture();
    let docs = f.project("docs", SiteKind::Static);
    let result = add(&f.state, f.form("docs.test", &docs, SiteKind::Static))
        .await
        .unwrap();

    assert_eq!(result.site.laravel_log_id, None);
    assert!(result.site.php_installed, "a static site needs no PHP");
    assert_eq!(result.site.php_effective, None);
    assert_eq!(result.site.access_log_id, "site:docs:access");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_broken_sites_json_is_an_error_for_the_list_and_empty_data_for_the_read_only_views() {
    let f = fixture();
    let project = f.project("shop", SiteKind::Laravel);
    crate::ssl::leaf::ensure_default(&f.ctx.paths, &f.ctx.config.get().tlds).unwrap();
    std::fs::write(f.ctx.paths.sites_file(), "{ not json").unwrap();

    assert_eq!(
        list(&f.state).await.unwrap_err().kind,
        ErrorKind::ConfigInvalid
    );
    assert_eq!(
        detect_folder(&f.state, project.display().to_string())
            .await
            .unwrap_err()
            .kind,
        ErrorKind::ConfigInvalid
    );

    // The Logs page keeps every runtime source and the application log, and lists no site.
    let rt = f.state.runtime().unwrap();
    let sources =
        crate::services::logsources::collect(&rt, &f.ctx.paths.logs().join("stackport.log"));
    assert!(sources.iter().any(|s| s.group == "php-fpm"));
    assert_eq!(
        sources.last().map(|s| s.id.as_str()),
        Some(crate::services::logsources::APP_SOURCE_ID)
    );
    assert!(!sources.iter().any(|s| s.id.starts_with("site:")));

    // The SSL page keeps its CA and built-in certificate cards.
    let fake = FakeRunner::new(vec![
        ok(""),                               // verify-cert
        fail(1, "does not exist"),            // defaults read EnterprisePoliciesEnabled
        ok("<plist><dict></dict></plist>"),   // defaults export
        fail(1, "No value at that key path"), // plutil extract Certificates
    ]);
    let view = crate::commands::ssl::view_blocking(&f.ctx, &fake).unwrap();
    assert!(view.site_certs.is_empty());
    assert!(view.ca.is_some() && view.default_cert.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sites_json_row_that_does_not_validate_is_treated_like_an_unparseable_file() {
    let f = fixture();
    crate::ssl::leaf::ensure_default(&f.ctx.paths, &f.ctx.config.get().tlds).unwrap();
    // Parses perfectly, but the id would name a generated file outside `config/nginx/sites/`.
    std::fs::write(
        f.ctx.paths.sites_file(),
        r#"{"version":1,"sites":[{"id":"../evil","name":"X","domain":"x.test",
             "path":"/tmp","kind":"static","createdAt":"2026-09-17T10:00:00+03:00"}]}"#,
    )
    .unwrap();

    let err = list(&f.state).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::ConfigInvalid, "{}", err.message);
    assert!(err.hint.is_some(), "the hint names the row and the field");

    // The read-only consumers degrade rather than fail, exactly as for unparseable JSON.
    let rt = f.state.runtime().unwrap();
    let sources =
        crate::services::logsources::collect(&rt, &f.ctx.paths.logs().join("stackport.log"));
    assert!(!sources.iter().any(|s| s.id.starts_with("site:")));
    assert!(sources.iter().any(|s| s.group == "php-fpm"));

    let fake = FakeRunner::new(vec![
        ok(""),
        fail(1, "does not exist"),
        ok("<plist><dict></dict></plist>"),
        fail(1, "No value at that key path"),
    ]);
    let view = crate::commands::ssl::view_blocking(&f.ctx, &fake).unwrap();
    assert!(view.site_certs.is_empty());
    assert!(view.ca.is_some() && view.default_cert.is_some());
}

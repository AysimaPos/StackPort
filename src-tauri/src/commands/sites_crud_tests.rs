use super::testkit::{fixture, stored_site};
use super::*;
use crate::commands::sites_doctor::{doctor, doctor_fix};
use crate::commands::sites_env::{env_apply, env_preview};
use crate::core::errors::ErrorKind;
use crate::sites::doctor::Check;
use crate::sites::model::SiteKind;

#[tokio::test(flavor = "multi_thread")]
async fn adding_a_site_returns_it_with_a_doctor_report_and_emits_sites_changed() {
    let f = fixture();
    let project = f.project("shop", SiteKind::Laravel);
    let result = add(&f.state, f.form("shop.test", &project, SiteKind::Laravel))
        .await
        .unwrap();

    assert_eq!(f.emitted(SITES_CHANGED), 1);
    assert_eq!(result.report.site_id, "shop");
    assert!(
        chrono::DateTime::parse_from_rfc3339(&result.report.checked_at).is_ok(),
        "{}",
        result.report.checked_at
    );
    assert!(
        !result.nginx_reloaded,
        "nothing is running, so nothing was reloaded"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn updating_and_removing_report_not_found_for_an_unknown_id() {
    let f = fixture();
    let project = f.project("shop", SiteKind::Laravel);
    let form = f.form("shop.test", &project, SiteKind::Laravel);

    let kinds = [
        update(&f.state, "ghost".into(), form)
            .await
            .unwrap_err()
            .kind,
        remove(&f.state, "ghost".into()).await.unwrap_err().kind,
        doctor(&f.state, "ghost".into()).await.unwrap_err().kind,
        doctor_fix(&f.state, "ghost".into(), Check::Env)
            .await
            .unwrap_err()
            .kind,
        env_preview(&f.state, "ghost".into())
            .await
            .unwrap_err()
            .kind,
        env_apply(&f.state, "ghost".into(), Vec::new())
            .await
            .unwrap_err()
            .kind,
    ];
    assert!(kinds.iter().all(|k| *k == ErrorKind::NotFound), "{kinds:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_save_whose_render_fails_still_announces_the_site_as_saved() {
    let f = fixture();
    let project = f.project("shop", SiteKind::Laravel);
    // nginx is installed but its factory files are gone, so `configure_all` fails *after*
    // `sites.json` has already been written — the "saved but not applied" case.
    for file in ["conf/mime.types", "conf/fastcgi_params"] {
        std::fs::remove_file(f.ctx.paths.service_dir("nginx", "1.30.5").join(file)).unwrap();
    }

    let err = add(&f.state, f.form("shop.test", &project, SiteKind::Laravel))
        .await
        .unwrap_err();

    assert!(
        err.hint.unwrap_or_default().contains("nginx"),
        "the pipeline's own hint survives the command layer"
    );
    assert_eq!(
        crate::sites::store::load(&f.ctx.paths).unwrap().len(),
        1,
        "the site really is saved"
    );
    assert_eq!(
        f.emitted(SITES_CHANGED),
        1,
        "a list that changed is announced even though the call failed"
    );
}

#[test]
fn a_new_site_needs_its_php_fpm_started_before_nginx() {
    let f = fixture();

    assert_eq!(
        services_for(&f.ctx, &stored_site("shop", SiteKind::Laravel, Some("8.4"))),
        vec!["php-8.4".to_string(), "nginx".to_string()],
        "spec §3.4 step 4: php-fpm first, then nginx"
    );
    assert_eq!(
        services_for(&f.ctx, &stored_site("docs", SiteKind::Static, None)),
        vec!["nginx".to_string()],
        "a static site needs no PHP at all"
    );
    assert_eq!(
        services_for(&f.ctx, &stored_site("old", SiteKind::Php, Some("8.2"))),
        vec!["php-8.4".to_string(), "nginx".to_string()],
        "a site whose own series is gone starts the series it actually falls back to"
    );
}

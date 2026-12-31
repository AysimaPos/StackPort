use super::checks_tests::{checks, ctx, healthy, site};
use super::*;
use crate::sites::model::SiteKind;
use std::os::unix::fs::PermissionsExt;

#[test]
fn a_fresh_clone_lists_env_app_key_and_vendor_with_their_fixes() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    std::fs::remove_file(tmp.path().join(".env")).unwrap();
    std::fs::write(tmp.path().join(".env.example"), "APP_KEY=\n").unwrap();
    std::fs::remove_dir_all(tmp.path().join("vendor")).unwrap();

    let findings = run(&site(tmp.path(), SiteKind::Laravel), &ctx());
    let by = |c: Check| findings.iter().find(|f| f.check == c).cloned();

    let env = by(Check::Env).expect("env finding");
    assert_eq!(env.severity, Severity::Error);
    assert!(
        env.fixable,
        "an .env.example is there, so the copy fix is offered"
    );

    let vendor = by(Check::Vendor).expect("vendor finding");
    assert!(vendor.fixable);

    // APP_KEY cannot be judged without an .env, so it is not reported at all yet
    assert!(by(Check::AppKey).is_none());
    assert!(by(Check::Overall).is_none());
}

#[test]
fn without_an_env_example_the_env_finding_offers_no_fix() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    std::fs::remove_file(tmp.path().join(".env")).unwrap();
    let env = run(&site(tmp.path(), SiteKind::Laravel), &ctx())
        .into_iter()
        .find(|f| f.check == Check::Env)
        .unwrap();
    assert!(!env.fixable);
    assert!(env.detail.contains(".env.example"), "{}", env.detail);
}

#[test]
fn an_empty_app_key_is_fixable_only_while_a_php_series_is_available() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    std::fs::write(
        tmp.path().join(".env"),
        "APP_KEY=\nAPP_URL=https://shop.test\n",
    )
    .unwrap();

    let finding = run(&site(tmp.path(), SiteKind::Laravel), &ctx())
        .into_iter()
        .find(|f| f.check == Check::AppKey)
        .unwrap();
    assert!(finding.fixable && finding.severity == Severity::Error);

    let mut no_php = ctx();
    no_php.php_installed.clear();
    no_php.fallback_php = None;
    let finding = run(&site(tmp.path(), SiteKind::Laravel), &no_php)
        .into_iter()
        .find(|f| f.check == Check::AppKey)
        .unwrap();
    assert!(!finding.fixable);
}

#[test]
fn vendor_is_not_fixable_without_composer() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    std::fs::remove_dir_all(tmp.path().join("vendor")).unwrap();
    let mut no_composer = ctx();
    no_composer.composer_installed = false;
    let finding = run(&site(tmp.path(), SiteKind::Laravel), &no_composer)
        .into_iter()
        .find(|f| f.check == Check::Vendor)
        .unwrap();
    assert!(!finding.fixable);
    assert!(finding.detail.contains("Composer"), "{}", finding.detail);
}

#[test]
fn a_wrong_app_url_and_wrong_db_settings_are_separate_fixable_warnings() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    std::fs::write(
        tmp.path().join(".env"),
        "APP_KEY=base64:abc\nAPP_URL=http://localhost\nDB_CONNECTION=sqlite\nDB_DATABASE=shop\n",
    )
    .unwrap();
    let findings = run(&site(tmp.path(), SiteKind::Laravel), &ctx());

    let url = findings.iter().find(|f| f.check == Check::AppUrl).unwrap();
    assert!(url.fixable && url.severity == Severity::Warn);
    assert!(url.detail.contains("https://shop.test"));

    let db = findings
        .iter()
        .find(|f| f.check == Check::Database)
        .unwrap();
    assert!(db.fixable);
    assert!(db.detail.contains("DB_CONNECTION"), "{}", db.detail);
}

#[test]
fn desired_values_never_rename_an_existing_database_but_fill_an_empty_one() {
    let with_name = "DB_DATABASE=acmestore\n";
    let pairs = desired_database(
        &site(std::path::Path::new("/tmp"), SiteKind::Laravel),
        &ctx(),
        with_name,
    );
    assert!(pairs.iter().all(|(k, _)| k != "DB_DATABASE"));
    assert!(pairs.contains(&("DB_HOST".to_string(), "127.0.0.1".to_string())));
    assert!(pairs.contains(&("DB_PORT".to_string(), "3306".to_string())));
    assert!(pairs.contains(&("DB_USERNAME".to_string(), "root".to_string())));

    let empty = "DB_DATABASE=\n";
    let pairs = desired_database(
        &site(std::path::Path::new("/tmp"), SiteKind::Laravel),
        &ctx(),
        empty,
    );
    assert!(pairs.contains(&("DB_DATABASE".to_string(), "shop".to_string())));
    assert_eq!(
        effective_database(
            &site(std::path::Path::new("/tmp"), SiteKind::Laravel),
            empty
        ),
        "shop"
    );
    assert_eq!(
        effective_database(
            &site(std::path::Path::new("/tmp"), SiteKind::Laravel),
            with_name
        ),
        "acmestore"
    );

    let mut no_mysql = ctx();
    no_mysql.mysql = None;
    assert!(desired_database(
        &site(std::path::Path::new("/tmp"), SiteKind::Laravel),
        &no_mysql,
        empty
    )
    .is_empty());
    assert_eq!(desired_app_url(&no_mysql).len(), 1);
}

#[test]
fn desired_env_puts_app_url_first_then_the_database_pairs() {
    let pairs = desired_env(
        &site(std::path::Path::new("/tmp"), SiteKind::Laravel),
        &ctx(),
        "DB_DATABASE=\n",
    );
    assert_eq!(
        pairs[0],
        ("APP_URL".to_string(), "https://shop.test".to_string())
    );
    assert!(pairs.iter().skip(1).any(|(k, _)| k == "DB_CONNECTION"));
    assert!(pairs.iter().skip(1).any(|(k, _)| k == "DB_DATABASE"));
}

#[test]
fn a_database_that_does_not_exist_yet_is_a_fixable_warning_only_while_mysql_answers() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    std::fs::write(
        tmp.path().join(".env"),
        "APP_KEY=base64:abc\nAPP_URL=https://shop.test\nDB_CONNECTION=mysql\nDB_HOST=127.0.0.1\n\
         DB_PORT=3306\nDB_DATABASE=missing_db\nDB_USERNAME=root\nDB_PASSWORD=\n",
    )
    .unwrap();

    let findings = run(&site(tmp.path(), SiteKind::Laravel), &ctx());
    let db = findings
        .iter()
        .find(|f| f.check == Check::DatabaseMissing)
        .unwrap();
    assert!(db.fixable);
    assert!(db.detail.contains("missing_db"));

    // MySQL down (or its listing failed): nothing is claimed about the database
    let mut down = ctx();
    if let Some(m) = down.mysql.as_mut() {
        m.running = false;
        m.databases = None;
    }
    assert!(run(&site(tmp.path(), SiteKind::Laravel), &down)
        .iter()
        .all(|f| f.check != Check::DatabaseMissing));
}

// ---- Fix round 1 ----

#[test]
fn an_env_that_is_actually_a_directory_is_reported_as_unreadable_not_missing() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    std::fs::remove_file(tmp.path().join(".env")).unwrap();
    std::fs::create_dir_all(tmp.path().join(".env")).unwrap();
    let findings = run(&site(tmp.path(), SiteKind::Laravel), &ctx());
    let f = findings
        .iter()
        .find(|f| f.check == Check::EnvUnreadable)
        .expect("a directory named .env is unreadable, not missing");
    assert_eq!(f.severity, Severity::Error);
    assert!(!f.fixable);
    assert!(
        checks(&findings).iter().all(|c| *c != Check::Env),
        "{findings:?}"
    );
    assert!(checks(&findings)
        .iter()
        .all(|c| *c != Check::AppKey && *c != Check::AppUrl && *c != Check::Database));
}

#[test]
fn an_env_that_exists_but_cannot_be_read_is_reported_as_unreadable_not_missing() {
    let tmp = tempfile::tempdir().unwrap();
    healthy(tmp.path());
    let env = tmp.path().join(".env");
    std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o000)).unwrap();
    if nix::unistd::geteuid().as_raw() == 0 {
        // root ignores file permission bits: cannot force the scenario, skip gracefully.
        std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o644)).unwrap();
        return;
    }
    let findings = run(&site(tmp.path(), SiteKind::Laravel), &ctx());
    std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o644)).unwrap();

    let f = findings
        .iter()
        .find(|f| f.check == Check::EnvUnreadable)
        .expect("an unreadable .env is unreadable, not missing");
    assert_eq!(f.severity, Severity::Error);
    assert!(!f.fixable);
    assert!(
        !f.detail.to_lowercase().contains("app_key"),
        "no file content leaks into the finding: {}",
        f.detail
    );
    assert!(checks(&findings).iter().all(|c| *c != Check::Env));
}

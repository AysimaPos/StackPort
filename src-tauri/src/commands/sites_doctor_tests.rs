use super::testkit::fixture;
use super::*;
use crate::commands::sites_doctor::doctor_fix;
use crate::commands::sites_env::env_preview;
use crate::core::errors::ErrorKind;
use crate::services::traits::mark_installed;
use crate::sites::doctor::Check;
use crate::sites::model::SiteKind;

#[tokio::test(flavor = "multi_thread")]
async fn a_check_without_a_fix_is_rejected() {
    let f = fixture();
    f.with_shop().await;

    for check in [Check::PhpVersion, Check::Folder, Check::Certificate] {
        let err = doctor_fix(&f.state, "shop".into(), check)
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::InvalidInput, "{check:?}");
        assert!(
            err.message.contains("otomatik düzeltme yok"),
            "{check:?}: {}",
            err.message
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_doctor_context_uses_the_live_my_cnf_port() {
    let f = fixture();
    let project = f.project("shop", SiteKind::Laravel);
    std::fs::write(
        project.join(".env"),
        "APP_KEY=base64:abc\nAPP_URL=http://localhost\n",
    )
    .unwrap();

    let dir = f.ctx.paths.service_dir("mysql", "8.4.11");
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    for bin in ["mysqld", "mysql", "mysqladmin"] {
        let path = dir.join("bin").join(bin);
        std::fs::write(&path, "#!/bin/sh\nexit 0\n").unwrap();
        crate::core::fsx::set_mode(&path, 0o755).unwrap();
    }
    mark_installed(&dir).unwrap();
    f.ctx
        .config
        .update(|c| c.mysql.active_version = Some("8.4.11".into()))
        .unwrap();
    // The live my.cnf has drifted away from `ports.mysql`; the doctor must follow the file.
    crate::mysql::cnf::ensure_my_cnf(&f.ctx.paths, "8.4", &dir, 3399).unwrap();
    assert_eq!(f.ctx.config.get().ports.mysql, 3306, "fixture sanity");

    add(&f.state, f.form("shop.test", &project, SiteKind::Laravel))
        .await
        .unwrap();

    let changes = env_preview(&f.state, "shop".into()).await.unwrap();
    let port = changes
        .iter()
        .find(|c| c.key == "DB_PORT")
        .expect("DB_PORT is proposed once MySQL is installed");
    assert_eq!(port.to, "3399");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_permission_fix_reports_the_chown_command_only_when_something_is_foreign() {
    let f = fixture();
    let project = f.with_shop().await;

    let result = doctor_fix(&f.state, "shop".into(), Check::Permissions)
        .await
        .unwrap();

    assert_eq!(
        result.command, None,
        "nothing in a temp tree belongs to another user"
    );
    assert_eq!(result.job_id, None);
    for dir in crate::sites::fixes::LARAVEL_CREATE {
        assert!(project.join(dir).is_dir(), "{dir}");
    }
}

/// Every `Check` variant. [`every_check_is_listed`] keeps this honest.
const ALL_CHECKS: [Check; 15] = [
    Check::Overall,
    Check::Folder,
    Check::DocumentRoot,
    Check::Env,
    Check::EnvUnreadable,
    Check::EnvInvalid,
    Check::AppKey,
    Check::Vendor,
    Check::Permissions,
    Check::AppUrl,
    Check::Database,
    Check::DatabaseMissing,
    Check::PhpVersion,
    Check::Certificate,
    Check::LaravelLog,
];

/// Exhaustiveness guard: no catch-all arm, so a variant added to `Check` stops this compiling
/// until it is handled — and the only sensible fix is to add it to [`ALL_CHECKS`] as well.
fn every_check_is_listed(check: Check) {
    match check {
        Check::Overall
        | Check::Folder
        | Check::DocumentRoot
        | Check::Env
        | Check::EnvUnreadable
        | Check::EnvInvalid
        | Check::AppKey
        | Check::Vendor
        | Check::Permissions
        | Check::AppUrl
        | Check::Database
        | Check::DatabaseMissing
        | Check::PhpVersion
        | Check::Certificate
        | Check::LaravelLog => {}
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_fix_dispatch_refuses_exactly_what_the_enum_says_is_not_fixable() {
    let f = fixture();
    f.with_shop().await;

    let mut refused = 0;
    for check in ALL_CHECKS {
        every_check_is_listed(check);
        if check.is_fixable() {
            continue;
        }
        let err = doctor_fix(&f.state, "shop".into(), check)
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::InvalidInput, "{check:?}");
        assert!(
            err.message.contains("otomatik düzeltme yok"),
            "{check:?}: {}",
            err.message
        );
        refused += 1;
    }
    assert_eq!(
        refused,
        ALL_CHECKS.len() - 7,
        "seven variants are fixable, the rest must all be refused"
    );
}

/// Addendum A4: the doctor proposes `DB_PORT` from the live `my.cnf`, and mysqld reads its
/// options from `[mysqld-<series>]` as well as `[mysqld]`. Reading only the plain group wrote
/// the configured default into the user's `.env` while the server listened somewhere else.
#[tokio::test(flavor = "multi_thread")]
async fn the_doctor_reads_the_db_port_from_the_version_suffixed_mysqld_group() {
    let f = fixture();
    let project = f.project("shop", SiteKind::Laravel);
    add(&f.state, f.form("shop.test", &project, SiteKind::Laravel))
        .await
        .unwrap();
    let mysql = f.ctx.paths.service_dir("mysql", "8.4.11");
    std::fs::create_dir_all(mysql.join("bin")).unwrap();
    std::fs::write(mysql.join("bin/mysqld"), b"").unwrap();
    mark_installed(&mysql).unwrap();
    crate::mysql::cnf::ensure_my_cnf(&f.ctx.paths, "8.4", &mysql, 3306).unwrap();
    let cnf = f.ctx.paths.mysql_cnf("8.4");
    let text = std::fs::read_to_string(&cnf).unwrap();
    std::fs::write(&cnf, format!("{text}\n[mysqld-8.4]\nport = 3399\n")).unwrap();

    let config = f.ctx.config.get();
    let site = crate::sites::store::load(&f.ctx.paths).unwrap().remove(0);
    let dctx = crate::commands::sites_doctor::doctor_ctx(
        &f.ctx,
        &config,
        &["8.4".to_string()],
        &site,
        false,
    );

    assert_eq!(
        dctx.mysql.as_ref().map(|m| m.port),
        Some(3399),
        "the doctor has to propose the port mysqld really binds"
    );
}

use super::view_tests::{ctx_with_fake_mysql, state_sharing};
use super::*;
use crate::core::config::ConfigStore;
use crate::core::paths::Paths;
use crate::installer::manifest::Manifest;
use crate::installer::steps::InstallCtx;
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread")]
async fn save_settings_rewrites_the_managed_port_and_reports_restart_required() {
    let (_tmp, ctx) = ctx_with_fake_mysql();
    // my.cnf has drifted to a different port than the one StackPort is configured for.
    let cnf_path = ctx.paths.mysql_cnf("8.4");
    let drifted = std::fs::read_to_string(&cnf_path)
        .unwrap()
        .replace("port = 3306", "port = 3399");
    std::fs::write(&cnf_path, drifted).unwrap();
    ctx.config.update(|c| c.ports.mysql = 13306).unwrap();
    let state = state_sharing(&ctx);

    let settings = MysqlSettings {
        max_connections: 120,
        ..MysqlSettings::default()
    };
    let output = save_settings_blocking(&ctx, &settings).unwrap();
    let result = finish(&state, output).await.unwrap();

    assert!(
        !result.view.running,
        "mysql-8.4 was never started in this test"
    );
    assert_eq!(result.restart_required, result.view.running);
    let cnf = std::fs::read_to_string(&cnf_path).unwrap();
    assert!(cnf.contains("port = 13306"), "{cnf}");
    assert!(!cnf.contains("port = 3399"), "{cnf}");
    assert!(cnf.contains("max_connections = 120"), "{cnf}");
}

#[test]
fn save_settings_rejects_out_of_range_values_without_touching_the_file() {
    let (_tmp, ctx) = ctx_with_fake_mysql();
    let cnf_path = ctx.paths.mysql_cnf("8.4");
    let before = std::fs::read_to_string(&cnf_path).unwrap();
    let bad = MysqlSettings {
        max_connections: 1,
        ..MysqlSettings::default()
    };
    let err = save_settings_blocking(&ctx, &bad).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
    assert_eq!(std::fs::read_to_string(&cnf_path).unwrap(), before);
}

#[test]
fn save_cnf_blocking_without_mysql_installed_is_not_installed() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let ctx = InstallCtx {
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
        manifest: Arc::new(Manifest::bundled().unwrap()),
        http: crate::installer::download::http_client().unwrap(),
        paths,
    };
    let err = save_cnf_blocking(&ctx, "[mysqld]\n").unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::NotInstalled);
}

/// Plan 03 backlog: mysqld reads my.cnf once, at startup, so a save only takes effect after
/// a restart — and the flag has to survive a page reload, which a React banner never could.
#[test]
fn a_saved_my_cnf_marks_the_running_server_as_stale() {
    let (_tmp, ctx) = ctx_with_fake_mysql();
    let rfc3339 =
        |at: std::time::SystemTime| chrono::DateTime::<chrono::Local>::from(at).to_rfc3339();
    let an_hour_ago = rfc3339(std::time::SystemTime::now() - std::time::Duration::from_secs(3600));
    let in_an_hour = rfc3339(std::time::SystemTime::now() + std::time::Duration::from_secs(3600));

    assert!(
        view_blocking(&ctx, true, Some(&an_hour_ago))
            .unwrap()
            .restart_required,
        "the file was written after that server started"
    );
    assert!(
        !view_blocking(&ctx, true, Some(&in_an_hour))
            .unwrap()
            .restart_required,
        "a server started after the save is already serving it"
    );
    assert!(
        !view_blocking(&ctx, true, None).unwrap().restart_required,
        "nothing running, nothing to restart"
    );
}

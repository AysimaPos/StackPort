use super::saves::restart_required;
use super::*;
use crate::core::config::ConfigStore;
use crate::core::events::RecordingSink;
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::installer::manifest::Manifest;
use crate::installer::steps::InstallCtx;
use crate::services::registry::Registry;
use crate::services::traits::mark_installed;
use std::sync::Arc;

pub(super) fn ctx_with_fake_mysql() -> (tempfile::TempDir, InstallCtx) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let dir = paths.service_dir("mysql", "8.4.11");
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    for b in ["mysqld", "mysql", "mysqladmin", "mysqldump"] {
        std::fs::write(dir.join("bin").join(b), "#!/bin/sh\nexit 0\n").unwrap();
        crate::core::fsx::set_mode(&dir.join("bin").join(b), 0o755).unwrap();
    }
    mark_installed(&dir).unwrap();
    let ctx = InstallCtx {
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
        manifest: Arc::new(Manifest::bundled().unwrap()),
        http: crate::installer::download::http_client().unwrap(),
        paths,
    };
    crate::mysql::cnf::ensure_my_cnf(&ctx.paths, "8.4", &dir, 3306).unwrap();
    (tmp, ctx)
}

#[test]
fn view_reports_install_state_settings_connection_and_no_databases_when_stopped() {
    let (_tmp, ctx) = ctx_with_fake_mysql();
    let v = view_blocking(&ctx, false, None).unwrap();
    assert!(v.installed && !v.running);
    assert_eq!(v.series.as_deref(), Some("8.4"));
    assert_eq!(v.version.as_deref(), Some("8.4.11"));
    assert_eq!(v.port, 3306);
    assert_eq!(v.connection.host, "127.0.0.1");
    assert!(!v.connection.password_set);
    assert!(v.connection.env_snippet.contains("DB_PASSWORD=\n"));
    assert!(v.databases.is_none());
    assert_eq!(v.settings, crate::mysql::cnf::MysqlSettings::default());
    assert!(v.cnf.contains("[mysqld]"));
    assert!(v.phpmyadmin_url.is_none());
    let json = serde_json::to_value(&v).unwrap();
    assert!(
        json["dataDirSize"].is_number()
            && json["connection"]["passwordSet"] == false
            && json["cnfPath"].is_string()
    );
}

#[test]
fn view_without_mysql_installed_is_empty_but_valid() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let ctx = InstallCtx {
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
        manifest: Arc::new(Manifest::bundled().unwrap()),
        http: crate::installer::download::http_client().unwrap(),
        paths,
    };
    let v = view_blocking(&ctx, false, None).unwrap();
    assert!(!v.installed && v.series.is_none() && v.cnf.is_empty() && v.databases.is_none());
}

/// A real `AppState` sharing `ctx`'s paths/config. `Supervisor::new` (called from
/// `set_runtime`) already calls `refresh()` on construction, so it does discover the fake
/// install and register a `Stopped` slot for `mysql-8.4` — `is_running` still reports
/// `false` because that slot's state is `Stopped`, not `Running`, never because no slot
/// exists at all.
pub(super) fn state_sharing(ctx: &InstallCtx) -> AppState {
    let state = AppState::new(
        Arc::new(RecordingSink::default()),
        ctx.manifest.clone(),
        Arc::new(Registry::default_registry()),
        ctx.http.clone(),
    );
    state.set_runtime(RuntimeCtx {
        paths: ctx.paths.clone(),
        config: ctx.config.clone(),
    });
    state
}

/// Item 4: `config.mysql.active_version` is a hand-editable string that ends up in
/// `config/mysql/<series>/my.cnf`. A poisoned one degrades to "no preference" instead of
/// building a path out of `..`.
#[test]
fn a_poisoned_active_version_is_ignored_rather_than_turned_into_a_path() {
    let (_tmp, ctx) = ctx_with_fake_mysql();
    for bad in ["../../etc", "8.4/../x", "8 4", ""] {
        ctx.config
            .update(|c| c.mysql.active_version = Some(bad.to_string()))
            .unwrap();
        assert_eq!(
            active_series(&ctx).as_deref(),
            Some("8.4"),
            "active_version {bad:?} must fall back to the installed series"
        );
        let v = view_blocking(&ctx, false, None).unwrap();
        assert!(v.installed && v.cnf.contains("[mysqld]"));
        assert!(
            v.cnf_path
                .starts_with(&ctx.paths.mysql_config_dir("8.4").display().to_string()),
            "{}",
            v.cnf_path
        );
    }
}

#[test]
fn restart_required_counts_starting_and_running_only() {
    assert!(!restart_required(None));
    assert!(!restart_required(Some(ServiceState::Stopped)));
    assert!(restart_required(Some(ServiceState::Starting)));
    assert!(restart_required(Some(ServiceState::Running)));
    assert!(!restart_required(Some(ServiceState::Stopping)));
    assert!(!restart_required(Some(ServiceState::Failed)));
}

#[test]
fn the_phpmyadmin_url_carries_a_non_default_http_port() {
    let (_tmp, ctx) = ctx_with_fake_mysql();
    let pma = ctx.paths.service_dir("phpmyadmin", "5.2.3");
    std::fs::create_dir_all(&pma).unwrap();
    std::fs::write(pma.join("index.php"), "<?php").unwrap();
    mark_installed(&pma).unwrap();

    assert_eq!(
        view_blocking(&ctx, false, None)
            .unwrap()
            .phpmyadmin_url
            .as_deref(),
        Some("http://phpmyadmin.localhost")
    );

    ctx.config.update(|c| c.ports.http = 8080).unwrap();

    assert_eq!(
        view_blocking(&ctx, false, None)
            .unwrap()
            .phpmyadmin_url
            .as_deref(),
        Some("http://phpmyadmin.localhost:8080")
    );
}

#[test]
fn view_names_a_password_mismatch_when_a_running_servers_listing_fails_with_access_denied() {
    let (_tmp, ctx) = ctx_with_fake_mysql();
    let dir = ctx.paths.service_dir("mysql", "8.4.11");
    std::fs::write(
        dir.join("bin/mysql"),
        "#!/bin/sh\necho \"ERROR 1045 (28000): Access denied for user 'root'@'localhost' (using password: YES)\" >&2\nexit 1\n",
    )
    .unwrap();

    let v = view_blocking(&ctx, true, None).unwrap();

    assert!(v.databases.is_none());
    let err = v
        .databases_error
        .as_ref()
        .expect("a running server's failed listing must carry a databases_error");
    assert_eq!(
        err.hint.as_deref(),
        Some(
            "Kayıtlı root şifresi sunucudakiyle eşleşmiyor olabilir. MySQL'i durdurup Şifreyi sıfırla bölümünden yeni şifre belirle."
        )
    );
    let rendered = serde_json::to_value(&v).unwrap().to_string();
    assert!(
        !rendered.contains("Access denied"),
        "raw server/client output must never reach the frontend: {rendered}"
    );
}

#[test]
fn view_keeps_the_servers_own_hint_when_the_listing_failure_is_not_a_password_mismatch() {
    let (_tmp, ctx) = ctx_with_fake_mysql();
    let dir = ctx.paths.service_dir("mysql", "8.4.11");
    std::fs::write(
        dir.join("bin/mysql"),
        "#!/bin/sh\necho \"ERROR 2002 (HY000): Can't connect\" >&2\nexit 1\n",
    )
    .unwrap();

    let v = view_blocking(&ctx, true, None).unwrap();

    assert!(v.databases.is_none());
    let err = v
        .databases_error
        .as_ref()
        .expect("a running server's failed listing must carry a databases_error");
    assert_eq!(
        err.hint.as_deref(),
        Some("Root şifresi doğru mu ve servis çalışıyor mu?")
    );
}

#[test]
fn view_has_no_databases_error_while_stopped_even_if_the_client_would_fail() {
    let (_tmp, ctx) = ctx_with_fake_mysql();
    let dir = ctx.paths.service_dir("mysql", "8.4.11");
    std::fs::write(
        dir.join("bin/mysql"),
        "#!/bin/sh\necho \"ERROR 1045 (28000): Access denied\" >&2\nexit 1\n",
    )
    .unwrap();

    let v = view_blocking(&ctx, false, None).unwrap();

    assert!(v.databases.is_none());
    assert!(v.databases_error.is_none());
}

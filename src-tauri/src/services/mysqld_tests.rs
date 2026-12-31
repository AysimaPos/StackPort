use super::*;
use crate::core::config::ConfigStore;
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use std::sync::Arc;
use std::time::Duration;

fn rt(paths: &Paths) -> RuntimeCtx {
    RuntimeCtx {
        paths: paths.clone(),
        config: Arc::new(ConfigStore::load_or_default(paths).unwrap()),
    }
}

#[test]
fn runtime_spec_health_and_stop_policy_follow_the_spec() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let ctx = rt(&paths);
    let r = MysqlRuntime {
        series: "8.4".into(),
        version: "8.4.11".into(),
        path: paths.service_dir("mysql", "8.4.11"),
    };
    assert_eq!(r.id(), "mysql-8.4");
    assert_eq!(r.display_name(), "MySQL 8.4.11");
    assert_eq!(r.kind(), "mysql");
    assert!(r.dependencies().is_empty());
    assert_eq!(r.endpoint(&ctx).as_deref(), Some("127.0.0.1:3306"));
    let spec = r.spawn_spec(&ctx).unwrap();
    assert!(spec.program.ends_with("services/mysql/8.4.11/bin/mysqld"));
    assert_eq!(
        spec.args,
        vec![format!(
            "--defaults-file={}",
            paths.mysql_cnf("8.4").display()
        )]
    );
    assert_eq!(
        spec.env,
        vec![(
            "PATH".to_string(),
            "/usr/bin:/bin:/usr/sbin:/sbin".to_string()
        )]
    );
    assert_eq!(spec.cwd, paths.root());
    assert!(spec.log_path.ends_with("logs/mysql-8.4.out.log"));
    assert_eq!(
        r.health(&ctx),
        HealthCheck::TcpConnect(std::net::SocketAddr::from(([127, 0, 0, 1], 3306)))
    );
    assert_eq!(r.health_timeout(), Duration::from_secs(90));
    let stop = r.stop_policy();
    assert_eq!(stop.graceful, Signal::SIGTERM);
    assert_eq!(stop.graceful_timeout, Duration::from_secs(60));
    assert_eq!(stop.term_timeout, Duration::from_secs(10));
    // 60 s SIGTERM wait + 10 s second SIGTERM wait + 2 s SIGKILL wait + 1 s margin.
    assert_eq!(
        crate::services::runtime::stop_budget(&stop),
        Duration::from_secs(73)
    );
    assert!(r.reload_signal().is_none());
    assert_eq!(r.config_files(&ctx), vec![paths.mysql_cnf("8.4")]);
    assert_eq!(
        r.log_files(&ctx),
        vec![paths.mysql_error_log(), paths.service_out_log("mysql-8.4")]
    );
    // my.cnf's `log-error` receives every diagnostic; the spawn log above stays empty.
    assert_eq!(r.diagnostics_log(&ctx), Some(paths.mysql_error_log()));
}

#[test]
fn preflight_validates_the_cnf_before_checking_the_port() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let dir = paths.service_dir("mysql", "8.4.11");
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(
        dir.join("bin/mysqld"),
        "#!/bin/sh\necho 'mysqld: [ERROR] Wrong group definition' >&2\nexit 1\n",
    )
    .unwrap();
    crate::core::fsx::set_mode(&dir.join("bin/mysqld"), 0o755).unwrap();
    std::fs::create_dir_all(paths.mysql_config_dir("8.4")).unwrap();
    std::fs::write(paths.mysql_cnf("8.4"), "[mysqld\n").unwrap();
    let r = MysqlRuntime {
        series: "8.4".into(),
        version: "8.4.11".into(),
        path: dir,
    };
    let err = r.preflight(&rt(&paths)).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
}

#[test]
fn preflight_checks_the_port_my_cnf_actually_binds_not_the_configured_default() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let dir = paths.service_dir("mysql", "8.4.11");
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(dir.join("bin/mysqld"), "#!/bin/sh\nexit 0\n").unwrap();
    crate::core::fsx::set_mode(&dir.join("bin/mysqld"), 0o755).unwrap();
    std::fs::create_dir_all(paths.mysql_config_dir("8.4")).unwrap();

    // Something is already listening on this ephemeral port; my.cnf has drifted to point at
    // it while `ports.mysql` (the configured default, 3306) stays free.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let busy_port = listener.local_addr().unwrap().port();
    std::fs::write(
        paths.mysql_cnf("8.4"),
        format!("[mysqld]\nport = {busy_port}\n"),
    )
    .unwrap();

    let ctx = rt(&paths);
    assert_eq!(
        ctx.config.get().ports.mysql,
        3306,
        "configured default, for contrast"
    );
    let r = MysqlRuntime {
        series: "8.4".into(),
        version: "8.4.11".into(),
        path: dir,
    };
    let err = r.preflight(&ctx).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::PortInUse);
    assert!(
        err.message.contains(&busy_port.to_string()),
        "{}",
        err.message
    );
    drop(listener);
}

#[test]
fn endpoint_and_health_use_the_port_my_cnf_actually_binds() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::create_dir_all(paths.mysql_config_dir("8.4")).unwrap();
    // my.cnf's port has drifted from ports.mysql (a raw edit, or a save not yet reloaded)
    std::fs::write(paths.mysql_cnf("8.4"), "[mysqld]\nport = 3399\n").unwrap();
    let ctx = rt(&paths);
    let r = MysqlRuntime {
        series: "8.4".into(),
        version: "8.4.11".into(),
        path: paths.service_dir("mysql", "8.4.11"),
    };
    assert_eq!(
        ctx.config.get().ports.mysql,
        3306,
        "config default, for contrast"
    );
    assert_eq!(r.endpoint(&ctx).as_deref(), Some("127.0.0.1:3399"));
    assert_eq!(
        r.health(&ctx),
        HealthCheck::TcpConnect(std::net::SocketAddr::from(([127, 0, 0, 1], 3399)))
    );
}

/// A real Mach-O binary, ad-hoc signed, at `<mysql dir>/bin/mysqld`, plus a live process running
/// it. `pidfile::exe_of` compares the kernel's own path, so the stand-in has to be a genuine
/// executable rather than a shell script (whose exe would be `/bin/sh`).
fn spawned_standin(dir: &std::path::Path) -> std::process::Child {
    let exe = dir.join(crate::services::mysql::MYSQLD_BIN);
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::copy("/bin/sleep", &exe).unwrap();
    crate::core::fsx::set_mode(&exe, 0o755).unwrap();
    assert!(std::process::Command::new("/usr/bin/codesign")
        .args(["--force", "-s", "-"])
        .arg(&exe)
        .status()
        .unwrap()
        .success());
    std::process::Command::new(&exe).arg("300").spawn().unwrap()
}

/// Addendum A5: `mysql::reset` runs `mysqld --init-file --skip-networking` over the same data
/// directory and records its pid. A supervised mysqld started on top of that dies on
/// `Unable to lock ./ibdata1` — a `Failed` card with a reason nobody can connect to the reset
/// they started a moment ago. The preflight refuses instead, and says why.
#[test]
fn preflight_refuses_while_the_password_reset_server_is_still_running() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let dir = paths.service_dir("mysql", "8.4.11");
    let mut child = spawned_standin(&dir);
    crate::process::pidfile::write_pid(&crate::mysql::reset::reset_pid_file(&paths), child.id())
        .unwrap();
    let r = MysqlRuntime {
        series: "8.4".into(),
        version: "8.4.11".into(),
        path: dir,
    };

    let err = r.preflight(&rt(&paths)).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::Conflict);
    assert_eq!(err.message, "Şifre sıfırlama süreci hâlâ çalışıyor");
    let _ = child.kill();
    let _ = child.wait();
}

/// The verification is the whole point: a reset pid file that outlived a reboot names a number
/// the kernel has since given to somebody else, and it must not block MySQL from ever starting
/// again. The start then proceeds and fails on its own merits (this fake is not a mysqld).
#[test]
fn a_reset_pid_file_naming_a_foreign_process_does_not_block_the_start() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let dir = paths.service_dir("mysql", "8.4.11");
    let mut child = spawned_standin(&paths.service_dir("impostor", "1.0"));
    crate::process::pidfile::write_pid(&crate::mysql::reset::reset_pid_file(&paths), child.id())
        .unwrap();
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(dir.join("bin/mysqld"), "#!/bin/sh\nexit 1\n").unwrap();
    crate::core::fsx::set_mode(&dir.join("bin/mysqld"), 0o755).unwrap();
    std::fs::create_dir_all(paths.mysql_config_dir("8.4")).unwrap();
    std::fs::write(paths.mysql_cnf("8.4"), "[mysqld]\nport = 3306\n").unwrap();
    let r = MysqlRuntime {
        series: "8.4".into(),
        version: "8.4.11".into(),
        path: dir,
    };

    let err = r.preflight(&rt(&paths)).unwrap_err();

    assert_ne!(
        err.kind,
        crate::core::errors::ErrorKind::Conflict,
        "an unverifiable pid must never stand in for a running reset: {err:?}"
    );
    let _ = child.kill();
    let _ = child.wait();
}

use super::*;
use crate::core::config::ConfigStore;
use crate::core::events::RecordingSink;
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::installer::manifest::Manifest;
use crate::services::registry::Registry;

#[tokio::test(flavor = "multi_thread")]
async fn boot_sweeps_validation_scratch_dirs_left_by_a_previous_session() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    // A candidate nginx.conf a crash left behind mid-validation.
    let stale = paths.nginx_tmp_dir().join("validate").join("abc");
    std::fs::create_dir_all(&stale).unwrap();
    std::fs::write(stale.join("nginx.conf"), "worker_processes 2;").unwrap();

    let state = AppState::new(
        Arc::new(RecordingSink::default()),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().unwrap(),
    );
    state.set_runtime(RuntimeCtx {
        paths: paths.clone(),
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
    });
    // Nothing is installed in this root, so the rest of the boot sequence is a no-op —
    // except the DNS server, which boots on its own free port.
    state
        .runtime()
        .unwrap()
        .config
        .update(|c| c.ports.dns = crate::dns::testkit::free_port())
        .unwrap();
    boot_services(
        state.supervisor().unwrap(),
        state.install_ctx().unwrap(),
        state.dns().unwrap(),
        state.sites_ops.clone(),
        state.sink.clone(),
    )
    .await;

    assert!(!paths.nginx_tmp_dir().join("validate").exists());
    assert_eq!(
        state.dns().unwrap().status().state,
        crate::services::runtime::ServiceState::Running,
        "DNS autostarts by default"
    );
    state.dns().unwrap().stop().await.unwrap();
}

/// Plan 02 backlog: nothing in the boot sequence has a command behind it, so a failure there
/// used to reach the log and nowhere else. It now also reaches the UI as `app:error`.
#[tokio::test(flavor = "multi_thread")]
async fn boot_reports_a_failed_autostart_to_the_ui() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    // Enough for `configure_all` to succeed, and a `bin/nginx` that cannot possibly run:
    // `nginx -t` is the first thing the preflight does, so nothing ever binds a port here.
    let php = paths.service_dir("php", "8.4.24");
    std::fs::create_dir_all(php.join("sbin")).unwrap();
    std::fs::write(php.join("sbin/php-fpm"), b"").unwrap();
    crate::services::traits::mark_installed(&php).unwrap();
    let nginx = paths.service_dir("nginx", "1.30.5");
    std::fs::create_dir_all(nginx.join("bin")).unwrap();
    std::fs::create_dir_all(nginx.join("conf")).unwrap();
    std::fs::write(nginx.join("bin/nginx"), b"").unwrap();
    std::fs::write(nginx.join("conf/mime.types"), "types {}\n").unwrap();
    std::fs::write(nginx.join("conf/fastcgi_params"), "fastcgi_param X y;\n").unwrap();
    crate::services::traits::mark_installed(&nginx).unwrap();

    let sink = Arc::new(RecordingSink::default());
    let state = AppState::new(
        sink.clone(),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().unwrap(),
    );
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    config
        .update(|c| {
            c.ports.dns = crate::dns::testkit::free_port();
            apply_autostart(c, "nginx", true);
        })
        .unwrap();
    state.set_runtime(RuntimeCtx {
        paths: paths.clone(),
        config,
    });

    boot_services(
        state.supervisor().unwrap(),
        state.install_ctx().unwrap(),
        state.dns().unwrap(),
        state.sites_ops.clone(),
        state.sink.clone(),
    )
    .await;

    let events = sink.events.lock().unwrap().clone();
    let reported: Vec<&serde_json::Value> = events
        .iter()
        .filter(|(name, _)| name == crate::core::events::APP_ERROR)
        .map(|(_, payload)| payload)
        .collect();
    assert_eq!(
        reported.len(),
        1,
        "exactly one failure — the re-render and DNS both succeed here: {events:?}"
    );
    assert!(
        reported[0]["message"]
            .as_str()
            .is_some_and(|m| !m.is_empty()),
        "a boot failure has to reach the UI: {events:?}"
    );
    assert_eq!(
        state.supervisor().unwrap().status("nginx").map(|s| s.state),
        Some(crate::services::runtime::ServiceState::Failed),
        "and it really is the autostart that failed"
    );
    let _ = state.dns().unwrap().stop().await;
}

#[test]
fn spawn_boot_if_configured_is_a_no_op_without_a_runtime() {
    // No runtime set: `state.supervisor()`/`state.install_ctx()` both error out, so this
    // must return without ever reaching `tauri::async_runtime::spawn` (which would panic
    // outside a Tauri/tokio context) — no #[tokio::test] needed for that branch.
    let state = AppState::new(
        Arc::new(RecordingSink::default()),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().unwrap(),
    );
    spawn_boot_if_configured(&state);
}

/// Addendum A5 (review I2): `adopt_orphans` can block for ~17 s stopping an orphaned
/// password-reset mysqld, and it must be **finished** before `start_all` spawns anything —
/// so it runs inside the boot's blocking body, ahead of `configure_all`.
///
/// The ordering is what this pins, from the outside: `php-8.4` has a live pid file and
/// autostart on, but no `php-fpm.conf`/`php.ini` at all. Adoption first leaves it `Running`
/// on the pid it took over; a `start_all` that got there first would have failed its
/// preflight on the missing configuration and left the slot `Failed`.
#[tokio::test(flavor = "multi_thread")]
async fn boot_finishes_adopting_orphans_before_start_all_touches_anything() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let sbin = paths.service_dir("php", "8.4.24").join("sbin");
    std::fs::create_dir_all(&sbin).unwrap();
    let exe = sbin.join("php-fpm");
    // A real Mach-O binary, ad-hoc signed: `pidfile::exe_of` compares the kernel's own path,
    // and an unsigned copy can be refused outright on this machine.
    std::fs::copy("/bin/sleep", &exe).unwrap();
    crate::core::fsx::set_mode(&exe, 0o755).unwrap();
    assert!(std::process::Command::new("/usr/bin/codesign")
        .args(["--force", "-s", "-"])
        .arg(&exe)
        .status()
        .unwrap()
        .success());
    crate::services::traits::mark_installed(&paths.service_dir("php", "8.4.24")).unwrap();
    let mut child = std::process::Command::new(&exe).arg("300").spawn().unwrap();
    let pid = child.id();
    crate::process::pidfile::write_pid(&paths.service_pid_file("php-8.4"), pid).unwrap();

    let state = AppState::new(
        Arc::new(RecordingSink::default()),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().unwrap(),
    );
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    config
        .update(|c| {
            c.ports.dns = crate::dns::testkit::free_port();
            apply_autostart(c, "php-8.4", true);
        })
        .unwrap();
    state.set_runtime(RuntimeCtx {
        paths: paths.clone(),
        config,
    });

    boot_services(
        state.supervisor().unwrap(),
        state.install_ctx().unwrap(),
        state.dns().unwrap(),
        state.sites_ops.clone(),
        state.sink.clone(),
    )
    .await;

    let status = state.supervisor().unwrap().status("php-8.4").unwrap();
    assert_eq!(
        status.state,
        crate::services::runtime::ServiceState::Running,
        "the orphan was adopted before start_all could try (and fail) to start it"
    );
    assert_eq!(
        status.pid,
        Some(pid),
        "and it is the very process we planted"
    );
    let _ = state.dns().unwrap().stop().await;
    let _ = child.kill();
    let _ = child.wait();
}

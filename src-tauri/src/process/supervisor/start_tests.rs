use super::*;
// Explicit since the split (Plan 07): `mod.rs` no longer imports these, so `use super::*` no
// longer carries them into this file.
use super::harness::{harness, plant_daemon, supervisor_for, wait_for};
use crate::core::config::ConfigStore;
use crate::core::errors::ErrorKind;
use crate::core::events::RecordingSink;
use crate::core::paths::Paths;
use crate::process::signals::Signal;
use crate::services::runtime::Runtime;
use crate::services::testkit::{
    diag_log, fake, fake_diagnosing, fake_on_port, fake_runtime, fake_versioned, FakeRuntime,
};
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread")]
async fn immediate_exit_is_failed_with_log_tail() {
    let (_tmp, sup, _sink) = harness(
        false,
        vec![fake("bad", "echo 'config error: boom' >&2; exit 3")],
    );
    let err = sup.start("bad").await.unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ProcessFailed);
    assert!(
        err.details.as_deref().unwrap_or("").contains("boom"),
        "{err:?}"
    );
    let status = sup.status("bad").unwrap();
    assert_eq!(status.state, ServiceState::Failed);
    assert!(status.pid.is_none());
}

/// mysqld writes every diagnostic to its own `log-error` file and nothing to stdout/stderr. A
/// failed start has to report what that file gained during this attempt — not the empty spawn
/// log, and not an older failure still sitting in the same file.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_start_reports_what_the_diagnostics_log_gained_during_the_attempt() {
    let (_tmp, sup, _sink) = harness(
        false,
        vec![fake_diagnosing(
            "db",
            "echo 'real reason' >> \"$DIAG_LOG\"; exit 1",
        )],
    );
    std::fs::write(diag_log(&sup.ctx().paths, "db"), "old failure line\n").unwrap();
    let err = sup.start("db").await.unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ProcessFailed);
    let details = err.details.clone().unwrap_or_default();
    assert!(details.contains("real reason"), "{err:?}");
    assert!(!details.contains("old failure line"), "{err:?}");
    let status = sup.status("db").unwrap();
    assert_eq!(status.state, ServiceState::Failed);
    assert_eq!(status.error.and_then(|e| e.details), err.details);
}

/// Without a diagnostics log of its own, the reason is what the daemon printed to
/// stdout/stderr during this attempt; what an earlier run left in that log is history.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_start_without_a_diagnostics_log_reports_this_attempts_output() {
    let (_tmp, sup, _sink) = harness(false, vec![fake("web", "echo 'stderr reason' >&2; exit 1")]);
    std::fs::write(sup.ctx().paths.service_out_log("web"), "old stderr line\n").unwrap();
    let err = sup.start("web").await.unwrap_err();
    let details = err.details.clone().unwrap_or_default();
    assert!(details.contains("stderr reason"), "{err:?}");
    assert!(!details.contains("old stderr line"), "{err:?}");
}

/// A crash long after a healthy start is diagnosed the same way: from what the diagnostics log
/// gained since the spawn.
#[tokio::test(flavor = "multi_thread")]
async fn a_crash_while_running_reports_what_the_diagnostics_log_gained_since_the_spawn() {
    let (tmp, sup, _sink) = harness(
        false,
        vec![fake_diagnosing(
            "db",
            "while [ ! -f crash.now ]; do sleep 0.05; done; \
             echo 'crash reason' >> \"$DIAG_LOG\"; exit 3",
        )],
    );
    std::fs::write(diag_log(&sup.ctx().paths, "db"), "old failure line\n").unwrap();
    assert_eq!(sup.start("db").await.unwrap().state, ServiceState::Running);
    // The daemon crashes only once it has been reported healthy, whatever the machine's load.
    std::fs::write(tmp.path().join("crash.now"), b"").unwrap();
    let failed = wait_for(Duration::from_secs(10), || {
        sup.status("db")
            .map(|s| s.state == ServiceState::Failed)
            .unwrap_or(false)
    })
    .await;
    let status = sup.status("db").unwrap();
    assert!(failed, "{status:?}");
    let details = status.error.and_then(|e| e.details).unwrap_or_default();
    assert!(details.contains("crash reason"), "{details:?}");
    assert!(!details.contains("old failure line"), "{details:?}");
}

/// An orphan adopted from a previous session is marked at adoption: when it crashes, the
/// details show what its diagnostics log gained since then, not what that session left there.
#[tokio::test(flavor = "multi_thread")]
async fn an_adopted_orphan_that_crashes_reports_what_its_diagnostics_log_gained_since_adoption() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    // The fixture's binary is the runtime's own program: adoption compares the two exactly now,
    // so a daemon has to be started from the file its `spawn_spec` names.
    let sleep = plant_daemon(&paths, "fake/1.0/bin", "sleep");
    // Own process group plus a reaper standing in for launchd, for the reasons given in
    // `adopts_an_orphan_whose_binary_lives_under_services`.
    let mut child = std::process::Command::new(&sleep)
        .arg("30")
        .process_group(0)
        .spawn()
        .unwrap();
    let pid = child.id();
    crate::process::pidfile::write_pid(&paths.service_pid_file("orphan"), pid).unwrap();
    let reap = tokio::task::spawn_blocking(move || {
        let _ = child.wait();
    });
    let diag = diag_log(&paths, "orphan");
    std::fs::write(&diag, "old failure line\n").unwrap();
    let orphan: Arc<dyn Runtime> = Arc::new(FakeRuntime {
        diagnostics: true,
        program: sleep.clone(),
        ..fake_runtime("orphan", "")
    });
    let sup = supervisor_for(&paths, vec![orphan]);

    sup.adopt_orphans();
    assert_eq!(sup.status("orphan").unwrap().state, ServiceState::Running);
    let mut log = std::fs::OpenOptions::new()
        .append(true)
        .open(&diag)
        .unwrap();
    writeln!(log, "crash reason").unwrap();
    crate::process::signals::signal_pid(pid, Signal::SIGKILL).unwrap();
    let failed = wait_for(Duration::from_secs(10), || {
        sup.status("orphan")
            .map(|s| s.state == ServiceState::Failed)
            .unwrap_or(false)
    })
    .await;
    let status = sup.status("orphan").unwrap();
    assert!(failed, "{status:?}");
    let details = status.error.and_then(|e| e.details).unwrap_or_default();
    assert!(details.contains("crash reason"), "{details:?}");
    assert!(!details.contains("old failure line"), "{details:?}");
    let _ = reap.await;
}

#[tokio::test(flavor = "multi_thread")]
async fn adopts_an_orphan_whose_binary_lives_under_services() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let bin_dir = paths.service_dir("fake", "1.0").join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let sleep = bin_dir.join("sleep");
    std::fs::copy("/bin/sleep", &sleep).unwrap();
    crate::core::fsx::set_mode(&sleep, 0o755).unwrap();
    // `.process_group(0)` makes each fixture its own process group leader, exactly like a
    // real daemon `spawn_daemon` started in a previous StackPort session — that is what lets
    // `stop`'s `killpg`-based signalling reach it at all. And unlike a *real* orphan (whose
    // original StackPort process has already exited, so launchd reparents and reaps it), this
    // fixture's direct OS parent is this very test process — so without reaping it ourselves
    // as it exits, it would linger as a zombie that `kill(pid, 0)` still reports as "alive",
    // defeating the liveness checks below. A background task standing in for launchd fixes
    // that for both fixtures.
    let mut child = std::process::Command::new(&sleep)
        .arg("30")
        .process_group(0)
        .spawn()
        .unwrap();
    let pid = child.id();
    crate::process::pidfile::write_pid(&paths.service_pid_file("orphan"), pid).unwrap();
    let reap_orphan = tokio::task::spawn_blocking(move || {
        let _ = child.wait();
    });
    let mut foreign = std::process::Command::new("/bin/sleep")
        .arg("30")
        .process_group(0)
        .spawn()
        .unwrap();
    let foreign_pid = foreign.id();
    crate::process::pidfile::write_pid(&paths.service_pid_file("foreign"), foreign_pid).unwrap();
    let reap_foreign = tokio::task::spawn_blocking(move || {
        let _ = foreign.wait();
    });
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    let ctx = Arc::new(RuntimeCtx {
        paths: paths.clone(),
        config,
    });
    let orphan: Arc<dyn Runtime> = Arc::new(FakeRuntime {
        program: sleep.clone(),
        ..fake_runtime("orphan", "")
    });
    let foreign_rt: Arc<dyn Runtime> = Arc::new(FakeRuntime {
        program: sleep,
        ..fake_runtime("foreign", "")
    });
    let sup = Supervisor::with_instances(
        ctx,
        Arc::new(RecordingSink::default()),
        vec![orphan, foreign_rt],
    );
    sup.adopt_orphans();
    assert_eq!(sup.status("orphan").unwrap().state, ServiceState::Running);
    assert_eq!(sup.status("orphan").unwrap().pid, Some(pid));
    assert_eq!(
        sup.status("foreign").unwrap().state,
        ServiceState::Stopped,
        "a /bin/sleep is not ours"
    );
    assert!(!paths.service_pid_file("foreign").exists());
    let stopped = sup.stop("orphan").await.unwrap();
    assert_eq!(stopped.state, ServiceState::Stopped);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !crate::process::pidfile::is_alive(pid),
        "now that it is its own process group leader, stop must actually kill it"
    );
    let _ = std::process::Command::new("/bin/kill")
        .arg(foreign_pid.to_string())
        .status();
    let _ = reap_orphan.await;
    let _ = reap_foreign.await;
}

/// A start that cannot have its port is refused in `preflight`, before anything is spawned — so
/// there is no pid to write, and a pid file left over from this attempt would be adopted at the
/// next launch as a process that never existed.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_blocked_by_a_busy_port_fails_without_writing_a_pid_file() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (_tmp, sup, _sink) = harness(false, vec![fake_on_port("web", "sleep 30", port)]);

    let err = sup.start("web").await.unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::PortInUse);
    let status = sup.status("web").unwrap();
    assert_eq!(status.state, ServiceState::Failed);
    assert!(
        status
            .message
            .unwrap_or_default()
            .contains(&port.to_string()),
        "the message names the port that is taken"
    );
    assert!(
        !sup.ctx().paths.service_pid_file("web").exists(),
        "nothing was spawned, so nothing may claim a pid"
    );
    drop(listener);
}

/// A running service whose newest installed version can be moved on, the way an install does it.
async fn running_version(first: &str) -> (tempfile::TempDir, Arc<Supervisor>, impl Fn(&str)) {
    let installed = Arc::new(std::sync::Mutex::new(first.to_string()));
    let seen = installed.clone();
    let (tmp, sup, _sink) = harness(
        false,
        vec![fake_versioned("web", "sleep 30", move || {
            Some(seen.lock().unwrap().clone())
        })],
    );
    sup.start("web").await.unwrap();
    let set = move |version: &str| *installed.lock().unwrap() = version.to_string();
    (tmp, sup, set)
}

/// The last step of an update: the process that still runs the old version gives way to one of
/// the new version.
#[tokio::test(flavor = "multi_thread")]
async fn restart_outdated_replaces_a_process_of_an_older_version() {
    let (_tmp, sup, install) = running_version("1.0.0").await;
    let old = sup.status("web").unwrap().pid;
    install("1.0.1");
    sup.refresh();

    let status = sup.restart_outdated("web").await.unwrap().unwrap();

    assert_eq!(status.state, ServiceState::Running);
    assert_ne!(status.pid, old, "a new process");
    assert_eq!(status.version.as_deref(), Some("1.0.1"));
    assert_eq!(status.pending_version, None);
    let _ = sup.stop("web").await;
}

/// A service the user stopped — before the update or while it was downloading — is not started
/// behind their back.
#[tokio::test(flavor = "multi_thread")]
async fn restart_outdated_leaves_a_stopped_service_stopped() {
    let (_tmp, sup, install) = running_version("1.0.0").await;
    install("1.0.1");
    sup.refresh();
    sup.stop("web").await.unwrap();

    assert!(sup.restart_outdated("web").await.unwrap().is_none());

    assert_eq!(sup.status("web").unwrap().state, ServiceState::Stopped);
}

#[tokio::test(flavor = "multi_thread")]
async fn restart_outdated_does_not_touch_a_current_process() {
    let (_tmp, sup, _install) = running_version("1.0.0").await;
    let pid = sup.status("web").unwrap().pid;

    assert!(sup.restart_outdated("web").await.unwrap().is_none());

    assert_eq!(sup.status("web").unwrap().pid, pid);
    let _ = sup.stop("web").await;
}

/// The new version checks the configuration before the old one is stopped for it.
#[tokio::test(flavor = "multi_thread")]
async fn restart_outdated_keeps_the_process_when_the_new_version_refuses_its_configuration() {
    let installed = Arc::new(std::sync::Mutex::new("1.0.0".to_string()));
    let seen = installed.clone();
    let runtime = FakeRuntime {
        pre_reload_error: Some("unknown directive".into()),
        version: Arc::new(move || Some(seen.lock().unwrap().clone())),
        ..fake_runtime("web", "sleep 30")
    };
    let (_tmp, sup, _sink) = harness(false, vec![Arc::new(runtime)]);
    let old = sup.start("web").await.unwrap();
    *installed.lock().unwrap() = "1.0.1".into();
    sup.refresh();

    let err = sup.restart_outdated("web").await.unwrap_err();

    assert_eq!(err.kind, ErrorKind::ConfigInvalid);
    let now = sup.status("web").unwrap();
    assert_eq!((now.state, now.pid), (ServiceState::Running, old.pid));
    assert_eq!(now.pending_version.as_deref(), Some("1.0.1"));
    let _ = sup.stop("web").await;
}

/// Removing the version an update left behind must not cost the user a running service.
#[tokio::test(flavor = "multi_thread")]
async fn only_the_running_version_is_protected_from_removal() {
    let (_tmp, sup, install) = running_version("1.0.1").await;

    let err = sup.uninstall_guard("web", None, "1.0.1").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    drop(sup.uninstall_guard("web", None, "1.0.0").unwrap());

    // The process counts, not what the next start would run.
    install("1.0.2");
    sup.refresh();
    let err = sup.uninstall_guard("web", None, "1.0.1").unwrap_err();
    assert!(err.message.contains("1.0.1"), "{}", err.message);
    assert!(
        err.hint.unwrap().contains("yeniden başlat"),
        "stopping it is not needed: a restart moves it to the newer version"
    );
    drop(sup.uninstall_guard("web", None, "1.0.2").unwrap());
    let _ = sup.stop("web").await;
}

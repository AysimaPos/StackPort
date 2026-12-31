use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use crate::core::config::ConfigStore;
use crate::core::events::RecordingSink;
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::process::pidfile;
use crate::process::signals::Signal;
use crate::process::supervisor::harness::{
    plant_daemon as plant, run_daemon as run, supervisor_for, supervisor_for_with, wait_for,
};
use crate::process::supervisor::signalseam::RecordingSignals;
use crate::process::supervisor::Supervisor;
use crate::services::runtime::ServiceState;
use crate::services::testkit::{fake_mysqld, fake_program};

fn root() -> (tempfile::TempDir, Paths) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    (tmp, paths)
}

/// Both binaries live under `services/`, which is all the old check asked: a pid file for php-8.4
/// naming a running nginx was adopted as php-fpm, and the next "stop php-8.4" would have taken the
/// web server down with it.
#[tokio::test(flavor = "multi_thread")]
async fn a_pid_file_pointing_at_a_foreign_binary_is_not_adopted_and_the_file_is_removed() {
    let (_tmp, paths) = root();
    let ours = plant(&paths, "php/8.4.24/sbin", "php-fpm");
    let impostor = plant(&paths, "nginx/1.30.5/bin", "nginx");
    let child = run(&impostor);
    let pid_file = paths.service_pid_file("php-8.4");
    pidfile::write_pid(&pid_file, child.0.id()).unwrap();
    let sup = supervisor_for(&paths, vec![fake_program("php-8.4", ours)]);

    sup.adopt_orphans();

    assert_eq!(
        sup.status("php-8.4").unwrap().state,
        ServiceState::Stopped,
        "a process that is not this service's own program is not this service"
    );
    assert!(!pid_file.exists(), "and the file that claimed it is gone");
}

/// `..` used to survive the comparison: `Path::starts_with` compares components, so a path that
/// climbs back out of `services/` still "started with" it. Both sides are normalised now, so the
/// program this runtime really spawns is `nginx` — and the live php-fpm is not it.
#[tokio::test(flavor = "multi_thread")]
async fn a_program_path_that_climbs_out_through_dot_dot_is_not_adopted() {
    let (_tmp, paths) = root();
    let ours = plant(&paths, "php/8.4.24/sbin", "php-fpm");
    plant(&paths, "nginx/1.30.5/bin", "nginx");
    let child = run(&ours);
    let pid_file = paths.service_pid_file("php-8.4");
    pidfile::write_pid(&pid_file, child.0.id()).unwrap();
    let climbing = paths
        .services()
        .join("php/8.4.24/sbin/../../../nginx/1.30.5/bin/nginx");
    let sup = supervisor_for(&paths, vec![fake_program("php-8.4", climbing)]);

    sup.adopt_orphans();

    assert_eq!(sup.status("php-8.4").unwrap().state, ServiceState::Stopped);
    assert!(!pid_file.exists());
}

/// The ordinary case, and the one that has to keep working: the pid really is running the binary
/// this runtime starts, so the service is taken over rather than abandoned.
#[tokio::test(flavor = "multi_thread")]
async fn a_pid_file_whose_program_matches_is_adopted_and_the_slot_becomes_running() {
    let (_tmp, paths) = root();
    let ours = plant(&paths, "php/8.4.24/sbin", "php-fpm");
    let child = run(&ours);
    let pid = child.0.id();
    pidfile::write_pid(&paths.service_pid_file("php-8.4"), pid).unwrap();
    let sup = supervisor_for(&paths, vec![fake_program("php-8.4", ours)]);

    sup.adopt_orphans();

    let status = sup.status("php-8.4").unwrap();
    assert_eq!(status.state, ServiceState::Running);
    assert_eq!(status.pid, Some(pid));
    assert!(
        paths.service_pid_file("php-8.4").exists(),
        "an adopted service keeps its pid file"
    );
}

/// 8.4.28 was installed next to a running 8.4.24 and the app died before a restart. The process is
/// still this service; treating it as a stranger deleted its pid file and left it holding the
/// socket (or MySQL's data directory) that the new version then could not get.
#[tokio::test(flavor = "multi_thread")]
async fn a_process_from_another_patch_version_of_the_series_is_adopted() {
    let (_tmp, paths) = root();
    let old = plant(&paths, "php/8.4.24/sbin", "php-fpm");
    let new = plant(&paths, "php/8.4.28/sbin", "php-fpm");
    let child = run(&old);
    let pid = child.0.id();
    pidfile::write_pid(&paths.service_pid_file("php-8.4"), pid).unwrap();
    let sup = supervisor_for(&paths, vec![fake_program("php-8.4", new)]);

    sup.adopt_orphans();

    let status = sup.status("php-8.4").unwrap();
    assert_eq!(status.state, ServiceState::Running);
    assert_eq!(status.pid, Some(pid));
    assert_eq!(
        status.version.as_deref(),
        Some("8.4.24"),
        "it says which version is really running"
    );
}

/// The real nginx runtime names its version, so an adopted older process has to be told apart from
/// the version that would start next.
#[tokio::test(flavor = "multi_thread")]
async fn an_adopted_older_version_is_named_and_the_newer_one_is_pending() {
    let (_tmp, paths) = root();
    let old = plant(&paths, "nginx/1.30.5/bin", "nginx");
    plant(&paths, "nginx/1.30.9/bin", "nginx");
    for version in ["1.30.5", "1.30.9"] {
        crate::services::traits::mark_installed(&paths.service_dir("nginx", version)).unwrap();
    }
    let child = run(&old);
    pidfile::write_pid(&paths.service_pid_file("nginx"), child.0.id()).unwrap();
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    config.update(|c| c.restart_policy.enabled = false).unwrap();
    let ctx = Arc::new(RuntimeCtx {
        paths: paths.clone(),
        config,
    });
    let sup = Supervisor::new(ctx, Arc::new(RecordingSink::default()));

    sup.adopt_orphans();

    let status = sup.status("nginx").unwrap();
    assert_eq!(status.state, ServiceState::Running);
    assert_eq!(status.name, "Nginx 1.30.5");
    assert_eq!(status.version.as_deref(), Some("1.30.5"));
    assert_eq!(status.pending_version.as_deref(), Some("1.30.9"));
}

/// The same program from another *series* is another service: php-8.3 is not php-8.4.
#[tokio::test(flavor = "multi_thread")]
async fn a_process_from_another_series_is_not_adopted() {
    let (_tmp, paths) = root();
    let other = plant(&paths, "php/8.3.37/sbin", "php-fpm");
    let ours = plant(&paths, "php/8.4.28/sbin", "php-fpm");
    let child = run(&other);
    let pid_file = paths.service_pid_file("php-8.4");
    pidfile::write_pid(&pid_file, child.0.id()).unwrap();
    let sup = supervisor_for(&paths, vec![fake_program("php-8.4", ours)]);

    sup.adopt_orphans();

    assert_eq!(sup.status("php-8.4").unwrap().state, ServiceState::Stopped);
    assert!(!pid_file.exists());
}

/// A pid file whose process is long gone is not an orphan, it is litter. `pidfile::alive_pid_in`
/// already deleted it before it answered `None`, so this pins behaviour rather than fixing it —
/// and it is the reason the rewritten loop needs no branch of its own for a dead pid.
#[tokio::test(flavor = "multi_thread")]
async fn a_pid_file_for_a_dead_pid_is_removed_silently() {
    let (_tmp, paths) = root();
    let ours = plant(&paths, "php/8.4.24/sbin", "php-fpm");
    let mut child = Command::new("/bin/sh")
        .args(["-c", "exit 0"])
        .spawn()
        .unwrap();
    let dead = child.id();
    child.wait().unwrap();
    let pid_file = paths.service_pid_file("php-8.4");
    pidfile::write_pid(&pid_file, dead).unwrap();
    let sup = supervisor_for(&paths, vec![fake_program("php-8.4", ours)]);

    sup.adopt_orphans();

    assert_eq!(sup.status("php-8.4").unwrap().state, ServiceState::Stopped);
    assert!(
        !pid_file.exists(),
        "the litter is swept up, not stepped over"
    );
}

/// The reset server is `mysqld` with the grant tables about to be rewritten and nothing else in
/// StackPort aware of it, so an app that died mid-reset must not leave it running — and it is not
/// a service either, so it is stopped rather than adopted into a slot.
#[tokio::test(flavor = "multi_thread")]
async fn a_password_reset_server_left_behind_by_a_crash_is_stopped_not_adopted() {
    let (_tmp, paths) = root();
    let mysqld = plant(&paths, "mysql/8.4.11/bin", "mysqld");
    let child = run(&mysqld);
    let pid = child.0.id();
    let pid_file = crate::mysql::reset::reset_pid_file(&paths);
    pidfile::write_pid(&pid_file, pid).unwrap();
    let signals = RecordingSignals::surviving(1);
    let sup = supervisor_for_with(
        &paths,
        vec![fake_mysqld("mysql-8.4", mysqld)],
        signals.clone(),
    );

    sup.adopt_orphans();

    let stopped = wait_for(Duration::from_secs(5), || !pid_file.exists()).await;
    assert!(stopped, "the pid file goes once the server is stopped");
    assert_eq!(signals.signals_for(pid), vec![Signal::SIGTERM]);
    assert_eq!(
        sup.status("mysql-8.4").unwrap().state,
        ServiceState::Stopped,
        "the reset server is never adopted as the MySQL service"
    );
}

/// A pid file that outlived a reboot names a number the kernel has since given to somebody else.
/// It is swept up, and nothing is signalled: the verification is the whole point.
#[tokio::test(flavor = "multi_thread")]
async fn a_reset_pid_file_naming_a_foreign_process_is_removed_without_a_signal() {
    let (_tmp, paths) = root();
    let mysqld = plant(&paths, "mysql/8.4.11/bin", "mysqld");
    let impostor = plant(&paths, "nginx/1.30.5/bin", "nginx");
    let child = run(&impostor);
    let pid_file = crate::mysql::reset::reset_pid_file(&paths);
    pidfile::write_pid(&pid_file, child.0.id()).unwrap();
    let signals = RecordingSignals::surviving(1);
    let sup = supervisor_for_with(
        &paths,
        vec![fake_mysqld("mysql-8.4", mysqld)],
        signals.clone(),
    );

    sup.adopt_orphans();

    assert!(!pid_file.exists());
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        signals.sent().is_empty(),
        "a pid that could not be verified is never signalled: {:?}",
        signals.sent()
    );
}

/// Review I2: the boot calls `adopt_orphans()` and then, a second later, starts every autostart
/// service — so a reset `mysqld` that is still flushing InnoDB when the supervised one spawns
/// means `Unable to lock ./ibdata1` and a `Failed` card nobody can explain. The sweep therefore
/// has to be **finished** when `adopt_orphans` returns, not merely scheduled.
///
/// The seam's first liveness probe is deliberately slow, so this asserts ordering rather than
/// luck: with the stop detached, nothing would have been signalled yet at this line.
#[tokio::test(flavor = "multi_thread")]
async fn the_reset_sweep_finishes_before_adopt_orphans_returns() {
    let (_tmp, paths) = root();
    let mysqld = plant(&paths, "mysql/8.4.11/bin", "mysqld");
    let child = run(&mysqld);
    let pid = child.0.id();
    let pid_file = crate::mysql::reset::reset_pid_file(&paths);
    pidfile::write_pid(&pid_file, pid).unwrap();
    let signals = RecordingSignals::surviving_slowly(1, Duration::from_millis(200));
    let sup = supervisor_for_with(
        &paths,
        vec![fake_mysqld("mysql-8.4", mysqld)],
        signals.clone(),
    );

    sup.adopt_orphans();

    assert_eq!(
        signals.signals_for(pid),
        vec![Signal::SIGTERM],
        "the stop ran inside the sweep, not on a task the boot never waits for"
    );
    assert!(
        !pid_file.exists(),
        "and the pid file is already gone when the boot moves on to start_all"
    );
}

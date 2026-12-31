use super::testkit::{ctx, fixture, okay, runner_after_sweep, Fixture};
use super::*;
use crate::core::events::RecordingSink;
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::process::cmd::fake::{ok, FakeRunner};
use crate::process::testkit::{ChildGuard, DaemonGuard};
use crate::services::runtime::ServiceState;
use crate::uninstall::plan::{plan, StepId, UninstallOptions};
use std::path::PathBuf;
use std::sync::Arc;

/// Plants a long-running executable at `<root>/services/<rel>/<name>`.
///
/// macOS AMFI SIGKILLs a bare copy of `/bin/sleep` the moment it execs: the copy still carries
/// Apple's signature, which no longer matches where the file now lives. `codesign --force -s -`
/// turns it back into an ordinary user binary; it writes only this temp file and never touches
/// the keychain (the same fixture `doctor::facts::processes`' tests use).
fn plant_binary(paths: &Paths, rel: &str, name: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let dir = paths.services().join(rel);
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join(name);
    std::fs::copy("/bin/sleep", &exe).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let signed = std::process::Command::new("/usr/bin/codesign")
        .args(["--force", "-s", "-"])
        .arg(&exe)
        .status()
        .expect("codesign should be runnable");
    assert!(signed.success(), "ad-hoc signing the planted binary failed");
    exe
}

/// Triage row 77: a php-fpm left over from a session that crashed is in no `sup.list()`, so the
/// uninstall used to delete its binary, its socket and its data out from under a live process.
/// The stop step sweeps for it (`doctor::facts::processes::sweep_orphans`) and stops it.
#[tokio::test(flavor = "multi_thread")]
async fn the_stop_step_also_stops_a_process_the_supervisor_never_adopted() {
    let mut f = fixture(runner_after_sweep(vec![]));
    let exe = plant_binary(&f.paths, "php/8.4.24/sbin", "php-fpm");
    let mut child = ChildGuard(std::process::Command::new(&exe).arg("300").spawn().unwrap());
    let pid = child.0.id();
    std::thread::sleep(std::time::Duration::from_millis(150));
    assert!(
        child.0.try_wait().unwrap().is_none(),
        "the planted daemon died on its own — the test would prove nothing"
    );
    // The sweep finds it, and the look after the SIGTERM finds nothing.
    f.state.runner = Arc::new(FakeRunner::new(vec![
        ok(&format!("{pid} {} 300\n", exe.display())),
        ok(""),
    ]));

    let outcome = stop_everything(&f.state, &|_| {}).await;

    assert!(
        matches!(&outcome, Ok((StepStatus::Done, _))),
        "nothing was left running: {outcome:?}"
    );
    // The kernel's own answer, not the fake's: the process really did take the signal.
    let mut status = None;
    for _ in 0..40 {
        status = child.0.try_wait().unwrap();
        if status.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    use std::os::unix::process::ExitStatusExt;
    assert_eq!(
        status.and_then(|s| s.signal()),
        Some(15),
        "the orphan should have been SIGTERMed"
    );
}

/// A supervised daemon whose binary really is `<root>/services/nginx/…/sbin/nginx` — an
/// ad-hoc-signed `sleep` — so the orphan sweep would find it if it were ever asked to.
struct PlantedDaemon {
    id: String,
    exe: PathBuf,
}

impl crate::services::runtime::Runtime for PlantedDaemon {
    fn id(&self) -> String {
        self.id.clone()
    }
    fn display_name(&self) -> String {
        format!("Fake {}", self.id)
    }
    fn kind(&self) -> &'static str {
        "fake"
    }
    fn version(&self) -> Option<String> {
        None
    }
    fn endpoint(&self, _: &RuntimeCtx) -> Option<String> {
        None
    }
    fn dependencies(&self) -> Vec<String> {
        Vec::new()
    }
    fn preflight(&self, _: &RuntimeCtx) -> crate::core::errors::AppResult<()> {
        Ok(())
    }
    fn spawn_spec(
        &self,
        ctx: &RuntimeCtx,
    ) -> crate::core::errors::AppResult<crate::process::child::SpawnSpec> {
        Ok(crate::process::child::SpawnSpec {
            program: self.exe.clone(),
            args: vec!["300".into()],
            env: Vec::new(),
            cwd: ctx.paths.root().to_path_buf(),
            log_path: ctx.paths.service_out_log(&self.id),
        })
    }
    fn health(&self, _: &RuntimeCtx) -> crate::process::health::HealthCheck {
        crate::process::health::HealthCheck::PidAlive(0)
    }
    fn health_timeout(&self) -> std::time::Duration {
        std::time::Duration::from_secs(3)
    }
    fn stop_policy(&self) -> crate::services::runtime::StopPolicy {
        crate::services::runtime::StopPolicy {
            graceful: crate::process::signals::Signal::SIGQUIT,
            graceful_timeout: std::time::Duration::from_millis(300),
            term_timeout: std::time::Duration::from_millis(300),
        }
    }
    fn reload_signal(&self) -> Option<crate::process::signals::Signal> {
        None
    }
    fn config_files(&self, _: &RuntimeCtx) -> Vec<PathBuf> {
        Vec::new()
    }
    fn log_files(&self, _: &RuntimeCtx) -> Vec<PathBuf> {
        Vec::new()
    }
}

/// Puts one live supervised daemon into the fixture's `AppState` and answers the stop step's
/// orphan sweep with a listing that names it — which is the whole point: a **supervised**
/// process must be stopped by the supervisor, never signalled out of band by the sweep.
async fn supervise_a_live_daemon(
    f: &mut Fixture,
) -> (Arc<crate::process::supervisor::Supervisor>, u32) {
    let exe = plant_binary(&f.paths, "nginx/1.30.5/sbin", "nginx");
    let rt = f.state.runtime().unwrap();
    let sup = crate::process::supervisor::Supervisor::with_instances(
        rt,
        Arc::new(RecordingSink::default()),
        vec![Arc::new(PlantedDaemon {
            id: crate::services::nginx::NGINX_ID.to_string(),
            exe: exe.clone(),
        })],
    );
    sup.start(crate::services::nginx::NGINX_ID).await.unwrap();
    let pid = sup
        .status(crate::services::nginx::NGINX_ID)
        .and_then(|s| s.pid)
        .expect("the planted daemon should be running");
    if let Ok(mut slot) = f.state.supervisor.write() {
        *slot = Some(sup.clone());
    }
    f.state.runner = Arc::new(FakeRunner::new(vec![ok(&format!(
        "{pid} {} 300\n",
        exe.display()
    ))]));
    (sup, pid)
}

/// Review fix round 1, C1: a service the supervisor **is** managing must be stopped through the
/// supervisor. Signalling it out of band makes the monitor read a crash, and the restart policy
/// then brings it back — into the root this run is about to delete.
#[tokio::test(flavor = "multi_thread")]
async fn the_stop_step_stops_a_supervised_service_through_the_supervisor() {
    let mut f = fixture(runner_after_sweep(vec![]));
    let (sup, pid) = supervise_a_live_daemon(&mut f).await;
    let _guard = DaemonGuard(Some(pid));
    let login = okay();
    let options = UninstallOptions::default();
    let steps = plan(&f.facts, &options);
    let stop = steps
        .iter()
        .find(|s| s.id == StepId::StopServices)
        .cloned()
        .unwrap();

    let result = run_step(&ctx(&f, &login), &stop, &options).await;

    let id = crate::services::nginx::NGINX_ID;
    assert_eq!(result.status, StepStatus::Done, "{result:?}");
    assert_eq!(
        sup.status(id).map(|s| s.state),
        Some(ServiceState::Stopped),
        "a supervised stop ends Stopped; Failed means it was signalled out of band"
    );
    // The restart policy's backoff is a second: nothing may come back into the root the run is
    // about to empty.
    tokio::time::sleep(std::time::Duration::from_millis(1600)).await;
    assert_eq!(
        sup.status(id).map(|s| s.state),
        Some(ServiceState::Stopped),
        "no restart may be scheduled for a service the uninstall stopped"
    );
    assert_eq!(
        remove_root_allowed(&result),
        Ok(()),
        "and the root removal proceeds"
    );
}

/// The second guard the same fix adds: even when the sweep does see a pid, one the supervisor
/// knows about is never signalled here — `stop_all` owns it, with its own policy and its own
/// budget.
#[test]
fn a_pid_the_supervisor_knows_is_never_signalled_out_of_band() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let exe = plant_binary(&paths, "php/8.4.24/sbin", "php-fpm");
    let mut child = ChildGuard(std::process::Command::new(&exe).arg("300").spawn().unwrap());
    let pid = child.0.id();
    std::thread::sleep(std::time::Duration::from_millis(150));
    let runner = FakeRunner::new(vec![ok(&format!("{pid} {} 300\n", exe.display()))]);

    let left = stop_stragglers(&paths, &runner, &[pid]);

    assert!(
        left.is_empty(),
        "a known pid is not this function's to report"
    );
    assert!(
        child.0.try_wait().unwrap().is_none(),
        "and it must still be running: the supervisor stops it, not the sweep"
    );
}

/// Addendum A10, the last sliver of the C1 hole: `Supervisor::stop_all` **skips** a `Failed`
/// slot on purpose, so the auto-restart its policy already scheduled survives — right choice for
/// "Tümünü durdur", wrong one for an uninstall, which is about to empty the root that restart
/// would land in. The uninstall's stop step settles those slots too, which retires the slot's
/// generation and is exactly what the monitor re-checks before acting on a scheduled restart.
#[tokio::test(flavor = "multi_thread")]
async fn the_stop_step_also_settles_a_failed_slot_so_no_restart_lands_in_the_emptied_root() {
    let f = fixture(runner_after_sweep(vec![]));
    let rt = f.state.runtime().unwrap();
    let id = "php-8.4";
    let sup = crate::process::supervisor::Supervisor::with_instances(
        rt,
        Arc::new(RecordingSink::default()),
        // Exits by itself a third of a second in: the monitor reads a crash, marks the slot
        // `Failed` and schedules a restart one second later.
        vec![crate::services::testkit::fake(id, "sleep 0.3")],
    );
    sup.start(id).await.unwrap();
    let failed = {
        let sup = sup.clone();
        let mut hit = false;
        for _ in 0..100 {
            if sup.status(id).map(|s| s.state) == Some(ServiceState::Failed) {
                hit = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        hit
    };
    assert!(failed, "{:?}", sup.status(id));
    if let Ok(mut slot) = f.state.supervisor.write() {
        *slot = Some(sup.clone());
    }

    let outcome = stop_everything(&f.state, &|_| {}).await;

    assert!(matches!(&outcome, Ok((StepStatus::Done, _))), "{outcome:?}");
    assert_eq!(
        sup.status(id).map(|s| s.state),
        Some(ServiceState::Stopped),
        "a Failed slot the uninstall passed over keeps its scheduled restart"
    );
    // Past the policy's one-second backoff: nothing may come back.
    tokio::time::sleep(std::time::Duration::from_millis(1600)).await;
    assert_eq!(
        sup.status(id).map(|s| s.state),
        Some(ServiceState::Stopped),
        "and the scheduled restart must have been cancelled, not merely delayed"
    );
}

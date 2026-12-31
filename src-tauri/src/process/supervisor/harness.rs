use super::*;
// Explicit since the split (Plan 07): `mod.rs` no longer imports these, so `use super::*` no
// longer carries them into this file.
use crate::core::config::ConfigStore;
use crate::core::events::RecordingSink;
use crate::core::paths::Paths;
use crate::process::testkit::ChildGuard;
use crate::services::runtime::Runtime;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::time::Duration;

/// Plants a long-running executable at `<root>/services/<rel>/<name>`.
///
/// macOS AMFI SIGKILLs a bare copy of `/bin/sleep` the moment it execs: the copy still carries
/// Apple's signature, which no longer matches where the file now lives. `codesign --force -s -`
/// turns it back into an ordinary user binary; it writes only this temp file and never touches the
/// keychain (the same fixture `doctor::fixes`'s tests use).
pub(super) fn plant_daemon(paths: &Paths, rel: &str, name: &str) -> PathBuf {
    let dir = paths.services().join(rel);
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join(name);
    std::fs::copy("/bin/sleep", &exe).unwrap();
    crate::core::fsx::set_mode(&exe, 0o755).unwrap();
    let signed = std::process::Command::new("/usr/bin/codesign")
        .args(["--force", "-s", "-"])
        .arg(&exe)
        .status()
        .expect("codesign should be runnable");
    assert!(signed.success(), "ad-hoc signing the planted binary failed");
    exe
}

/// Runs a planted binary as its own process group leader, exactly as `spawn_daemon` would have in
/// the session these fixtures stand in for — that is what lets a `killpg`-based stop reach it.
pub(super) fn run_daemon(exe: &std::path::Path) -> ChildGuard {
    let mut guard = ChildGuard(
        std::process::Command::new(exe)
            .arg("300")
            .process_group(0)
            .spawn()
            .unwrap(),
    );
    std::thread::sleep(Duration::from_millis(150));
    assert!(
        guard.0.try_wait().unwrap().is_none(),
        "the planted binary died on its own — the test would prove nothing"
    );
    guard
}

/// A supervisor over a root that already exists: the adoption tests plant real binaries under it
/// and write real pid files before the supervisor is built. Automatic restarts are off, so a
/// fixture that is killed mid-test stays where the assertions can see it.
pub(super) fn supervisor_for(paths: &Paths, instances: Vec<Arc<dyn Runtime>>) -> Arc<Supervisor> {
    supervisor_for_with(paths, instances, super::signalseam::real())
}

/// The same, with a signal seam of the caller's choosing — the reset sweep signals a process the
/// test planted, and a recording seam is what lets it watch that without killing anything.
pub(super) fn supervisor_for_with(
    paths: &Paths,
    instances: Vec<Arc<dyn Runtime>>,
    signals: Arc<dyn super::Signals>,
) -> Arc<Supervisor> {
    let config = Arc::new(ConfigStore::load_or_default(paths).unwrap());
    config.update(|c| c.restart_policy.enabled = false).unwrap();
    let ctx = Arc::new(RuntimeCtx {
        paths: paths.clone(),
        config,
    });
    Supervisor::with_instances_and_signals(
        ctx,
        Arc::new(RecordingSink::default()),
        instances,
        signals,
    )
}

pub(super) fn harness(
    restart_enabled: bool,
    instances: Vec<Arc<dyn Runtime>>,
) -> (tempfile::TempDir, Arc<Supervisor>, Arc<RecordingSink>) {
    harness_with(restart_enabled, instances, super::signalseam::real())
}

/// The same, with a signal seam of the caller's choosing.
pub(super) fn harness_with(
    restart_enabled: bool,
    instances: Vec<Arc<dyn Runtime>>,
    signals: Arc<dyn super::Signals>,
) -> (tempfile::TempDir, Arc<Supervisor>, Arc<RecordingSink>) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    config
        .update(|c| {
            c.restart_policy.enabled = restart_enabled;
            c.restart_policy.max_restarts = 2;
        })
        .unwrap();
    let ctx = Arc::new(RuntimeCtx { paths, config });
    let sink = Arc::new(RecordingSink::default());
    let sup = Supervisor::with_instances_and_signals(ctx, sink.clone(), instances, signals);
    (tmp, sup, sink)
}

/// Puts a slot into `Running` with `pid` on record, without spawning anything: what the stop
/// tests need when the signals themselves are recorded rather than sent.
pub(super) fn pretend_running(sup: &Arc<Supervisor>, id: &str, pid: u32) {
    sup.update(id, |slot| {
        slot.status.state = ServiceState::Running;
        slot.status.pid = Some(pid);
    });
}

/// Every `service:status` event recorded for `id`, as state names in order.
pub(super) fn states_of(sink: &RecordingSink, id: &str) -> Vec<String> {
    sink.events
        .lock()
        .map(|events| {
            events
                .iter()
                .filter(|(name, payload)| {
                    name == crate::core::events::SERVICE_STATUS && payload["id"] == id
                })
                .map(|(_, payload)| payload["state"].as_str().unwrap_or_default().to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// Polls `predicate` every 50 ms until it holds, or `deadline` elapses; returns whether it
/// held. Timing-sensitive supervisor behaviour (a crash, a restart backoff) is observed this
/// way rather than with a fixed sleep, so a loaded machine only makes these tests slower.
pub(super) async fn wait_for(deadline: Duration, mut predicate: impl FnMut() -> bool) -> bool {
    let until = tokio::time::Instant::now() + deadline;
    loop {
        if predicate() {
            return true;
        }
        if tokio::time::Instant::now() >= until {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

pub(super) fn generation_of(sup: &Supervisor, id: &str) -> u64 {
    sup.slots.lock().unwrap().get(id).unwrap().generation
}

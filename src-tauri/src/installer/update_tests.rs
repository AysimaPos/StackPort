use super::*;
use crate::core::errors::ErrorKind;
use crate::core::events::RecordingSink;
use crate::core::jobs::{JobInfo, JobStatus};
use crate::core::paths::Paths;
use crate::installer::install::testkit::{
    fixture, state_with, FAKE_ID, FAKE_VERSION, OTHER_VERSION, PAYLOAD, USER_FILE,
};
use crate::process::supervisor::Supervisor;
use crate::services::runtime::ServiceState;
use crate::services::testkit::{fake_runtime, FakeRuntime};
use crate::services::traits::{installed_versions_in, mark_installed, INSTALLED_MARKER};
use std::sync::Arc;
use std::time::Duration;

/// A state with [`FAKE_VERSION`] installed and [`OTHER_VERSION`] listed next to it.
fn installed_state() -> (tempfile::TempDir, AppState, Paths) {
    let (tmp, paths, source) = fixture();
    let dir = paths.service_dir(FAKE_ID, FAKE_VERSION);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(PAYLOAD), b"payload").unwrap();
    mark_installed(&dir).unwrap();
    let state = state_with(&paths, source, false);
    (tmp, state, paths)
}

/// Gives the state `service` as the fake package's own, which like the real ones always starts the
/// newest installed version.
fn with_service(state: &AppState, paths: &Paths, service: FakeRuntime) -> Arc<Supervisor> {
    let ctx = state.runtime().unwrap();
    ctx.config
        .update(|c| c.restart_policy.enabled = false)
        .unwrap();
    let packages = paths.service_root(FAKE_ID);
    let sup = Supervisor::with_instances(
        ctx,
        Arc::new(RecordingSink::default()),
        vec![Arc::new(FakeRuntime {
            version: Arc::new(move || {
                installed_versions_in(&packages, INSTALLED_MARKER)
                    .first()
                    .map(|(version, _)| version.clone())
            }),
            ..service
        })],
    );
    *state.supervisor.write().unwrap() = Some(sup.clone());
    sup
}

async fn finished(state: &AppState, job: &str) -> JobInfo {
    state
        .jobs
        .wait(job, Duration::from_secs(20))
        .await
        .expect("the job is known")
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_installs_next_to_the_old_version_and_restarts_the_running_service() {
    let (_tmp, state, paths) = installed_state();
    let sup = with_service(&state, &paths, fake_runtime(FAKE_ID, "sleep 30"));
    let old = sup.start(FAKE_ID).await.unwrap();
    assert_eq!(old.version.as_deref(), Some(FAKE_VERSION));

    let job = update_package(&state, FAKE_ID, OTHER_VERSION).unwrap();
    let info = finished(&state, &job).await;

    assert_eq!(info.status, JobStatus::Succeeded, "{info:?}");
    assert!(info.title.contains("güncelleniyor"), "{}", info.title);
    let now = sup.status(FAKE_ID).unwrap();
    assert_eq!(now.state, ServiceState::Running);
    assert_eq!(now.version.as_deref(), Some(OTHER_VERSION));
    assert_eq!(now.pending_version, None);
    assert_ne!(now.pid, old.pid);
    assert!(
        paths.service_dir(FAKE_ID, FAKE_VERSION).is_dir(),
        "the old version is the way back"
    );
    let _ = sup.stop(FAKE_ID).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_does_not_start_a_service_the_user_stopped() {
    let (_tmp, state, paths) = installed_state();
    let sup = with_service(&state, &paths, fake_runtime(FAKE_ID, "sleep 30"));

    let job = update_package(&state, FAKE_ID, OTHER_VERSION).unwrap();
    let info = finished(&state, &job).await;

    assert_eq!(info.status, JobStatus::Succeeded, "{info:?}");
    assert_eq!(sup.status(FAKE_ID).unwrap().state, ServiceState::Stopped);
    assert!(paths.service_dir(FAKE_ID, OTHER_VERSION).is_dir());
}

/// The one moment an update can take a working service away. It has to say so, and how to undo it.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_version_that_does_not_start_fails_the_job_and_names_the_way_back() {
    let (_tmp, state, paths) = installed_state();
    let script = format!(
        "if [ -e services/{FAKE_ID}/{OTHER_VERSION} ]; then echo boom >&2; exit 1; fi; sleep 30"
    );
    let sup = with_service(&state, &paths, fake_runtime(FAKE_ID, &script));
    sup.start(FAKE_ID).await.unwrap();

    let job = update_package(&state, FAKE_ID, OTHER_VERSION).unwrap();
    let info = finished(&state, &job).await;

    assert_eq!(info.status, JobStatus::Failed);
    let error = info.error.unwrap();
    assert!(error.message.contains(OTHER_VERSION), "{error:?}");
    assert!(error.message.contains("başlatılamadı"), "{error:?}");
    let hint = error.hint.unwrap_or_default();
    assert!(
        hint.contains(OTHER_VERSION) && hint.contains(FAKE_VERSION),
        "{hint}"
    );
    assert!(
        error.details.unwrap_or_default().contains("boom"),
        "and why it did not start"
    );
    assert!(
        paths.service_dir(FAKE_ID, OTHER_VERSION).is_dir(),
        "installed is installed; the user decides what to remove"
    );
}

/// `nginx -t` of the new version may refuse a file the old one was happy with. That is found out
/// before anything is stopped, so the sites stay up.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_version_that_refuses_the_configuration_leaves_the_old_one_running() {
    let (_tmp, state, paths) = installed_state();
    let service = FakeRuntime {
        pre_reload_error: Some("unknown directive".into()),
        ..fake_runtime(FAKE_ID, "sleep 30")
    };
    let sup = with_service(&state, &paths, service);
    let old = sup.start(FAKE_ID).await.unwrap();

    let job = update_package(&state, FAKE_ID, OTHER_VERSION).unwrap();
    let info = finished(&state, &job).await;

    assert_eq!(info.status, JobStatus::Failed);
    let now = sup.status(FAKE_ID).unwrap();
    assert_eq!((now.state, now.pid), (ServiceState::Running, old.pid));
    let error = info.error.unwrap();
    assert!(error.details.unwrap().contains("unknown directive"));
    let hint = error.hint.unwrap();
    assert!(
        hint.contains(&format!("{FAKE_VERSION} çalışmaya devam ediyor")),
        "{hint}"
    );
    let _ = sup.stop(FAKE_ID).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_version_that_updates_an_installed_one_is_accepted() {
    let (_tmp, paths, source) = fixture();
    let state = state_with(&paths, source, false);

    let nothing_installed = update_package(&state, FAKE_ID, OTHER_VERSION).unwrap_err();
    assert_eq!(nothing_installed.kind, ErrorKind::NotFound);

    let (_tmp, state, _paths) = installed_state();
    for version in [FAKE_VERSION, "9.9.9"] {
        let err = update_package(&state, FAKE_ID, version).unwrap_err();
        assert_eq!(err.kind, ErrorKind::NotFound, "{version}: {err:?}");
    }
    assert_eq!(
        update_package(&state, "nope", "1").unwrap_err().kind,
        ErrorKind::NotFound
    );
}

/// One step back is worth its disk space, a drawer full of old versions is not.
#[tokio::test(flavor = "multi_thread")]
async fn an_update_keeps_the_version_it_replaced_and_removes_the_ones_before_it() {
    let (_tmp, state, paths) = installed_state();
    let ancient = paths.service_dir(FAKE_ID, "1.0.0");
    std::fs::create_dir_all(&ancient).unwrap();
    std::fs::write(ancient.join(PAYLOAD), b"payload").unwrap();
    mark_installed(&ancient).unwrap();
    let sup = with_service(&state, &paths, fake_runtime(FAKE_ID, "sleep 30"));
    sup.start(FAKE_ID).await.unwrap();

    let job = update_package(&state, FAKE_ID, OTHER_VERSION).unwrap();
    let info = finished(&state, &job).await;

    assert_eq!(info.status, JobStatus::Succeeded, "{info:?}");
    assert!(!ancient.exists());
    assert!(paths.service_dir(FAKE_ID, FAKE_VERSION).is_dir());
    assert_eq!(sup.status(FAKE_ID).unwrap().state, ServiceState::Running);
    let _ = sup.stop(FAKE_ID).await;
}

/// While the new version is not in use nobody can say it works, so nothing is thrown away.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_update_removes_nothing() {
    let (_tmp, state, paths) = installed_state();
    let ancient = paths.service_dir(FAKE_ID, "1.0.0");
    std::fs::create_dir_all(&ancient).unwrap();
    std::fs::write(ancient.join(PAYLOAD), b"payload").unwrap();
    mark_installed(&ancient).unwrap();
    let service = FakeRuntime {
        pre_reload_error: Some("unknown directive".into()),
        ..fake_runtime(FAKE_ID, "sleep 30")
    };
    let sup = with_service(&state, &paths, service);
    sup.start(FAKE_ID).await.unwrap();

    let job = update_package(&state, FAKE_ID, OTHER_VERSION).unwrap();

    assert_eq!(finished(&state, &job).await.status, JobStatus::Failed);
    assert!(ancient.is_dir());
    let _ = sup.stop(FAKE_ID).await;
}

/// Another series the user installed next to it, or a version with their own files in it, is not
/// for an update to throw away.
#[tokio::test(flavor = "multi_thread")]
async fn an_update_leaves_other_series_and_the_users_files_alone() {
    let (_tmp, state, paths) = installed_state();
    let other = paths.service_dir(FAKE_ID, "0.9.0");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join(PAYLOAD), b"payload").unwrap();
    mark_installed(&other).unwrap();
    let mine = paths.service_dir(FAKE_ID, "1.0.0");
    std::fs::create_dir_all(&mine).unwrap();
    std::fs::write(mine.join(PAYLOAD), b"payload").unwrap();
    std::fs::write(mine.join(USER_FILE), b"mine").unwrap();
    mark_installed(&mine).unwrap();

    let job = update_package(&state, FAKE_ID, OTHER_VERSION).unwrap();

    assert_eq!(finished(&state, &job).await.status, JobStatus::Succeeded);
    assert!(other.is_dir());
    assert!(mine.is_dir());
}

/// Puts `version` of the fake package on disk the way an install leaves it.
fn plant(paths: &Paths, version: &str) -> std::path::PathBuf {
    let dir = paths.service_dir(FAKE_ID, version);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(PAYLOAD), b"payload").unwrap();
    mark_installed(&dir).unwrap();
    dir
}

/// 1.0.0 serves, 1.2.3 was installed but never ran (its update was refused). The way back from
/// 1.3.0 is the version that worked, not the newest of the old ones.
#[tokio::test(flavor = "multi_thread")]
async fn the_way_back_is_the_version_that_was_running() {
    let (_tmp, state, paths) = installed_state();
    std::fs::remove_dir_all(paths.service_dir(FAKE_ID, FAKE_VERSION)).unwrap();
    let worked = plant(&paths, "1.0.0");
    let sup = with_service(&state, &paths, fake_runtime(FAKE_ID, "sleep 30"));
    sup.start(FAKE_ID).await.unwrap();
    let never_ran = plant(&paths, FAKE_VERSION);
    sup.refresh();

    let job = update_package(&state, FAKE_ID, OTHER_VERSION).unwrap();
    let info = finished(&state, &job).await;

    assert_eq!(info.status, JobStatus::Succeeded, "{info:?}");
    assert!(worked.is_dir());
    assert!(!never_ran.exists());
    let _ = sup.stop(FAKE_ID).await;
}

/// Nothing was started, so nobody knows yet whether the new version works.
#[tokio::test(flavor = "multi_thread")]
async fn an_update_of_a_stopped_service_removes_nothing() {
    let (_tmp, state, paths) = installed_state();
    let older = plant(&paths, "1.0.0");
    let _sup = with_service(&state, &paths, fake_runtime(FAKE_ID, "sleep 30"));

    let job = update_package(&state, FAKE_ID, OTHER_VERSION).unwrap();

    assert_eq!(finished(&state, &job).await.status, JobStatus::Succeeded);
    assert!(older.is_dir());
    assert!(paths.service_dir(FAKE_ID, FAKE_VERSION).is_dir());
}

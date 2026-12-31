use super::testkit::{
    fixture, state_with, FakePackage, FAKE_ID, FAKE_VERSION, OTHER_VERSION, PAYLOAD,
};
use super::*;
use crate::core::config::ConfigStore;
use crate::core::events::{EventSink, RecordingSink};
use crate::core::jobs::JobStatus;
use crate::core::state::RuntimeCtx;
use crate::installer::manifest::Manifest;
use crate::services::registry::Registry;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn successful_install_marks_the_version_and_lists_it() {
    let (_tmp, paths, source) = fixture();
    let state = state_with(&paths, source, false);
    let pkg = state.registry.get(FAKE_ID).unwrap();

    let id = install_package(&state, FAKE_ID, FAKE_VERSION).unwrap();
    let info = state.jobs.wait(&id, Duration::from_secs(10)).await.unwrap();

    assert_eq!(info.status, JobStatus::Succeeded, "{:?}", info.error);
    let dir = paths.service_dir(FAKE_ID, FAKE_VERSION);
    assert!(dir.join(INSTALLED_MARKER).is_file());
    assert_eq!(pkg.installed(&paths).len(), 1);
}

#[tokio::test]
async fn failed_post_install_removes_the_version_and_leaves_nothing_installed() {
    let (_tmp, paths, source) = fixture();
    let state = state_with(&paths, source, true);
    let pkg = state.registry.get(FAKE_ID).unwrap();

    let id = install_package(&state, FAKE_ID, FAKE_VERSION).unwrap();
    let info = state.jobs.wait(&id, Duration::from_secs(10)).await.unwrap();

    assert_eq!(info.status, JobStatus::Failed);
    assert!(
        !paths.service_dir(FAKE_ID, FAKE_VERSION).exists(),
        "the half-installed version directory must be gone"
    );
    assert!(pkg.installed(&paths).is_empty());
}

#[tokio::test]
async fn a_second_install_of_the_same_version_is_a_conflict_until_the_job_ends() {
    let (_tmp, paths, source) = fixture();
    let state = state_with(&paths, source, false);

    let id = install_package(&state, FAKE_ID, FAKE_VERSION).unwrap();
    let err = install_package(&state, FAKE_ID, FAKE_VERSION).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);

    state.jobs.wait(&id, Duration::from_secs(10)).await.unwrap();
    assert!(
        state.installing.lock().unwrap().is_empty(),
        "the claim must be released when the job ends"
    );
}

#[tokio::test]
async fn install_emits_packages_changed_but_not_settings_changed_for_a_tool() {
    let (_tmp, paths, source) = fixture();
    let sink = Arc::new(RecordingSink::default());
    let manifest: Manifest = serde_json::from_str(&format!(
        r#"{{"version":1,"packages":{{"{FAKE_ID}":{{"name":"Sahte paket","kind":"tool",
            "versions":[{{"version":"{FAKE_VERSION}"}}]}}}}}}"#
    ))
    .unwrap();
    let state = AppState::new(
        sink.clone() as Arc<dyn EventSink>,
        Arc::new(manifest),
        Arc::new(Registry::new(vec![Arc::new(FakePackage {
            source,
            post_install_fails: false,
        })])),
        crate::installer::download::http_client().unwrap(),
    );
    state.set_runtime(RuntimeCtx {
        paths: paths.clone(),
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
    });

    let id = install_package(&state, FAKE_ID, FAKE_VERSION).unwrap();
    state.jobs.wait(&id, Duration::from_secs(10)).await.unwrap();

    let events = sink.events.lock().unwrap();
    assert!(events.iter().any(|(name, _)| name == PACKAGES_CHANGED));
    assert!(!events.iter().any(|(name, _)| name == SETTINGS_CHANGED));
}

/// Review I1, the installer doors. Both halves end in `configure_all`, which reads `sites.json`
/// and then prunes every site-owned file whose id is not in the list it read — so neither may
/// run next to a site mutation. The install job takes the lock from inside its own task (the
/// download must not hold it), the uninstall takes it around "remove the version + re-render".
#[tokio::test(flavor = "multi_thread")]
async fn the_install_job_waits_for_the_sites_lock_before_it_re_renders() {
    let (_tmp, paths, source) = fixture();
    let state = state_with(&paths, source, false);

    let held = state.sites_ops.lock().await;
    let id = install_package(&state, FAKE_ID, FAKE_VERSION).unwrap();
    let waiting = state
        .jobs
        .wait(&id, Duration::from_millis(250))
        .await
        .unwrap();

    assert!(
        !waiting.status.is_finished(),
        "the job must sit at sites_ops instead of re-rendering: {:?}",
        waiting.status
    );
    // The install itself got as far as the marker — only the shared re-render is blocked.
    assert!(paths
        .service_dir(FAKE_ID, FAKE_VERSION)
        .join(INSTALLED_MARKER)
        .is_file());
    drop(held);

    let done = state.jobs.wait(&id, Duration::from_secs(10)).await.unwrap();
    assert_eq!(done.status, JobStatus::Succeeded, "{:?}", done.error);
}

#[tokio::test]
async fn a_version_directory_without_the_marker_is_removed_before_a_fresh_install() {
    let (_tmp, paths, source) = fixture();
    let dir = paths.service_dir(FAKE_ID, FAKE_VERSION);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("stale.txt"), b"left behind by a killed run").unwrap();
    let state = state_with(&paths, source, false);

    let id = install_package(&state, FAKE_ID, FAKE_VERSION).unwrap();
    let info = state.jobs.wait(&id, Duration::from_secs(10)).await.unwrap();

    assert_eq!(info.status, JobStatus::Succeeded, "{:?}", info.error);
    assert!(
        !dir.join("stale.txt").exists(),
        "an unmarked leftover must not half-shadow the new install"
    );
    assert!(dir.join(INSTALLED_MARKER).is_file());
}

#[tokio::test]
async fn a_version_directory_with_the_marker_is_reported_as_already_installed() {
    let (_tmp, paths, source) = fixture();
    let dir = paths.service_dir(FAKE_ID, FAKE_VERSION);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(PAYLOAD), b"payload").unwrap();
    mark_installed(&dir).unwrap();
    let state = state_with(&paths, source, false);

    let err = install_package(&state, FAKE_ID, FAKE_VERSION).unwrap_err();

    assert_eq!(err.kind, ErrorKind::AlreadyInstalled);
}

#[tokio::test]
async fn a_failed_install_removes_an_unmarked_leftover_it_took_over() {
    let (_tmp, paths, source) = fixture();
    let dir = paths.service_dir(FAKE_ID, FAKE_VERSION);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("stale.txt"), b"left behind by a killed run").unwrap();
    let state = state_with(&paths, source, true);

    let id = install_package(&state, FAKE_ID, FAKE_VERSION).unwrap();
    let info = state.jobs.wait(&id, Duration::from_secs(10)).await.unwrap();

    assert_eq!(info.status, JobStatus::Failed);
    assert!(
        !dir.exists(),
        "a directory without the marker was never a real installation"
    );
}

#[tokio::test]
async fn a_failed_install_keeps_a_directory_that_was_already_marked() {
    let (_tmp, paths, source) = fixture();
    let dir = paths.service_dir(FAKE_ID, FAKE_VERSION);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("keepme.txt"), b"a real, marked installation").unwrap();
    mark_installed(&dir).unwrap();
    let state = state_with(&paths, source, true);

    let id = install_package(&state, FAKE_ID, FAKE_VERSION).unwrap();
    let info = state.jobs.wait(&id, Duration::from_secs(10)).await.unwrap();

    assert_eq!(info.status, JobStatus::Failed);
    assert!(
        dir.join("keepme.txt").is_file(),
        "a marked installation is not this install's to delete"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn two_installs_of_the_same_package_with_different_versions_serialize() {
    let (_tmp, paths, source) = fixture();
    let state = state_with(&paths, source, false);

    // The first job parks on the sites lock, so its claim is provably still held below.
    let held = state.sites_ops.lock().await;
    let id = install_package(&state, FAKE_ID, FAKE_VERSION).unwrap();
    let err = install_package(&state, FAKE_ID, OTHER_VERSION).unwrap_err();

    assert_eq!(err.kind, ErrorKind::Conflict);
    assert_eq!(err.message, "Bu paketin bir sürümü zaten kuruluyor");

    drop(held);
    state.jobs.wait(&id, Duration::from_secs(10)).await.unwrap();
    let second =
        install_package(&state, FAKE_ID, OTHER_VERSION).expect("the claim ends with the job");
    state
        .jobs
        .wait(&second, Duration::from_secs(10))
        .await
        .unwrap();
}

/// The claim is released by `Drop` **inside** the job's future (`install.rs` binds it as the
/// first statement of the async block), so an unwinding panic has to free it. A refactor that
/// moved the guard outside the future — or wrapped the body in `catch_unwind` — would leave
/// "Bu paketin bir sürümü zaten kuruluyor" stuck until the application is restarted, with
/// nothing in the UI to explain it. Now that a panicking job is `Failed` rather than `Running`
/// forever (Plan 07 item 3), this is the failure mode worth pinning.
#[tokio::test]
async fn a_panicking_install_job_releases_its_in_flight_claim() {
    let set: InFlightInstalls = Arc::new(std::sync::Mutex::new(std::collections::HashSet::new()));
    let jobs = crate::core::jobs::JobManager::new(Arc::new(RecordingSink::default()));
    let claim = InFlight::claim(&set, FAKE_ID).unwrap();
    assert_eq!(set.lock().unwrap().len(), 1);

    let id = jobs.spawn("install", "Sahte paket kuruluyor", move |_job| async move {
        let _in_flight = claim;
        panic!("a step panicked");
    });
    let info = jobs.wait(&id, Duration::from_secs(5)).await.unwrap();

    assert_eq!(info.status, JobStatus::Failed);
    assert!(
        set.lock().unwrap().is_empty(),
        "a panicking job must release the package claim"
    );
}

/// Somebody who installs a series knows about it: removing it later must not announce it again.
/// Before the first list was recorded there is nothing to add to.
#[tokio::test(flavor = "multi_thread")]
async fn an_installed_series_counts_as_seen() {
    for baseline in [Some(crate::services::series::SeenSeries::new()), None] {
        let (_tmp, paths, source) = fixture();
        let state = state_with(&paths, source, false);
        let config = state.runtime().unwrap().config.clone();
        config.update(|c| c.seen_series = baseline.clone()).unwrap();

        let job = install_package(&state, FAKE_ID, FAKE_VERSION).unwrap();
        let info = state
            .jobs
            .wait(&job, Duration::from_secs(10))
            .await
            .unwrap();

        assert_eq!(info.status, JobStatus::Succeeded, "{info:?}");
        let seen = config.get().seen_series;
        assert_eq!(seen.is_some(), baseline.is_some());
        assert!(seen.is_none_or(|seen| seen[FAKE_ID].contains("1")));
    }
}

/// An older version installed next to a newer one would never be used, so it is not installed.
#[tokio::test]
async fn a_version_that_would_not_be_used_is_refused() {
    let (_tmp, paths, source) = fixture();
    let dir = paths.service_dir(FAKE_ID, OTHER_VERSION);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(PAYLOAD), b"x").unwrap();
    mark_installed(&dir).unwrap();
    let state = state_with(&paths, source, false);

    let err = install_package(&state, FAKE_ID, FAKE_VERSION).unwrap_err();

    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(err.message.contains(OTHER_VERSION), "{}", err.message);
    assert!(err.hint.unwrap().contains("kaldır"));
}

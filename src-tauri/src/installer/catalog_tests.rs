use super::super::catalog_fetch::{resolve_manifest_url, DEFAULT_MANIFEST_URL};
use super::testkit::{remote_manifest, state_over};
use super::*;
use crate::core::config::ConfigStore;
use crate::core::errors::ErrorKind;
use crate::core::events::RecordingSink;
use crate::core::state::RuntimeCtx;
use crate::installer::manifest::Manifest;
use crate::services::registry::Registry;
use std::sync::Arc;

fn remote_body() -> Vec<u8> {
    serde_json::to_vec(&remote_manifest()).unwrap()
}

#[test]
fn manifest_url_falls_back_to_the_default_when_unset_or_blank() {
    assert_eq!(resolve_manifest_url(None).unwrap(), DEFAULT_MANIFEST_URL);
    assert_eq!(
        resolve_manifest_url(Some("   ".into())).unwrap(),
        DEFAULT_MANIFEST_URL
    );
    assert_eq!(
        resolve_manifest_url(Some(" https://mirror.example/m.json ".into())).unwrap(),
        "https://mirror.example/m.json"
    );
    assert_eq!(
        resolve_manifest_url(Some("http://mirror.example/m.json".into()))
            .unwrap_err()
            .kind,
        ErrorKind::InvalidInput
    );
}

#[tokio::test]
async fn refresh_from_writes_the_cache_swaps_the_manifest_and_emits_both_events() {
    let mut server = mockito::Server::new_async().await;
    let body = remote_body();
    let mock = server
        .mock("GET", "/manifest.json")
        .with_body(body.clone())
        .create_async()
        .await;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    let sink = Arc::new(RecordingSink::default());
    let state = state_over(&root, sink.clone());
    let url = format!("{}/manifest.json", server.url());

    let result = refresh_from(&state, &url).await.unwrap();
    mock.assert_async().await;

    assert!(result.updated);
    assert_eq!(result.info, info(&state));
    assert_eq!(result.info.source, CatalogSource::Remote);
    assert!(result.info.fetched_at.is_some());
    let active = state.manifest();
    assert!(active.version("php", "9.9.9").is_some());
    assert!(active.version("php", "8.4.28").is_none());

    let paths = state.runtime().unwrap().paths.clone();
    assert_eq!(std::fs::read(paths.manifest_cache()).unwrap(), body);
    assert!(load_cached(&paths, &Manifest::bundled().unwrap())
        .unwrap()
        .manifest
        .version("php", "9.9.9")
        .is_some());
    let events = sink.events.lock().unwrap();
    assert!(events.iter().any(|(name, _)| name == PACKAGES_CHANGED));
    assert!(events.iter().any(|(name, _)| name == SETTINGS_CHANGED));
}

#[tokio::test]
async fn refresh_from_http_error_leaves_the_manifest_and_cache_untouched() {
    let mut server = mockito::Server::new_async().await;
    let _mock = server
        .mock("GET", "/manifest.json")
        .with_status(500)
        .with_body("boom")
        .create_async()
        .await;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    let sink = Arc::new(RecordingSink::default());
    let state = state_over(&root, sink.clone());
    let before = state.manifest();

    let err = refresh_from(&state, &format!("{}/manifest.json", server.url()))
        .await
        .unwrap_err();

    assert_eq!(err.kind, ErrorKind::DownloadFailed);
    assert!(err.message.contains("500"), "{}", err.message);
    assert!(Arc::ptr_eq(&before, &state.manifest()));
    let paths = state.runtime().unwrap().paths.clone();
    assert!(!paths.manifest_cache().exists());
    assert!(sink.events.lock().unwrap().is_empty());
}

#[tokio::test]
async fn refresh_from_invalid_body_leaves_the_manifest_and_cache_untouched() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    let sink = Arc::new(RecordingSink::default());
    let state = state_over(&root, sink.clone());
    let paths = state.runtime().unwrap().paths.clone();
    let before = state.manifest();

    // A manifest missing a registered package: valid JSON, fails coverage.
    let mut missing = serde_json::to_value(remote_manifest()).unwrap();
    missing["packages"].as_object_mut().unwrap().remove("php");
    // A manifest with a bad sha256: valid JSON, fails validation.
    let mut bad_sha = serde_json::to_value(remote_manifest()).unwrap();
    bad_sha["packages"]["php"]["versions"][0]["assets"]["cli"]["sha256"] = "zz".into();

    for body in [
        b"not json".to_vec(),
        serde_json::to_vec(&missing).unwrap(),
        serde_json::to_vec(&bad_sha).unwrap(),
    ] {
        let mut server = mockito::Server::new_async().await;
        let _mock = server
            .mock("GET", "/manifest.json")
            .with_body(body)
            .create_async()
            .await;
        let err = refresh_from(&state, &format!("{}/manifest.json", server.url()))
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::InvalidInput, "{}", err.message);
        assert!(Arc::ptr_eq(&before, &state.manifest()));
        assert!(!paths.manifest_cache().exists());
    }
    assert!(sink.events.lock().unwrap().is_empty());
}

#[tokio::test]
async fn refresh_from_rejects_an_oversized_body() {
    let mut server = mockito::Server::new_async().await;
    let _mock = server
        .mock("GET", "/manifest.json")
        .with_body(vec![b' '; MAX_MANIFEST_BYTES + 1])
        .create_async()
        .await;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    let state = state_over(&root, Arc::new(RecordingSink::default()));
    let before = state.manifest();

    let err = refresh_from(&state, &format!("{}/manifest.json", server.url()))
        .await
        .unwrap_err();

    assert_eq!(err.kind, ErrorKind::DownloadFailed);
    assert!(Arc::ptr_eq(&before, &state.manifest()));
    let paths = state.runtime().unwrap().paths.clone();
    assert!(!paths.manifest_cache().exists());
}

#[tokio::test]
async fn refresh_from_refuses_plain_http_to_a_remote_host() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    let state = state_over(&root, Arc::new(RecordingSink::default()));
    let err = refresh_from(&state, "http://example.com/manifest.json")
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::InvalidInput);
    let err = refresh_from(&state, "not a url").await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::InvalidInput);
}

#[tokio::test]
async fn refresh_without_a_root_fails_before_touching_the_network() {
    let state = AppState::new(
        Arc::new(RecordingSink::default()),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().unwrap(),
    );
    let err = refresh(&state).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotConfigured);
}

#[test]
fn set_runtime_adopts_a_valid_cached_manifest() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    let paths = Paths::new(&root);
    paths.ensure_layout().unwrap();
    fsx::write_atomic(&paths.manifest_cache(), &remote_body()).unwrap();
    let state = AppState::new(
        Arc::new(RecordingSink::default()),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().unwrap(),
    );
    assert!(state.manifest().version("php", "9.9.9").is_none());
    assert_eq!(info(&state).source, CatalogSource::Bundled);
    assert_eq!(info(&state).fetched_at, None);

    state.set_runtime(RuntimeCtx {
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
        paths: paths.clone(),
    });

    assert!(state.manifest().version("php", "9.9.9").is_some());
    assert_eq!(info(&state).source, CatalogSource::Remote);
    assert!(
        info(&state).fetched_at.is_some(),
        "the cache write time is reported"
    );
}

#[test]
fn set_runtime_ignores_a_corrupt_or_oversized_cache() {
    for bytes in [
        b"not json".to_vec(),
        Vec::new(),
        vec![b' '; MAX_MANIFEST_BYTES + 1],
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        let paths = Paths::new(&root);
        paths.ensure_layout().unwrap();
        fsx::write_atomic(&paths.manifest_cache(), &bytes).unwrap();
        let state = AppState::new(
            Arc::new(RecordingSink::default()),
            Arc::new(Manifest::bundled().unwrap()),
            Arc::new(Registry::default_registry()),
            crate::installer::download::http_client().unwrap(),
        );

        state.set_runtime(RuntimeCtx {
            config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
            paths: paths.clone(),
        });

        assert!(state.manifest().version("php", "8.4.28").is_some());
        assert!(state.manifest().version("php", "9.9.9").is_none());
        assert_eq!(info(&state).source, CatalogSource::Bundled);
    }
}

//! Which catalog wins, and when: an older one must never replace a newer one, the active catalog
//! must follow the root it came from, and a refresh must not outlive that root.
use super::testkit::{remote_manifest, state_over};
use super::*;
use crate::core::config::ConfigStore;
use crate::core::events::RecordingSink;
use crate::core::state::RuntimeCtx;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// The online catalog of [`remote_manifest`] (PHP 9.9.9), published as `revision`.
fn body_at(revision: u32) -> Vec<u8> {
    let mut value = serde_json::to_value(remote_manifest()).unwrap();
    value["revision"] = revision.into();
    serde_json::to_vec(&value).unwrap()
}

fn runtime_at(root: &Path) -> RuntimeCtx {
    let paths = Paths::new(root);
    paths.ensure_layout().unwrap();
    RuntimeCtx {
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
        paths,
    }
}

fn is_bundled(state: &AppState) -> bool {
    let active = state.manifest();
    active.version("php", "8.4.28").is_some() && active.version("php", "9.9.9").is_none()
}

/// The user refreshed once, then installed a rebuilt StackPort that pins newer versions: the
/// cache on disk is now the older catalog, and it used to hide the new pins at every launch.
#[test]
fn a_cached_catalog_older_than_the_bundled_one_is_ignored() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    let state = state_over(&root, Arc::new(RecordingSink::default()));
    let runtime = runtime_at(&root);
    fsx::write_atomic(&runtime.paths.manifest_cache(), &body_at(1)).unwrap();

    state.set_runtime(runtime);

    assert!(is_bundled(&state), "an old cache must not shadow the build");
}

/// The published file can lag behind the build (a branch that is not merged yet). Adopting it
/// would take versions *away* and call that an update.
#[tokio::test]
async fn an_online_catalog_older_than_the_active_one_is_not_adopted() {
    let mut server = mockito::Server::new_async().await;
    let _mock = server
        .mock("GET", "/manifest.json")
        .with_body(body_at(1))
        .create_async()
        .await;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    let sink = Arc::new(RecordingSink::default());
    let state = state_over(&root, sink.clone());

    let result = refresh_from(&state, &format!("{}/manifest.json", server.url()))
        .await
        .unwrap();

    assert!(!result.updated);
    assert_eq!(result.info.source, CatalogSource::Bundled);
    assert!(is_bundled(&state));
    assert!(!Paths::new(&root).manifest_cache().exists());
    assert!(sink.events.lock().unwrap().is_empty(), "nothing changed");
}

/// Guided uninstall, then a new setup in the same session: the new root has no cache, so the
/// catalog of the deleted root must not live on in memory.
#[tokio::test]
async fn a_new_root_does_not_inherit_the_catalog_of_the_previous_one() {
    let mut server = mockito::Server::new_async().await;
    let _mock = server
        .mock("GET", "/manifest.json")
        .with_body(body_at(u32::MAX))
        .create_async()
        .await;
    let tmp = tempfile::tempdir().unwrap();
    let state = state_over(&tmp.path().join("old"), Arc::new(RecordingSink::default()));
    refresh_from(&state, &format!("{}/manifest.json", server.url()))
        .await
        .unwrap();
    assert!(!is_bundled(&state), "the online catalog is active");

    state.clear_runtime();
    assert!(is_bundled(&state), "it went away with its root");

    state.set_runtime(runtime_at(&tmp.path().join("new")));
    assert!(is_bundled(&state));
}

/// The guided uninstall holds `sites_ops` while it deletes the root. A response that arrives
/// meanwhile used to write `cache/manifest.json` — and with it the folder just deleted.
#[tokio::test(flavor = "multi_thread")]
async fn a_refresh_that_outlives_its_root_does_not_recreate_it() {
    let mut server = mockito::Server::new_async().await;
    let mock = server
        .mock("GET", "/manifest.json")
        .with_body(body_at(u32::MAX))
        .create_async()
        .await;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    let state = Arc::new(state_over(&root, Arc::new(RecordingSink::default())));

    let uninstall = state.sites_ops.lock().await;
    let (handle, url) = (state.clone(), format!("{}/manifest.json", server.url()));
    let refresh = tokio::spawn(async move { refresh_from(&handle, &url).await });
    while !mock.matched_async().await {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    std::fs::remove_dir_all(&root).unwrap();
    state.clear_runtime();
    drop(uninstall);

    let err = refresh.await.unwrap().unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotConfigured);
    assert!(!root.exists(), "the deleted root must stay deleted");
}

/// Every hop has to be HTTPS, not only the first one: the manifest carries the checksums that
/// everything it links to is verified against. `0.0.0.0` reaches the same test server without
/// being one of the loopback names a development server may use.
#[tokio::test]
async fn a_redirect_that_leaves_https_is_refused() {
    let mut server = mockito::Server::new_async().await;
    let port = server.socket_address().port();
    let _redirect = server
        .mock("GET", "/manifest.json")
        .with_status(302)
        .with_header("location", &format!("http://0.0.0.0:{port}/other.json"))
        .create_async()
        .await;
    let target = server
        .mock("GET", "/other.json")
        .with_body(body_at(u32::MAX))
        .expect(0)
        .create_async()
        .await;
    let tmp = tempfile::tempdir().unwrap();
    let state = state_over(&tmp.path().join("root"), Arc::new(RecordingSink::default()));

    let err = refresh_from(&state, &format!("{}/manifest.json", server.url()))
        .await
        .unwrap_err();

    assert_eq!(err.kind, ErrorKind::DownloadFailed);
    assert!(is_bundled(&state));
    target.assert_async().await;
}

/// Valid JSON that no installer could use: adopting it would replace a working catalog with one
/// whose every install fails, and the UI has no way back.
#[tokio::test]
async fn a_catalog_no_package_could_be_installed_from_is_refused() {
    type Edit = fn(&mut serde_json::Value);
    let edits: [(&str, Edit); 4] = [
        ("php without its fpm asset", |packages| {
            packages["php"]["versions"][0]["assets"]
                .as_object_mut()
                .unwrap()
                .remove("fpm");
        }),
        ("nginx without a build source", |packages| {
            packages["nginx"]["versions"][0]["build"]
                .as_object_mut()
                .unwrap()
                .remove("pcre2");
        }),
        ("php without a series", |packages| {
            packages["php"]["versions"][0]["series"] = serde_json::Value::Null;
        }),
        ("mysql under a series it does not belong to", |packages| {
            packages["mysql"]["versions"][0]["series"] = "8".into();
        }),
    ];
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    let state = state_over(&root, Arc::new(RecordingSink::default()));
    for (what, edit) in edits {
        let mut value: serde_json::Value = serde_json::from_slice(&body_at(u32::MAX)).unwrap();
        edit(&mut value["packages"]);
        let mut server = mockito::Server::new_async().await;
        let _mock = server
            .mock("GET", "/manifest.json")
            .with_body(serde_json::to_vec(&value).unwrap())
            .create_async()
            .await;

        let outcome = refresh_from(&state, &format!("{}/manifest.json", server.url())).await;

        assert_eq!(
            outcome.err().map(|e| e.kind),
            Some(ErrorKind::InvalidInput),
            "{what}"
        );
        assert!(is_bundled(&state), "{what}");
        assert!(!Paths::new(&root).manifest_cache().exists(), "{what}");
    }
}

/// The real address, the real file: a build must be able to adopt what is published there. The
/// active catalog is dated back to revision 0, so the published one counts as newer. With
/// `STACKPORT_MANIFEST_URL` it checks a list that is not published yet.
#[tokio::test]
#[ignore = "needs the network; run with STACKPORT_IT=1"]
async fn the_published_catalog_is_adopted_from_its_default_address() {
    if std::env::var("STACKPORT_IT").is_err() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let state = state_over(&tmp.path().join("root"), Arc::new(RecordingSink::default()));
    let mut old = Manifest::bundled().unwrap();
    old.revision = 0;
    state.set_catalog(ActiveCatalog::bundled(Arc::new(old)));

    let result = refresh_from(&state, &manifest_url()).await.unwrap();

    assert!(result.updated);
    assert_eq!(result.info.source, CatalogSource::Remote);
    assert!(state.manifest().revision > 0);
}

/// The UI reads the two parts as one object.
#[test]
fn a_refresh_result_is_flat_on_the_wire() {
    let result = CatalogRefresh {
        info: CatalogInfo {
            source: CatalogSource::Remote,
            fetched_at: None,
            url: "https://example.com/m.json".into(),
        },
        updated: true,
    };
    assert_eq!(
        serde_json::to_value(result).unwrap(),
        serde_json::json!({
            "source": "remote",
            "fetchedAt": null,
            "url": "https://example.com/m.json",
            "updated": true
        })
    );
}

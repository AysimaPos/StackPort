use super::*;

#[test]
fn bootstrap_returns_none_without_pointer_or_root() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(bootstrap_runtime(&tmp.path().join("app.json"))
        .unwrap()
        .is_none());
    crate::core::config::save_pointer_to(
        &tmp.path().join("app.json"),
        &tmp.path().join("missing-root"),
    )
    .unwrap();
    assert!(bootstrap_runtime(&tmp.path().join("app.json"))
        .unwrap()
        .is_none());
}

/// Review I3: the guided uninstall deletes the root, and anything still holding a
/// `RuntimeCtx` would write `config/stackport.json` and `backups/config/` straight back into
/// it — `fsx::write_atomic_with_mode` creates the parent directory first. So the job drops
/// every handle that points at the root, and `sites_ops` (which serialises whatever is still
/// running) is deliberately left alone.
#[test]
fn clear_runtime_drops_every_handle_that_points_at_the_root() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("root"));
    paths.ensure_layout().unwrap();
    let state = AppState::new(
        Arc::new(crate::core::events::RecordingSink::default()),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().unwrap(),
    );
    state.set_runtime(RuntimeCtx {
        paths: paths.clone(),
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
    });
    if let Ok(mut installing) = state.installing.lock() {
        installing.insert("php".to_string());
    }
    assert!(state.runtime().is_ok());

    state.clear_runtime();

    for kind in [
        state.runtime().err().map(|e| e.kind),
        state.supervisor().err().map(|e| e.kind),
        state.dns().err().map(|e| e.kind),
    ] {
        assert_eq!(kind, Some(crate::core::errors::ErrorKind::NotConfigured));
    }
    assert!(state
        .installing
        .lock()
        .map(|set| set.is_empty())
        .unwrap_or(false));
    assert!(
        state.sites_ops.try_lock().is_ok(),
        "the sites lock is not a root handle and stays usable"
    );
}

/// Triage row 57 / contradiction 3: `install_ctx` is called from async command bodies, so it
/// has to be safe to reach from a blocking task — which means the whole `AppState` and the
/// `InstallCtx` it hands back must be `Send + Sync + 'static`. It is a lock read plus four
/// handle clones, so it stays callable on the async runtime too; this pins the shape, not the
/// scheduler.
#[tokio::test]
async fn install_ctx_is_reachable_from_a_blocking_task() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("root"));
    paths.ensure_layout().unwrap();
    let state = Arc::new(AppState::new(
        Arc::new(crate::core::events::RecordingSink::default()),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().unwrap(),
    ));
    state.set_runtime(RuntimeCtx {
        paths: paths.clone(),
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
    });

    let handle = state.clone();
    let ctx = tokio::task::spawn_blocking(move || handle.install_ctx())
        .await
        .unwrap()
        .unwrap();

    assert_eq!(ctx.paths.root(), paths.root());
}

#[test]
fn bootstrap_loads_existing_root() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    Paths::new(&root).ensure_layout().unwrap();
    crate::core::config::save_pointer_to(&tmp.path().join("app.json"), &root).unwrap();
    let rt = bootstrap_runtime(&tmp.path().join("app.json"))
        .unwrap()
        .unwrap();
    assert_eq!(rt.paths.root(), root.as_path());
}

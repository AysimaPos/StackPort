use super::{create_root_checked, skip_step, skip_step_checked, validate_root};
use crate::core::config::{load_pointer_from, ConfigStore, StepState};
use crate::core::errors::ErrorKind;
use crate::core::events::RecordingSink;
use crate::core::paths::Paths;
use crate::core::state::{AppState, RuntimeCtx};
use crate::installer::manifest::Manifest;
use crate::services::registry::Registry;
use std::sync::Arc;

/// Spec §3.2 step 4 / Plan 01 backlog: `path` and `autostart` are skippable too, so all
/// four of `SetupState`'s optional slots behave the same way. `packages` is not — the
/// wizard's own install step decides that one.
#[test]
fn skip_step_only_moves_a_pending_skippable_step() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let config = ConfigStore::load_or_default(&paths).unwrap();

    for step in ["dns", "path", "autostart"] {
        assert!(skip_step(&config, step).unwrap(), "{step} was Pending");
    }
    assert_eq!(config.get().setup.dns, StepState::Skipped);
    assert_eq!(config.get().setup.path, StepState::Skipped);
    assert_eq!(config.get().setup.autostart, StepState::Skipped);

    config.update(|c| c.setup.ssl = StepState::Done).unwrap();
    assert!(
        !skip_step(&config, "ssl").unwrap(),
        "already Done, nothing to do"
    );
    assert_eq!(
        config.get().setup.ssl,
        StepState::Done,
        "a finished step is not undone by a skip"
    );
    // And a second skip of an already-skipped step is a no-op too.
    assert!(!skip_step(&config, "path").unwrap());

    for unknown in ["packages", "", "SSL", "Path"] {
        let err = skip_step(&config, unknown).unwrap_err();
        assert_eq!(err.kind, ErrorKind::InvalidInput, "{unknown}");
    }
    assert_eq!(config.get().setup.packages, StepState::Pending);
}

/// A configured `AppState` over a temp root, for driving `skip_step_checked` the way the
/// `#[tauri::command]` wrapper does — `sink` is handed back separately (still typed as
/// `RecordingSink`) so the test can inspect exactly what was emitted.
fn state_over(paths: &Paths, config: Arc<ConfigStore>) -> (AppState, Arc<RecordingSink>) {
    let sink = Arc::new(RecordingSink::default());
    let state = AppState::new(
        sink.clone(),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().unwrap(),
    );
    state.set_runtime(RuntimeCtx {
        paths: paths.clone(),
        config,
    });
    (state, sink)
}

#[tokio::test(flavor = "multi_thread")]
async fn skip_step_checked_is_a_no_op_for_a_step_that_is_already_done() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    config.update(|c| c.setup.ssl = StepState::Done).unwrap();
    let before_mtime = std::fs::metadata(paths.config_file())
        .unwrap()
        .modified()
        .unwrap();
    let before_backups = std::fs::read_dir(paths.backups()).unwrap().count();
    let (state, sink) = state_over(&paths, config);

    let info = skip_step_checked(&state, "ssl").await.unwrap();

    assert_eq!(
        info.setup.unwrap().ssl,
        StepState::Done,
        "a Done step stays Done"
    );
    assert_eq!(
        std::fs::metadata(paths.config_file())
            .unwrap()
            .modified()
            .unwrap(),
        before_mtime,
        "an already-done step must not rewrite the config file"
    );
    assert_eq!(
        std::fs::read_dir(paths.backups()).unwrap().count(),
        before_backups,
        "an already-done step must not rotate a config backup"
    );
    assert!(
        sink.events.lock().unwrap().is_empty(),
        "no settings:changed event for a no-op skip"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn skip_step_checked_skips_a_pending_step_and_emits_settings_changed() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    let (state, sink) = state_over(&paths, config);

    let info = skip_step_checked(&state, "dns").await.unwrap();

    assert_eq!(info.setup.unwrap().dns, StepState::Skipped);
    assert_eq!(
        sink.events.lock().unwrap().len(),
        1,
        "a real skip emits settings:changed"
    );
}

#[test]
fn root_must_be_absolute_spaceless_with_existing_parent() {
    assert!(validate_root("relative/path").is_err());
    assert!(validate_root("/").is_err());
    assert!(validate_root("/Applications/Stack Port").is_err());
    assert!(validate_root("/nonexistent-parent-xyz/StackPort").is_err());
    let tmp = tempfile::tempdir().unwrap();
    let ok = validate_root(&format!("{}/StackPort", tmp.path().display())).unwrap();
    assert!(ok.ends_with("StackPort"));
}

#[test]
fn the_returned_root_is_normalised() {
    let tmp = tempfile::tempdir().unwrap();
    let root = validate_root(&format!("{}/nested/../StackPort/.", tmp.path().display()))
        .expect("a path that normalises to an existing parent is valid");
    assert_eq!(root, tmp.path().join("StackPort"));
    // `..` must not be able to climb out to a one-level root either
    assert!(validate_root("/Applications/../etc").is_err());
}

// --- Fix round 1, F1(b): the root can no longer carry a shell metacharacter -------------

#[test]
fn root_rejects_shell_metacharacters() {
    for bad in [
        "/Applications/Stack$Port",
        "/Applications/Stack\"Port",
        "/Applications/Stack`Port",
        "/Applications/Stack;Port",
    ] {
        let err = validate_root(bad).unwrap_err();
        assert_eq!(err.kind, ErrorKind::InvalidInput, "{bad}");
        assert!(
            err.message.contains("özel karakter"),
            "{bad}: {}",
            err.message
        );
        assert!(err.hint.is_some(), "{bad}");
    }
}

// ---- Residual round, re-review Important 1 ------------------------------------------

/// The wizard's new "Geri" chain reaches the root step on a configured, **running** app:
/// rerun setup → packages → Geri → system → Geri → root → "Klasörü oluştur ve devam et".
/// `set_runtime` installs a fresh `Supervisor` and `DnsService` and drops the old ones —
/// and there is no `Drop` impl, children are spawned `kill_on_drop(false)`, so nginx,
/// php-fpm and mysqld would keep running with their ports held while the app reported
/// everything `Stopped`. Creating the root it already has must therefore change nothing at
/// all.
#[test]
fn creating_the_same_root_again_on_a_running_app_keeps_the_supervisor() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("StackPort");
    std::fs::create_dir_all(&root).unwrap();
    let paths = Paths::new(&root);
    paths.ensure_layout().unwrap();
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    let (state, sink) = state_over(&paths, config.clone());
    let supervisor = state.supervisor().unwrap();
    let dns = state.dns().unwrap();

    let info = create_root_checked(
        &state,
        &root.display().to_string(),
        &tmp.path().join("app.json"),
    )
    .unwrap();

    assert!(info.configured);
    assert_eq!(
        info.root_path.as_deref(),
        Some(root.display().to_string().as_str())
    );
    assert!(
        Arc::ptr_eq(&supervisor, &state.supervisor().unwrap()),
        "the live supervisor must survive: a fresh one orphans every running daemon"
    );
    assert!(Arc::ptr_eq(&dns, &state.dns().unwrap()), "and so must DNS");
    assert!(
        Arc::ptr_eq(&config, &state.runtime().unwrap().config),
        "the configuration is not reloaded either"
    );
    assert!(
        sink.events.lock().unwrap().is_empty(),
        "nothing happened, so nothing is announced"
    );
}

/// A different root on a running app is refused rather than swapped in. The guided
/// uninstall is the one door that clears the runtime, and after that a new root may be
/// created normally.
#[test]
fn a_different_root_on_a_running_app_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("StackPort");
    let other = tmp.path().join("Elsewhere");
    for dir in [&root, &other] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let paths = Paths::new(&root);
    paths.ensure_layout().unwrap();
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    let (state, _sink) = state_over(&paths, config);
    let supervisor = state.supervisor().unwrap();

    let pointer = tmp.path().join("app.json");
    let err = create_root_checked(&state, &other.display().to_string(), &pointer).unwrap_err();

    assert_eq!(err.kind, ErrorKind::InvalidInput);
    assert_eq!(err.message, "Kök klasör kurulumdan sonra değiştirilemez");
    assert_eq!(
        err.hint.as_deref(),
        Some("Önce kaldırma sihirbazını kullan")
    );
    assert!(Arc::ptr_eq(&supervisor, &state.supervisor().unwrap()));
    assert_eq!(state.runtime().unwrap().paths.root(), root.as_path());
    assert!(
        !other.join("config").exists(),
        "and the refused root is not laid out"
    );

    assert!(!pointer.exists(), "a refused root is not pointed at either");

    // The uninstall's own door: once the runtime is gone, a new root is allowed again.
    state.clear_runtime();
    let info = create_root_checked(&state, &other.display().to_string(), &pointer).unwrap();
    assert_eq!(
        info.root_path.as_deref(),
        Some(other.display().to_string().as_str())
    );
}

// ---- Plan 07 safety: no test may reach the real pointer file ---------------------------

/// The pointer is written where the caller says. The wizard's command hands over
/// `pointer_file()` — the real `~/Library/Application Support/…/app.json` — and a test hands
/// over a temp file, so `cargo test` can never re-point the user's installed app. (It did, on
/// every run, until 2026-09-18: the test above wrote the real pointer with a temp "Elsewhere"
/// root, and the next launch of the real app opened the setup wizard.)
#[test]
fn creating_a_root_writes_the_pointer_the_caller_names() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("StackPort");
    std::fs::create_dir_all(&root).unwrap();
    let pointer = tmp.path().join("support").join("app.json");
    let state = AppState::new(
        Arc::new(RecordingSink::default()),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().unwrap(),
    );

    let info = create_root_checked(&state, &root.display().to_string(), &pointer).unwrap();

    assert!(info.configured);
    assert_eq!(
        load_pointer_from(&pointer).unwrap().map(|p| p.root_path),
        Some(root.clone()),
        "the named pointer file holds the new root"
    );
    assert_eq!(state.runtime().unwrap().paths.root(), root.as_path());
}

#[test]
fn root_accepts_non_ascii_letters() {
    let tmp = tempfile::tempdir().unwrap();
    // the parent of the candidate root must exist for `validate_root`'s last rule
    std::fs::create_dir_all(tmp.path().join("ayşegül")).unwrap();
    let candidate = format!("{}/ayşegül/StackPort-2", tmp.path().display());

    let ok = validate_root(&candidate).unwrap();

    assert!(ok.ends_with("StackPort-2"));
}

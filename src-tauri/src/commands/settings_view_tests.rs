use super::testkit::{root_with_nginx, state_for, APP_VERSION};
use super::*;
use crate::autostart::LoginItemState;
use crate::core::config::StepState;

fn view_of(state: &AppState, home: &std::path::Path) -> SettingsView {
    let src = ViewSources::of(state).unwrap();
    view_blocking(&src, APP_VERSION, home, LoginItemState::default()).unwrap()
}

/// Plan 03 backlog: the MySQL root password is never handed out. `settings_get` and every
/// `SettingsView` carry `""`; `has_root_password` is all the page learns.
#[test]
fn the_password_never_leaves_the_backend() {
    let (_tmp, paths) = root_with_nginx();
    let (state, _sink) = state_for(&paths);
    let home = tempfile::tempdir().unwrap();
    state
        .runtime()
        .unwrap()
        .config
        .update(|c| c.mysql.root_password = "secret".into())
        .unwrap();

    let stored = state.runtime().unwrap().config.get();
    assert_eq!(stored.mysql.root_password, "secret", "it really is stored");
    assert_eq!(redact(stored).mysql.root_password, "");

    let view = view_of(&state, home.path());

    assert!(view.has_root_password);
    assert_eq!(view.config.mysql.root_password, "");
    let json = serde_json::to_value(&view).unwrap().to_string();
    assert!(!json.contains("secret"), "{json}");
}

/// The pair, guarded together so a future refactor cannot leak the password back through either
/// door: `settings_get` is `redact(config)` and `settings_view` is `view_blocking`.
#[test]
fn settings_get_is_redacted_but_settings_view_still_says_there_is_a_password() {
    let (_tmp, paths) = root_with_nginx();
    let (state, _sink) = state_for(&paths);
    let home = tempfile::tempdir().unwrap();

    assert!(
        !view_of(&state, home.path()).has_root_password,
        "no password set yet"
    );

    state
        .runtime()
        .unwrap()
        .config
        .update(|c| c.mysql.root_password = "hunter2".into())
        .unwrap();

    let redacted = serde_json::to_value(redact(state.runtime().unwrap().config.get())).unwrap();
    assert_eq!(redacted["mysql"]["rootPassword"], "");
    assert!(view_of(&state, home.path()).has_root_password);
}

#[test]
fn the_view_lists_the_packages_and_the_path_status() {
    let (_tmp, paths) = root_with_nginx();
    let (state, _sink) = state_for(&paths);
    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join(".zshrc"),
        format!("{}\n", crate::shell::path::block_body(paths.root())),
    )
    .unwrap();

    let view = view_of(&state, home.path());

    assert_eq!(view.php_series, ["8.4"]);
    assert_eq!(view.app_version, APP_VERSION);
    assert_eq!(view.root_path, paths.root().display().to_string());
    assert_eq!(view.www_path, paths.www().display().to_string());
    assert!(!view.restart_required, "nothing is running");
    let php = view
        .packages
        .iter()
        .find(|p| p.id == "php")
        .expect("php is in the catalog");
    assert!(
        php.installed.contains(&"8.4.28".to_string()),
        "{:?}",
        php.installed
    );
    let manifest_default = state
        .manifest()
        .package("php")
        .and_then(|pkg| pkg.versions.iter().find(|v| v.default))
        .map(|v| v.version.clone());
    assert!(manifest_default.is_some(), "the bundled manifest has one");
    assert_eq!(php.latest, manifest_default);
    assert_eq!(
        view.path_integration[0].state,
        crate::shell::path::BlockState::Ok
    );
}

#[test]
fn enabling_the_path_integration_writes_the_block_and_finishes_the_setup_step() {
    let (_tmp, paths) = root_with_nginx();
    let (state, _sink) = state_for(&paths);
    let home = tempfile::tempdir().unwrap();
    let rt = state.runtime().unwrap();

    set_path_integration_blocking(&rt, home.path(), true).unwrap();

    let zshrc = std::fs::read_to_string(home.path().join(".zshrc")).unwrap();
    assert!(zshrc.contains(crate::shell::path::BEGIN), "{zshrc}");
    assert!(
        zshrc.contains(&format!("{}/bin", paths.root().display())),
        "{zshrc}"
    );
    assert!(rt.config.get().path_integration);
    assert_eq!(rt.config.get().setup.path, StepState::Done);

    set_path_integration_blocking(&rt, home.path(), false).unwrap();

    let zshrc = std::fs::read_to_string(home.path().join(".zshrc")).unwrap();
    assert!(!zshrc.contains(crate::shell::path::BEGIN), "{zshrc}");
    assert!(!rt.config.get().path_integration);
    assert_eq!(
        rt.config.get().setup.path,
        StepState::Done,
        "turning it off is an explicit choice too"
    );
}

#[test]
fn a_broken_zshrc_is_reported_and_the_setting_is_not_flipped() {
    let (_tmp, paths) = root_with_nginx();
    let (state, _sink) = state_for(&paths);
    let home = tempfile::tempdir().unwrap();
    // One BEGIN, no END: StackPort will not guess where the block ends.
    std::fs::write(
        home.path().join(".zshrc"),
        format!(
            "{}\nexport PATH=\"/somewhere/bin:$PATH\"\n",
            crate::shell::path::BEGIN
        ),
    )
    .unwrap();
    let rt = state.runtime().unwrap();

    let err = set_path_integration_blocking(&rt, home.path(), true).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert!(!rt.config.get().path_integration);
    assert_eq!(rt.config.get().setup.path, StepState::Pending);
}

#[test]
fn rerun_setup_only_reopens_the_wizard() {
    let (_tmp, paths) = root_with_nginx();
    let (state, _sink) = state_for(&paths);
    let rt = state.runtime().unwrap();
    rt.config
        .update(|c| {
            c.setup.completed = true;
            c.setup.dns = StepState::Done;
            c.setup.ssl = StepState::Skipped;
        })
        .unwrap();

    rerun_setup_blocking(&rt).unwrap();

    let setup = rt.config.get().setup;
    assert!(!setup.completed);
    assert_eq!(setup.dns, StepState::Done, "a finished step stays finished");
    assert_eq!(setup.ssl, StepState::Skipped);
}

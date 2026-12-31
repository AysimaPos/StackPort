use super::testkit::{root_with_nginx, scratch, state_for, APP_VERSION};
use super::*;
use crate::autostart::LoginItemState;
use crate::core::config::ConfigStore;
use crate::core::events::RecordingSink;
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::installer::manifest::Manifest;
use crate::services::registry::Registry;
use std::sync::Arc;

/// `state_for` with a scripted runner: the uninstall's fact gather asks `defaults` about the
/// Firefox policy, and no test may reach the real defaults domain (Global Constraints).
fn state_with_runner(
    paths: &Paths,
    runner: Arc<crate::process::cmd::fake::FakeRunner>,
) -> (AppState, Arc<RecordingSink>) {
    let sink = Arc::new(RecordingSink::default());
    let mut state = AppState::new(
        sink.clone(),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().unwrap(),
    );
    state.runner = runner;
    state.set_runtime(RuntimeCtx {
        paths: paths.clone(),
        config: Arc::new(ConfigStore::load_or_default(paths).unwrap()),
    });
    (state, sink)
}

#[test]
fn the_uninstall_plan_describes_this_machine() {
    use crate::uninstall::plan::{
        plan, validate_options, StepId, UninstallOptions, CONFIRM_PHRASE,
    };

    let (_tmp, paths) = root_with_nginx();
    let (state, _sink) = state_with_runner(
        &paths,
        Arc::new(crate::process::cmd::fake::FakeRunner::new(vec![])),
    );
    let (home, resolver) = scratch();
    let port = state.runtime().unwrap().config.get().ports.dns;
    std::fs::write(
        resolver.path().join("test"),
        crate::dns::resolver::expected_content(port),
    )
    .unwrap();
    std::fs::write(
        home.path().join(".zshrc"),
        format!("{}\n", crate::shell::path::block_body(paths.root())),
    )
    .unwrap();

    let input = UninstallInputs::of(
        &state,
        home.path().to_path_buf(),
        resolver.path().to_path_buf(),
        LoginItemState::default(),
    )
    .unwrap();
    let facts = uninstall_facts_blocking(&input).unwrap();

    assert_eq!(facts.root, paths.root());
    assert_eq!(facts.resolver_tlds, ["test"]);
    assert!(facts.running_services.is_empty(), "nothing was started");
    assert!(!facts.ca_present && !facts.firefox_policy && !facts.login_item_enabled);
    assert_eq!(
        facts.path_files,
        [home.path().join(".zshrc").display().to_string()]
    );
    assert_eq!(
        facts.app_support,
        home.path()
            .join("Library/Application Support/com.aysimapos.stackport")
    );
    assert_eq!(
        facts.app_logs,
        home.path().join("Library/Logs/com.aysimapos.stackport")
    );

    let ids: Vec<StepId> = plan(&facts, &UninstallOptions::default())
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(
        ids,
        [
            StepId::StopServices,
            StepId::RemoveResolvers,
            StepId::RemovePathBlock,
            StepId::RemoveRoot,
            StepId::RemoveAppSupport,
            StepId::RemoveAppLogs,
        ],
        "no CA, no Firefox policy, and no login item in a debug build"
    );

    let err = validate_options(&UninstallOptions {
        keep_www: false,
        confirmation: String::new(),
    })
    .unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
    assert!(validate_options(&UninstallOptions {
        keep_www: false,
        confirmation: CONFIRM_PHRASE.into(),
    })
    .is_ok());
}

/// Controller ruling Q6: `Done` and `Skipped` both count as success — a step that was skipped
/// because there was nothing to do, or because the user closed the password dialog, did not fail.
/// `run_all` may also answer with a single `Failed` result for the whole run (root mismatch).
#[test]
fn the_uninstall_summary_counts_skipped_as_success() {
    use crate::uninstall::plan::StepId;
    use crate::uninstall::run::{StepResult, StepStatus};

    let result = |id: StepId, status: StepStatus| StepResult {
        id,
        title: "x".into(),
        status,
        message: "y".into(),
    };

    assert_eq!(
        summary(&[
            result(StepId::StopServices, StepStatus::Done),
            result(StepId::RemoveRoot, StepStatus::Done),
        ]),
        "2 adım tamamlandı"
    );
    assert_eq!(
        summary(&[
            result(StepId::StopServices, StepStatus::Done),
            result(StepId::RemoveResolvers, StepStatus::Skipped),
            result(StepId::RemoveRoot, StepStatus::Done),
        ]),
        "3 adım tamamlandı",
        "a skipped step is not a failure"
    );
    let mixed = summary(&[
        result(StepId::StopServices, StepStatus::Done),
        result(StepId::RemoveRoot, StepStatus::Failed),
    ]);
    assert_eq!(mixed, "1 adım tamamlandı, 1 adım tamamlanamadı");
    // The root-mismatch shape: `run_all` returns exactly one result for the whole run.
    assert_eq!(
        summary(&[result(StepId::RemoveRoot, StepStatus::Failed)]),
        "0 adım tamamlandı, 1 adım tamamlanamadı"
    );
    assert_eq!(summary(&[]), "0 adım tamamlandı");
}

// ---- Final fix wave ---------------------------------------------------------------------

/// Review I3: after a run whose `RemoveRoot` really finished, the app still held an
/// `Arc<ConfigStore>` pointing at `<root>/config/stackport.json` — and `fsx::write_atomic_with_mode`
/// starts with `create_dir_all(parent)`. So closing the dialog instead of quitting and flipping
/// any toggle brought `/Applications/StackPort` back with a valid-looking config, after the user
/// was told the folder was deleted. The `RemoveRoot` step result decides it, not the summary.
#[tokio::test(flavor = "multi_thread")]
async fn a_finished_uninstall_leaves_no_runtime_to_write_the_root_back() {
    use crate::uninstall::plan::StepId;
    use crate::uninstall::run::{StepResult, StepStatus};

    let (_tmp, paths) = root_with_nginx();
    let (state, _sink) = state_for(&paths);
    let (home, resolver) = scratch();
    let results = [
        StepResult {
            id: StepId::StopServices,
            title: "x".into(),
            status: StepStatus::Done,
            message: "y".into(),
        },
        StepResult {
            id: StepId::RemoveRoot,
            title: "x".into(),
            status: StepStatus::Done,
            message: "y".into(),
        },
    ];
    // What the executor would have left behind.
    std::fs::remove_dir_all(paths.root()).unwrap();

    finish_uninstall(&state, &results);

    assert_eq!(
        state.runtime().err().map(|e| e.kind),
        Some(crate::core::errors::ErrorKind::NotConfigured)
    );
    let err = update_checked(
        &state,
        serde_json::json!({ "language": "en" }),
        APP_VERSION,
        home.path(),
        resolver.path(),
        LoginItemState::default(),
    )
    .await
    .unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::NotConfigured);
    assert!(
        !paths.root().exists(),
        "nothing may re-create the deleted root"
    );
}

/// The other half of the rule: a run that did **not** get the root deleted keeps its runtime, so
/// the user can read the checklist, fix whatever blocked it and try again.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_uninstall_keeps_the_runtime_so_it_can_be_retried() {
    use crate::uninstall::plan::StepId;
    use crate::uninstall::run::{StepResult, StepStatus};

    let (_tmp, paths) = root_with_nginx();
    let (state, _sink) = state_for(&paths);

    finish_uninstall(
        &state,
        &[StepResult {
            id: StepId::RemoveRoot,
            title: "x".into(),
            status: StepStatus::Failed,
            message: "y".into(),
        }],
    );

    assert_eq!(
        state.runtime().map(|rt| rt.paths.root().to_path_buf()).ok(),
        Some(paths.root().to_path_buf())
    );
}

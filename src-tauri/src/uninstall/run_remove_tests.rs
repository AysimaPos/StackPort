use super::testkit::{ctx, fixture, okay, result_for, runner_after_sweep};
use super::*;
use crate::process::cmd::fake::ok;
use crate::uninstall::plan::{plan, StepId, UninstallOptions, UninstallStep};

#[tokio::test(flavor = "multi_thread")]
async fn a_symlink_inside_the_root_is_removed_as_a_link_never_followed() {
    // A project symlinked into `www/` (or anywhere else in the root) is a normal setup. The
    // removal must unlink it and stop there: following it would delete the user's documents,
    // which live outside the root and are none of StackPort's business.
    let runner = runner_after_sweep(vec![ok("")]);
    let f = fixture(runner);
    let outside = f.home.join("Documents");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("thesis.txt"), b"precious").unwrap();
    std::os::unix::fs::symlink(&outside, f.paths.www().join("docs")).unwrap();
    std::os::unix::fs::symlink(&outside, f.paths.root().join("docs")).unwrap();

    let options = UninstallOptions {
        keep_www: false,
        confirmation: crate::uninstall::plan::CONFIRM_PHRASE.into(),
    };
    let steps = plan(&f.facts, &options);
    let login = okay();

    let results = run_all(&ctx(&f, &login), &steps, &options, &|_| {}).await;

    assert!(
        results.iter().all(|r| r.status == StepStatus::Done),
        "{results:?}"
    );
    assert!(!f.paths.root().exists(), "the root and both links are gone");
    assert_eq!(
        std::fs::read_to_string(outside.join("thesis.txt")).unwrap(),
        "precious",
        "what the link pointed at must survive untouched"
    );
}

// ---- Final fix wave, review M5: the root goes first, StackPort's own two directories after ----

/// A `RemoveRoot` that failed leaves a full root on disk. `app.json` — the pointer that tells
/// StackPort where that root is — must therefore survive, or the user is left with a folder the
/// app can no longer see, plan or retry. The two steps report `Skipped`, not `Done`: nothing was
/// deleted and the checklist has to say so.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_root_removal_leaves_the_pointer_file_alone() {
    let f = fixture(runner_after_sweep(vec![]));
    // keep_www = false without the typed phrase: `remove_root_in` refuses before it deletes
    // anything, which is the cheapest honest way to make the one irreversible step fail.
    let options = UninstallOptions {
        keep_www: false,
        confirmation: String::new(),
    };
    let steps: Vec<UninstallStep> = plan(&f.facts, &options)
        .into_iter()
        .filter(|s| {
            matches!(
                s.id,
                StepId::RemoveRoot | StepId::RemoveAppSupport | StepId::RemoveAppLogs
            )
        })
        .collect();
    let login = okay();

    let results = run_all(&ctx(&f, &login), &steps, &options, &|_| {}).await;

    assert_eq!(
        result_for(&results, StepId::RemoveRoot).status,
        StepStatus::Failed
    );
    for id in [StepId::RemoveAppSupport, StepId::RemoveAppLogs] {
        let step = result_for(&results, id);
        assert_eq!(step.status, StepStatus::Skipped, "{step:?}");
        assert_eq!(step.message, "kök silinemediği için bırakıldı");
    }
    assert!(
        f.app_support.join("app.json").is_file(),
        "the root pointer has to outlive a failed root removal"
    );
    assert!(f.app_logs.exists());
    // And the run really did reach the root step in the planned order, root first.
    let order: Vec<StepId> = results.iter().map(|r| r.id).collect();
    assert_eq!(
        order,
        vec![
            StepId::StopServices,
            StepId::RemoveRoot,
            StepId::RemoveAppSupport,
            StepId::RemoveAppLogs
        ]
    );
}

/// The happy path is unchanged: a root that really went takes StackPort's own directories with
/// it, in the same run.
#[tokio::test(flavor = "multi_thread")]
async fn a_successful_root_removal_still_takes_the_app_directories() {
    let f = fixture(runner_after_sweep(vec![]));
    let options = UninstallOptions::default();
    let steps: Vec<UninstallStep> = plan(&f.facts, &options)
        .into_iter()
        .filter(|s| {
            matches!(
                s.id,
                StepId::RemoveRoot | StepId::RemoveAppSupport | StepId::RemoveAppLogs
            )
        })
        .collect();
    let login = okay();

    let results = run_all(&ctx(&f, &login), &steps, &options, &|_| {}).await;

    assert!(
        results.iter().all(|r| r.status == StepStatus::Done),
        "{results:?}"
    );
    assert!(!f.app_support.exists());
    assert!(!f.app_logs.exists());
}

#[test]
fn the_final_note_names_the_folder_that_is_still_there() {
    let done = |id: StepId, status: StepStatus| StepResult {
        id,
        title: "x".into(),
        status,
        message: "y".into(),
    };
    let root = std::path::Path::new("/Applications/StackPort");

    let cleared = [done(StepId::RemoveRoot, StepStatus::Done)];
    assert!(root_removed(&cleared));
    assert_eq!(final_note(&cleared, root), crate::uninstall::FINAL_NOTE);

    let left = [done(StepId::RemoveRoot, StepStatus::Failed)];
    assert!(!root_removed(&left));
    let note = final_note(&left, root);
    assert!(
        note.starts_with(&crate::uninstall::FINAL_NOTE.to_string()),
        "{note}"
    );
    assert!(
        note.contains("kalan klasörü elle sil: /Applications/StackPort"),
        "{note}"
    );

    // The root-mismatch shape: `run_all` answers with one refused result and no RemoveRoot
    // success in it, so the note still points at the folder.
    assert!(!root_removed(&[done(
        StepId::StopServices,
        StepStatus::Done
    )]));
}

/// Triage row 80: a folder that is already gone is exactly what every app directory reports as
/// `Skipped` "Zaten yok" — reporting it as a failed step told the user to go and delete a folder
/// that was not there, and skipped the two app directories that still had to go.
#[tokio::test(flavor = "multi_thread")]
async fn a_root_that_is_already_gone_is_skipped_not_failed() {
    let runner = runner_after_sweep(vec![]);
    let mut f = fixture(runner);
    // Neither of these two steps is the subject here, and both write inside the root on their
    // way (the PATH block rotates a backup into `<root>/backups/shell/`), which would put the
    // folder back before the root step ever ran.
    f.facts.path_files = Vec::new();
    f.facts.resolver_tlds = Vec::new();
    let options = UninstallOptions::default();
    let steps = plan(&f.facts, &options);
    let login = okay();
    // A previous run, a crash between the two, or the user with the Finder.
    std::fs::remove_dir_all(f.paths.root()).unwrap();

    let results = run_all(&ctx(&f, &login), &steps, &options, &|_| {}).await;

    let root = result_for(&results, StepId::RemoveRoot);
    assert_eq!(root.status, StepStatus::Skipped, "{root:?}");
    assert_eq!(root.message, "Zaten yok");
    assert!(
        root_removed(&results),
        "the folder is gone, whoever removed it"
    );
    assert_eq!(
        final_note(&results, f.paths.root()),
        crate::uninstall::FINAL_NOTE,
        "and the note must not name a folder that is not there"
    );
    assert_eq!(
        result_for(&results, StepId::RemoveAppSupport).status,
        StepStatus::Done,
        "the app directories still go"
    );
    assert!(!f.app_support.exists() && !f.app_logs.exists());
}

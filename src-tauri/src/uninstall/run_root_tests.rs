use super::testkit::{ctx, fixture, okay, result_for, runner_after_sweep};
use super::*;
use crate::core::paths::Paths;
use crate::process::cmd::fake::ok;
use crate::uninstall::plan::{plan, StepId, UninstallOptions};

#[tokio::test(flavor = "multi_thread")]
async fn the_typed_confirmation_removes_the_projects_and_the_root_itself() {
    let runner = runner_after_sweep(vec![ok("")]);
    let f = fixture(runner);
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
    assert!(!f.paths.www().exists());
    assert!(!f.paths.root().exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn remove_root_refuses_keep_www_false_without_the_phrase() {
    // C2: the typed confirmation is the only gate on the one irreversible action, so the
    // executor stands behind it too — a command layer that forgets `validate_options` (or a
    // webview payload of `{"keepWww": false}`) must not be able to delete the projects.
    let runner = runner_after_sweep(vec![ok("")]);
    let f = fixture(runner);
    let options = UninstallOptions {
        keep_www: false,
        confirmation: String::new(),
    };
    let steps = plan(&f.facts, &options);
    let login = okay();

    let results = run_all(&ctx(&f, &login), &steps, &options, &|_| {}).await;

    let root = result_for(&results, StepId::RemoveRoot);
    assert_eq!(root.status, StepStatus::Failed);
    assert!(
        root.message
            .contains(crate::uninstall::plan::CONFIRM_PHRASE),
        "{}",
        root.message
    );
    assert!(f.paths.www().join("acmestore/artisan").is_file());
    assert!(f.paths.root().is_dir(), "nothing in the root was emptied");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_symlinked_root_is_refused_and_its_target_untouched() {
    // C1: `read_dir` follows a symlinked root and every entry path resolves through the link,
    // so the per-entry unlink protection would not help. Refusing is better than canonicalising:
    // canonicalising silently retargets the deletion at a directory the dialog never showed.
    let runner = runner_after_sweep(vec![ok("")]);
    let f = fixture(runner);
    let victim = f.home.join("precious");
    std::fs::create_dir_all(&victim).unwrap();
    std::fs::write(victim.join("thesis.txt"), b"years of work").unwrap();

    let link = f.paths.root().parent().unwrap().join("linked-root");
    std::os::unix::fs::symlink(&victim, &link).unwrap();
    let linked = Paths::new(&link);
    let options = UninstallOptions {
        keep_www: false,
        confirmation: crate::uninstall::plan::CONFIRM_PHRASE.into(),
    };

    let outcome = remove_root_in(&linked, &f.home, &options);

    let err = outcome.unwrap_err();
    assert!(err.message.contains("sembolik"), "{}", err.message);
    assert_eq!(
        std::fs::read_to_string(victim.join("thesis.txt")).unwrap(),
        "years of work",
        "the link's target must be untouched"
    );
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink(),
        "the link itself is left for the user to remove"
    );
}

#[test]
fn a_root_that_is_a_regular_file_is_refused_before_read_dir() {
    // A regular file passes every lexical test but `read_dir` fails on it; the non-directory
    // rule is what actually catches it.
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("not-a-folder");
    std::fs::write(&file, b"x").unwrap();

    let err = remove_root_in(
        &Paths::new(&file),
        &tmp.path().join("home"),
        &UninstallOptions::default(),
    )
    .unwrap_err();

    assert!(err.message.contains("klasör değil"), "{}", err.message);
    assert!(file.is_file(), "the file is left alone");
}

#[test]
fn a_root_identical_to_home_by_inode_is_refused() {
    // The lexical `root != home` test compares text, and the same directory has many spellings:
    // a trailing slash, `/System/Volumes/Data/Users/x`, or a home reached through a link.
    let tmp = tempfile::tempdir().unwrap();
    let real_home = tmp.path().join("home");
    std::fs::create_dir_all(real_home.join("Documents")).unwrap();
    Paths::new(&real_home).ensure_layout().unwrap();
    let home_by_another_name = tmp.path().join("home-link");
    std::os::unix::fs::symlink(&real_home, &home_by_another_name).unwrap();

    // Lexically these are two different paths, so only the inode check can refuse this.
    assert!(crate::uninstall::plan::plausible_root(
        &real_home,
        &home_by_another_name
    ));
    let err = remove_root_in(
        &Paths::new(&real_home),
        &home_by_another_name,
        &UninstallOptions::default(),
    )
    .unwrap_err();

    assert!(err.message.contains("ev klasör"), "{}", err.message);
    assert!(real_home.join("Documents").is_dir());
}

#[test]
fn a_root_without_the_stackport_layout_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Documents");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("taxes.pdf"), b"x").unwrap();
    std::fs::write(root.join("notes.md"), b"x").unwrap();

    let err = remove_root_in(
        &Paths::new(&root),
        &tmp.path().join("home"),
        &UninstallOptions::default(),
    )
    .unwrap_err();

    assert!(err.message.contains("StackPort kökü"), "{}", err.message);
    assert!(root.join("taxes.pdf").is_file(), "nothing was deleted");
    assert!(root.join("notes.md").is_file());
}

#[test]
fn a_root_with_only_the_layout_dirs_is_accepted() {
    // "Set up the root, quit, uninstall": `ensure_layout` writes no file and
    // `ConfigStore::load_or_default` does not persist defaults, so `config/stackport.json` does
    // not exist yet. Refusing that would be safe but wrong.
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("StackPort");
    let paths = Paths::new(&root);
    paths.ensure_layout().unwrap();
    assert!(!paths.config_file().exists(), "fixture sanity");

    let (status, _message) = remove_root_in(
        &paths,
        &tmp.path().join("home"),
        &UninstallOptions::default(),
    )
    .unwrap();

    assert_eq!(status, StepStatus::Done);
    assert!(!paths.config().exists());
    assert!(paths.www().is_dir(), "www is kept by default");
}

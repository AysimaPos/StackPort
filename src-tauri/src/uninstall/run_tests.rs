use super::testkit::{ctx, fixture, okay, runner_after_sweep};
use super::*;
use crate::process::cmd::fake::ok;
use crate::uninstall::plan::{plan, StepId, UninstallOptions, UninstallStep};
use std::path::PathBuf;
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread")]
async fn a_default_uninstall_clears_everything_but_the_projects() {
    // One scripted success for the resolver removal's osascript call. The FakeRunner never
    // touches /etc, so the assertion below is on the argument vector it recorded.
    let runner = runner_after_sweep(vec![ok("")]);
    let f = fixture(runner.clone());
    let options = UninstallOptions::default();
    let steps = plan(&f.facts, &options);
    let login = okay();
    let seen = std::sync::Mutex::new(Vec::new());

    let results = run_all(&ctx(&f, &login), &steps, &options, &|r| {
        seen.lock().unwrap().push(r.id)
    })
    .await;

    assert!(
        results.iter().all(|r| r.status == StepStatus::Done),
        "{results:?}"
    );
    assert_eq!(
        seen.lock().unwrap().len(),
        results.len(),
        "every step is reported live"
    );

    // the projects survive, everything else is gone
    assert!(f.paths.www().join("acmestore/artisan").is_file());
    assert!(!f.paths.services().exists());
    assert!(!f.paths.config().exists());
    assert!(
        f.paths.root().is_dir(),
        "the root itself stays because www is in it"
    );
    // the resolver step really asked the privileged script to remove OUR file, by name and by
    // the port that file names (the FakeRunner stands in for osascript, so the file itself
    // stays on disk — asserting on it would be asserting on the fake)
    // The stop step's orphan sweep is the other call (`pgrep`, an empty listing), and it never
    // prompts for anything.
    let calls = runner.calls();
    let prompts: Vec<_> = calls
        .iter()
        .filter(|call| call.program.ends_with("osascript"))
        .collect();
    assert_eq!(prompts.len(), 1, "exactly one admin prompt: {calls:?}");
    assert_eq!(
        &prompts[0].args[3..],
        [
            "remove".to_string(),
            f.dns_port.to_string(),
            "test".to_string()
        ]
    );
    // the outside-the-root traces are gone
    assert!(!f.app_support.exists());
    assert!(!f.app_logs.exists());
    assert_eq!(
        std::fs::read_to_string(f.home.join(".zshrc")).unwrap(),
        "# mine\n",
        "the user's own shell file is left exactly as it was"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_stop_sweep_runs_first_even_when_the_plan_omits_it() {
    // I3: a service can start between the confirm dialog and the run, so the executor does not
    // trust the list it is handed to contain the stop.
    let runner = runner_after_sweep(vec![ok("")]);
    let f = fixture(runner);
    let options = UninstallOptions::default();
    let steps: Vec<UninstallStep> = plan(&f.facts, &options)
        .into_iter()
        .filter(|s| s.id != StepId::StopServices)
        .collect();
    let login = okay();

    let results = run_all(&ctx(&f, &login), &steps, &options, &|_| {}).await;

    assert_eq!(results.first().unwrap().id, StepId::StopServices);
    assert_eq!(results.len(), steps.len() + 1);
    assert!(results.iter().all(|r| r.status == StepStatus::Done));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plan_built_for_another_root_runs_nothing_at_all() {
    // m3: the dialog showed `facts.root`; the executor deletes `paths.root()`. If they ever
    // disagree the user approved the deletion of a different directory.
    let runner = runner_after_sweep(vec![ok("")]);
    let mut f = fixture(runner);
    let options = UninstallOptions::default();
    let steps = plan(&f.facts, &options);
    f.facts.root = PathBuf::from("/Applications/SomewhereElse");
    let login = okay();

    let results = run_all(&ctx(&f, &login), &steps, &options, &|_| {}).await;

    assert_eq!(results.len(), 1, "{results:?}");
    assert_eq!(results[0].status, StepStatus::Failed);
    assert!(f.paths.config().is_dir(), "not one step ran");
    assert!(f.app_support.is_dir());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_whole_run_is_send_so_a_command_can_spawn_it() {
    // Task 8 drives this from a `#[tauri::command]`, whose future tauri hands to
    // `async_runtime::spawn` — that needs `Send`. A `&dyn Fn(..)` without `+ Sync` is not, and
    // the failure only shows up in the command layer, far from here. This pins it down.
    fn assert_send<T: Send>(_: &T) {}

    let runner = runner_after_sweep(vec![ok("")]);
    let f = fixture(runner);
    let options = UninstallOptions::default();
    let steps = plan(&f.facts, &options);
    let login = okay();
    let context = ctx(&f, &login);
    let report = |_: &StepResult| {};

    let running = run_all(&context, &steps, &options, &report);
    assert_send(&running);
    assert_eq!(running.await.len(), steps.len());
}

#[test]
fn a_step_result_serialises_for_the_live_checklist() {
    let json = serde_json::to_value(StepResult {
        id: StepId::RemoveRoot,
        title: "StackPort klasörünü sil".into(),
        status: StepStatus::Done,
        message: "Silindi".into(),
    })
    .unwrap();
    assert_eq!(json["id"], "removeRoot");
    assert_eq!(json["status"], "done");
    assert_eq!(json["title"], "StackPort klasörünü sil");
    assert_eq!(json["message"], "Silindi");

    let skipped = serde_json::to_value(StepStatus::Skipped).unwrap();
    assert_eq!(
        skipped, "skipped",
        "the checklist has three states, not two"
    );
}

// ---- Final fix wave, review I2: the run owns `sites_ops` from first step to last ------------

/// `RemoveRoot` deletes every site-owned file, and `sites::service::commit` re-creates exactly
/// those. The uninstall dialog can be hidden mid-run, so the user really can reach the Sites
/// page while the root is being emptied — and the executor has to be holding the lock that
/// serialises the two, for the whole run, not just for a step.
#[tokio::test(flavor = "multi_thread")]
async fn the_whole_run_holds_the_sites_lock() {
    let f = fixture(runner_after_sweep(vec![]));
    let options = UninstallOptions::default();
    // No resolver step: the scripted runner answers nothing, and this test is about the lock.
    let steps: Vec<UninstallStep> = plan(&f.facts, &options)
        .into_iter()
        .filter(|s| s.id != StepId::RemoveResolvers)
        .collect();
    let login = okay();
    let free_at_some_point = std::sync::atomic::AtomicBool::new(false);

    run_all_under_sites_lock(&ctx(&f, &login), &steps, &options, &|_| {
        if f.state.sites_ops.try_lock().is_ok() {
            free_at_some_point.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    })
    .await;

    assert!(
        !free_at_some_point.load(std::sync::atomic::Ordering::SeqCst),
        "a site mutation could have slipped in while the root was being emptied"
    );
    assert!(
        f.state.sites_ops.try_lock().is_ok(),
        "and the guard is dropped when the run ends"
    );
}

/// The same thing from the other side: a `blocking_under_sites_lock` closure — the one door
/// every renderer goes through — only runs once the uninstall has finished.
#[tokio::test(flavor = "multi_thread")]
async fn a_site_write_waits_for_the_whole_uninstall() {
    let f = fixture(runner_after_sweep(vec![]));
    let options = UninstallOptions::default();
    let steps: Vec<UninstallStep> = plan(&f.facts, &options)
        .into_iter()
        .filter(|s| s.id != StepId::RemoveResolvers)
        .collect();
    let login = okay();
    let order = Arc::new(std::sync::Mutex::new(Vec::<&'static str>::new()));
    let first_step = Arc::new(tokio::sync::Notify::new());

    let writer = {
        let (lock, order, first_step) =
            (f.state.sites_ops.clone(), order.clone(), first_step.clone());
        async move {
            // Only once the run is really under way: waiting for the lock before the executor
            // took it would prove nothing.
            first_step.notified().await;
            crate::commands::blocking_under_sites_lock(&lock, move || {
                order.lock().unwrap_or_else(|e| e.into_inner()).push("site");
                Ok(())
            })
            .await
            .unwrap();
        }
    };
    let run = {
        let (order, first_step) = (order.clone(), first_step.clone());
        async move {
            run_all_under_sites_lock(&ctx(&f, &login), &steps, &options, &|_| {
                first_step.notify_one()
            })
            .await;
            order
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push("uninstall");
        }
    };

    tokio::join!(run, writer);

    assert_eq!(
        *order.lock().unwrap_or_else(|e| e.into_inner()),
        ["uninstall", "site"],
        "the site write has to wait for the run to finish"
    );
}

/// Re-review Minor 3: the runtime was dropped *after* `run_all_under_sites_lock` returned, i.e.
/// after the guard was released — so a `sites_add` queued on that lock could win it in the
/// window and re-create `config/` in the folder the executor had just deleted, with a live
/// `ConfigStore` still pointing into it. The drop happens under the same guard now.
#[tokio::test(flavor = "multi_thread")]
async fn the_runtime_is_dropped_before_the_lock_is_released() {
    let f = fixture(runner_after_sweep(vec![]));
    let options = UninstallOptions {
        keep_www: false,
        confirmation: crate::uninstall::plan::CONFIRM_PHRASE.into(),
    };
    let steps: Vec<UninstallStep> = plan(&f.facts, &options)
        .into_iter()
        .filter(|s| s.id != StepId::RemoveResolvers)
        .collect();
    let login = okay();
    let first_step = Arc::new(tokio::sync::Notify::new());
    let runtime_alive_for_the_writer = std::sync::atomic::AtomicBool::new(true);

    let writer = async {
        // Queued on the lock while the run is under way, exactly like a `sites_add` the user
        // starts from the hidden dialog.
        first_step.notified().await;
        let _ops = f.state.sites_ops.lock().await;
        runtime_alive_for_the_writer.store(
            f.state.runtime().is_ok(),
            std::sync::atomic::Ordering::SeqCst,
        );
    };
    let run = async {
        let results = run_all_under_sites_lock(&ctx(&f, &login), &steps, &options, &|_| {
            first_step.notify_one()
        })
        .await;
        assert!(root_removed(&results), "{results:?}");
        assert!(
            f.state.runtime().is_err(),
            "the runtime is gone by the time the guard is released"
        );
    };

    tokio::join!(run, writer);

    assert!(
        !runtime_alive_for_the_writer.load(std::sync::atomic::Ordering::SeqCst),
        "the next writer must not find a ConfigStore pointing into the deleted root"
    );
    assert!(!f.paths.root().exists(), "and the root really went");
}

use super::testkit::{ctx, fixture, okay, result_for, runner_after_sweep, status};
use super::*;
use crate::core::paths::APP_IDENTIFIER;
use crate::process::cmd::fake::ok;
use crate::services::runtime::ServiceState;
use crate::uninstall::plan::{plan, StepId, UninstallOptions};

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_password_dialog_skips_that_step_and_nothing_else() {
    // osascript reports a cancelled dialog with -128; Plan 04 maps it to AdminCancelled. The
    // user chose this, so the checklist must not paint it as a broken uninstall.
    let runner = runner_after_sweep(vec![crate::process::cmd::fake::fail(
        1,
        "execution error: User canceled. (-128)",
    )]);
    let f = fixture(runner);
    let options = UninstallOptions::default();
    let steps = plan(&f.facts, &options);
    let login = okay();

    let results = run_all(&ctx(&f, &login), &steps, &options, &|_| {}).await;

    let resolvers = result_for(&results, StepId::RemoveResolvers);
    assert_eq!(resolvers.status, StepStatus::Skipped);
    assert_eq!(
        resolvers.message,
        "Yönetici parolası girilmedi; /etc/resolver dosyaları yerinde kaldı — yeniden deneyebilirsin"
    );
    assert!(
        results
            .iter()
            .filter(|r| r.id != StepId::RemoveResolvers)
            .all(|r| r.status == StepStatus::Done),
        "one skipped step must not stop the rest: {results:?}"
    );
    assert!(!f.paths.services().exists(), "the root was still cleared");
    assert!(
        f.resolver_dir.join("test").is_file(),
        "the resolver file is still there — that is what was skipped"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_login_item_that_cannot_be_disabled_is_reported_not_fatal() {
    let runner = runner_after_sweep(vec![ok("")]);
    let f = fixture(runner);
    let options = UninstallOptions::default();
    let steps = plan(&f.facts, &options);
    let login = || -> crate::core::errors::AppResult<()> {
        Err(crate::core::errors::AppError::invalid("Geliştirme sürümü")
            .hint("Derlenmiş .app ile çalışır"))
    };

    let results = run_all(&ctx(&f, &login), &steps, &options, &|_| {}).await;

    let item = result_for(&results, StepId::DisableLoginItem);
    assert_eq!(item.status, StepStatus::Failed);
    assert_eq!(
        item.message, "Geliştirme sürümü — Derlenmiş .app ile çalışır",
        "the hint is the only actionable text a StepResult can carry"
    );
    assert!(!f.paths.config().exists(), "the rest still ran");
}

#[tokio::test(flavor = "multi_thread")]
async fn app_support_outside_the_identifier_dir_is_refused() {
    // I1: these two are unguarded parameters. If Task 8 ever hands over a parent directory — or
    // a `home` that fell back to `/` because HOME was unset — this must refuse, not recurse.
    let runner = runner_after_sweep(vec![ok("")]);
    let mut f = fixture(runner);
    let parent = f.app_support.parent().unwrap().to_path_buf();
    f.app_support = parent.clone();
    f.app_logs = f.app_logs.parent().unwrap().to_path_buf();
    let options = UninstallOptions::default();
    let steps = plan(&f.facts, &options);
    let login = okay();

    let results = run_all(&ctx(&f, &login), &steps, &options, &|_| {}).await;

    for id in [StepId::RemoveAppSupport, StepId::RemoveAppLogs] {
        let step = result_for(&results, id);
        assert_eq!(step.status, StepStatus::Failed, "{id:?}");
        assert!(step.message.contains("StackPort'un"), "{}", step.message);
    }
    assert!(parent.is_dir(), "Application Support itself must survive");
    assert!(parent.join(APP_IDENTIFIER).is_dir());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_app_support_dir_is_skipped() {
    let runner = runner_after_sweep(vec![ok("")]);
    let f = fixture(runner);
    std::fs::remove_dir_all(&f.app_support).unwrap();
    let options = UninstallOptions::default();
    let steps = plan(&f.facts, &options);
    let login = okay();

    let results = run_all(&ctx(&f, &login), &steps, &options, &|_| {}).await;

    let step = result_for(&results, StepId::RemoveAppSupport);
    assert_eq!(step.status, StepStatus::Skipped);
    assert_eq!(step.message, "Zaten yok");
    assert_eq!(
        result_for(&results, StepId::RemoveAppLogs).status,
        StepStatus::Done,
        "the one that is there is still removed"
    );
}

#[test]
fn a_service_that_will_not_stop_fails_the_step_and_blocks_remove_root() {
    // I4: the two decisions the stop step is built from, tested directly. An end-to-end version
    // would need a daemon that survives SIGKILL — `Supervisor::stop_all` escalates to SIGKILL
    // and settles every slot, so no fake runtime can stay Running past it. The controller's
    // stated fallback applies; the wiring in `stop_everything`/`run_all` is one call each.
    let statuses = [
        status("nginx", ServiceState::Running),
        status("mysql-8.4", ServiceState::Stopping),
        status("php-8.4", ServiceState::Starting),
        status("phpmyadmin", ServiceState::Stopped),
        status("composer", ServiceState::Failed),
    ];
    assert_eq!(
        unstopped(&statuses),
        vec![
            "nginx".to_string(),
            "mysql-8.4".to_string(),
            "php-8.4".to_string()
        ],
        "Stopped and Failed are stopped; the three in-flight states are not"
    );
    assert!(unstopped(&[status("nginx", ServiceState::Stopped)]).is_empty());

    let stuck = StepResult {
        id: StepId::StopServices,
        title: "Servisleri durdur".into(),
        status: StepStatus::Failed,
        message: "Durdurulamadı: nginx, mysql-8.4".into(),
    };
    assert_eq!(
        remove_root_allowed(&stuck),
        Err(msg!(
            "Servisler durdurulamadığı için kök boşaltılmadı",
            "The root was not emptied because the services could not be stopped"
        )),
        "binaries, sockets, pidfiles and MySQL data must not be unlinked under a live daemon"
    );
    let stopped = StepResult {
        status: StepStatus::Done,
        ..stuck.clone()
    };
    assert_eq!(remove_root_allowed(&stopped), Ok(()));
    // Plan 07 / triage row 80: `Skipped` is what `result_of` writes for a step the user
    // stopped, and "the services were not stopped" is the same fact for the root whichever way
    // it happened. `stop_everything` cannot produce it today, so nothing on a real path
    // changes — the rule just stops depending on that.
    let cancelled = StepResult {
        status: StepStatus::Skipped,
        ..stuck.clone()
    };
    assert!(remove_root_allowed(&cancelled).is_err());
}

/// Triage row 80: closing the keychain dialog is a decision, not a permission failure —
/// `untrust_every_anchor` used to re-wrap it as `PermissionDenied`, which `result_of` can only
/// read as a red step.
#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_keychain_dialog_leaves_the_ca_step_skipped() {
    let ca = crate::ssl::testkit::genuine_ca();
    let listing = crate::ssl::testkit::listing(&[&ca]);
    // The resolver script, then the two listings `untrust` needs, then the closed dialog.
    let runner = runner_after_sweep(vec![
        ok(""),
        ok(&listing),
        ok(&listing),
        crate::process::cmd::fake::fail(
            1,
            "SecTrustSettingsSetTrustSettings: The authorization was canceled by the user.",
        ),
    ]);
    let mut f = fixture(runner);
    f.facts.ca_present = true;
    let options = UninstallOptions::default();
    let steps = plan(&f.facts, &options);
    let login = okay();

    let results = run_all(&ctx(&f, &login), &steps, &options, &|_| {}).await;

    let ca_step = result_for(&results, StepId::UntrustCa);
    assert_eq!(ca_step.status, StepStatus::Skipped, "{ca_step:?}");
    assert!(
        ca_step.message.contains("iptal edildi"),
        "{}",
        ca_step.message
    );
    assert!(
        results
            .iter()
            .filter(|r| r.id != StepId::UntrustCa)
            .all(|r| r.status == StepStatus::Done),
        "a skipped keychain step must not stop the rest: {results:?}"
    );
}

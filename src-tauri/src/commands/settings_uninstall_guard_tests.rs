use super::testkit::{root_with_nginx, state_for};
use super::*;
use std::sync::Arc;
use std::time::Duration;

// ---- Fix round 2 ----

/// Task 12 review: the uninstall dialog can be dismissed and reopened, and nothing on the backend
/// stopped a second `run_all` from starting on the same tree while the first was still deleting
/// it. One at a time, refused with the id of the job that is already running — and that wording
/// wins over the wider "a job is running" one, because it names what is actually in the way.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_uninstall_while_one_runs_is_refused() {
    let (_tmp, paths) = root_with_nginx();
    let (state, _sink) = state_for(&paths);

    guard_uninstall_can_start(&state.jobs, UNINSTALL_ACTION).expect("nothing is running yet");

    let gate = Arc::new(tokio::sync::Notify::new());
    let running = state.jobs.spawn(UNINSTALL_JOB_KIND, "kaldırma", {
        let gate = gate.clone();
        move |_job| async move {
            gate.notified().await;
            Ok(())
        }
    });
    // A second, different job in flight must not change the wording: the uninstall-kind case is
    // checked first.
    let other_gate = Arc::new(tokio::sync::Notify::new());
    let _other = state.jobs.spawn("install", "başka iş", {
        let gate = other_gate.clone();
        move |_job| async move {
            gate.notified().await;
            Ok(())
        }
    });

    let err = guard_uninstall_can_start(&state.jobs, UNINSTALL_ACTION).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::Conflict);
    assert_eq!(err.message, "Kaldırma zaten çalışıyor");
    assert_eq!(
        err.hint.as_deref(),
        Some("İşler panelinden bitmesini bekle")
    );
    assert!(
        err.details.as_deref().is_some_and(|d| d.contains(&running)),
        "the running job's id has to travel with the refusal: {:?}",
        err.details
    );

    gate.notify_one();
    other_gate.notify_one();
    for id in [&running, &_other] {
        let finished = state
            .jobs
            .wait(id, Duration::from_secs(10))
            .await
            .expect("the job is still tracked");
        assert!(finished.status.is_finished(), "{:?}", finished.status);
    }

    guard_uninstall_can_start(&state.jobs, UNINSTALL_ACTION)
        .expect("a finished uninstall does not block the next one");
}

/// Fix round 3: an install job downloads and extracts **into the root** while the uninstall is
/// emptying it, and the uninstall's own `StopServices` step stops daemons, not jobs. So the
/// refusal is not "one uninstall at a time" but "no uninstall while anything is running".
#[tokio::test(flavor = "multi_thread")]
async fn an_uninstall_is_refused_while_any_job_runs() {
    let (_tmp, paths) = root_with_nginx();
    let (state, _sink) = state_for(&paths);

    let gate = Arc::new(tokio::sync::Notify::new());
    let installing = state.jobs.spawn("install", "PHP kuruluyor", {
        let gate = gate.clone();
        move |_job| async move {
            gate.notified().await;
            Ok(())
        }
    });

    let err = guard_uninstall_can_start(&state.jobs, UNINSTALL_ACTION).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::Conflict);
    assert_eq!(err.message, "Bir iş çalışırken kaldırma yapılamaz");
    assert_eq!(
        err.hint.as_deref(),
        Some("İşler panelinden bitmesini bekle")
    );
    assert!(
        err.details
            .as_deref()
            .is_some_and(|d| d.contains(&installing)),
        "the running job's id has to travel with the refusal: {:?}",
        err.details
    );

    gate.notify_one();
    state
        .jobs
        .wait(&installing, Duration::from_secs(10))
        .await
        .expect("the job is still tracked");

    guard_uninstall_can_start(&state.jobs, UNINSTALL_ACTION)
        .expect("a finished job blocks nothing");
}

/// Review M6: `guard_uninstall_can_start` reads the jobs drawer and `JobManager::spawn` writes
/// to it, with nothing in between — so two `settings_uninstall` calls could both pass the guard
/// before either registered a job. The claim is atomic now: however many callers arrive at once,
/// exactly one gets a job id and the rest are refused.
#[tokio::test(flavor = "multi_thread")]
async fn only_one_of_many_simultaneous_uninstalls_claims_the_slot() {
    let (_tmp, paths) = root_with_nginx();
    let (state, _sink) = state_for(&paths);
    let gate = Arc::new(tokio::sync::Notify::new());

    let threads = 8;
    let barrier = Arc::new(std::sync::Barrier::new(threads));
    let outcomes: Vec<AppResult<String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                let (barrier, gate, state) = (barrier.clone(), gate.clone(), &state);
                scope.spawn(move || {
                    barrier.wait();
                    spawn_guarded(state, move |_job| async move {
                        gate.notified().await;
                        Ok(())
                    })
                })
            })
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    });

    let claimed: Vec<&String> = outcomes.iter().filter_map(|o| o.as_ref().ok()).collect();
    assert_eq!(claimed.len(), 1, "exactly one job may exist: {outcomes:?}");
    for refusal in outcomes.iter().filter_map(|o| o.as_ref().err()) {
        assert_eq!(refusal.kind, crate::core::errors::ErrorKind::Conflict);
    }
    assert_eq!(state.jobs.list().len(), 1);

    gate.notify_waiters();
    state
        .jobs
        .wait(claimed[0], Duration::from_secs(10))
        .await
        .expect("the job is still tracked");
}

/// The wizard's own door: the frontend disables the button while a removal runs, and the backend
/// refuses anyway. `settings_rerun_setup` writes the config — into a root that may be halfway
/// deleted.
#[tokio::test(flavor = "multi_thread")]
async fn rerunning_the_setup_is_refused_while_an_uninstall_runs() {
    let (_tmp, paths) = root_with_nginx();
    let (state, _sink) = state_for(&paths);
    let rt = state.runtime().unwrap();
    rt.config.update(|c| c.setup.completed = true).unwrap();

    let gate = Arc::new(tokio::sync::Notify::new());
    let running = state.jobs.spawn(UNINSTALL_JOB_KIND, "kaldırma", {
        let gate = gate.clone();
        move |_job| async move {
            gate.notified().await;
            Ok(())
        }
    });

    let err = rerun_setup_checked(&state).await.unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::Conflict);
    assert!(
        rt.config.get().setup.completed,
        "and the wizard was not reopened"
    );

    gate.notify_one();
    state
        .jobs
        .wait(&running, Duration::from_secs(10))
        .await
        .expect("the job is still tracked");
    rerun_setup_checked(&state)
        .await
        .expect("a finished uninstall blocks nothing");
    assert!(!rt.config.get().setup.completed);
}

// ---- Residual round ------------------------------------------------------------------------

/// Re-review Minor 1: the rerun-setup guard borrowed the uninstall's wording, so a user who
/// clicked "Sistem kurulumunu yeniden çalıştır" while a PHP package was installing got a toast
/// about an uninstall they never asked for. The refusal names the action the user took.
#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_names_the_action_the_user_asked_for() {
    let (_tmp, paths) = root_with_nginx();
    let (state, _sink) = state_for(&paths);
    let gate = Arc::new(tokio::sync::Notify::new());
    let installing = state.jobs.spawn("install", "PHP kuruluyor", {
        let gate = gate.clone();
        move |_job| async move {
            gate.notified().await;
            Ok(())
        }
    });

    let rerun = rerun_setup_checked(&state).await.unwrap_err();
    let uninstall = guard_uninstall_can_start(&state.jobs, UNINSTALL_ACTION).unwrap_err();

    assert_eq!(
        rerun.message,
        "Bir iş çalışırken kurulumu yeniden çalıştırma yapılamaz"
    );
    assert_eq!(uninstall.message, "Bir iş çalışırken kaldırma yapılamaz");
    for err in [&rerun, &uninstall] {
        assert_eq!(err.kind, crate::core::errors::ErrorKind::Conflict);
        assert!(err
            .details
            .as_deref()
            .is_some_and(|d| d.contains(&installing)));
    }

    gate.notify_one();
    state
        .jobs
        .wait(&installing, Duration::from_secs(10))
        .await
        .expect("the job is still tracked");
}

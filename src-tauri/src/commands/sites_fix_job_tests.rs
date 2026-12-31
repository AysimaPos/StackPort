use super::testkit::{fixture, Fixture};
use super::*;
use crate::commands::sites_doctor::doctor_fix;
use crate::core::errors::ErrorKind;
use crate::sites::doctor::Check;
use crate::sites::model::SiteKind;
use std::path::Path;

// ---- final fix wave: one fix job per site ----

/// A `php` that blocks until the test creates `gate`, then exits 0. The bounded loop is a
/// safety valve: a test that fails before opening the gate still leaves nothing behind for
/// more than ten seconds.
fn blocking_php(f: &Fixture, gate: &Path) {
    let bin = f.ctx.paths.service_dir("php", "8.4.24").join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let php = bin.join("php");
    std::fs::write(
        &php,
        format!(
            "#!/bin/sh\ni=0\nwhile [ ! -f '{}' ] && [ $i -lt 200 ]; do sleep 0.05; i=$((i+1)); done\nexit 0\n",
            gate.display()
        ),
    )
    .unwrap();
    crate::core::fsx::set_mode(&php, 0o755).unwrap();
}

async fn wait_for_running_job(state: &AppState, id: &str) {
    for _ in 0..200 {
        if state
            .jobs
            .get(id)
            .is_some_and(|info| info.status == crate::core::jobs::JobStatus::Running)
        {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the fix job never started");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_fix_while_one_is_running_returns_the_running_job_instead_of_starting_another() {
    let f = fixture();
    let gate = f.ctx.paths.tmp().join("open-the-gate");
    blocking_php(&f, &gate);
    let project = f.project("shop", SiteKind::Laravel);
    std::fs::write(project.join(".env"), "APP_KEY=\n").unwrap();
    add(&f.state, f.form("shop.test", &project, SiteKind::Laravel))
        .await
        .unwrap();

    let first = doctor_fix(&f.state, "shop".into(), Check::AppKey)
        .await
        .unwrap()
        .job_id
        .expect("key:generate runs as a job");
    wait_for_running_job(&f.state, &first).await;

    let second = doctor_fix(&f.state, "shop".into(), Check::AppKey)
        .await
        .unwrap()
        .job_id
        .expect("the caller is told which job to keep watching");

    assert_eq!(
        second, first,
        "a second fix must join the running job, not start a second artisan in the same folder"
    );
    assert_eq!(
        f.state
            .jobs
            .list()
            .iter()
            .filter(|j| j.kind == "site-fix")
            .count(),
        1,
        "exactly one fix job exists for the site"
    );

    // Let it finish, and the site is free to be fixed again — with a *new* job.
    std::fs::create_dir_all(gate.parent().unwrap()).unwrap();
    std::fs::write(&gate, b"go").unwrap();
    let done = f
        .state
        .jobs
        .wait(&first, std::time::Duration::from_secs(20))
        .await
        .expect("the job is tracked");
    assert!(done.status.is_finished(), "{:?}", done.status);

    let third = doctor_fix(&f.state, "shop".into(), Check::AppKey)
        .await
        .unwrap()
        .job_id
        .expect("a finished job never blocks the next fix");
    assert_ne!(third, first, "the claim is released when the job ends");
    std::fs::write(&gate, b"go").unwrap();
    let _ = f
        .state
        .jobs
        .wait(&third, std::time::Duration::from_secs(20))
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_different_fix_while_a_job_is_running_is_refused_instead_of_joining_the_wrong_job() {
    let f = fixture();
    let gate = f.ctx.paths.tmp().join("open-the-gate-2");
    blocking_php(&f, &gate);
    let project = f.project("blog", SiteKind::Laravel);
    std::fs::write(project.join(".env"), "APP_KEY=\nAPP_URL=http://localhost\n").unwrap();
    add(&f.state, f.form("blog.test", &project, SiteKind::Laravel))
        .await
        .unwrap();

    let running = doctor_fix(&f.state, "blog".into(), Check::AppKey)
        .await
        .unwrap()
        .job_id
        .expect("key:generate runs as a job");
    wait_for_running_job(&f.state, &running).await;
    let env_before = std::fs::read(project.join(".env")).unwrap();

    // `appUrl` rewrites the same .env the running artisan job is about to write: answering with
    // the key:generate job's id would tell the caller its fix is under way when it never ran.
    let err = doctor_fix(&f.state, "blog".into(), Check::AppUrl)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict, "{err:?}");
    assert!(err.hint.is_some(), "the refusal says what to do next");
    assert_eq!(
        std::fs::read(project.join(".env")).unwrap(),
        env_before,
        "nothing was written while the job holds the site"
    );

    std::fs::create_dir_all(gate.parent().unwrap()).unwrap();
    std::fs::write(&gate, b"go").unwrap();
    let _ = f
        .state
        .jobs
        .wait(&running, std::time::Duration::from_secs(20))
        .await;
}

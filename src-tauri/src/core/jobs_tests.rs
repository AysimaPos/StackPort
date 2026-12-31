use super::*;
use crate::core::events::RecordingSink;
use std::time::Duration;

#[tokio::test]
async fn job_runs_logs_and_succeeds() {
    let sink = Arc::new(RecordingSink::default());
    let jobs = JobManager::new(sink.clone());
    let id = jobs.spawn("test", "Deneme", |job| async move {
        job.log("merhaba");
        job.progress(0.5, "yarı");
        Ok(())
    });
    let info = jobs.wait(&id, Duration::from_secs(2)).await.unwrap();
    assert_eq!(info.status, JobStatus::Succeeded);
    assert_eq!(info.log, vec!["merhaba".to_string()]);
    assert_eq!(info.progress, Some(1.0));
    let events = sink.events.lock().unwrap();
    assert!(events.iter().all(|(name, _)| name == JOB_UPDATE));
    assert!(events.iter().any(|(_, p)| p["line"] == "merhaba"));
}

#[tokio::test]
async fn failing_job_records_error() {
    let jobs = JobManager::new(Arc::new(RecordingSink::default()));
    let id = jobs.spawn("test", "Hata", |_job| async move {
        Err(AppError::invalid("patladı"))
    });
    let info = jobs.wait(&id, Duration::from_secs(2)).await.unwrap();
    assert_eq!(info.status, JobStatus::Failed);
    assert_eq!(info.error.unwrap().message, "patladı");
}

#[tokio::test]
async fn cancel_marks_job_cancelled() {
    let jobs = JobManager::new(Arc::new(RecordingSink::default()));
    let id = jobs.spawn("test", "Uzun", |job| async move {
        loop {
            job.check_cancelled()?;
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    tokio::time::sleep(Duration::from_millis(30)).await;
    jobs.cancel(&id).unwrap();
    let info = jobs.wait(&id, Duration::from_secs(2)).await.unwrap();
    assert_eq!(info.status, JobStatus::Cancelled);
}

/// A closure that panics used to leave the job `Running` forever: `tauri::async_runtime::spawn`
/// swallows the panic into a `JoinError` nothing was reading, and `waitForJob` in the webview
/// polls until the user gives up. The supervising task turns it into a job the UI can finish on.
#[tokio::test]
async fn a_panicking_closure_finishes_the_job_as_failed() {
    let jobs = JobManager::new(Arc::new(RecordingSink::default()));
    let id = jobs.spawn("test", "Panik", |_job| async { panic!("boom") });

    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    let info = loop {
        let info = jobs.get(&id).expect("the job is tracked");
        if info.status.is_finished() || tokio::time::Instant::now() >= deadline {
            break info;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };

    assert_eq!(info.status, JobStatus::Failed);
    let error = info.error.expect("a panicked job carries an error");
    assert_eq!(error.message, "İş beklenmedik şekilde sonlandı");
    assert!(
        error.details.is_some_and(|d| !d.is_empty()),
        "the join error is kept as details"
    );
    assert!(info.finished_at.is_some());
}

#[tokio::test]
async fn the_log_keeps_only_the_newest_lines_and_never_reallocates_from_the_front() {
    let jobs = JobManager::new(Arc::new(RecordingSink::default()));
    let id = jobs.spawn("test", "Çok satır", |job| async move {
        for i in 0..(MAX_LOG_LINES + 10) {
            job.log(format!("satır {i}"));
        }
        Ok(())
    });
    let info = jobs.wait(&id, Duration::from_secs(10)).await.unwrap();
    assert_eq!(info.status, JobStatus::Succeeded);
    assert_eq!(info.log.len(), MAX_LOG_LINES);
    assert_eq!(info.log.first().map(|line| line.as_str()), Some("satır 10"));
    assert_eq!(
        info.log.last().map(|line| line.as_str()),
        Some(format!("satır {}", MAX_LOG_LINES + 9).as_str())
    );
}

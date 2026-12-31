use crate::core::text::{msg, Text};
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::errors::{AppError, AppResult, ErrorKind};
use super::events::{EventSink, JOB_UPDATE};

/// The shapes a job has — the three DTOs and the record the map holds — live next door so this
/// file stays about the lifecycle (CLAUDE.md §4.1). Re-exported, so `core::jobs::JobInfo` and
/// friends are unchanged for every caller.
#[path = "jobs_types.rs"]
mod types;
pub use types::{JobInfo, JobStatus, JobUpdate};
use types::{Tracked, MAX_LOG_LINES};

#[derive(Clone)]
pub struct JobHandle {
    id: String,
    manager: Arc<JobManager>,
    cancel: CancellationToken,
}

impl JobHandle {
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn log(&self, line: impl Into<Text>) {
        self.manager.append_log(&self.id, line.into());
    }
    pub fn progress(&self, fraction: f32, message: impl Into<Text>) {
        self.manager
            .set_progress(&self.id, fraction.clamp(0.0, 1.0), message.into());
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }
    pub fn check_cancelled(&self) -> AppResult<()> {
        if self.is_cancelled() {
            Err(AppError::new(
                ErrorKind::Cancelled,
                msg!("İşlem iptal edildi", "The operation was cancelled"),
            ))
        } else {
            Ok(())
        }
    }
    pub fn cancel_token(&self) -> CancellationToken {
        self.cancel.clone()
    }
}

pub struct JobManager {
    jobs: Mutex<HashMap<String, Tracked>>,
    sink: Arc<dyn EventSink>,
}

fn now() -> String {
    chrono::Local::now().to_rfc3339()
}

impl JobManager {
    pub fn new(sink: Arc<dyn EventSink>) -> Arc<Self> {
        Arc::new(Self {
            jobs: Mutex::new(HashMap::new()),
            sink,
        })
    }

    /// Spawns `f` on Tauri's async runtime and tracks it. Returns the job id immediately.
    /// `tauri::async_runtime::spawn` (not `tokio::spawn`) so callers that are not inside a
    /// tokio context — the tray menu, window event handlers — can start jobs too.
    pub fn spawn<F, Fut>(self: &Arc<Self>, kind: &str, title: impl Into<Text>, f: F) -> String
    where
        F: FnOnce(JobHandle) -> Fut + Send + 'static,
        Fut: Future<Output = AppResult<()>> + Send + 'static,
    {
        let id = uuid::Uuid::new_v4().to_string();
        let cancel = CancellationToken::new();
        let info = JobInfo {
            id: id.clone(),
            kind: kind.to_string(),
            title: title.into(),
            status: JobStatus::Running,
            progress: Some(0.0),
            message: None,
            error: None,
            started_at: now(),
            finished_at: None,
            log: Vec::new(),
        };
        if let Ok(mut jobs) = self.jobs.lock() {
            jobs.insert(id.clone(), Tracked::new(info.clone(), cancel.clone()));
        }
        self.sink.emit(
            JOB_UPDATE,
            serde_json::to_value(info.update(None)).unwrap_or_default(),
        );
        let handle = JobHandle {
            id: id.clone(),
            manager: self.clone(),
            cancel: cancel.clone(),
        };
        let manager = self.clone();
        let job_id = id.clone();
        let task = tauri::async_runtime::spawn(async move {
            let result = f(handle).await;
            let status = match &result {
                Ok(()) => JobStatus::Succeeded,
                Err(e) if e.kind == ErrorKind::Cancelled || cancel.is_cancelled() => {
                    JobStatus::Cancelled
                }
                Err(_) => JobStatus::Failed,
            };
            manager.finish(&job_id, status, result.err());
        });
        // A panicking closure never reaches `finish` above: the panic becomes a `JoinError` that
        // nothing was reading, so the job stayed `Running` for the life of the process while
        // `waitForJob` polled it. This supervising task is that reader; `Ok(())` means the
        // closure finished the job itself. It only works because the process unwinds, which is
        // why `[profile.release]`'s `panic = "abort"` had to go.
        let supervisor = self.clone();
        let watched = id.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = task.await {
                log::error!("job {watched} ended without finishing itself: {e}");
                supervisor.finish(
                    &watched,
                    JobStatus::Failed,
                    Some(
                        AppError::internal(msg!(
                            "İş beklenmedik şekilde sonlandı",
                            "The job ended unexpectedly"
                        ))
                        .details(e.to_string()),
                    ),
                );
            }
        });
        id
    }

    pub fn list(&self) -> Vec<JobInfo> {
        let mut all: Vec<JobInfo> = self
            .jobs
            .lock()
            .map(|j| j.values().map(Tracked::snapshot).collect())
            .unwrap_or_default();
        all.sort_by(|a, b| b.started_at.cmp(&a.started_at));
        all
    }

    pub fn get(&self, id: &str) -> Option<JobInfo> {
        self.jobs
            .lock()
            .ok()
            .and_then(|j| j.get(id).map(Tracked::snapshot))
    }

    pub fn cancel(&self, id: &str) -> AppResult<()> {
        let token = self
            .jobs
            .lock()
            .ok()
            .and_then(|j| j.get(id).map(|t| t.cancel.clone()))
            .ok_or_else(|| AppError::not_found(msg!("İş bulunamadı", "Job not found")))?;
        token.cancel();
        Ok(())
    }

    /// Test/CLI helper: polls until the job finishes or the timeout elapses.
    pub async fn wait(&self, id: &str, timeout: Duration) -> Option<JobInfo> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let info = self.get(id)?;
            if info.status.is_finished() {
                return Some(info);
            }
            if tokio::time::Instant::now() >= deadline {
                return self.get(id);
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Locks the job map, applies `f` to the job's `JobInfo` (returning the newest log line,
    /// if any), and emits the resulting `JobUpdate`. Shared by every method that mutates an
    /// already-tracked job in place; `spawn` inserts a fresh entry so it does not go through here.
    fn mutate(&self, id: &str, f: impl FnOnce(&mut Tracked) -> Option<Text>) {
        let update = self.jobs.lock().ok().and_then(|mut jobs| {
            jobs.get_mut(id).map(|tracked| {
                let line = f(tracked);
                tracked.info.update(line)
            })
        });
        if let Some(u) = update {
            self.sink
                .emit(JOB_UPDATE, serde_json::to_value(u).unwrap_or_default());
        }
    }

    fn append_log(&self, id: &str, line: Text) {
        self.mutate(id, |tracked| {
            tracked.log.push_back(line.clone());
            while tracked.log.len() > MAX_LOG_LINES {
                tracked.log.pop_front();
            }
            Some(line)
        });
    }

    fn set_progress(&self, id: &str, fraction: f32, message: Text) {
        self.mutate(id, |tracked| {
            tracked.info.progress = Some(fraction);
            tracked.info.message = Some(message);
            None
        });
    }

    /// Idempotent: the supervising task in [`Self::spawn`] also calls it, and a job that already
    /// finished keeps the outcome it recorded.
    fn finish(&self, id: &str, status: JobStatus, error: Option<AppError>) {
        self.mutate(id, |tracked| {
            let info = &mut tracked.info;
            if info.status.is_finished() {
                return None;
            }
            info.status = status;
            info.finished_at = Some(now());
            if status == JobStatus::Succeeded {
                info.progress = Some(1.0);
            }
            if let Some(e) = &error {
                info.message = Some(e.message.clone());
            }
            info.error = error;
            None
        });
    }
}

#[cfg(test)]
#[path = "jobs_tests.rs"]
mod tests;

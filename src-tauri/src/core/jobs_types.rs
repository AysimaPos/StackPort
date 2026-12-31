//! The jobs drawer's data: the three DTOs that cross the IPC boundary, and the record the
//! manager keeps beside each of them.
//!
//! Split out of [`super::jobs`] (CLAUDE.md §4.1) and attached back with `#[path]`, so
//! `core::jobs::{JobStatus, JobInfo, JobUpdate}` are still where every caller looks for them.
//! Nothing here knows about the manager, the runtime or the event sink — it is the shape of a
//! job, not its lifecycle.
use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::core::errors::AppError;
use crate::core::text::Text;

pub(super) const MAX_LOG_LINES: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JobStatus {
    Queued,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

impl JobStatus {
    pub fn is_finished(self) -> bool {
        matches!(
            self,
            JobStatus::Succeeded | JobStatus::Failed | JobStatus::Cancelled
        )
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobInfo {
    pub id: String,
    pub kind: String,
    pub title: Text,
    pub status: JobStatus,
    pub progress: Option<f32>,
    pub message: Option<Text>,
    pub error: Option<AppError>,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub log: Vec<Text>,
}

/// Event payload: the job without its full log, plus the newest log line if any.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobUpdate {
    pub id: String,
    pub kind: String,
    pub title: Text,
    pub status: JobStatus,
    pub progress: Option<f32>,
    pub message: Option<Text>,
    pub error: Option<AppError>,
    pub line: Option<Text>,
}

/// A tracked job: the DTO fields, the log as a ring buffer, and the cancellation token. The log
/// is a `VecDeque` because trimming at the cap used to be `Vec::remove(0)` — a memmove of the
/// whole 2000-line buffer per line past it. `JobInfo` keeps its `Vec`, so the DTO is unchanged.
pub(super) struct Tracked {
    pub(super) info: JobInfo,
    pub(super) log: VecDeque<Text>,
    pub(super) cancel: CancellationToken,
}

impl Tracked {
    /// The ring starts empty. Here rather than at the call site so `VecDeque` — the whole point
    /// of this file — does not leak back into the manager's imports.
    pub(super) fn new(info: JobInfo, cancel: CancellationToken) -> Self {
        Self {
            info,
            log: VecDeque::new(),
            cancel,
        }
    }

    pub(super) fn snapshot(&self) -> JobInfo {
        JobInfo {
            log: self.log.iter().cloned().collect(),
            ..self.info.clone()
        }
    }
}

impl JobInfo {
    pub(super) fn update(&self, line: Option<Text>) -> JobUpdate {
        JobUpdate {
            id: self.id.clone(),
            kind: self.kind.clone(),
            title: self.title.clone(),
            status: self.status,
            progress: self.progress,
            message: self.message.clone(),
            error: self.error.clone(),
            line,
        }
    }
}

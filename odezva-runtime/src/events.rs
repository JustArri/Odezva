use odezva_core::jobs::{Job, JobId, Progress};
use serde::Serialize;
use utoipa::ToSchema;

/// One server-sent event of the job service's `/api/events`, serialized as
/// JSON.
#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum Notification {
    /// A job was queued or changed state; carries the full job.
    Job(Box<Job>),

    /// A running job's progress, at most a few times per second per job.
    JobProgress(JobProgress),

    /// A job and its results were deleted.
    JobDeleted(JobDeleted),
}

#[derive(Debug, Serialize, ToSchema)]
pub struct JobDeleted {
    pub job_id: JobId,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct JobProgress {
    pub job_id: JobId,
    pub progress: Progress,
}

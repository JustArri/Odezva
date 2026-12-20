use odezva_core::jobs::{Job, JobId, Progress, study::Evaluation};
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

    /// A study's evaluation was added or changed: queued, run, scored.
    StudyEvaluation(Box<StudyEvaluation>),
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StudyEvaluation {
    /// The study's job.
    pub job_id: JobId,
    /// Its index in the study.
    pub index: usize,
    pub evaluation: Evaluation,
    /// The study's best evaluation now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub best: Option<usize>,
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

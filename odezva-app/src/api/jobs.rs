//! Jobs: running setups, and their results.

use super::ProjectPath;
use crate::{
    app_state::AppState,
    jobs::{JobManager, JobsError},
};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use odezva_core::{
    data::{model::ModelIssue, output::OutputId, project::ProjectId, setup::SetupId},
    jobs::{
        Job, JobId, SubmitError,
        results::{Array, ArrayRef, Results},
        store::StoreError,
    },
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::{router::OpenApiRouter, routes};

/// Routes under `/projects`.
pub fn project_router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(run_setup))
        .routes(routes!(project_jobs))
}

/// Routes under `/jobs`.
pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_jobs))
        .routes(routes!(job, delete_job))
        .routes(routes!(cancel_job))
        .routes(routes!(rerun_job))
        .routes(routes!(results))
        .routes(routes!(dataset))
}

/// A job, and whether the project changed since it was submitted.
#[derive(Debug, Serialize, ToSchema)]
pub struct JobView {
    #[serde(flatten)]
    pub job: Job,
    /// Whether the project differs from the job's snapshot; `null` when the
    /// project is not open.
    pub outdated: Option<bool>,
}

/// Why a setup cannot run, with the model issues to fix.
#[derive(Debug, Serialize, ToSchema)]
pub struct RunRejected {
    pub message: String,
    pub issues: Vec<ModelIssue>,
}

pub enum JobApiError {
    Rejected(RunRejected),
    Other(StatusCode, String),
}

impl IntoResponse for JobApiError {
    fn into_response(self) -> Response {
        match self {
            JobApiError::Rejected(rejected) => {
                (StatusCode::CONFLICT, Json(rejected)).into_response()
            }
            JobApiError::Other(status, message) => (status, message).into_response(),
        }
    }
}

impl From<JobsError> for JobApiError {
    fn from(error: JobsError) -> Self {
        let message = error.to_string();
        let status = match error {
            JobsError::Submit(SubmitError::NotRunnable { issues }) => {
                return JobApiError::Rejected(RunRejected { message, issues });
            }
            JobsError::Submit(SubmitError::SetupNotFound(_))
            | JobsError::Store(
                StoreError::JobNotFound(_)
                | StoreError::NoResults(_)
                | StoreError::DatasetNotFound { .. },
            ) => StatusCode::NOT_FOUND,
            JobsError::NoSolver(_) => StatusCode::NOT_IMPLEMENTED,
            JobsError::NotEnded(_) | JobsError::Ended(_) => StatusCode::CONFLICT,
            JobsError::Submit(SubmitError::Snapshot(_)) | JobsError::Store(_) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        JobApiError::Other(status, message)
    }
}

impl From<StoreError> for JobApiError {
    fn from(error: StoreError) -> Self {
        JobsError::Store(error).into()
    }
}

type JobResult<T> = Result<T, JobApiError>;

/// Runs store work off the async runtime.
async fn blocking<T: Send + 'static>(
    state: &AppState,
    work: impl FnOnce(&JobManager) -> Result<T, JobsError> + Send + 'static,
) -> JobResult<T> {
    let jobs = state.jobs.clone();
    tokio::task::spawn_blocking(move || work(&jobs))
        .await
        .map_err(|error| JobApiError::Other(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?
        .map_err(Into::into)
}

/// Adds `outdated` to jobs, comparing each open project's fingerprint once.
async fn views(state: &AppState, jobs: Vec<Job>) -> Vec<JobView> {
    let mut fingerprints: HashMap<ProjectId, Option<String>> = HashMap::new();
    let mut views = Vec::with_capacity(jobs.len());
    for job in jobs {
        let current = match fingerprints.get(&job.project) {
            Some(current) => current.clone(),
            None => {
                let current = match state.projects.get(job.project).await {
                    Some(project) => Some(project.read().await.fingerprint()),
                    None => None,
                };
                fingerprints.insert(job.project, current.clone());
                current
            }
        };
        let outdated = current.map(|current| current != job.fingerprint);
        views.push(JobView { job, outdated });
    }
    views
}

async fn view(state: &AppState, job: Job) -> JobView {
    views(state, vec![job]).await.pop().expect("one job")
}

#[derive(Deserialize, IntoParams)]
struct SetupPath {
    project_id: ProjectId,
    setup_id: SetupId,
}

#[derive(Deserialize, IntoParams)]
struct JobPath {
    job_id: JobId,
}

#[derive(Deserialize, IntoParams)]
struct DatasetPath {
    job_id: JobId,
    output_id: OutputId,
    /// From the results index: `values`, `e0.values`, …
    dataset: String,
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/setups/{setup_id}/run",
    params(SetupPath),
    description = "Queues a job running the setup on the project as it is now; later edits do \
        not affect it. The model is built from the current definition, whether or not it is \
        dirty. Rejected unless the model has no issues, in general or for this setup.",
    responses(
        (status = CREATED, body = JobView, description = "Job queued"),
        (status = NOT_FOUND, body = String, description = "Project is not open or setup not found"),
        (status = CONFLICT, body = RunRejected, description = "The setup cannot run; `issues` says why"),
        (status = NOT_IMPLEMENTED, body = String, description = "No solver of the setup's kind is available"),
    ),
)]
async fn run_setup(
    State(state): State<AppState>,
    Path(SetupPath {
        project_id,
        setup_id,
    }): Path<SetupPath>,
) -> JobResult<(StatusCode, Json<JobView>)> {
    let project = super::get_project(&state, project_id)
        .await
        .map_err(|(status, message)| JobApiError::Other(status, message))?;
    let (job, spec) = state
        .jobs
        .prepare(project_id, &*project.read().await, setup_id)?;
    let job = blocking(&state, move |jobs| jobs.enqueue(job, &spec)).await?;
    Ok((StatusCode::CREATED, Json(view(&state, job).await)))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/jobs",
    params(ProjectPath),
    description = "The project's jobs, newest first. The project need not be open.",
    responses((status = OK, body = Vec<JobView>, description = "Jobs")),
)]
async fn project_jobs(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> JobResult<Json<Vec<JobView>>> {
    let jobs = blocking(&state, move |jobs| {
        Ok(jobs
            .jobs()?
            .into_iter()
            .filter(|job| job.project == project_id)
            .collect())
    })
    .await?;
    Ok(Json(views(&state, jobs).await))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "",
    description = "Every job, newest first.",
    responses((status = OK, body = Vec<JobView>, description = "Jobs")),
)]
async fn list_jobs(State(state): State<AppState>) -> JobResult<Json<Vec<JobView>>> {
    let jobs = blocking(&state, JobManager::jobs).await?;
    Ok(Json(views(&state, jobs).await))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{job_id}",
    params(JobPath),
    responses(
        (status = OK, body = JobView, description = "The job; a running one with its progress"),
        (status = NOT_FOUND, body = String, description = "Job not found"),
    ),
)]
async fn job(
    State(state): State<AppState>,
    Path(JobPath { job_id }): Path<JobPath>,
) -> JobResult<Json<JobView>> {
    let job = blocking(&state, move |jobs| jobs.job(job_id)).await?;
    Ok(Json(view(&state, job).await))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{job_id}",
    params(JobPath),
    description = "Deletes an ended job and its results.",
    responses(
        (status = NO_CONTENT, description = "Job deleted"),
        (status = NOT_FOUND, body = String, description = "Job not found"),
        (status = CONFLICT, body = String, description = "The job is queued or running; cancel it first"),
    ),
)]
async fn delete_job(
    State(state): State<AppState>,
    Path(JobPath { job_id }): Path<JobPath>,
) -> JobResult<StatusCode> {
    blocking(&state, move |jobs| jobs.delete(job_id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{job_id}/cancel",
    params(JobPath),
    description = "Cancels a job. A queued job ends at once. A running one is returned still \
        running and ends as cancelled, without results, when its solver next checks; a `job` \
        event says when.",
    responses(
        (status = OK, body = JobView, description = "The job after the request"),
        (status = NOT_FOUND, body = String, description = "Job not found"),
        (status = CONFLICT, body = String, description = "The job has already ended"),
    ),
)]
async fn cancel_job(
    State(state): State<AppState>,
    Path(JobPath { job_id }): Path<JobPath>,
) -> JobResult<Json<JobView>> {
    let job = blocking(&state, move |jobs| jobs.cancel(job_id)).await?;
    Ok(Json(view(&state, job).await))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{job_id}/rerun",
    params(JobPath),
    description = "Queues a new job with the same project snapshot and setup.",
    responses(
        (status = CREATED, body = JobView, description = "The new job"),
        (status = NOT_FOUND, body = String, description = "Job not found"),
        (status = NOT_IMPLEMENTED, body = String, description = "No solver of the setup's kind is available"),
    ),
)]
async fn rerun_job(
    State(state): State<AppState>,
    Path(JobPath { job_id }): Path<JobPath>,
) -> JobResult<(StatusCode, Json<JobView>)> {
    let job = blocking(&state, move |jobs| jobs.rerun(job_id)).await?;
    Ok((StatusCode::CREATED, Json(view(&state, job).await)))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{job_id}/results",
    params(JobPath),
    description = "The results index of a finished job: every output's data, with each array \
        named by its dataset. Values are in SI units. Fetch arrays from \
        `/jobs/{job_id}/results/{output_id}/{dataset}`.",
    responses(
        (status = OK, body = Results<ArrayRef>, description = "Results index"),
        (status = NOT_FOUND, body = String, description = "Job not found, or it has no results"),
    ),
)]
async fn results(
    State(state): State<AppState>,
    Path(JobPath { job_id }): Path<JobPath>,
) -> JobResult<Json<Results<ArrayRef>>> {
    let results = blocking(&state, move |jobs| Ok(jobs.store().results(job_id)?)).await?;
    Ok(Json(results))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{job_id}/results/{output_id}/{dataset}",
    params(DatasetPath),
    description = "One array. JSON by default; with `Accept: application/x-npy`, the NumPy file \
        as stored (`numpy.load` reads it).",
    responses(
        (status = OK, body = Array, description = "The array"),
        (status = OK, body = Vec<u8>, content_type = "application/x-npy", description = "The array as a NumPy file"),
        (status = NOT_FOUND, body = String, description = "Job, results or dataset not found"),
    ),
)]
async fn dataset(
    State(state): State<AppState>,
    Path(DatasetPath {
        job_id,
        output_id,
        dataset,
    }): Path<DatasetPath>,
    headers: HeaderMap,
) -> JobResult<Response> {
    let npy = headers
        .get(header::ACCEPT)
        .and_then(|accept| accept.to_str().ok())
        .is_some_and(|accept| accept.contains("application/x-npy"));
    if npy {
        let bytes = blocking(&state, move |jobs| {
            Ok(jobs.store().dataset_file(job_id, output_id, &dataset)?)
        })
        .await?;
        Ok(([(header::CONTENT_TYPE, "application/x-npy")], bytes).into_response())
    } else {
        let array = blocking(&state, move |jobs| {
            Ok(jobs.store().dataset(job_id, output_id, &dataset)?)
        })
        .await?;
        Ok(Json(array).into_response())
    }
}

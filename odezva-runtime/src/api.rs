//! The job service's HTTP API.

use crate::{
    events::Notification,
    jobs::store::{Extent, Owner, ResonanceRequest, StoreError},
    pool::{JobManager, JobsError},
    status::{Machine, ServiceStatus},
};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
};
use futures_util::{Stream, StreamExt, stream};
use odezva_core::{
    api_error::{ErrorBody, ErrorCode},
    data::{
        capability::{MesherInfo, SolverInfo},
        element::ElementInfo,
        excitation::{ExcitationId, ExcitationInfo},
        material_map::{MapQuery, MaterialMap, query_map},
        model::ModelIssue,
        output::{OutputId, OutputInfo},
        project::ProjectId,
        setup::Drive,
        signal::SignalId,
        units::{FrequencyUnit, Units},
    },
    jobs::{
        Combination, Job, JobId, JobSpec, ParameterValue, PointSplit, SplitBy, SubmitError,
        SweepSpec,
        adapt::{AdaptSpec, Adaptation},
        goals::{Goal, GoalReport, Told},
        network::NetworkParameters,
        npy,
        resonances::Resonances,
        results::{Array, ArrayRef, DiagnosticResult, Results},
        study::{Evaluation, Study, StudySpec},
        touchstone::{TouchstoneFormat, TouchstoneOptions, TouchstoneVersion},
    },
};
use serde::{Deserialize, Serialize};
use std::{convert::Infallible, sync::Arc};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio_util::sync::CancellationToken;
use utoipa::{IntoParams, OpenApi, ToSchema};
use utoipa_axum::{router::OpenApiRouter, routes};
use utoipa_scalar::{Scalar, Servable};

const VERSION: &str = env!("APP_VERSION");

#[derive(Clone)]
pub struct RuntimeState {
    pub stop: CancellationToken,
    pub notifications: broadcast::Sender<Arc<Notification>>,
    pub jobs: Arc<JobManager>,
    /// This service's name for people, in its status.
    pub name: Arc<str>,
}

/// The API, its OpenAPI document at `/api/openapi.json` and interactive docs
/// at `/api/docs`.
pub fn router() -> axum::Router<RuntimeState> {
    let (router, openapi) = api_router().split_for_parts();
    let openapi_json = openapi.clone();

    router
        .route(
            "/api/openapi.json",
            axum::routing::get(move || async move { axum::Json(openapi_json) }),
        )
        .merge(Scalar::with_url("/api/docs", openapi))
        .layer(axum::middleware::map_response(json_errors))
}

pub fn api_router() -> OpenApiRouter<RuntimeState> {
    #[derive(OpenApi)]
    #[openapi(info(title = "Odezva runtime API"), components(schemas(Notification)))]
    struct Api;

    let jobs = OpenApiRouter::new()
        .routes(routes!(list_jobs, submit_job))
        .routes(routes!(check_job))
        .routes(routes!(mesh_job))
        .routes(routes!(port_modes))
        .routes(routes!(job, delete_job))
        .routes(routes!(cancel_job))
        .routes(routes!(set_priority))
        .routes(routes!(rerun_job))
        .routes(routes!(combine_job))
        .routes(routes!(split_job))
        .routes(routes!(sweep_job))
        .routes(routes!(adapt_job))
        .routes(routes!(adaptation))
        .routes(routes!(start_study))
        .routes(routes!(study))
        .routes(routes!(evaluate))
        .routes(routes!(tell))
        .routes(routes!(close_study))
        .routes(routes!(continue_study))
        .routes(routes!(approve))
        .routes(routes!(snapshot))
        .routes(routes!(material_map))
        .routes(routes!(results))
        .routes(routes!(network))
        .routes(routes!(touchstone))
        .routes(routes!(mdif))
        .routes(routes!(vtk))
        .routes(routes!(resonances))
        .routes(routes!(goals))
        .routes(routes!(extent))
        .routes(routes!(dataset))
        .routes(routes!(diagnostic_dataset));
    let mut service = OpenApiRouter::new()
        .routes(routes!(health))
        .routes(routes!(version))
        .routes(routes!(license))
        .routes(routes!(status))
        .routes(routes!(events))
        .routes(routes!(solvers))
        .routes(routes!(meshers));
    let mut jobs = jobs;
    odezva_core::api_tags::tag(service.get_openapi_mut(), "service");
    odezva_core::api_tags::tag(jobs.get_openapi_mut(), "jobs");
    let api = service.nest("/jobs", jobs);

    let mut router = OpenApiRouter::with_openapi(Api::openapi()).nest("/api", api);
    router.get_openapi_mut().info.version = VERSION.to_owned();
    router
}

#[utoipa::path(
    get,
    path = "/health",
    responses((status = OK, body = String, description = "Server is up")),
)]
async fn health() -> &'static str {
    "ok"
}

#[utoipa::path(
    get,
    path = "/version",
    responses((status = OK, body = String, content_type = "application/json", description = "Application version")),
)]
async fn version() -> axum::Json<&'static str> {
    axum::Json(VERSION)
}

#[utoipa::path(
    get,
    path = "/license",
    description = "The license this copy of the service is made under: its terms, the \
        licensor's required notice, and the version and commit the copy was built from.",
    responses((status = OK, body = odezva_license::LicenseInfo, description = "The license")),
)]
async fn license() -> axum::Json<odezva_license::LicenseInfo> {
    axum::Json(odezva_license::LicenseInfo::new(VERSION))
}

#[utoipa::path(
    get,
    path = "/status",
    description = "How busy this service is: its jobs against its worker slots, and its \
        machine's load. A client with several job services picks one by it.",
    responses((status = OK, body = ServiceStatus, description = "Status")),
)]
async fn status(State(state): State<RuntimeState>) -> Json<ServiceStatus> {
    let (running, queued, workers) = state.jobs.load();
    Json(ServiceStatus {
        name: state.name.to_string(),
        version: VERSION.to_owned(),
        instance: state.jobs.instance().to_owned(),
        workers,
        running,
        queued,
        machine: tokio::task::spawn_blocking(Machine::read)
            .await
            .expect("reading the machine's load panicked"),
    })
}

#[utoipa::path(
    get,
    path = "/solvers",
    description = "The solvers this service runs jobs with, each with what it supports. A \
        submitted job is checked against its solver: what the solver does not support is \
        reported as `unsupported` issues in a 409.",
    responses((status = OK, body = Vec<SolverInfo>, description = "Solvers")),
)]
async fn solvers(State(state): State<RuntimeState>) -> Json<Vec<SolverInfo>> {
    Json(state.jobs.solvers().to_vec())
}

#[utoipa::path(
    get,
    path = "/meshers",
    description = "The meshers this service's solvers discretize structures with, each with its \
        capabilities and settings. A solver names its mesher in `mesher` and lists the mesher's \
        settings among its own.",
    responses((status = OK, body = Vec<MesherInfo>, description = "Meshers")),
)]
async fn meshers(State(state): State<RuntimeState>) -> Json<Vec<MesherInfo>> {
    Json(state.jobs.meshers())
}

#[utoipa::path(
    get,
    path = "/events",
    extensions(("x-mcp" = json!({ "skip": "a stream of events, which a tool call cannot return" }))),
    description = "Server-sent events. Each event's data is a JSON [Notification](#/components/schemas/Notification). \
        Events are not replayed; a client that falls behind is disconnected and should refetch what it shows.",
    responses(
        (status = OK, body = String, content_type = "text/event-stream", description = "Stream of JSON Notification events"),
    )
)]
async fn events(
    State(state): State<RuntimeState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let receiver = state.notifications.subscribe();

    let stream = stream::unfold(receiver, |mut receiver| async move {
        loop {
            match receiver.recv().await {
                Ok(notification) => match serde_json::to_string(notification.as_ref()) {
                    Ok(json) => return Some((Ok(Event::default().data(json)), receiver)),
                    Err(error) => {
                        tracing::error!(?error, "failed to serialize notification");
                    }
                },
                Err(RecvError::Lagged(count)) => {
                    tracing::warn!(count, "event stream receiver lagged; disconnecting");
                    return None;
                }
                Err(RecvError::Closed) => return None,
            }
        }
    });

    // Opens the stream at once through proxies that hold headers until the
    // body starts.
    let opened = stream::once(async { Ok(Event::default().comment("connected")) });

    Sse::new(
        opened
            .chain(stream)
            .take_until(state.stop.cancelled_owned()),
    )
    .keep_alive(KeepAlive::default())
}

//--------------------------------------------------------------------------------------------------

/// What a job's snapshot defined, for describing its results: as the editor
/// gives them for an open project, fields in the snapshot's units.
#[derive(Debug, Serialize, ToSchema)]
pub struct JobSnapshot {
    pub units: Units,
    pub outputs: Vec<OutputInfo>,
    pub excitations: Vec<ExcitationInfo>,
    /// The elements its setup's model holds.
    pub elements: Vec<ElementInfo>,
    /// The excitations its setup leaves out of its model.
    pub left_out: Vec<ExcitationId>,
    /// The excitations the job drives; absent, all its model holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driven: Option<Vec<ExcitationId>>,
}

/// An error answer: its JSON body, with the status its code stands for.
#[derive(Debug)]
pub struct JobApiError(pub ErrorBody);

impl JobApiError {
    fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self(ErrorBody::new(code, message))
    }
}

impl IntoResponse for JobApiError {
    fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.0.code.status()).expect("a valid status");
        (status, Json(self.0)).into_response()
    }
}

/// Rewrites error answers that are not JSON, such as a body that does not
/// parse or an unknown route, into an [`ErrorBody`] with its code's status.
async fn json_errors(response: Response) -> Response {
    let status = response.status();
    let json = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.contains("json"));
    if !(status.is_client_error() || status.is_server_error()) || json {
        return response;
    }
    let text = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned())
        .unwrap_or_default();
    let message = match text.is_empty() {
        true => status.canonical_reason().unwrap_or("error").to_lowercase(),
        false => text,
    };
    JobApiError::new(ErrorCode::of_status(status.as_u16()), message).into_response()
}

impl From<JobsError> for JobApiError {
    fn from(error: JobsError) -> Self {
        let message = error.to_string();
        let code = match error {
            JobsError::Submit(SubmitError::NotRunnable { issues }) => {
                return JobApiError(ErrorBody {
                    issues: Some(issues),
                    ..ErrorBody::new(ErrorCode::NotRunnable, message)
                });
            }
            JobsError::Submit(
                SubmitError::SetupNotFound(_)
                | SubmitError::SweepNotFound(_)
                | SubmitError::OptimizationNotFound(_)
                | SubmitError::Value { .. }
                | SubmitError::Goal { .. },
            ) => ErrorCode::InvalidRequest,
            JobsError::Store(
                StoreError::JobNotFound(_)
                | StoreError::NoResults(_)
                | StoreError::DatasetNotFound { .. }
                | StoreError::NoSMatrix { .. },
            ) => ErrorCode::NotFound,
            JobsError::Store(StoreError::Invalid(_)) => ErrorCode::InvalidRequest,
            JobsError::Store(StoreError::Remote(_)) => ErrorCode::Internal,
            JobsError::NoSolver(_) => ErrorCode::NoSolver,
            JobsError::NoMesher(_) => ErrorCode::Unsupported,
            JobsError::Meshing(_) => ErrorCode::NotRunnable,
            JobsError::NoPortModes(_) => ErrorCode::Unsupported,
            JobsError::PortModes(_) => ErrorCode::NotRunnable,
            JobsError::NotEnded(_) => ErrorCode::JobNotEnded,
            JobsError::Ended(_) => ErrorCode::JobEnded,
            JobsError::NoResults(_) | JobsError::Combined(_) => ErrorCode::NotCombinable,
            JobsError::Split(_) => ErrorCode::InvalidRequest,
            JobsError::InGroup { .. } => ErrorCode::InUse,
            JobsError::NotStudy(_) => ErrorCode::InvalidRequest,
            JobsError::Submit(SubmitError::Snapshot(_)) | JobsError::Store(_) => {
                ErrorCode::Internal
            }
        };
        JobApiError::new(code, message)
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
    state: &RuntimeState,
    work: impl FnOnce(&JobManager) -> Result<T, JobsError> + Send + 'static,
) -> JobResult<T> {
    let jobs = state.jobs.clone();
    tokio::task::spawn_blocking(move || work(&jobs))
        .await
        .map_err(|error| JobApiError::new(ErrorCode::Internal, error.to_string()))?
        .map_err(Into::into)
}

#[derive(Deserialize, IntoParams)]
struct JobsQuery {
    /// Only the jobs of the project with this id.
    project: Option<ProjectId>,
}

#[derive(Deserialize, IntoParams)]
struct JobPath {
    job_id: JobId,
}

#[derive(Deserialize, IntoParams)]
struct DatasetPath {
    job_id: JobId,
    output_id: OutputId,
    /// From the results index: `values`, `e0m0.values`, …
    dataset: String,
}

#[derive(Deserialize, IntoParams)]
struct FramesQuery {
    /// The first frame along the array's first axis; with `count`, only
    /// those frames are served, the first axis shortened to them.
    start: Option<usize>,
    /// How many frames from `start` (default 0); absent: the whole array.
    count: Option<usize>,
}

#[derive(Deserialize, IntoParams)]
struct ExtentQuery {
    /// Datasets of the output, comma-separated, such as `x,y,z`.
    datasets: String,
}

#[derive(Deserialize, IntoParams)]
struct OutputPath {
    job_id: JobId,
    output_id: OutputId,
}

#[derive(Deserialize, IntoParams)]
struct CopyQuery {
    /// The output's copy, in copy nodes; absent, copy 0.
    copy: Option<u32>,
    /// In a sweep job, the point whose result it is; required there.
    point: Option<usize>,
}

#[derive(Deserialize, IntoParams)]
struct NetworkQuery {
    /// `s` (default), `z` or `y`.
    #[serde(default)]
    #[param(inline)]
    parameters: NetworkParameters,
    /// For `s` only: Ω, one per terminal in the S-matrix's order or one
    /// for all, comma-separated, such as `50,75`. A complex one, such as
    /// `15-133.8j` (a chip's), refers S as power waves: zero at the
    /// conjugate match. Absent: each port's load at each frequency, as
    /// power waves, for ports with one (`load_impedances` in the result),
    /// and the result's own for the rest.
    reference_impedances: Option<String>,
    /// In a sweep job, the point whose S-matrix it is; required there.
    point: Option<usize>,
}

#[derive(Deserialize, IntoParams)]
struct ResonanceQuery {
    /// A real dataset of the output whose first axis is time: a probe's
    /// values, or a port signals result's incident or outgoing waves.
    /// Absent: the output's single time signal.
    dataset: Option<String>,
    /// The column of a `[time, terminal]` dataset; default 0.
    #[serde(default)]
    column: usize,
    /// Hz; absent: the start of the frequencies of interest.
    band_start: Option<f64>,
    /// Hz; absent: the end of the frequencies of interest.
    band_end: Option<f64>,
    /// s, where the fit starts; absent: when the last drive has ended.
    window_start: Option<f64>,
    /// In a sweep job, the point whose signal is fitted.
    point: Option<usize>,
}

#[derive(Deserialize, IntoParams)]
struct TouchstoneQuery {
    /// `s` (default), `z` or `y`.
    #[serde(default)]
    #[param(inline)]
    parameters: NetworkParameters,
    /// `ma` (default, magnitude and angle), `db` or `ri`.
    #[serde(default)]
    #[param(inline)]
    format: TouchstoneFormat,
    /// `1` or `2`. Absent: 1 where one reference impedance serves every
    /// port, else 2 (always 2 for Z and Y).
    #[param(inline)]
    version: Option<TouchstoneVersion>,
    /// In a sweep job, the point whose S-matrix it is; required there. Its
    /// values head the comments, and the file is named after it.
    point: Option<usize>,
    /// Ω, comma-separated, one per terminal or one for all. For S, what it
    /// is renormalized to (absent: the result's own); for Z and Y in
    /// version 1, the one impedance they are normalized by (absent: 50).
    reference_impedances: Option<String>,
    /// `Hz`, `kHz`, `MHz` or `GHz`. Absent: the project's, GHz for THz.
    #[param(value_type = Option<String>)]
    frequency_unit: Option<FrequencyUnit>,
}

#[derive(Deserialize, IntoParams)]
struct MdifQuery {
    /// `s` (default), `z` or `y`.
    #[serde(default)]
    #[param(inline)]
    parameters: NetworkParameters,
    /// `ma` (default, magnitude and angle), `db` or `ri`.
    #[serde(default)]
    #[param(inline)]
    format: TouchstoneFormat,
    /// Ω, comma-separated, one per terminal or one for all, but one value
    /// in the end: each block has one. For S, what it is renormalized to
    /// (absent: the result's own); for Z and Y, the impedance they are
    /// normalized by (absent: 50).
    reference_impedances: Option<String>,
    /// `Hz`, `kHz`, `MHz` or `GHz`. Absent: the project's, GHz for THz.
    #[param(value_type = Option<String>)]
    frequency_unit: Option<FrequencyUnit>,
}

/// One impedance: `50`, `15-133.8j`, `15-j133.8`, `-133.8j` (an `i` serves
/// too), spaces allowed.
fn parse_impedance(text: &str) -> Option<crate::jobs::results::Complex> {
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let units = text.matches(['j', 'i']).count();
    if units == 0 {
        return text
            .parse()
            .ok()
            .map(|re| crate::jobs::results::Complex::new(re, 0.0));
    }
    if units > 1 {
        return None;
    }
    // The unit may stand before or after the imaginary part's number.
    let body = text.replace(['j', 'i'], "");
    let bytes = body.as_bytes();
    // The last sign that is not an exponent's or the first character.
    let split = (1..bytes.len())
        .rev()
        .find(|&k| matches!(bytes[k], b'+' | b'-') && !matches!(bytes[k - 1], b'e' | b'E'));
    let (re, im) = match split {
        Some(k) => (body[..k].parse().ok()?, &body[k..]),
        None => (0.0, body.as_str()),
    };
    let im = match im {
        "" | "+" => 1.0,
        "-" => -1.0,
        im => im.parse().ok()?,
    };
    Some(crate::jobs::results::Complex::new(re, im))
}

/// Comma-separated impedances, complex or real, or `invalid_request`.
fn complex_impedance_list(
    text: Option<String>,
) -> JobResult<Option<Vec<crate::jobs::results::Complex>>> {
    text.map(|text| {
        text.split(',')
            .map(parse_impedance)
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| {
                JobApiError::new(
                    ErrorCode::InvalidRequest,
                    format!(
                        "reference impedances '{text}' are not comma-separated impedances, such \
                         as 50 or 15-133.8j"
                    ),
                )
            })
    })
    .transpose()
}

/// Comma-separated numbers, or `invalid_request`.
fn impedance_list(text: Option<String>) -> JobResult<Option<Vec<f64>>> {
    text.map(|text| {
        text.split(',')
            .map(|value| value.trim().parse::<f64>())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| {
                JobApiError::new(
                    ErrorCode::InvalidRequest,
                    format!("reference impedances '{text}' are not comma-separated numbers"),
                )
            })
    })
    .transpose()
}

#[derive(Deserialize, IntoParams)]
struct DiagnosticDatasetPath {
    job_id: JobId,
    /// The diagnostic's id, such as `energy`.
    diagnostic: String,
    /// From the results index: `energy`, `e0m0.energy`, …
    dataset: String,
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "",
    request_body = JobSpec,
    description = "Queues a job running a setup of the project in the spec. The job service \
        builds the model from the project itself; the spec is rejected unless the model has no \
        issues, in general or for this setup, and the setup's solver supports everything the \
        setup uses and takes its settings. The project editor answers the spec of any of its \
        projects' setups.",
    responses(
        (status = CREATED, body = Job, description = "Job queued"),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody, description = "The spec or its project is not valid, or the project has no such setup"),
        (status = CONFLICT, body = ErrorBody, description = "The setup cannot run; `issues` says why"),
        (status = NOT_IMPLEMENTED, body = ErrorBody, description = "This service has no solver with the setup's solver id"),
    ),
)]
async fn submit_job(
    State(state): State<RuntimeState>,
    Json(spec): Json<JobSpec>,
) -> JobResult<(StatusCode, Json<Job>)> {
    let job = blocking(&state, move |jobs| jobs.submit(&spec)).await?;
    Ok((StatusCode::CREATED, Json(job)))
}

#[utoipa::path(
    post,
    path = "/check",
    request_body = JobSpec,
    description = "Checks a spec against its setup's solver without queueing it: what the setup \
        uses that the solver does not support (`unsupported`), and settings the solver does not \
        take or values outside their range (`invalid_setting`, `out_of_range`, `unevaluable`). \
        An empty list means the solver accepts it; general model issues are the editor's.",
    responses(
        (status = OK, body = Vec<ModelIssue>, description = "What the solver would reject"),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody, description = "The project has no such setup"),
        (status = NOT_IMPLEMENTED, body = ErrorBody, description = "This service has no solver with the setup's solver id"),
    ),
)]
async fn check_job(
    State(state): State<RuntimeState>,
    Json(spec): Json<JobSpec>,
) -> JobResult<Json<Vec<ModelIssue>>> {
    let issues = blocking(&state, move |jobs| jobs.check(&spec)).await?;
    Ok(Json(issues))
}

#[utoipa::path(
    post,
    path = "/mesh",
    request_body = JobSpec,
    description = "Meshes a spec with its setup's solver's mesher, as a run would, without \
        queueing it: the same result as the solver's `mesh` diagnostic, with its arrays inline. \
        The spec is checked as a submitted one is.",
    responses(
        (status = OK, body = DiagnosticResult<Array>, description = "The mesh"),
        (status = CONFLICT, body = ErrorBody, description = "The setup cannot run, or meshing failed"),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody, description = "The setup's solver has no mesher, or the project has no such setup"),
        (status = NOT_IMPLEMENTED, body = ErrorBody, description = "This service has no solver with the setup's solver id"),
    ),
)]
async fn mesh_job(
    State(state): State<RuntimeState>,
    Json(spec): Json<JobSpec>,
) -> JobResult<Json<DiagnosticResult<Array>>> {
    let mesh = blocking(&state, move |jobs| jobs.mesh(&spec)).await?;
    Ok(Json(mesh))
}

#[utoipa::path(
    post,
    path = "/port-modes",
    request_body = JobSpec,
    description = "Solves the modes of a spec's waveguide ports as its setup's solver would, \
        without queueing it, to pick the modes a port lists: per port, its line's positions \
        and, per system, its first modes' effective indexes and cutoffs at the mode frequency, \
        with each propagating mode's E and H along the line for 1 W per meter. The spec is \
        checked as a submitted one is, except for the modes its ports list.",
    responses(
        (status = OK, body = DiagnosticResult<Array>, description = "The port modes"),
        (status = CONFLICT, body = ErrorBody, description = "The setup cannot run, or solving failed"),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody, description = "The setup's solver solves no port modes, or the project has no such setup"),
        (status = NOT_IMPLEMENTED, body = ErrorBody, description = "This service has no solver with the setup's solver id"),
    ),
)]
async fn port_modes(
    State(state): State<RuntimeState>,
    Json(spec): Json<JobSpec>,
) -> JobResult<Json<DiagnosticResult<Array>>> {
    let modes = blocking(&state, move |jobs| jobs.port_modes(&spec)).await?;
    Ok(Json(modes))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "",
    params(JobsQuery),
    description = "Every job, newest first.",
    responses((status = OK, body = Vec<Job>, description = "Jobs")),
)]
async fn list_jobs(
    State(state): State<RuntimeState>,
    Query(JobsQuery { project }): Query<JobsQuery>,
) -> JobResult<Json<Vec<Job>>> {
    let mut jobs = blocking(&state, JobManager::jobs).await?;
    if let Some(project) = project {
        jobs.retain(|job| job.project == Some(project));
    }
    Ok(Json(jobs))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{job_id}",
    params(JobPath),
    responses(
        (status = OK, body = Job, description = "The job; a running one with its progress"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job not found"),
    ),
)]
async fn job(
    State(state): State<RuntimeState>,
    Path(JobPath { job_id }): Path<JobPath>,
) -> JobResult<Json<Job>> {
    let job = blocking(&state, move |jobs| jobs.job(job_id)).await?;
    Ok(Json(job))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{job_id}",
    params(JobPath),
    description = "Deletes an ended job and its results; a split job with its parts.",
    responses(
        (status = NO_CONTENT, description = "Job deleted"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job not found"),
        (status = CONFLICT, body = ErrorBody, description = "The job is queued or running; cancel it first (`job_not_ended`). Or it is a part of a split job, which keeps its large arrays there (`in_use`)"),
    ),
)]
async fn delete_job(
    State(state): State<RuntimeState>,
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
        (status = OK, body = Job, description = "The job after the request"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job not found"),
        (status = CONFLICT, body = ErrorBody, description = "The job has already ended"),
    ),
)]
async fn cancel_job(
    State(state): State<RuntimeState>,
    Path(JobPath { job_id }): Path<JobPath>,
) -> JobResult<Json<Job>> {
    let job = blocking(&state, move |jobs| jobs.cancel(job_id)).await?;
    Ok(Json(job))
}

//--------------------------------------------------------------------------------------------------

/// A job's new priority.
#[derive(Debug, Deserialize, ToSchema)]
pub struct PriorityRequest {
    /// Higher first; jobs of equal priority start in the order submitted.
    pub priority: i32,
}

#[utoipa::path(
    put,
    path = "/{job_id}/priority",
    params(JobPath),
    request_body = PriorityRequest,
    description = "Sets a job's priority. A queued job moves behind every queued job of its new \
        priority or higher; a running one keeps running, as no job is stopped for another.",
    responses(
        (status = OK, body = Job, description = "The job after the request"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job not found"),
        (status = CONFLICT, body = ErrorBody, description = "The job has already ended"),
    ),
)]
async fn set_priority(
    State(state): State<RuntimeState>,
    Path(JobPath { job_id }): Path<JobPath>,
    Json(request): Json<PriorityRequest>,
) -> JobResult<Json<Job>> {
    let job = blocking(&state, move |jobs| {
        jobs.set_priority(job_id, request.priority)
    })
    .await?;
    Ok(Json(job))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{job_id}/rerun",
    params(JobPath),
    description = "Queues a new job with the same project snapshot and setup. A split job \
        or sweep splits again over the same services. A study starts again from the start \
        with the same goals, budget, search (its seed too, so an automatic search proposes \
        the same points), verify setup and fixed mesh, on the same services. Mesh passes run \
        again with the same settings.",
    responses(
        (status = CREATED, body = Job, description = "The new job"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job not found"),
        (status = NOT_IMPLEMENTED, body = ErrorBody, description = "No solver of the setup's kind is available"),
    ),
)]
async fn rerun_job(
    State(state): State<RuntimeState>,
    Path(JobPath { job_id }): Path<JobPath>,
) -> JobResult<(StatusCode, Json<Job>)> {
    let job = blocking(&state, move |jobs| jobs.rerun(job_id)).await?;
    Ok((StatusCode::CREATED, Json(job)))
}

//--------------------------------------------------------------------------------------------------

/// The drives of a combination, written as a joint setup's are.
#[derive(Debug, Deserialize, ToSchema)]
struct CombineBody {
    /// At least one, each a terminal the job solved, once.
    drives: Vec<Drive<String>>,
    /// The signal spectra are divided by; by default the first drive's
    /// excitation's signal.
    #[serde(default)]
    reference_signal: Option<SignalId>,
    /// Where the drives' phases are taken, project frequency unit; by
    /// default the middle of the frequencies of interest.
    #[serde(default)]
    phase_frequency: Option<String>,
}

#[utoipa::path(
    post,
    path = "/{job_id}/combine",
    params(JobPath),
    request_body = CombineBody,
    description = "Queues a job that combines this finished job's runs linearly, as if the \
        drives had been solved together: each terminal's run scaled by its amplitude and \
        delayed by its delay (in the project's time unit). Probes, frequency monitors and \
        S-parameters (as F-parameters and active S-parameters) are combined; the results' \
        `warnings` name what is left out. Needs a linear, time-invariant structure.",
    responses(
        (status = CREATED, body = Job, description = "The combination job"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job not found"),
        (status = CONFLICT, body = ErrorBody, description = "The job has no results or is a combination (`not_combinable`), or the drives have issues (`not_runnable`, with `issues`)"),
    ),
)]
async fn combine_job(
    State(state): State<RuntimeState>,
    Path(JobPath { job_id }): Path<JobPath>,
    Json(body): Json<CombineBody>,
) -> JobResult<(StatusCode, Json<Job>)> {
    let combination = Combination {
        source: job_id,
        drives: body.drives,
        reference_signal: body.reference_signal,
        phase_frequency: body.phase_frequency,
    };
    let job = blocking(&state, move |jobs| jobs.combine(combination)).await?;
    Ok((StatusCode::CREATED, Json(job)))
}

//--------------------------------------------------------------------------------------------------

/// A job to split into parts.
#[derive(Debug, Deserialize, ToSchema)]
struct SplitBody {
    /// The job, without `excitations`: the parts run every excitation of
    /// its setup between them.
    spec: JobSpec,
    /// How many parts at most, by default one per worker of the services;
    /// never more than the setup's excitations.
    #[serde(default)]
    parts: Option<usize>,
    /// The job services that run the parts, their workers taking turns:
    /// addresses such as `http://lab:8082`, and `here` for this one. By
    /// default this one alone.
    #[serde(default)]
    services: Vec<String>,
    /// What the parts divide: `runs` (the default), some of the setup's
    /// excitations each; or `band`, every excitation over a slice of the
    /// frequency points each, never fewer than two.
    #[serde(default)]
    by: SplitBy,
}

#[utoipa::path(
    post,
    path = "/split",
    request_body = SplitBody,
    description = "Splits a job into parts that run its setup's excitations between them, \
        each a job of its own listing them in `excitations` and the split job in `part_of`, \
        and returns the split job: running, with its `parts`, as long as they are. The parts \
        go to the workers of `services` in turn (`here` and other job services' addresses; by \
        default this one alone); each other service must answer, be of this version and have \
        the setup's solver alike. With `by: band` each part instead runs every excitation over \
        a slice of the frequency points (`band` in its spec), as if it were the frequencies of \
        interest, so its pulse and a Bloch-periodic run's angle follow the slice while the \
        mesh stays the whole band's; the join puts every spectrum's slices one after another, \
        takes an output at one frequency from the part whose slice holds it, and one in time \
        from the first part. Once every part has finished, the split job joins their \
        results: the S-matrices column by column, referred to the reference impedances, and \
        each part's runs, their arrays up to 1 MB copied and larger ones left with the part \
        (`location`), served through the split job all the same: one on another service is \
        fetched when first read. A part that fails or is cancelled fails the split job and \
        cancels the others; cancelling or deleting the split job does so to its parts too.",
    responses(
        (status = CREATED, body = Job, description = "The split job, with its parts queued"),
        (status = BAD_REQUEST, body = ErrorBody, description = "The spec has `excitations`, `parts` is 0, the setup solves its excitations together, or a service cannot take parts"),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody, description = "The spec or its project is not valid, or the project has no such setup"),
        (status = CONFLICT, body = ErrorBody, description = "The setup cannot run; `issues` says why"),
        (status = NOT_IMPLEMENTED, body = ErrorBody, description = "This service has no solver with the setup's solver id"),
    ),
)]
async fn split_job(
    State(state): State<RuntimeState>,
    Json(body): Json<SplitBody>,
) -> JobResult<(StatusCode, Json<Job>)> {
    let job = blocking(&state, move |jobs| {
        jobs.split(&body.spec, body.parts, &body.services, body.by)
    })
    .await?;
    Ok((StatusCode::CREATED, Json(job)))
}

//--------------------------------------------------------------------------------------------------

/// A sweep to run.
#[derive(Debug, Deserialize, ToSchema)]
struct SweepBody {
    /// The setup's job spec and every point's parameter values, as the
    /// editor's `sweep-spec` gives them.
    sweep: SweepSpec,
    /// The job services that run the points, their workers taking turns:
    /// addresses such as `http://lab:8082`, and `here` for this one. By
    /// default this one alone.
    #[serde(default)]
    services: Vec<String>,
    /// Splits each point by runs or band, as a split job of its own on this
    /// service whose parts go to the workers of `services`.
    #[serde(default)]
    split: Option<PointSplit>,
}

#[utoipa::path(
    post,
    path = "/sweep",
    request_body = SweepBody,
    description = "Runs a parameter sweep: the spec's job once per point, each point a job of \
        its own with the point's parameter `values` and the sweep job in `part_of`, and \
        returns the sweep job: running, with its points as `parts`, as long as they are. The \
        points go to the workers of `services` in turn, as a split job's parts do; values a \
        parameter would not take are refused before any runs. A point that fails or is \
        cancelled fails alone, named in the sweep job's warnings. Once every point has ended, \
        the sweep job's results are its finished points': each output and diagnostic tagged \
        with its `point`, an index into the results' `points` (each point's values), its \
        arrays up to 1 MB copied as `p<point>.<dataset>` and larger ones left with the point \
        (`location`), served through the sweep job all the same. With `split`, each point \
        is a split job here (by `runs` or `band`, at most `parts` parts) whose parts go to \
        those workers in turn, and its results are joined as a split job's before the sweep \
        joins the points; arrays left with a point's parts stay there. Cancelling or \
        deleting the sweep job does so to its points too.",
    responses(
        (status = CREATED, body = Job, description = "The sweep job, with its points queued"),
        (status = BAD_REQUEST, body = ErrorBody, description = "No points or too many, the spec has `excitations`, `band` or `values`, a point's values are not ones its parameters take, or a service cannot take points"),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody, description = "The spec or its project is not valid, or the project has no such setup"),
        (status = CONFLICT, body = ErrorBody, description = "The setup cannot run; `issues` says why"),
        (status = NOT_IMPLEMENTED, body = ErrorBody, description = "This service has no solver with the setup's solver id"),
    ),
)]
async fn sweep_job(
    State(state): State<RuntimeState>,
    Json(body): Json<SweepBody>,
) -> JobResult<(StatusCode, Json<Job>)> {
    let job = blocking(&state, move |jobs| {
        jobs.sweep(&body.sweep, &body.services, body.split)
    })
    .await?;
    Ok((StatusCode::CREATED, Json(job)))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/adapt",
    request_body = AdaptSpec,
    description = "Runs adaptive mesh passes of a setup: its job again and again on this \
        service's workers, each pass with the setup's cells per wavelength, cells per radius and \
        metal edge refinement (those its solver has, one at 0 left off) multiplied by `factor` \
        once more, until the largest |ΔS| from the pass before, over every S-parameter output \
        and frequency, is at most `tolerance`, after at least `min_passes` passes and at most \
        `max_passes`. Returns the job: running, its passes as `parts` as they start, each \
        labeled with its raised settings in `values`. Its record (`adaptation`) gives each \
        pass's settings, state and change, and the outcome: `settled` (the last pass's \
        settings are the ones to use), `unsettled` or `stopped`. Once the passes end, its \
        results are the passes' as a sweep's points. Cancelling or deleting it does so to its \
        passes too.",
    responses(
        (status = CREATED, body = Job, description = "The job, with its first pass about to start"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Settings out of range, the spec has `excitations`, `band` or `values`, the project has no S-parameter output, or the solver has no cells per wavelength"),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody, description = "The spec or its project is not valid, or the project has no such setup"),
        (status = CONFLICT, body = ErrorBody, description = "The setup cannot run; `issues` says why"),
        (status = NOT_IMPLEMENTED, body = ErrorBody, description = "This service has no solver with the setup's solver id"),
    ),
)]
async fn adapt_job(
    State(state): State<RuntimeState>,
    Json(body): Json<AdaptSpec>,
) -> JobResult<(StatusCode, Json<Job>)> {
    let job = blocking(&state, move |jobs| jobs.adapt(&body)).await?;
    Ok((StatusCode::CREATED, Json(job)))
}

#[utoipa::path(
    get,
    path = "/{job_id}/adaptation",
    params(JobPath),
    description = "Adaptive mesh passes' record: the settings, the raised settings as the setup \
        has them, each pass with its settings, state and largest |ΔS| from the pass before, and \
        the outcome once they have ended.",
    responses(
        (status = OK, body = Adaptation, description = "The record"),
        (status = BAD_REQUEST, body = ErrorBody, description = "The job has no mesh passes"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job not found"),
    ),
)]
async fn adaptation(
    State(state): State<RuntimeState>,
    Path(JobPath { job_id }): Path<JobPath>,
) -> JobResult<Json<Adaptation>> {
    let record = blocking(&state, move |jobs| jobs.adaptation_record(job_id)).await?;
    Ok(Json(record))
}

//--------------------------------------------------------------------------------------------------

/// A study to start.
#[derive(Debug, Deserialize, ToSchema)]
struct StudyBody {
    /// The setup's job spec, the goals in SI units, the budget and the
    /// search, as the editor's `study-spec` gives them.
    study: StudySpec,
    /// The job services that run the points, their workers taking turns:
    /// addresses such as `http://lab:8082`, and `here` for this one. By
    /// default this one alone.
    #[serde(default)]
    services: Vec<String>,
}

#[utoipa::path(
    post,
    path = "/study",
    request_body = StudyBody,
    description = "Starts a study, the record an optimization keeps: it runs points as they \
        are asked for (`evaluate`), each the spec's job with the point's parameter `values`, \
        scores each by the goals once it finishes, and keeps every point with its values, \
        job, goal values and cost, and the best (`study`). Whoever chooses the points (a \
        script's own algorithm, a built-in one, or a person) drives it through these calls. \
        With a `search`, its algorithm runs batches by itself, or in assisted search proposes \
        each (`proposal` in the record) and waits for `approve`; it learns from points the \
        client evaluates too, and closes the study once it has converged. Returns the study's job, running until it is closed or its budget has run; points \
        are its `parts`. Cancelling it cancels its running points; deleting it deletes them.",
    responses(
        (status = CREATED, body = Job, description = "The study's job"),
        (status = BAD_REQUEST, body = ErrorBody, description = "The spec has `excitations`, `band` or `values`, a weight or budget is not valid, or a service cannot take points"),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody, description = "The spec or its project is not valid, or the project has no such setup"),
        (status = CONFLICT, body = ErrorBody, description = "The setup cannot run; `issues` says why"),
        (status = NOT_IMPLEMENTED, body = ErrorBody, description = "This service has no solver with the setup's solver id"),
    ),
)]
async fn start_study(
    State(state): State<RuntimeState>,
    Json(body): Json<StudyBody>,
) -> JobResult<(StatusCode, Json<Job>)> {
    let job = blocking(&state, move |jobs| jobs.study(&body.study, &body.services)).await?;
    Ok((StatusCode::CREATED, Json(job)))
}

#[utoipa::path(
    get,
    path = "/{job_id}/study",
    params(JobPath),
    description = "A study's record: its goals and budget, every point in the order it was \
        asked for, with its values, job, state, goal values and cost, and the best point. A \
        point that failed has no cost: take it as infinite.",
    responses(
        (status = OK, body = Study, description = "The record"),
        (status = BAD_REQUEST, body = ErrorBody, description = "The job is not a study"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job not found"),
    ),
)]
async fn study(
    State(state): State<RuntimeState>,
    Path(JobPath { job_id }): Path<JobPath>,
) -> JobResult<Json<Study>> {
    let study = blocking(&state, move |jobs| jobs.study_record(job_id)).await?;
    Ok(Json(study))
}

/// Points to run in a study.
#[derive(Debug, Deserialize, ToSchema)]
struct EvaluateBody {
    /// Each point's parameter values, by parameter name, as expressions.
    points: Vec<Vec<ParameterValue>>,
}

#[utoipa::path(
    post,
    path = "/{job_id}/evaluate",
    params(JobPath),
    request_body = EvaluateBody,
    description = "Runs points in a running study, each a job with its parameter values, on \
        the study's services in turn. Every point's values are checked before any runs. Each \
        point is scored when its job finishes (`study_evaluation` events say so), or waits \
        for the client to tell what its goals need. Returns the record with the new points \
        at its end.",
    responses(
        (status = OK, body = Study, description = "The record"),
        (status = BAD_REQUEST, body = ErrorBody, description = "No points or too many, values the parameters do not take, more points than the budget leaves, a closed study, or not a study"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job not found"),
        (status = CONFLICT, body = ErrorBody, description = "The study has ended"),
    ),
)]
async fn evaluate(
    State(state): State<RuntimeState>,
    Path(JobPath { job_id }): Path<JobPath>,
    Json(body): Json<EvaluateBody>,
) -> JobResult<Json<Study>> {
    let study = blocking(&state, move |jobs| jobs.evaluate(job_id, body.points)).await?;
    Ok(Json(study))
}

/// What the client tells of a point.
#[derive(Debug, Deserialize, ToSchema)]
struct TellBody {
    /// The point's index in the study.
    evaluation: usize,
    /// Values of the goals' `told` measures, by name.
    #[serde(default)]
    told: Told,
    /// The point's whole cost, computed however the client likes; it
    /// then stands for the goals'.
    #[serde(default)]
    cost: Option<f64>,
}

#[utoipa::path(
    post,
    path = "/{job_id}/tell",
    params(JobPath),
    request_body = TellBody,
    description = "Tells a study about a point that has run: values its goals' `told` \
        measures need, and or its whole cost, for a cost the goals cannot express. A point \
        that waited for them is scored. Works after the study has ended too.",
    responses(
        (status = OK, body = Evaluation, description = "The point"),
        (status = BAD_REQUEST, body = ErrorBody, description = "No such point, one that has not run or failed, a value that is not a number, or not a study"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job not found"),
    ),
)]
async fn tell(
    State(state): State<RuntimeState>,
    Path(JobPath { job_id }): Path<JobPath>,
    Json(body): Json<TellBody>,
) -> JobResult<Json<Evaluation>> {
    let evaluation = blocking(&state, move |jobs| {
        jobs.tell(job_id, body.evaluation, body.told, body.cost)
    })
    .await?;
    Ok(Json(evaluation))
}

#[utoipa::path(
    post,
    path = "/{job_id}/close",
    params(JobPath),
    description = "Closes a running study: it takes no more points, drops a batch waiting for \
        approval, and finishes once those it has have run.",
    responses(
        (status = OK, body = Study, description = "The record"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Not a study"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job not found"),
        (status = CONFLICT, body = ErrorBody, description = "The study has ended"),
    ),
)]
async fn close_study(
    State(state): State<RuntimeState>,
    Path(JobPath { job_id }): Path<JobPath>,
) -> JobResult<Json<Study>> {
    let study = blocking(&state, move |jobs| jobs.close_study(job_id)).await?;
    Ok(Json(study))
}

/// Where a continued study runs its points.
#[derive(Debug, Default, Deserialize, ToSchema)]
struct ContinueBody {
    /// The job services that run the points, as when it started. By
    /// default those it ran on.
    #[serde(default)]
    services: Vec<String>,
}

#[utoipa::path(
    post,
    path = "/{job_id}/continue",
    params(JobPath),
    request_body = ContinueBody,
    description = "Continues a cancelled study on its own snapshot: its record goes on where it \
        stopped, points the cancel cut off (state `cancelled`) do not count against its budget, \
        and its algorithm, if it has one, starts over from the best point so far. Returns its \
        job, running again.",
    responses(
        (status = OK, body = Job, description = "The study's job"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Not a study, not cancelled, its budget has run, or a service cannot take points"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job not found"),
    ),
)]
async fn continue_study(
    State(state): State<RuntimeState>,
    Path(JobPath { job_id }): Path<JobPath>,
    Json(body): Json<ContinueBody>,
) -> JobResult<Json<Job>> {
    let job = blocking(&state, move |jobs| {
        jobs.continue_study(job_id, &body.services)
    })
    .await?;
    Ok(Json(job))
}

/// The batch to run of those an algorithm proposed.
#[derive(Debug, Default, Deserialize, ToSchema)]
struct ApproveBody {
    /// The points to run, by default the proposal as it is. A point in
    /// the place of a proposed one stands for it; proposed points left out
    /// count as failed; points beyond the proposal's run as the client's.
    /// None at all rejects the batch.
    #[serde(default)]
    points: Option<Vec<Vec<ParameterValue>>>,
}

#[utoipa::path(
    post,
    path = "/{job_id}/approve",
    params(JobPath),
    request_body = ApproveBody,
    description = "Runs the batch an assisted study's algorithm proposes (`proposal` in the \
        record), as it is or changed, and lets the algorithm go on once its points are scored.",
    responses(
        (status = OK, body = Study, description = "The record"),
        (status = BAD_REQUEST, body = ErrorBody, description = "No batch is proposed, values the parameters do not take, more points than the budget leaves, or not a study"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job not found"),
        (status = CONFLICT, body = ErrorBody, description = "The study has ended"),
    ),
)]
async fn approve(
    State(state): State<RuntimeState>,
    Path(JobPath { job_id }): Path<JobPath>,
    Json(body): Json<ApproveBody>,
) -> JobResult<Json<Study>> {
    let study = blocking(&state, move |jobs| jobs.approve(job_id, body.points)).await?;
    Ok(Json(study))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{job_id}/snapshot",
    params(JobPath),
    description = "The outputs, excitations and elements of the project snapshot a job ran, \
        with their parameters as written, in the snapshot's units, and which excitations its \
        setup leaves out and the job drives.",
    responses(
        (status = OK, body = JobSnapshot, description = "The snapshot's outputs and excitations"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job not found"),
    ),
)]
async fn snapshot(
    State(state): State<RuntimeState>,
    Path(JobPath { job_id }): Path<JobPath>,
) -> JobResult<Json<JobSnapshot>> {
    let spec = blocking(&state, move |jobs| Ok(jobs.store().spec(job_id)?)).await?;
    let setup = spec.project.setup(spec.setup).map(|info| info.setup);
    let disabled = setup
        .as_ref()
        .map(|setup| setup.disabled.clone())
        .unwrap_or_default();
    Ok(Json(JobSnapshot {
        units: spec.project.units(),
        outputs: spec.project.outputs(),
        excitations: spec.project.excitations(),
        elements: spec
            .project
            .elements()
            .into_iter()
            .filter(|element| !disabled.elements.contains(&element.id))
            .collect(),
        left_out: disabled.excitations,
        driven: spec
            .excitations
            .clone()
            .or_else(|| setup.and_then(|setup| setup.excitations)),
    }))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{job_id}/map",
    params(JobPath, MapQuery),
    description = "The material map of the project snapshot a job ran, as the editor samples a \
        project's model: what results draw behind fields. The span is in the snapshot's time \
        unit.",
    responses(
        (status = OK, body = MaterialMap, description = "The sampled map"),
        (status = BAD_REQUEST, body = ErrorBody, description = "The span is empty or not finite, or the frames out of range"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job not found"),
        (status = CONFLICT, body = ErrorBody, description = "The snapshot's domain has no extent"),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody, description = "The snapshot is not 1D"),
    ),
)]
async fn material_map(
    State(state): State<RuntimeState>,
    Path(JobPath { job_id }): Path<JobPath>,
    Query(query): Query<MapQuery>,
) -> JobResult<Json<MaterialMap>> {
    let spec = blocking(&state, move |jobs| Ok(jobs.store().spec(job_id)?)).await?;
    let map = tokio::task::spawn_blocking(move || {
        let mut project = spec.project;
        project.update_model();
        query_map(&project, &query)
    })
    .await
    .map_err(|error| JobApiError::new(ErrorCode::Internal, error.to_string()))?;
    map.map(Json)
        .map_err(|error| JobApiError::new(error.code(), error.to_string()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{job_id}/results",
    params(JobPath),
    description = "The results index of a finished job: every output's data, and the \
        diagnostics its setup asked for, with each array named by its dataset. Values are in SI \
        units. Fetch arrays from `/jobs/{job_id}/results/{output_id}/{dataset}` and \
        `/jobs/{job_id}/diagnostics/{diagnostic}/{dataset}`.",
    responses(
        (status = OK, body = Results<ArrayRef>, description = "Results index"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job not found, or it has no results"),
    ),
)]
async fn results(
    State(state): State<RuntimeState>,
    Path(JobPath { job_id }): Path<JobPath>,
) -> JobResult<Json<Results<ArrayRef>>> {
    let results = blocking(&state, move |jobs| Ok(jobs.store().results(job_id)?)).await?;
    Ok(Json(results))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{job_id}/results/{output_id}/{dataset}",
    description = "One array. JSON by default; with `Accept: application/x-npy`, the NumPy file \
        in f64, a packed one unpacked (`numpy.load` reads it). With `count`, only those frames \
        along the first axis, such as a few time steps of a field series.",
    params(DatasetPath, FramesQuery),
    responses(
        (status = OK, description = "The array, as JSON or a NumPy file", content(
            (Array = "application/json"),
            (Vec<u8> = "application/x-npy"),
        )),
        (status = NOT_FOUND, body = ErrorBody, description = "Job, results or dataset not found"),
    ),
)]
async fn dataset(
    State(state): State<RuntimeState>,
    Path(DatasetPath {
        job_id,
        output_id,
        dataset,
    }): Path<DatasetPath>,
    Query(frames): Query<FramesQuery>,
    headers: HeaderMap,
) -> JobResult<Response> {
    serve_dataset(
        state,
        job_id,
        Owner::Output(output_id),
        dataset,
        frames,
        &headers,
    )
    .await
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{job_id}/results/{output_id}/extent",
    params(OutputPath, ExtentQuery),
    description = "The smallest and largest value of each dataset named, read without serving \
        them: a color scale for a whole series before its frames load. A complex dataset gives \
        its largest modulus, from 0. Datasets of one shape also give the largest magnitude of \
        the vector they form point by point, such as |E| from its components.",
    responses(
        (status = OK, body = Extent, description = "The ranges, in the order asked"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job, results or dataset not found"),
    ),
)]
async fn extent(
    State(state): State<RuntimeState>,
    Path(OutputPath { job_id, output_id }): Path<OutputPath>,
    Query(ExtentQuery { datasets }): Query<ExtentQuery>,
) -> JobResult<Json<Extent>> {
    let datasets: Vec<String> = datasets
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    let extent = blocking(&state, move |jobs| {
        Ok(jobs
            .store()
            .extent(job_id, &Owner::Output(output_id), &datasets)?)
    })
    .await?;
    Ok(Json(extent))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{job_id}/results/{output_id}/network",
    params(OutputPath, NetworkQuery),
    description = "An S-parameters output's matrix in another form, computed from the stored \
        S-matrix: `[frequency, i, j]`, complex, over the S-matrix's frequencies. `z` gives the \
        impedance matrix (Ω), `y` the admittance matrix (S), `s` the S-matrix, renormalized to \
        `reference_impedances` when given, else referred to the ports' loads where they have \
        them. Entries of a singular matrix are NaN (null in JSON). \
        JSON by default; with `Accept: application/x-npy`, a NumPy file.",
    responses(
        (status = OK, description = "The matrix, as JSON or a NumPy file", content(
            (Array = "application/json"),
            (Vec<u8> = "application/x-npy"),
        )),
        (status = BAD_REQUEST, body = ErrorBody, description = "Invalid parameters or reference impedances"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job or output not found, or the output has no S-matrix"),
    ),
)]
async fn network(
    State(state): State<RuntimeState>,
    Path(OutputPath { job_id, output_id }): Path<OutputPath>,
    Query(NetworkQuery {
        parameters,
        reference_impedances,
        point,
    }): Query<NetworkQuery>,
    headers: HeaderMap,
) -> JobResult<Response> {
    let impedances = complex_impedance_list(reference_impedances)?;
    let array = blocking(&state, move |jobs| {
        Ok(jobs
            .store()
            .network(job_id, output_id, point, parameters, impedances.as_deref())?)
    })
    .await?;
    if accepts_npy(&headers) {
        let mut bytes = Vec::new();
        npy::write(&mut bytes, &array.shape, &array.data)
            .map_err(|error| JobApiError::new(ErrorCode::Internal, error.to_string()))?;
        Ok(([(header::CONTENT_TYPE, "application/x-npy")], bytes).into_response())
    } else {
        Ok(Json(array).into_response())
    }
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{job_id}/results/{output_id}/touchstone",
    params(OutputPath, TouchstoneQuery),
    description = "An S-parameters output's matrix as a Touchstone file, computed from the \
        stored S-matrix: S, Z or Y, version 1 (`.sNp`) or 2.0 (`.ts`). The header comments name \
        the job, the project, the output and each port mode.",
    responses(
        (status = OK, body = String, content_type = "text/plain", description = "The file, with a Content-Disposition naming it"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Invalid options or reference impedances"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job or output not found, or the output has no S-matrix"),
    ),
)]
async fn touchstone(
    State(state): State<RuntimeState>,
    Path(OutputPath { job_id, output_id }): Path<OutputPath>,
    Query(query): Query<TouchstoneQuery>,
) -> JobResult<Response> {
    let options = TouchstoneOptions {
        parameters: query.parameters,
        format: query.format,
        version: query.version,
        reference_impedances: impedance_list(query.reference_impedances)?,
        frequency_unit: query.frequency_unit,
    };
    let program = format!("Odezva {VERSION}");
    let (name, text) = blocking(&state, move |jobs| {
        Ok(jobs
            .store()
            .touchstone(job_id, output_id, query.point, &options, &program)?)
    })
    .await?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        text,
    )
        .into_response())
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{job_id}/results/{output_id}/mdif",
    params(OutputPath, MdifQuery),
    description = "A sweep job's S-parameters output as one MDIF file (`.mdf`), for ADS, AWR \
        and other tools that read parametric data: for each finished point, its parameters' \
        values in project units as `VAR` lines, then a block of S, Z or Y as version 1 \
        Touchstone data (one reference impedance for every port, at most 9 ports). Points \
        that did not finish are named in the comments.",
    responses(
        (status = OK, body = String, content_type = "text/plain", description = "The file, with a Content-Disposition naming it"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Not a sweep job, invalid options, or ports with different reference impedances"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job or output not found, or no point has an S-matrix"),
    ),
)]
async fn mdif(
    State(state): State<RuntimeState>,
    Path(OutputPath { job_id, output_id }): Path<OutputPath>,
    Query(query): Query<MdifQuery>,
) -> JobResult<Response> {
    let options = TouchstoneOptions {
        parameters: query.parameters,
        format: query.format,
        version: None,
        reference_impedances: impedance_list(query.reference_impedances)?,
        frequency_unit: query.frequency_unit,
    };
    let program = format!("Odezva {VERSION}");
    let (name, text) = blocking(&state, move |jobs| {
        Ok(jobs.store().mdif(job_id, output_id, &options, &program)?)
    })
    .await?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        text,
    )
        .into_response())
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{job_id}/results/{output_id}/vtk",
    extensions(("x-mcp" = json!({ "skip": "a binary file for ParaView, VisIt or PyVista; read the arrays instead" }))),
    params(OutputPath, CopyQuery),
    description = "A field or scalar map as VTK XML, for ParaView, VisIt or PyVista: a snapshot \
        as one rectilinear grid (`.vtr`) with the phasor's real and imaginary parts as vectors \
        (`E_re`, `E_im`), a series as a zip of a `.pvd` collection and a `.vtr` per frame. \
        Coordinates in m; `material` holds each point's material id where the solver gives it, \
        −1 where none.",
    responses(
        (status = OK, body = Vec<u8>, content_type = "application/octet-stream", description = "The file, with a Content-Disposition naming it"),
        (status = BAD_REQUEST, body = ErrorBody, description = "The output is no map on a rectilinear grid"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job or results not found"),
    ),
)]
async fn vtk(
    State(state): State<RuntimeState>,
    Path(OutputPath { job_id, output_id }): Path<OutputPath>,
    Query(CopyQuery { copy, point }): Query<CopyQuery>,
) -> JobResult<Response> {
    let (name, content_type, bytes) = blocking(&state, move |jobs| {
        Ok(jobs
            .store()
            .vtk(job_id, output_id, copy.unwrap_or(0), point)?)
    })
    .await?;
    Ok((
        [
            (header::CONTENT_TYPE, content_type.to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        bytes,
    )
        .into_response())
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{job_id}/results/{output_id}/resonances",
    params(OutputPath, ResonanceQuery),
    description = "Resonances fitted to one of the output's stored time signals after the \
        drives end: each decaying mode within the band with its frequency, decay rate, Q, and \
        amplitude and phase at the window's start, ordered by frequency. The residual is the \
        fit's relative error over the window.",
    responses(
        (status = OK, body = Resonances, description = "The resonances"),
        (status = BAD_REQUEST, body = ErrorBody, description = "An invalid band, column or window, or several time signals and no dataset named"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job, output or dataset not found"),
    ),
)]
async fn resonances(
    State(state): State<RuntimeState>,
    Path(OutputPath { job_id, output_id }): Path<OutputPath>,
    Query(query): Query<ResonanceQuery>,
) -> JobResult<Json<Resonances>> {
    let request = ResonanceRequest {
        dataset: query.dataset,
        column: query.column,
        band_start: query.band_start,
        band_end: query.band_end,
        window_start: query.window_start,
        point: query.point,
    };
    let resonances = blocking(&state, move |jobs| {
        Ok(jobs.store().resonances(job_id, output_id, &request)?)
    })
    .await?;
    Ok(Json(resonances))
}

//--------------------------------------------------------------------------------------------------

/// Goals to measure on a job's results.
#[derive(Debug, Deserialize, ToSchema)]
struct GoalsBody {
    goals: Vec<Goal>,
    /// In a sweep job, the point whose results are measured.
    #[serde(default)]
    point: Option<usize>,
    /// The values of `told` measures, by name.
    #[serde(default)]
    told: Told,
}

#[utoipa::path(
    post,
    path = "/{job_id}/goals",
    params(JobPath),
    request_body = GoalsBody,
    description = "Measures goals on a finished job's results, as an optimization scores a \
        point: each goal's measure (a network entry, a far-field direction, a resonance, or a \
        told value) over its band, held against its target, and the cost they add up to. \
        Frequencies are in Hz. Changes nothing.",
    responses(
        (status = OK, body = GoalReport, description = "Each goal's values and share, and the cost"),
        (status = BAD_REQUEST, body = ErrorBody, description = "A goal that cannot be measured on these results, named by its index"),
        (status = NOT_FOUND, body = ErrorBody, description = "Job, output or dataset not found"),
    ),
)]
async fn goals(
    State(state): State<RuntimeState>,
    Path(JobPath { job_id }): Path<JobPath>,
    Json(body): Json<GoalsBody>,
) -> JobResult<Json<GoalReport>> {
    let report = blocking(&state, move |jobs| {
        Ok(jobs
            .store()
            .goals(job_id, body.point, &body.goals, &body.told)?)
    })
    .await?;
    Ok(Json(report))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{job_id}/diagnostics/{diagnostic}/{dataset}",
    params(DiagnosticDatasetPath, FramesQuery),
    description = "One array of a diagnostic. JSON by default; with `Accept: application/x-npy`, \
        the NumPy file as stored. With `count`, only those frames along the first axis.",
    responses(
        (status = OK, description = "The array, as JSON or a NumPy file", content(
            (Array = "application/json"),
            (Vec<u8> = "application/x-npy"),
        )),
        (status = NOT_FOUND, body = ErrorBody, description = "Job, results or dataset not found"),
    ),
)]
async fn diagnostic_dataset(
    State(state): State<RuntimeState>,
    Path(DiagnosticDatasetPath {
        job_id,
        diagnostic,
        dataset,
    }): Path<DiagnosticDatasetPath>,
    Query(frames): Query<FramesQuery>,
    headers: HeaderMap,
) -> JobResult<Response> {
    serve_dataset(
        state,
        job_id,
        Owner::Diagnostic(diagnostic),
        dataset,
        frames,
        &headers,
    )
    .await
}

/// A stored array or some of its frames, as JSON or as an `.npy` file if
/// the client accepts it.
async fn serve_dataset(
    state: RuntimeState,
    job_id: JobId,
    owner: Owner,
    dataset: String,
    frames: FramesQuery,
    headers: &HeaderMap,
) -> JobResult<Response> {
    let npy = accepts_npy(headers);
    if let Some(count) = frames.count {
        let start = frames.start.unwrap_or(0);
        let (bytes, unit) = blocking(&state, move |jobs| {
            let store = jobs.store();
            let unit = store.dataset_ref(job_id, &owner, &dataset)?.unit;
            Ok((
                store.dataset_frames(job_id, &owner, &dataset, start, count)?,
                unit,
            ))
        })
        .await?;
        if npy {
            return Ok(([(header::CONTENT_TYPE, "application/x-npy")], bytes).into_response());
        }
        let (shape, data) = npy::read(bytes.as_slice())
            .map_err(|error| JobApiError::new(ErrorCode::Internal, error.to_string()))?;
        return Ok(Json(Array { shape, unit, data }).into_response());
    }
    if npy {
        let bytes = blocking(&state, move |jobs| {
            Ok(jobs.store().dataset_file(job_id, &owner, &dataset)?)
        })
        .await?;
        Ok(([(header::CONTENT_TYPE, "application/x-npy")], bytes).into_response())
    } else {
        let array = blocking(&state, move |jobs| {
            Ok(jobs.store().dataset(job_id, &owner, &dataset)?)
        })
        .await?;
        Ok(Json(array).into_response())
    }
}

fn accepts_npy(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .and_then(|accept| accept.to_str().ok())
        .is_some_and(|accept| accept.contains("application/x-npy"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::results::Complex;

    /// Impedances are read as engineers write them.
    #[test]
    fn impedances_parse_real_and_complex() {
        let z = |re, im| Some(Complex::new(re, im));
        for (text, expected) in [
            ("50", z(50.0, 0.0)),
            ("15-133.8j", z(15.0, -133.8)),
            ("15 - j133.8", z(15.0, -133.8)),
            ("15+133.8i", z(15.0, 133.8)),
            ("-133.8j", z(0.0, -133.8)),
            ("1e2-1e-1j", z(100.0, -0.1)),
            ("j", z(0.0, 1.0)),
            ("50x", None),
            ("1j2j", None),
        ] {
            assert_eq!(parse_impedance(text), expected, "{text}");
        }
    }
}

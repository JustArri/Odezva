use super::{ApiResult, ProjectPath, get_project, project_error};
use crate::{app_state::AppState, events::ProjectChangeKind};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use odezva_core::{
    data::{
        project::{Project, ProjectId},
        signal::{SignalId, SignalInfo, SignalInput, SignalPatch},
    },
    waveform::SignalPreview,
};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_signals, create_signal))
        .routes(routes!(signal, update_signal, delete_signal))
        .routes(routes!(signal_preview))
}

#[derive(Deserialize, IntoParams)]
struct PreviewQuery {
    /// Samples of the waveform, 2 to 100 000. Default 500.
    points: Option<usize>,
}

#[derive(Deserialize, IntoParams)]
struct SignalPath {
    project_id: ProjectId,
    signal_id: SignalId,
}

fn publish(
    state: &AppState,
    project_id: ProjectId,
    project: &Project,
    updated: Vec<SignalInfo>,
    deleted: Vec<SignalId>,
) {
    state.publish(
        project_id,
        project,
        ProjectChangeKind::Signals { updated, deleted },
    );
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/signals",
    params(ProjectPath),
    responses(
        (status = OK, body = Vec<SignalInfo>, description = "Signals in id order"),
        (status = NOT_FOUND, body = String, description = "Project is not open"),
    ),
)]
async fn list_signals(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<SignalInfo>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.signals()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/signals",
    params(ProjectPath),
    request_body = SignalInput,
    description = "Creates a signal. A waveform expression may use `$t`; every other field must \
        be constant.",
    responses(
        (status = CREATED, body = SignalInfo, description = "Signal created"),
        (status = BAD_REQUEST, body = String, description = "Empty or duplicate name, or a field uses a variable it may not use"),
        (status = NOT_FOUND, body = String, description = "Project is not open"),
    ),
)]
async fn create_signal(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(input): Json<SignalInput>,
) -> ApiResult<(StatusCode, Json<SignalInfo>)> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let id = project.create_signal(input).map_err(project_error)?;
    let info = project.signal(id).expect("created signal exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok((StatusCode::CREATED, Json(info)))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/signals/{signal_id}",
    params(SignalPath),
    responses(
        (status = OK, body = SignalInfo, description = "The signal"),
        (status = NOT_FOUND, body = String, description = "Project is not open or signal not found"),
    ),
)]
async fn signal(
    State(state): State<AppState>,
    Path(SignalPath {
        project_id,
        signal_id,
    }): Path<SignalPath>,
) -> ApiResult<Json<SignalInfo>> {
    let project = get_project(&state, project_id).await?;
    let info = project.read().await.signal(signal_id);
    info.map(Json).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            format!("signal {signal_id} not found"),
        )
    })
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    patch,
    path = "/{project_id}/signals/{signal_id}",
    params(SignalPath),
    request_body = SignalPatch,
    description = "Changes the given fields. The update is atomic: if a field is rejected, nothing \
        changes. The built-in signal accepts only `name`.",
    responses(
        (status = OK, body = SignalInfo, description = "The updated signal"),
        (status = BAD_REQUEST, body = String, description = "Empty or duplicate name, or a field uses a variable it may not use"),
        (status = NOT_FOUND, body = String, description = "Project is not open or signal not found"),
        (status = CONFLICT, body = String, description = "The signal is built in and its kind cannot change"),
    ),
)]
async fn update_signal(
    State(state): State<AppState>,
    Path(SignalPath {
        project_id,
        signal_id,
    }): Path<SignalPath>,
    Json(patch): Json<SignalPatch>,
) -> ApiResult<Json<SignalInfo>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project
        .update_signal(signal_id, patch)
        .map_err(project_error)?;
    let info = project.signal(signal_id).expect("updated signal exists");
    publish(&state, project_id, &project, vec![info.clone()], Vec::new());
    Ok(Json(info))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{project_id}/signals/{signal_id}",
    params(SignalPath),
    responses(
        (status = NO_CONTENT, description = "Signal deleted"),
        (status = NOT_FOUND, body = String, description = "Project is not open or signal not found"),
        (status = CONFLICT, body = String, description = "The signal is built in or in use; the message lists its users"),
    ),
)]
async fn delete_signal(
    State(state): State<AppState>,
    Path(SignalPath {
        project_id,
        signal_id,
    }): Path<SignalPath>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project.delete_signal(signal_id).map_err(project_error)?;
    publish(&state, project_id, &project, Vec::new(), vec![signal_id]);
    Ok(StatusCode::NO_CONTENT)
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/signals/{signal_id}/preview",
    params(SignalPath, PreviewQuery),
    description = "Samples the signal as solvers run it, from the current definition (the model \
        need not be up to date): the waveform over its duration and the magnitude of its spectrum.",
    responses(
        (status = OK, body = SignalPreview, description = "The sampled signal"),
        (status = NOT_FOUND, body = String, description = "Project is not open or signal not found"),
        (status = UNPROCESSABLE_ENTITY, body = String, description = "The signal or the frequencies of interest have no value"),
    ),
)]
async fn signal_preview(
    State(state): State<AppState>,
    Path(SignalPath {
        project_id,
        signal_id,
    }): Path<SignalPath>,
    Query(PreviewQuery { points }): Query<PreviewQuery>,
) -> ApiResult<Json<SignalPreview>> {
    let project = get_project(&state, project_id).await?;
    let project = project.read().await;
    if project.signal(signal_id).is_none() {
        return Err((
            StatusCode::NOT_FOUND,
            format!("signal {signal_id} not found"),
        ));
    }
    SignalPreview::of_project(&project, signal_id, points.unwrap_or(500))
        .map(Json)
        .map_err(|message| (StatusCode::UNPROCESSABLE_ENTITY, message))
}

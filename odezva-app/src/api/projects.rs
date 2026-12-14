use super::{ApiResult, ProjectPath, get_project, project_error};
use crate::{app_state::AppState, events::ProjectChangeKind};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use odezva_core::{
    data::{
        geometry::one_d::LayerInfo,
        project::{ParameterInfo, Project, ProjectId},
        units::{Frequency, Interval},
    },
    project_files,
    projects::{InsertError, RemoveError},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_projects, create_project))
        .routes(routes!(project, close_project))
        .routes(routes!(save_project))
        .routes(routes!(set_name))
        .routes(routes!(set_frequency_range))
}

pub fn saved_router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_saved_projects))
        .routes(routes!(open_saved_project))
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ProjectSummary {
    pub id: ProjectId,
    pub name: String,
    /// Increases with every edit.
    pub revision: u64,
    /// Whether edits are not yet reflected in the model.
    pub dirty: bool,
    /// Revision of the last built model, if any.
    pub model_revision: Option<u64>,
}

impl ProjectSummary {
    pub fn new(id: ProjectId, project: &Project) -> Self {
        Self {
            id,
            name: project.name().to_owned(),
            revision: project.revision(),
            dirty: project.is_dirty(),
            model_revision: project.model().map(|model| model.revision),
        }
    }
}

/// A project's full definition.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProjectDetails {
    #[serde(flatten)]
    pub summary: ProjectSummary,
    pub frequency_range: Interval<Frequency>,
    pub parameters: Vec<ParameterInfo>,
    pub layers: Vec<LayerInfo>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateProject {
    pub name: String,
    pub frequency_range: Interval<Frequency>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SavedProject {
    pub id: ProjectId,
    /// `None` when the saved file could not be read as a project.
    pub name: Option<String>,
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "",
    responses((status = OK, body = Vec<ProjectSummary>, description = "Open projects, by name")),
)]
async fn list_projects(State(state): State<AppState>) -> Json<Vec<ProjectSummary>> {
    let mut summaries = Vec::new();
    for id in state.projects.list().await {
        if let Some(project) = state.projects.get(id).await {
            summaries.push(ProjectSummary::new(id, &*project.read().await));
        }
    }
    summaries.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.id.cmp(&b.id))
    });
    Json(summaries)
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "",
    request_body = CreateProject,
    responses(
        (status = CREATED, body = ProjectSummary, description = "Project created and open"),
        (status = BAD_REQUEST, body = String, description = "Invalid name or frequency range"),
    ),
)]
async fn create_project(
    State(state): State<AppState>,
    Json(request): Json<CreateProject>,
) -> ApiResult<(StatusCode, Json<ProjectSummary>)> {
    let project = Project::new(request.name, request.frequency_range).map_err(project_error)?;
    let id = ProjectId::random();
    let summary = open(&state, id, project).await?;
    Ok((StatusCode::CREATED, Json(summary)))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}",
    params(ProjectPath),
    responses(
        (status = OK, body = ProjectDetails, description = "The project definition"),
        (status = NOT_FOUND, body = String, description = "Project is not open"),
    ),
)]
async fn project(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<ProjectDetails>> {
    let project = get_project(&state, project_id).await?;
    let project = project.read().await;
    Ok(Json(ProjectDetails {
        summary: ProjectSummary::new(project_id, &project),
        frequency_range: project.frequency_range(),
        parameters: project.parameters(),
        layers: project.layers(),
    }))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    delete,
    path = "/{project_id}",
    params(ProjectPath),
    description = "Closes the project without saving it.",
    responses(
        (status = NO_CONTENT, description = "Project closed"),
        (status = NOT_FOUND, body = String, description = "Project is not open"),
        (status = CONFLICT, body = String, description = "Project is busy; retry"),
    ),
)]
async fn close_project(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<StatusCode> {
    let project = state
        .projects
        .remove(project_id)
        .await
        .map_err(|error| match error {
            RemoveError::NotFound => (
                StatusCode::NOT_FOUND,
                format!("project {project_id} is not open"),
            ),
            RemoveError::ProjectInUse => (StatusCode::CONFLICT, error.to_string()),
        })?;
    state.publish(project_id, &project, ProjectChangeKind::Closed);
    Ok(StatusCode::NO_CONTENT)
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/save",
    params(ProjectPath),
    responses(
        (status = NO_CONTENT, description = "Project saved"),
        (status = NOT_FOUND, body = String, description = "Project is not open"),
        (status = INTERNAL_SERVER_ERROR, body = String, description = "Saving failed"),
    ),
)]
async fn save_project(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let project = project.read().await;
    project_files::save(project_id, &project)
        .await
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    state.publish(project_id, &project, ProjectChangeKind::Saved);
    Ok(StatusCode::NO_CONTENT)
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    put,
    path = "/{project_id}/name",
    params(ProjectPath),
    request_body = String,
    responses(
        (status = NO_CONTENT, description = "Name set"),
        (status = BAD_REQUEST, body = String, description = "Empty name"),
        (status = NOT_FOUND, body = String, description = "Project is not open"),
    ),
)]
async fn set_name(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(name): Json<String>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project.set_name(name.clone()).map_err(project_error)?;
    state.publish(project_id, &project, ProjectChangeKind::Name { name });
    Ok(StatusCode::NO_CONTENT)
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    put,
    path = "/{project_id}/frequency-range",
    params(ProjectPath),
    request_body = Interval<Frequency>,
    responses(
        (status = NO_CONTENT, description = "Frequency range set"),
        (status = BAD_REQUEST, body = String, description = "Invalid frequency range"),
        (status = NOT_FOUND, body = String, description = "Project is not open"),
    ),
)]
async fn set_frequency_range(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(frequency_range): Json<Interval<Frequency>>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project
        .set_frequency_range(frequency_range)
        .map_err(project_error)?;
    state.publish(
        project_id,
        &project,
        ProjectChangeKind::FrequencyRange { frequency_range },
    );
    Ok(StatusCode::NO_CONTENT)
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "",
    responses(
        (status = OK, body = Vec<SavedProject>, description = "Saved projects, by name"),
        (status = INTERNAL_SERVER_ERROR, body = String, description = "Projects directory unreadable"),
    ),
)]
async fn list_saved_projects() -> ApiResult<Json<Vec<SavedProject>>> {
    let saved = project_files::list()
        .await
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    Ok(Json(
        saved
            .into_iter()
            .map(|(id, preview)| SavedProject {
                id,
                name: preview.map(|preview| preview.name),
            })
            .collect(),
    ))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/open",
    params(ProjectPath),
    responses(
        (status = OK, body = ProjectSummary, description = "Project opened"),
        (status = BAD_REQUEST, body = String, description = "Saved project is missing or invalid"),
        (status = CONFLICT, body = String, description = "Project is already open"),
    ),
)]
async fn open_saved_project(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<ProjectSummary>> {
    let project = project_files::load(project_id)
        .await
        .map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()))?;
    Ok(Json(open(&state, project_id, project).await?))
}

async fn open(state: &AppState, id: ProjectId, project: Project) -> ApiResult<ProjectSummary> {
    let summary = ProjectSummary::new(id, &project);
    let project = state
        .projects
        .insert(id, project)
        .await
        .map_err(|error| match error {
            InsertError::AlreadyExists => (
                StatusCode::CONFLICT,
                format!("project {id} is already open"),
            ),
        })?;
    state.publish(
        id,
        &*project.read().await,
        ProjectChangeKind::Opened {
            project: summary.clone(),
        },
    );
    Ok(summary)
}

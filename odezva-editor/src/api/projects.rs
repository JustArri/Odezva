use super::{ApiError, ApiResult, ProjectPath, get_project, project_error};
use crate::{app_state::AppState, events::ProjectChangeKind};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use odezva_core::{
    api_error::{ErrorBody, ErrorCode},
    data::{
        domain::{Dimension, DomainInfo},
        element::ElementInfo,
        excitation::ExcitationInfo,
        field::{ExprInfo, Quantity},
        mask::MaskInfo,
        material::MaterialInfo,
        node::{NodeCopies, NodeInfo},
        optimization::OptimizationInfo,
        output::OutputInfo,
        project::{ParameterInfo, Project, ProjectId},
        setup::SetupInfo,
        signal::SignalInfo,
        sweep::SweepInfo,
        units::{Interval, Units},
    },
    project_files::{self, FolderError, ProjectFileError},
    projects::{InsertError, RemoveError},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_projects, create_project))
        .routes(routes!(project, close_project))
        .routes(routes!(save_project))
        .routes(routes!(save_project_as))
        .routes(routes!(set_name))
        .routes(routes!(units, set_units))
        .routes(routes!(rescale_units))
        .routes(routes!(set_frequencies_of_interest))
}

pub fn saved_router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_saved_projects))
        .routes(routes!(open_saved_project))
        .routes(routes!(delete_saved_project))
        .routes(routes!(move_saved_project))
        .routes(routes!(rename_saved_project))
}

pub fn folders_router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_folders, create_folder, delete_folder))
        .routes(routes!(rename_folder))
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ProjectSummary {
    pub id: ProjectId,
    pub name: String,

    /// Increases with every edit.
    pub revision: u64,

    /// Whether edits are not yet reflected in the model.
    pub dirty: bool,

    /// Whether the project differs from its saved file, or has none yet.
    pub unsaved: bool,

    /// Revision of the last built model, if any.
    pub model_revision: Option<u64>,

    /// A hash of the definition; a job is outdated while it differs from
    /// the job's `fingerprint`.
    pub fingerprint: String,
}

impl ProjectSummary {
    pub fn new(id: ProjectId, project: &Project) -> Self {
        Self {
            id,
            name: project.name().to_owned(),
            revision: project.revision(),
            dirty: project.is_dirty(),
            unsaved: project.is_unsaved(),
            model_revision: project.model().map(|model| model.revision),
            fingerprint: project.fingerprint(),
        }
    }
}

/// A project's full definition.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProjectDetails {
    #[serde(flatten)]
    pub summary: ProjectSummary,
    pub units: Units,
    /// In the project's frequency unit.
    pub frequencies_of_interest: Interval<ExprInfo>,
    pub parameters: Vec<ParameterInfo>,
    pub materials: Vec<MaterialInfo>,
    pub domain: DomainInfo,
    /// The geometry tree's nodes, in id order.
    pub geometry: Vec<NodeInfo>,
    /// The nodes whose fields use copy indices, with their fields per copy,
    /// as `GET /geometry/copies` gives them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub graded_copies: Vec<NodeCopies>,
    /// Each array whose cells have states, with every copy's state, as
    /// `GET /geometry/cells` gives them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cell_states: Vec<odezva_core::data::node::ArrayCells>,
    pub elements: Vec<ElementInfo>,
    pub signals: Vec<SignalInfo>,
    pub excitations: Vec<ExcitationInfo>,
    pub outputs: Vec<OutputInfo>,
    pub setups: Vec<SetupInfo>,
    pub masks: Vec<MaskInfo>,
    pub tables: Vec<odezva_core::data::table::TableInfo>,
    pub sweeps: Vec<SweepInfo>,
    pub optimizations: Vec<OptimizationInfo>,
    /// Networks makers measured, by part number, that elements run as.
    pub part_models: Vec<odezva_core::data::part_model::PartModelInfo>,
    /// Footprint files drawn boards' parts take pads from, by name.
    pub footprints: Vec<odezva_core::data::footprints::FootprintInfo>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateProject {
    pub name: String,
    /// Fixed for the project's lifetime. Defaults to 1D.
    #[serde(default)]
    pub dimension: Dimension,
    /// Defaults to mm, GHz and ns.
    #[serde(default)]
    pub units: Units,
    /// Expressions in the project's frequency unit; they must be constant.
    pub frequencies_of_interest: Interval<String>,

    /// The folder its first save goes into, such as `antennas/patches`; it
    /// must exist. Defaults to the top.
    #[serde(default)]
    pub folder: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SaveAs {
    /// The copy's name.
    pub name: String,

    /// The folder it is saved into, such as `antennas/patches`; it must
    /// exist. Defaults to the project's own folder.
    #[serde(default)]
    pub folder: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SavedProject {
    pub id: ProjectId,
    /// `None` when the saved file could not be read as a project.
    pub name: Option<String>,
    /// Why the file could not be read, when it could not.
    pub error: Option<String>,
    /// The folder's path, such as `antennas/patches`; empty at the top.
    pub folder: String,
    /// When the project was created; `None` for files written without it.
    pub created: Option<DateTime<Utc>>,
    /// When the file was last saved.
    pub modified: Option<DateTime<Utc>>,
    /// `None` when the saved file could not be read as a project.
    pub dimension: Option<Dimension>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewFolder {
    /// The folder's path, such as `antennas/patches`; missing folders on the
    /// way are created too.
    pub path: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct FolderRename {
    pub from: String,
    /// The new path; its parent folder must exist.
    pub to: String,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct FolderQuery {
    /// The folder's path.
    pub path: String,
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
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty name, an invalid folder path, or a bound of the frequencies of interest uses $t, $x, $y or $z"),
        (status = NOT_FOUND, body = ErrorBody, description = "No such folder"),
    ),
)]
async fn create_project(
    State(state): State<AppState>,
    Json(request): Json<CreateProject>,
) -> ApiResult<(StatusCode, Json<ProjectSummary>)> {
    let folder = project_files::check_folder(&request.folder)
        .await
        .map_err(folder_error)?;
    let project = Project::new(
        request.name,
        request.dimension,
        request.units,
        request.frequencies_of_interest,
    )
    .map_err(project_error)?;
    let id = ProjectId::random();
    if !folder.is_empty() {
        state.first_folders.lock().unwrap().insert(id, folder);
    }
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
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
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
        units: project.units(),
        frequencies_of_interest: project.frequencies_of_interest(),
        parameters: project.parameters(),
        materials: project.materials(),
        domain: project.domain(),
        geometry: project.geometry(),
        graded_copies: project.graded_copies(),
        cell_states: project.cell_states(),
        elements: project.elements(),
        signals: project.signals(),
        excitations: project.excitations(),
        outputs: project.outputs(),
        setups: project.setups(),
        masks: project.masks(),
        tables: project.tables(),
        sweeps: project.sweeps(),
        optimizations: project.optimizations(),
        part_models: project.part_models(),
        footprints: project.footprints(),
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
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
        (status = CONFLICT, body = ErrorBody, description = "Project is busy; retry"),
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
            RemoveError::NotFound => {
                ApiError::not_found(format!("project {project_id} is not open"))
            }
            RemoveError::ProjectInUse => ApiError::new(ErrorCode::InUse, error.to_string()),
        })?;
    state.first_folders.lock().unwrap().remove(&project_id);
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
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
        (status = INTERNAL_SERVER_ERROR, body = ErrorBody, description = "Saving failed"),
    ),
)]
async fn save_project(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let folder = state
        .first_folders
        .lock()
        .unwrap()
        .get(&project_id)
        .cloned();
    project_files::save(project_id, &project, folder.as_deref().unwrap_or(""))
        .await
        .map_err(ApiError::internal)?;
    state.first_folders.lock().unwrap().remove(&project_id);
    project.mark_saved();
    state.publish(project_id, &project, ProjectChangeKind::Saved);
    Ok(StatusCode::NO_CONTENT)
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/save_as",
    params(ProjectPath),
    request_body = SaveAs,
    description = "Saves the project, as it is now, as a new project under a new name, and \
                   opens the copy. The project itself stays open as it was, unsaved edits and \
                   all; its jobs stay with it.",
    responses(
        (status = CREATED, body = ProjectSummary, description = "The copy, saved and open"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty name or an invalid folder path"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open, or no such folder"),
        (status = INTERNAL_SERVER_ERROR, body = ErrorBody, description = "Saving failed"),
    ),
)]
async fn save_project_as(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(request): Json<SaveAs>,
) -> ApiResult<(StatusCode, Json<ProjectSummary>)> {
    let folder = match request.folder {
        Some(folder) => folder,
        None => match project_files::folder_of(project_id)
            .await
            .map_err(ApiError::internal)?
        {
            Some(folder) => folder,
            None => state
                .first_folders
                .lock()
                .unwrap()
                .get(&project_id)
                .cloned()
                .unwrap_or_default(),
        },
    };
    let folder = project_files::check_folder(&folder)
        .await
        .map_err(folder_error)?;
    let project = get_project(&state, project_id).await?;
    let mut copy = project
        .read()
        .await
        .copy_as(request.name)
        .map_err(project_error)?;
    let id = ProjectId::random();
    project_files::save(id, &copy, &folder)
        .await
        .map_err(ApiError::internal)?;
    copy.mark_saved();
    let summary = open(&state, id, copy).await?;
    Ok((StatusCode::CREATED, Json(summary)))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    put,
    path = "/{project_id}/name",
    params(ProjectPath),
    request_body(content = String, content_type = "application/json", description = "The new name, as a JSON string"),
    responses(
        (status = NO_CONTENT, description = "Name set"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty name"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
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
    get,
    path = "/{project_id}/units",
    params(ProjectPath),
    responses(
        (status = OK, body = Units, description = "The units expressions are written in"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn units(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Units>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.units()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    put,
    path = "/{project_id}/units",
    params(ProjectPath),
    request_body = Units,
    description = "Sets the units expressions are written in. Stored expressions are not \
                   rescaled: `2` stays `2` and now means 2 of the new unit.",
    responses(
        (status = NO_CONTENT, description = "Units set"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn set_units(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(units): Json<Units>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let revision = project.revision();
    project.set_units(units);
    if project.revision() != revision {
        state.publish(
            project_id,
            &project,
            ProjectChangeKind::Units {
                units,
                rescaled: false,
            },
        );
    }
    Ok(StatusCode::NO_CONTENT)
}

//--------------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
pub struct RescaleUnits {
    pub units: Units,

    /// The quantity of each number setting, by solver id and setting key, as
    /// the job service's `/solvers` lists them: the editor does not know
    /// solvers. A setting left out keeps its text.
    #[serde(default)]
    pub setting_quantities: BTreeMap<String, BTreeMap<String, Quantity>>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Rescaled {
    /// Setup settings kept as written, since their quantity was not given.
    pub unscaled: Vec<String>,
}

#[utoipa::path(
    post,
    path = "/{project_id}/units/rescale",
    params(ProjectPath),
    request_body = RescaleUnits,
    description = "Sets the units and rewrites every field so that it keeps its value: `2` mm \
                   becomes `0.2` cm, and an expression keeps its text with a factor around it \
                   and its `$x`, `$y`, `$z`, `$t` in the old units, as in `(w + $z * 10) * 0.1`. \
                   Rescaling back restores the text. Parameters are not rewritten.",
    responses(
        (status = OK, body = Rescaled, description = "Units set and fields rewritten"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn rescale_units(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(RescaleUnits {
        units,
        setting_quantities,
    }): Json<RescaleUnits>,
) -> ApiResult<Json<Rescaled>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let revision = project.revision();
    let quantity = |solver: &str, key: &str| {
        setting_quantities
            .get(solver)
            .and_then(|settings| settings.get(key))
            .copied()
    };
    let unscaled = project
        .rescale_units(units, &quantity)
        .map_err(project_error)?;
    if project.revision() != revision {
        // Fields changed with the units; the event does not carry them.
        state.publish(
            project_id,
            &project,
            ProjectChangeKind::Units {
                units,
                rescaled: true,
            },
        );
    }
    Ok(Json(Rescaled { unscaled }))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    put,
    path = "/{project_id}/frequencies-of-interest",
    params(ProjectPath),
    request_body = Interval<String>,
    description = "Sets both bounds, as expressions in the project's frequency unit. A range \
                   that is negative or reversed is accepted and reported by the model.",
    responses(
        (status = OK, body = Interval<ExprInfo>, description = "The new frequencies of interest"),
        (status = BAD_REQUEST, body = ErrorBody, description = "A bound uses $t, $x, $y or $z; nothing changes"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn set_frequencies_of_interest(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(frequencies_of_interest): Json<Interval<String>>,
) -> ApiResult<Json<Interval<ExprInfo>>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let revision = project.revision();
    project
        .set_frequencies_of_interest(frequencies_of_interest)
        .map_err(project_error)?;
    let frequencies_of_interest = project.frequencies_of_interest();
    if project.revision() != revision {
        state.publish(
            project_id,
            &project,
            ProjectChangeKind::FrequenciesOfInterest {
                frequencies_of_interest: frequencies_of_interest.clone(),
            },
        );
    }
    Ok(Json(frequencies_of_interest))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "",
    responses(
        (status = OK, body = Vec<SavedProject>, description = "Saved projects, by name"),
        (status = INTERNAL_SERVER_ERROR, body = ErrorBody, description = "Projects directory unreadable"),
    ),
)]
async fn list_saved_projects() -> ApiResult<Json<Vec<SavedProject>>> {
    let (saved, _) = project_files::list().await.map_err(ApiError::internal)?;
    Ok(Json(
        saved
            .into_iter()
            .map(|file| {
                let (name, created, dimension, error) = match file.preview {
                    Ok(preview) => (
                        Some(preview.name),
                        preview.created,
                        Some(
                            preview
                                .domain
                                .map(|domain| domain.dimension)
                                .unwrap_or_default(),
                        ),
                        None,
                    ),
                    Err(error) => (None, None, None, Some(error)),
                };
                SavedProject {
                    id: file.id,
                    name,
                    error,
                    folder: file.folder,
                    created,
                    modified: file.modified,
                    dimension,
                }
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
        (status = BAD_REQUEST, body = ErrorBody, description = "Saved project is missing or invalid"),
        (status = CONFLICT, body = ErrorBody, description = "Project is already open"),
    ),
)]
async fn open_saved_project(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<ProjectSummary>> {
    let project = project_files::load(project_id)
        .await
        .map_err(|error| ApiError::new(ErrorCode::InvalidRequest, error.to_string()))?;
    Ok(Json(open(&state, project_id, project).await?))
}

#[utoipa::path(
    delete,
    path = "/{project_id}",
    params(ProjectPath),
    description = "Deletes a saved project's file. An open project must be closed first.",
    responses(
        (status = NO_CONTENT, description = "Saved project deleted"),
        (status = NOT_FOUND, body = ErrorBody, description = "No saved project with this id"),
        (status = CONFLICT, body = ErrorBody, description = "Project is open"),
        (status = INTERNAL_SERVER_ERROR, body = ErrorBody, description = "File could not be deleted"),
    ),
)]
async fn delete_saved_project(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<StatusCode> {
    if state.projects.get(project_id).await.is_some() {
        return Err(ApiError::new(
            ErrorCode::ProjectOpen,
            format!("project {project_id} is open; close it first"),
        ));
    }
    match project_files::delete(project_id).await {
        Ok(true) => {
            state.publish_saved();
            Ok(StatusCode::NO_CONTENT)
        }
        Ok(false) => Err(ApiError::not_found(format!(
            "no saved project {project_id}"
        ))),
        Err(error) => Err(ApiError::internal(error)),
    }
}

#[utoipa::path(
    put,
    path = "/{project_id}/folder",
    params(ProjectPath),
    description = "Moves a saved project into a folder that exists; an empty path is the top. \
                   An open project keeps saving to where it moved.",
    request_body(content = String, content_type = "application/json", description = "The folder's path, as a JSON string"),
    responses(
        (status = NO_CONTENT, description = "Project moved"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Invalid folder path"),
        (status = NOT_FOUND, body = ErrorBody, description = "No such saved project or folder"),
    ),
)]
async fn move_saved_project(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(folder): Json<String>,
) -> ApiResult<StatusCode> {
    project_files::move_project(project_id, &folder)
        .await
        .map_err(folder_error)?;
    state.publish_saved();
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    put,
    path = "/{project_id}/name",
    params(ProjectPath),
    description = "Renames a saved project in its file. An open project is renamed too, and its \
                   other unsaved edits stay unsaved.",
    request_body(content = String, content_type = "application/json", description = "The new name, as a JSON string"),
    responses(
        (status = NO_CONTENT, description = "Project renamed"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty name, or the file cannot be read as a project"),
        (status = NOT_FOUND, body = ErrorBody, description = "No saved project with this id"),
    ),
)]
async fn rename_saved_project(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(name): Json<String>,
) -> ApiResult<StatusCode> {
    let mut saved = match project_files::load(project_id).await {
        Ok(project) => project,
        Err(ProjectFileError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(ApiError::not_found(format!(
                "no saved project {project_id}"
            )));
        }
        Err(error) => return Err(ApiError::new(ErrorCode::InvalidRequest, error.to_string())),
    };
    saved.set_name(name.clone()).map_err(project_error)?;
    if let Some(open) = state.projects.get(project_id).await {
        let mut open = open.write().await;
        open.set_name(name.clone()).map_err(project_error)?;
        state.publish(project_id, &open, ProjectChangeKind::Name { name });
    }
    project_files::save(project_id, &saved, "")
        .await
        .map_err(|error| ApiError::internal(error.to_string()))?;
    state.publish_saved();
    Ok(StatusCode::NO_CONTENT)
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "",
    description = "Every folder of saved projects, by path; nested folders are listed each.",
    responses(
        (status = OK, body = Vec<String>, description = "Folder paths, sorted"),
        (status = INTERNAL_SERVER_ERROR, body = ErrorBody, description = "Projects directory unreadable"),
    ),
)]
async fn list_folders() -> ApiResult<Json<Vec<String>>> {
    let (_, folders) = project_files::list().await.map_err(ApiError::internal)?;
    Ok(Json(folders))
}

#[utoipa::path(
    post,
    path = "",
    request_body = NewFolder,
    responses(
        (status = CREATED, body = String, description = "Folder created; its path as stored"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Invalid path or the folder exists"),
    ),
)]
async fn create_folder(
    State(state): State<AppState>,
    Json(NewFolder { path }): Json<NewFolder>,
) -> ApiResult<(StatusCode, Json<String>)> {
    let path = project_files::create_folder(&path)
        .await
        .map_err(folder_error)?;
    state.publish_saved();
    Ok((StatusCode::CREATED, Json(path)))
}

#[utoipa::path(
    post,
    path = "/rename",
    description = "Renames a folder or moves it into another, with all it holds.",
    request_body = FolderRename,
    responses(
        (status = OK, body = String, description = "Folder renamed; its new path"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Invalid path, the target exists, or a move into itself"),
        (status = NOT_FOUND, body = ErrorBody, description = "No such folder"),
    ),
)]
async fn rename_folder(
    State(state): State<AppState>,
    Json(FolderRename { from, to }): Json<FolderRename>,
) -> ApiResult<Json<String>> {
    let path = project_files::rename_folder(&from, &to)
        .await
        .map_err(folder_error)?;
    state.publish_saved();
    Ok(Json(path))
}

#[utoipa::path(
    delete,
    path = "",
    params(FolderQuery),
    description = "Deletes an empty folder.",
    responses(
        (status = NO_CONTENT, description = "Folder deleted"),
        (status = NOT_FOUND, body = ErrorBody, description = "No such folder"),
        (status = CONFLICT, body = ErrorBody, description = "The folder is not empty"),
    ),
)]
async fn delete_folder(
    State(state): State<AppState>,
    Query(FolderQuery { path }): Query<FolderQuery>,
) -> ApiResult<StatusCode> {
    project_files::delete_folder(&path)
        .await
        .map_err(folder_error)?;
    state.publish_saved();
    Ok(StatusCode::NO_CONTENT)
}

fn folder_error(error: FolderError) -> ApiError {
    let code = match error {
        FolderError::InvalidPath(_) | FolderError::AlreadyExists(_) | FolderError::IntoItself => {
            ErrorCode::InvalidRequest
        }
        FolderError::NotFound(_) | FolderError::ProjectNotFound(_) => ErrorCode::NotFound,
        FolderError::NotEmpty(_) => ErrorCode::InUse,
        FolderError::Io(error) => return ApiError::internal(error),
    };
    ApiError::new(code, error.to_string())
}

/// Opens a project with its model built, so it can be checked and run
/// right away; later edits only mark the model dirty.
async fn open(state: &AppState, id: ProjectId, mut project: Project) -> ApiResult<ProjectSummary> {
    project.update_model();
    let summary = ProjectSummary::new(id, &project);
    let project = state
        .projects
        .insert(id, project)
        .await
        .map_err(|error| match error {
            InsertError::AlreadyExists => ApiError::new(
                ErrorCode::ProjectOpen,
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

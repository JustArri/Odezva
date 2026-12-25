//! The geometry tree: groups, objects and booleans, all nodes under one
//! kind of id (`book/src/design/geometry-tree.md`).

use super::{
    ApiError, ApiResult, ProjectPath, get_project, project_error,
    setups::{leaving_out, publish_touched},
};
use crate::{app_state::AppState, events::ProjectChangeKind};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use odezva_core::{
    Real,
    api_error::ErrorBody,
    data::{
        board::{BoardImport, BoardImported, BoardReimport, BoardView},
        edge_bevels::SurfaceView,
        element::ElementId,
        excitation::ExcitationId,
        geometry::Point,
        mesh::{MeshImport, MeshImported, MeshReimport, MeshView},
        model::ModelIssue,
        node::{
            GeometryEdit, NodeCopies, NodeId, NodeInfo, NodeInput, NodePatch, NodeTree, TagInfo,
        },
        output::OutputId,
        placing::AnchorPoint,
        project::{ParameterChanges, PointContent, Project, ProjectId},
    },
    expressions::ParameterId,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::{router::OpenApiRouter, routes};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_geometry, create_node, replace_geometry))
        .routes(routes!(geometry_tree))
        .routes(routes!(geometry_tags))
        .routes(routes!(set_tag_enabled))
        .routes(routes!(geometry_copies))
        .routes(routes!(geometry_cells))
        .routes(routes!(edit_geometry))
        .routes(routes!(content_at))
        .routes(routes!(anchor_points))
        .routes(routes!(import_board))
        .routes(routes!(preview_board))
        .routes(routes!(board_view, reimport_board))
        .routes(routes!(export_kicad))
        .routes(routes!(import_mesh))
        .routes(routes!(mesh_view, reimport_mesh))
        .routes(routes!(surface_view))
        .routes(routes!(wire_to_tube))
        .routes(routes!(node, update_node, delete_node))
}

#[derive(Deserialize, IntoParams)]
struct NodePath {
    project_id: ProjectId,
    node_id: NodeId,
}

/// Publishes the whole geometry: any edit can move its siblings' indexes
/// and its contents' paths.
pub(super) fn publish_geometry(
    state: &AppState,
    project_id: ProjectId,
    project: &Project,
    deleted: Vec<NodeId>,
) {
    state.publish(
        project_id,
        project,
        ProjectChangeKind::Geometry {
            updated: project.geometry(),
            deleted,
        },
    );
}

/// What a geometry edit may delete: nodes, and the elements, excitations
/// and outputs in them.
struct Before {
    nodes: Vec<NodeId>,
    elements: Vec<ElementId>,
    excitations: Vec<ExcitationId>,
    outputs: Vec<OutputId>,
}

fn before(project: &Project) -> Before {
    Before {
        nodes: project.geometry().into_iter().map(|node| node.id).collect(),
        elements: project.elements().into_iter().map(|e| e.id).collect(),
        excitations: project.excitations().into_iter().map(|e| e.id).collect(),
        outputs: project.outputs().into_iter().map(|o| o.id).collect(),
    }
}

/// Publishes the geometry and what an edit deleted since `before`.
fn publish_after(state: &AppState, project_id: ProjectId, project: &Project, before: Before) {
    let nodes = before
        .nodes
        .into_iter()
        .filter(|&id| project.node(id).is_none())
        .collect();
    publish_geometry(state, project_id, project, nodes);
    // A board's components come and go as elements.
    let added: Vec<_> = project
        .elements()
        .into_iter()
        .filter(|element| !before.elements.contains(&element.id))
        .collect();
    let elements: Vec<_> = before
        .elements
        .into_iter()
        .filter(|&id| project.element(id).is_none())
        .collect();
    if !elements.is_empty() || !added.is_empty() {
        state.publish(
            project_id,
            project,
            ProjectChangeKind::Elements {
                updated: added,
                deleted: elements,
            },
        );
    }
    let excitations: Vec<_> = before
        .excitations
        .into_iter()
        .filter(|&id| project.excitation(id).is_none())
        .collect();
    if !excitations.is_empty() {
        state.publish(
            project_id,
            project,
            ProjectChangeKind::Excitations {
                updated: Vec::new(),
                deleted: excitations,
            },
        );
    }
    let outputs: Vec<_> = before
        .outputs
        .into_iter()
        .filter(|&id| project.output(id).is_none())
        .collect();
    if !outputs.is_empty() {
        state.publish(
            project_id,
            project,
            ProjectChangeKind::Outputs {
                updated: Vec::new(),
                deleted: outputs,
            },
        );
    }
}

//--------------------------------------------------------------------------------------------------

#[derive(Deserialize, IntoParams)]
struct TagQuery {
    /// Only the nodes of this tag: those that carry it, all in them, and
    /// the boards whose content carries it.
    tag: Option<String>,
}

#[utoipa::path(
    get,
    path = "/{project_id}/geometry",
    params(ProjectPath, TagQuery),
    responses(
        (status = OK, body = Vec<NodeInfo>, description = "Every node in id order, each with its parent and its index among its siblings"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn list_geometry(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Query(TagQuery { tag }): Query<TagQuery>,
) -> ApiResult<Json<Vec<NodeInfo>>> {
    let project = get_project(&state, project_id).await?;
    let project = project.read().await;
    Ok(Json(match tag {
        Some(tag) => project.tagged_nodes(&tag),
        None => project.geometry(),
    }))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/geometry/tags",
    params(ProjectPath),
    description = "The geometry's tags: those its nodes carry, and those of boards' content, `layer:` and a layer's name or `net:` and a net's. \
        A tag on a group covers what is in it.",
    responses(
        (status = OK, body = Vec<TagInfo>, description = "Each tag, in order, with the nodes that carry it and the boards whose content does"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn geometry_tags(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<TagInfo>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.geometry_tags()))
}

//--------------------------------------------------------------------------------------------------

#[derive(Deserialize, ToSchema)]
struct TagEnabled {
    tag: String,
    enabled: bool,
}

/// What switching a tag changed, each in id order.
#[derive(Serialize, ToSchema)]
struct TagSwitched {
    nodes: Vec<NodeInfo>,
    elements: Vec<ElementId>,
    excitations: Vec<ExcitationId>,
    outputs: Vec<OutputId>,
}

#[utoipa::path(
    post,
    path = "/{project_id}/geometry/tags/enabled",
    params(ProjectPath),
    request_body = TagEnabled,
    description = "Enables or disables the nodes, elements, excitations and outputs that carry `tag`; what is in a node follows it, as ever. \
        A board's layer nodes carry `layer:<name>` and its net nodes `net:<net>`, so one tag reaches a net on every layer. \
        To leave a tag out of one setup alone, list it in the setup's `disabled.tags` instead.",
    responses(
        (status = OK, body = TagSwitched, description = "What it changed"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Nothing has the tag"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn set_tag_enabled(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(TagEnabled { tag, enabled }): Json<TagEnabled>,
) -> ApiResult<Json<TagSwitched>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let changed = project
        .set_tag_enabled(&tag, enabled)
        .map_err(project_error)?;
    if !changed.nodes.is_empty() {
        publish_geometry(&state, project_id, &project, Vec::new());
    }
    let elements: Vec<_> = changed
        .elements
        .iter()
        .filter_map(|&id| project.element(id))
        .collect();
    if !elements.is_empty() {
        super::elements::publish(&state, project_id, &project, elements, Vec::new());
    }
    let excitations: Vec<_> = changed
        .excitations
        .iter()
        .filter_map(|&id| project.excitation(id))
        .collect();
    if !excitations.is_empty() {
        super::excitations::publish(&state, project_id, &project, excitations, Vec::new());
    }
    let outputs: Vec<_> = changed
        .outputs
        .iter()
        .filter_map(|&id| project.output(id))
        .collect();
    if !outputs.is_empty() {
        super::outputs::publish(&state, project_id, &project, outputs, Vec::new());
    }
    Ok(Json(TagSwitched {
        nodes: changed
            .nodes
            .into_iter()
            .filter_map(|id| project.node(id))
            .collect(),
        elements: changed.elements,
        excitations: changed.excitations,
        outputs: changed.outputs,
    }))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/geometry/tree",
    params(ProjectPath),
    responses(
        (status = OK, body = Vec<NodeTree>, description = "The top's nodes in order, each with its children in order: the later in front"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn geometry_tree(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<NodeTree>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.geometry_tree()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/geometry/copies",
    params(ProjectPath),
    description = "The nodes whose own fields use the copy indices $i, $j, $k or $n, each with its fields' values for every copy of the copy nodes around it: what each copy draws. \
        `index` gives the copy's index in each copy node around, the outermost first. Nodes in no copy node, or in one whose copies have no value yet, are left out.",
    responses(
        (status = OK, body = Vec<NodeCopies>, description = "The graded nodes, by id"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn geometry_copies(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<NodeCopies>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.graded_copies()))
}

#[utoipa::path(
    get,
    path = "/{project_id}/geometry/cells",
    params(ProjectPath),
    description = "The arrays whose cells have states, from a mask or a state expression: every copy's index along the steps and its state, and whether state 0 is left out. \
        Arrays whose copies or states have no value yet are left out.",
    responses(
        (status = OK, body = Vec<odezva_core::data::node::ArrayCells>, description = "The arrays, by id"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn geometry_cells(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
) -> ApiResult<Json<Vec<odezva_core::data::node::ArrayCells>>> {
    let project = get_project(&state, project_id).await?;
    Ok(Json(project.read().await.cell_states()))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    path = "/{project_id}/geometry",
    params(ProjectPath),
    request_body = NodeInput,
    description = "Creates a node, and the nodes in `children` inside it: a group, an object (a shape filled with a material), a boolean (its children combined, filled with its material), an extrude or a revolve (the solid its one sheet sweeps, filled with its material), a copy node, a sheet, a wire, a board or a mesh. \
        An extruded or revolved solid is an extrude or a revolve node with its profile as a sheet in `children`. \
        Shape fields are lengths in the project's unit and must be constant. `parent` is an id or a path of names (`board/top`). \
        Nothing is created if any node is rejected.",
    responses(
        (status = CREATED, body = NodeInfo, description = "The node created"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty name, or one its siblings have; unknown material or parent; a parent that is an object; or a shape field that uses $t, $x, $y or $z"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn create_node(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(input): Json<NodeInput>,
) -> ApiResult<(StatusCode, Json<NodeInfo>)> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let id = project.create_node(input).map_err(project_error)?;
    let info = project.node(id).expect("created node exists");
    publish_geometry(&state, project_id, &project, Vec::new());
    Ok((StatusCode::CREATED, Json(info)))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    put,
    path = "/{project_id}/geometry",
    params(ProjectPath),
    request_body = Vec<NodeInput>,
    description = "Replaces the whole geometry with these nodes and their children, in order, under new ids. \
        Setups forget the nodes they left out. Nothing changes if any node is rejected.",
    responses(
        (status = OK, body = Vec<NodeInfo>, description = "The new nodes, in id order"),
        (status = BAD_REQUEST, body = ErrorBody, description = "A node is rejected; nothing changes"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn replace_geometry(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(inputs): Json<Vec<NodeInput>>,
) -> ApiResult<Json<Vec<NodeInfo>>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let before = before(&project);
    let touched = leaving_out(&project, |_| true);
    project.replace_geometry(inputs).map_err(project_error)?;
    publish_after(&state, project_id, &project, before);
    publish_touched(&state, project_id, &project, touched);
    Ok(Json(project.geometry()))
}

//--------------------------------------------------------------------------------------------------

/// A batch of edits.
#[derive(Debug, Deserialize, ToSchema)]
struct GeometryEdits {
    /// Applied in order, all or none. A later edit may name the nodes
    /// earlier ones created or renamed by their paths.
    edits: Vec<GeometryEdit>,
    /// Checks the edits and reports the model they would give, without
    /// applying them.
    #[serde(default)]
    dry_run: bool,
}

/// What a batch did, or would do.
#[derive(Debug, Serialize, ToSchema)]
struct GeometryEditsResult {
    /// Per edit, the node it acted on: a created node's id, a deleted
    /// node's former one. In a dry run, the ids the nodes would get.
    nodes: Vec<NodeId>,
    /// Whether the edits were applied: false for a dry run.
    applied: bool,
    /// In a dry run, the issues of the model the edits would give, which
    /// keep it from running.
    #[serde(skip_serializing_if = "Option::is_none")]
    issues: Option<Vec<ModelIssue>>,
    /// In a dry run, the model's warnings.
    #[serde(skip_serializing_if = "Option::is_none")]
    warnings: Option<Vec<ModelIssue>>,
}

#[utoipa::path(
    post,
    path = "/{project_id}/geometry/edits",
    params(ProjectPath),
    request_body = GeometryEdits,
    description = "Applies creates, updates (renames, moves, field changes) and deletes in order, as one edit: all or none. \
        Nodes are named by id or by path, so a later edit can refer to a node an earlier one created. \
        With `dry_run`, nothing changes and the answer lists the issues the resulting model would have.",
    responses(
        (status = OK, body = GeometryEditsResult, description = "The edits were applied, or checked in a dry run"),
        (status = BAD_REQUEST, body = ErrorBody, description = "An edit is rejected, named by its index; nothing changes"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn edit_geometry(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(GeometryEdits { edits, dry_run }): Json<GeometryEdits>,
) -> ApiResult<Json<GeometryEditsResult>> {
    let project = get_project(&state, project_id).await?;
    if dry_run {
        let project = project.read().await;
        let (nodes, model) = project.try_geometry_edits(edits).map_err(project_error)?;
        return Ok(Json(GeometryEditsResult {
            nodes,
            applied: false,
            issues: Some(model.issues),
            warnings: Some(model.warnings),
        }));
    }
    let mut project = project.write().await;
    let snapshot = before(&project);
    let count = snapshot.nodes.len();
    let touched = leaving_out(&project, |_| true);
    let nodes = project.edit_geometry(edits).map_err(project_error)?;
    // Setups forget deleted nodes, and what was in them, they left out.
    let deleted = snapshot.nodes.iter().any(|&id| project.node(id).is_none());
    let touched = if deleted || project.geometry().len() < count {
        touched
    } else {
        Vec::new()
    };
    publish_after(&state, project_id, &project, snapshot);
    publish_touched(&state, project_id, &project, touched);
    Ok(Json(GeometryEditsResult {
        nodes,
        applied: true,
        issues: None,
        warnings: None,
    }))
}

//--------------------------------------------------------------------------------------------------

/// A point in the project's length unit; the axes the dimension has.
#[derive(Debug, Deserialize, IntoParams)]
struct PointQuery {
    x: Option<Real>,
    y: Option<Real>,
    z: Option<Real>,
}

#[utoipa::path(
    get,
    path = "/{project_id}/geometry/at",
    params(ProjectPath, PointQuery),
    description = "What fills a point, as the solvers see it: the object or boolean in front there and its material, or the domain's background. \
        Reads the project as it is now, not the last updated model.",
    responses(
        (status = OK, body = PointContent, description = "The node and material at the point"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn content_at(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Query(PointQuery { x, y, z }): Query<PointQuery>,
) -> ApiResult<Json<PointContent>> {
    let project = get_project(&state, project_id).await?;
    let content = project.read().await.content_at(Point {
        anchor: None,
        x,
        y,
        z,
    });
    Ok(Json(content))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/geometry/{node_id}",
    params(NodePath),
    responses(
        (status = OK, body = NodeInfo, description = "The node"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or node not found"),
    ),
)]
async fn node(
    State(state): State<AppState>,
    Path(NodePath {
        project_id,
        node_id,
    }): Path<NodePath>,
) -> ApiResult<Json<NodeInfo>> {
    let project = get_project(&state, project_id).await?;
    let info = project.read().await.node(node_id);
    info.map(Json)
        .ok_or_else(|| ApiError::not_found(format!("geometry node {node_id} not found")))
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    patch,
    path = "/{project_id}/geometry/{node_id}",
    params(NodePath),
    request_body = NodePatch,
    description = "Changes the given fields; a node keeps its kind. `parent` (an id or a path, `null` for the top) and `index` move it. \
        The update is atomic: if a field is rejected, nothing changes.",
    responses(
        (status = OK, body = NodeInfo, description = "The updated node"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Empty name or one its siblings have, unknown material or parent, a field its kind lacks, a move into itself or an object, or a shape field that uses $t, $x, $y or $z"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or node not found"),
    ),
)]
async fn update_node(
    State(state): State<AppState>,
    Path(NodePath {
        project_id,
        node_id,
    }): Path<NodePath>,
    Json(patch): Json<NodePatch>,
) -> ApiResult<Json<NodeInfo>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project.update_node(node_id, patch).map_err(project_error)?;
    let info = project.node(node_id).expect("updated node exists");
    publish_geometry(&state, project_id, &project, Vec::new());
    Ok(Json(info))
}

#[utoipa::path(
    post,
    path = "/{project_id}/geometry/{node_id}/tube",
    params(NodePath),
    description = "Replaces a wire by an object with a tube of the same points, radius and material, for a wire too thick \
        for its cells. The node keeps its id, name, place in the tree, transform and tags, so what refers to it still does. \
        A wire along the axes gets its staircase corners as points, written from its points' coordinates.",
    responses(
        (status = OK, body = NodeInfo, description = "The node, now an object"),
        (status = BAD_REQUEST, body = ErrorBody, description = "The node is not a wire, or a point of a wire along the axes has no value"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or node not found"),
    ),
)]
async fn wire_to_tube(
    State(state): State<AppState>,
    Path(NodePath {
        project_id,
        node_id,
    }): Path<NodePath>,
) -> ApiResult<Json<NodeInfo>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    project.wire_to_tube(node_id).map_err(project_error)?;
    let info = project.node(node_id).expect("converted node exists");
    publish_geometry(&state, project_id, &project, Vec::new());
    Ok(Json(info))
}

//--------------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, IntoParams)]
struct DeleteQuery {
    /// Deletes the nodes inside too; without it, a node holding others is
    /// refused.
    #[serde(default)]
    with_contents: bool,
}

#[utoipa::path(
    delete,
    path = "/{project_id}/geometry/{node_id}",
    params(NodePath, DeleteQuery),
    responses(
        (status = NO_CONTENT, description = "Node deleted"),
        (status = CONFLICT, body = ErrorBody, description = "The node holds others, and `with_contents` is not set"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or node not found"),
    ),
)]
async fn delete_node(
    State(state): State<AppState>,
    Path(NodePath {
        project_id,
        node_id,
    }): Path<NodePath>,
    Query(DeleteQuery { with_contents }): Query<DeleteQuery>,
) -> ApiResult<StatusCode> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let before = before(&project);
    let touched = leaving_out(&project, |_| true);
    project
        .delete_node(node_id, with_contents)
        .map_err(project_error)?;
    publish_after(&state, project_id, &project, before);
    publish_touched(&state, project_id, &project, touched);
    Ok(StatusCode::NO_CONTENT)
}

//--------------------------------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/{project_id}/geometry/{node_id}/anchors",
    params(NodePath),
    description = "The points a node offers as anchors, where they are now: its origin, then its shape's \
        features (face centers, edge middles, corners, `center`) by the names `at` takes. \
        Flat faces can bound a gap. Empty while a transform has no constant value.",
    responses(
        (status = OK, body = Vec<AnchorPoint>, description = "The origin first, then the features"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or node not found"),
    ),
)]
async fn anchor_points(
    State(state): State<AppState>,
    Path(NodePath {
        project_id,
        node_id,
    }): Path<NodePath>,
) -> ApiResult<Json<Vec<AnchorPoint>>> {
    let project = get_project(&state, project_id).await?;
    let points = project
        .read()
        .await
        .anchor_points(node_id)
        .map_err(project_error)?;
    Ok(Json(points))
}

//--------------------------------------------------------------------------------------------------

/// After an import: the new materials and elements with the geometry.
fn publish_board(
    state: &AppState,
    project_id: ProjectId,
    project: &Project,
    before: Before,
    parameters: Vec<ParameterId>,
) {
    // Its `pcb_` parameters, created, updated or removed.
    let now = project.parameters();
    let deleted = parameters
        .into_iter()
        .filter(|id| now.iter().all(|parameter| parameter.id != *id))
        .collect();
    state.publish(
        project_id,
        project,
        ProjectChangeKind::Parameters {
            changes: ParameterChanges {
                updated: now,
                deleted,
                inlined: Vec::new(),
            },
        },
    );
    state.publish(
        project_id,
        project,
        ProjectChangeKind::Materials {
            updated: project.materials(),
            deleted: Vec::new(),
        },
    );
    publish_after(state, project_id, project, before);
}

#[utoipa::path(
    post,
    path = "/{project_id}/geometry/boards",
    params(ProjectPath),
    request_body = BoardImport,
    description = "Imports a KiCad board (`.kicad_pcb`, KiCad 6 or later) as a board node: the project keeps the file's text. \
        Its dielectric layers get materials named by the stackup's material (`FR4`, `FR4 2` for another FR4), reusing a project \
        material of that name and the same εr and tan δ; `parameters` picks which values become `pcb_` parameters; \
        its copper is PEC unless `copper` names a conductor. The board node holds what the import makes: a node per layer, top down \
        (`board_layer`, with its material and, as a parameter, its thickness), each copper layer a `board_net` node per net (tagged `net:<net>`), \
        `vias` (plated holes, by net) and `parts` (a `board_part` per footprint, by reference). Two-pad resistors, inductors and \
        capacitors become elements between their pads, on their part nodes. Disable a layer, net or part node to leave it out; \
        those nodes cannot be created, deleted, moved or renamed. 3D projects only.",
    responses(
        (status = CREATED, body = BoardImported, description = "The board node, and notes on what it left out"),
        (status = BAD_REQUEST, body = ErrorBody, description = "The file does not read as a board, or the node is rejected"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn import_board(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(input): Json<BoardImport>,
) -> ApiResult<(StatusCode, Json<BoardImported>)> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let snapshot = before(&project);
    let parameters = project.parameters().into_iter().map(|p| p.id).collect();
    let imported = project.import_board(input).map_err(project_error)?;
    publish_board(&state, project_id, &project, snapshot, parameters);
    Ok((StatusCode::CREATED, Json(imported)))
}

/// A board file to read without importing it.
#[derive(Deserialize, ToSchema)]
struct BoardPreview {
    file_name: String,
    content: String,
}

#[utoipa::path(
    post,
    path = "/{project_id}/geometry/boards/preview",
    params(ProjectPath),
    request_body = BoardPreview,
    description = "Reads a KiCad board file without importing it, to show what an import would bring: its stackup (each layer's \
        thickness, material, εr and tan δ as the file names them), nets and footprints, in the project's units.",
    responses(
        (status = OK, body = BoardView, description = "The board as the file gives it"),
        (status = BAD_REQUEST, body = ErrorBody, description = "The file does not read as a board"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn preview_board(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(BoardPreview { file_name, content }): Json<BoardPreview>,
) -> ApiResult<Json<BoardView>> {
    let project = get_project(&state, project_id).await?;
    let project = project.read().await;
    let view = project
        .preview_board(file_name, content)
        .map_err(project_error)?;
    Ok(Json(view))
}

#[utoipa::path(
    get,
    path = "/{project_id}/geometry/{node_id}/kicad-footprint",
    params(NodePath),
    description = "A drawn board as KiCad files, with the parameters' current values. The footprint (KiCad 8 format) holds \
        each net's copper on an outer layer as `smd` custom pads numbered by the net, a pad per piece, cut where a part's \
        pad lies, with no mask opening; vias through the board are `thru_hole` pads of their net; a keepout over the \
        outline stops the board's own pours. The board's origin is the footprint's anchor, y down as in KiCad. Parts \
        are footprints of their own: `parts` gives each one's place in the same frame, with its nets. The symbol has a \
        pin per net, so the block goes in the schematic and takes its nets from its wires; it is left out of the BOM. \
        A board with copper on an inner layer, or with issues, is refused.",
    responses(
        (status = OK, body = odezva_core::data::kicad_export::KicadExport, description = "The footprint, symbol, parts and notes"),
        (status = BAD_REQUEST, body = ErrorBody, description = "Not a drawn board, copper on an inner layer, or an issue on a node"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or node not found"),
    ),
)]
async fn export_kicad(
    State(state): State<AppState>,
    Path(NodePath {
        project_id,
        node_id,
    }): Path<NodePath>,
) -> ApiResult<Json<odezva_core::data::kicad_export::KicadExport>> {
    let project = get_project(&state, project_id).await?;
    let export = project
        .read()
        .await
        .export_kicad(node_id)
        .map_err(project_error)?;
    Ok(Json(export))
}

#[utoipa::path(
    get,
    path = "/{project_id}/geometry/{node_id}/board",
    params(NodePath),
    description = "A board node's board, in its frame and the project's units: its layers (top first, with heights), nets, \
        footprints with their pads' anchor names, and every piece of copper and outline flattened to loops of (x, y), \
        arcs as short lines, for drawing.",
    responses(
        (status = OK, body = BoardView, description = "The board"),
        (status = BAD_REQUEST, body = ErrorBody, description = "The node is not a board"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or node not found"),
    ),
)]
async fn board_view(
    State(state): State<AppState>,
    Path(NodePath {
        project_id,
        node_id,
    }): Path<NodePath>,
) -> ApiResult<Json<BoardView>> {
    let project = get_project(&state, project_id).await?;
    let view = project
        .read()
        .await
        .board_view(node_id)
        .map_err(project_error)?;
    Ok(Json(view))
}

#[utoipa::path(
    put,
    path = "/{project_id}/geometry/{node_id}/board",
    params(NodePath),
    request_body = BoardReimport,
    description = "Re-imports a board node from the file's new text. Its layer, net and part nodes still there keep their settings \
        (enabled, tags, a layer's material and thickness); new ones come enabled, gone ones go, noted. Its parts' elements are made again. \
        New dielectric layers get materials as an import gives them.",
    responses(
        (status = OK, body = BoardImported, description = "The board node, and notes on what it left out"),
        (status = BAD_REQUEST, body = ErrorBody, description = "The file does not read as a board, or the node is not one"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or node not found"),
    ),
)]
async fn reimport_board(
    State(state): State<AppState>,
    Path(NodePath {
        project_id,
        node_id,
    }): Path<NodePath>,
    Json(input): Json<BoardReimport>,
) -> ApiResult<Json<BoardImported>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let snapshot = before(&project);
    let parameters = project.parameters().into_iter().map(|p| p.id).collect();
    let imported = project
        .reimport_board(node_id, input)
        .map_err(project_error)?;
    publish_board(&state, project_id, &project, snapshot, parameters);
    Ok(Json(imported))
}

#[utoipa::path(
    post,
    path = "/{project_id}/geometry/meshes",
    params(ProjectPath),
    request_body = MeshImport,
    description = "Imports an STL file as a mesh node: ASCII STL as `text`, or any STL as `base64`. The project keeps its \
        triangles, vertices shared where equal; triangles of no area are left out. Its material is PEC unless `material` \
        names another. `scale` is the project's length units per unit of the file: STL has no units. A mesh with holes \
        imports, with notes, but fills nothing until a closed one replaces it. 3D projects only.",
    responses(
        (status = CREATED, body = MeshImported, description = "The mesh node, and notes on the file"),
        (status = BAD_REQUEST, body = ErrorBody, description = "The file does not read as STL, or the node is rejected"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open"),
    ),
)]
async fn import_mesh(
    State(state): State<AppState>,
    Path(ProjectPath { project_id }): Path<ProjectPath>,
    Json(input): Json<MeshImport>,
) -> ApiResult<(StatusCode, Json<MeshImported>)> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let snapshot = before(&project);
    let imported = project.import_mesh(input).map_err(project_error)?;
    publish_after(&state, project_id, &project, snapshot);
    Ok((StatusCode::CREATED, Json(imported)))
}

#[utoipa::path(
    get,
    path = "/{project_id}/geometry/{node_id}/mesh",
    params(NodePath),
    description = "A mesh node's triangles in its file's numbers, before its scale and transform: vertices as x, y, z in \
        turn, triangles as three vertex indices each, and whether they bound a solid.",
    responses(
        (status = OK, body = MeshView, description = "The mesh"),
        (status = BAD_REQUEST, body = ErrorBody, description = "The node is not a mesh"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or node not found"),
    ),
)]
async fn mesh_view(
    State(state): State<AppState>,
    Path(NodePath {
        project_id,
        node_id,
    }): Path<NodePath>,
) -> ApiResult<Json<MeshView>> {
    let project = get_project(&state, project_id).await?;
    let view = project
        .read()
        .await
        .mesh_view(node_id)
        .map_err(project_error)?;
    Ok(Json(view))
}

#[utoipa::path(
    get,
    path = "/{project_id}/geometry/{node_id}/surface",
    params(NodePath),
    description = "The surface the server makes of an offset, a shell, or a boolean with bevels or either in it, as \
        the model would be built now, in the project's length unit: in 3D vertices as x, y, z in turn and triangles \
        as three vertex indices each, in 2D the boundary's loops; and the node's issues.",
    responses(
        (status = OK, body = SurfaceView, description = "The surface"),
        (status = BAD_REQUEST, body = ErrorBody, description = "The node makes no such surface, or is not in the model"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or node not found"),
    ),
)]
async fn surface_view(
    State(state): State<AppState>,
    Path(NodePath {
        project_id,
        node_id,
    }): Path<NodePath>,
) -> ApiResult<Json<SurfaceView>> {
    let project = get_project(&state, project_id).await?;
    let view = project
        .read()
        .await
        .surface_view(node_id)
        .map_err(project_error)?;
    Ok(Json(view))
}

#[utoipa::path(
    put,
    path = "/{project_id}/geometry/{node_id}/mesh",
    params(NodePath),
    request_body = MeshReimport,
    description = "Re-imports a mesh node from a new STL file, keeping its material, scale and transform.",
    responses(
        (status = OK, body = MeshImported, description = "The mesh node, and notes on the file"),
        (status = BAD_REQUEST, body = ErrorBody, description = "The file does not read as STL, or the node is not a mesh"),
        (status = NOT_FOUND, body = ErrorBody, description = "Project is not open or node not found"),
    ),
)]
async fn reimport_mesh(
    State(state): State<AppState>,
    Path(NodePath {
        project_id,
        node_id,
    }): Path<NodePath>,
    Json(input): Json<MeshReimport>,
) -> ApiResult<Json<MeshImported>> {
    let project = get_project(&state, project_id).await?;
    let mut project = project.write().await;
    let snapshot = before(&project);
    let imported = project
        .reimport_mesh(node_id, input)
        .map_err(project_error)?;
    publish_after(&state, project_id, &project, snapshot);
    Ok(Json(imported))
}

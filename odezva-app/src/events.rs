use crate::api::projects::ProjectSummary;
use odezva_core::data::{
    geometry::one_d::LayerInfo,
    model::Model,
    project::{ParameterChanges, ProjectId},
    units::{Frequency, Interval},
};
use serde::Serialize;
use utoipa::ToSchema;

/// One server-sent event of `/api/events`, serialized as JSON.
#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum Notification {
    ProjectChange(ProjectChange),
}

/// A change of an open project. Changes carry the new data, so clients need
/// not refetch. `revision` increases with every edit of the project; a gap
/// means a missed change, after which a client should refetch the project.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProjectChange {
    pub project_id: ProjectId,
    pub revision: u64,
    /// Whether the project has edits not yet reflected in its model.
    pub dirty: bool,

    #[serde(flatten)]
    pub kind: ProjectChangeKind,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum ProjectChangeKind {
    Opened {
        project: ProjectSummary,
    },
    Closed,
    Saved,
    Name {
        name: String,
    },
    FrequencyRange {
        frequency_range: Interval<Frequency>,
    },
    Parameters {
        changes: ParameterChanges,
    },
    Layers {
        layers: Vec<LayerInfo>,
    },
    Model {
        model: Model,
    },
}

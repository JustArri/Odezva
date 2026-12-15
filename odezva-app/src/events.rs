use crate::api::projects::ProjectSummary;
use odezva_core::{
    data::{
        domain::DomainInfo,
        excitation::{ExcitationId, ExcitationInfo},
        field::ExprInfo,
        material::{MaterialId, MaterialInfo},
        model::Model,
        object::{ObjectId, ObjectInfo},
        output::{OutputId, OutputInfo},
        project::{ParameterChanges, ProjectId},
        setup::{SetupId, SetupInfo},
        signal::{SignalId, SignalInfo},
        units::{Interval, Units},
    },
    jobs::{Job, JobId, Progress},
};
use serde::Serialize;
use utoipa::ToSchema;

/// One server-sent event of `/api/events`, serialized as JSON.
// Sent once in an `Arc` to every subscriber, so variant sizes do not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum Notification {
    ProjectChange(ProjectChange),
    /// A job was queued or changed state; carries the full job.
    Job(Job),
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

/// A change of an open project. Changes carry the new data, so clients need
/// not refetch. `revision` increases with every edit of the project; a gap
/// means a missed change, after which a client should refetch the project.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProjectChange {
    pub project_id: ProjectId,
    pub revision: u64,

    /// Whether the project has edits not yet reflected in its model.
    pub dirty: bool,

    /// Whether the project differs from its saved file, or has none yet.
    pub unsaved: bool,

    /// The project's fingerprint after the change, to tell which jobs it
    /// made outdated.
    pub fingerprint: String,

    #[serde(flatten)]
    pub kind: ProjectChangeKind,
}

// Built once per edit and serialized at once, so variant sizes do not matter.
#[allow(clippy::large_enum_variant)]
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
    Units {
        units: Units,
    },
    FrequencyRange {
        frequency_range: Interval<ExprInfo>,
    },
    Parameters {
        changes: ParameterChanges,
    },
    /// Materials created or changed, with their full new state, and deleted.
    Materials {
        updated: Vec<MaterialInfo>,
        deleted: Vec<MaterialId>,
    },
    Domain {
        domain: DomainInfo,
    },
    /// Objects created or changed, with their full new state, and deleted.
    Objects {
        updated: Vec<ObjectInfo>,
        deleted: Vec<ObjectId>,
    },
    /// Signals created or changed, with their full new state, and deleted.
    Signals {
        updated: Vec<SignalInfo>,
        deleted: Vec<SignalId>,
    },
    /// Excitations created or changed, with their full new state, and
    /// deleted.
    Excitations {
        updated: Vec<ExcitationInfo>,
        deleted: Vec<ExcitationId>,
    },
    /// Outputs created or changed, with their full new state, and deleted.
    Outputs {
        updated: Vec<OutputInfo>,
        deleted: Vec<OutputId>,
    },
    /// Setups created or changed, with their full new state, and deleted.
    Setups {
        updated: Vec<SetupInfo>,
        deleted: Vec<SetupId>,
    },
    Model {
        model: Model,
    },
}

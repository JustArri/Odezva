use crate::api::projects::ProjectSummary;
use odezva_core::{
    data::{
        domain::DomainInfo,
        element::{ElementId, ElementInfo},
        excitation::{ExcitationId, ExcitationInfo},
        field::ExprInfo,
        mask::{MaskId, MaskInfo},
        material::{MaterialId, MaterialInfo},
        model::Model,
        node::{NodeId, NodeInfo},
        optimization::{OptimizationId, OptimizationInfo},
        output::{OutputId, OutputInfo},
        project::{ParameterChanges, ProjectId},
        setup::{SetupId, SetupInfo},
        signal::{SignalId, SignalInfo},
        sweep::{SweepId, SweepInfo},
        table::TableInfo,
        units::{Interval, Units},
    },
    expressions::TableId,
};
use serde::Serialize;
use utoipa::ToSchema;

/// One server-sent event of the editor's `/api/events`, serialized as JSON.
// Built once per change and shared, so variant sizes do not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum Notification {
    ProjectChange(ProjectChange),

    /// Saved projects or folders were added, moved, renamed or deleted.
    SavedProjects,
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
        /// Whether fields were rewritten to keep their values; the event
        /// does not carry them.
        rescaled: bool,
    },
    FrequenciesOfInterest {
        frequencies_of_interest: Interval<ExprInfo>,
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
    /// The geometry tree's nodes: every node with its full new state,
    /// since an edit can move its siblings' indexes and its contents'
    /// paths, and those deleted.
    Geometry {
        updated: Vec<NodeInfo>,
        deleted: Vec<NodeId>,
    },
    /// Lumped elements created or changed, with their full new state, and
    /// deleted.
    Elements {
        updated: Vec<ElementInfo>,
        deleted: Vec<ElementId>,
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
    /// Masks created or changed, with their full new state, and deleted.
    Masks {
        updated: Vec<MaskInfo>,
        deleted: Vec<MaskId>,
    },
    /// Tables created or changed, with their full new state, and deleted.
    /// A parameter edit can change their cells' values too: clients
    /// refetch them on `Parameters`.
    Tables {
        updated: Vec<TableInfo>,
        deleted: Vec<TableId>,
    },
    /// Sweeps created or changed, with their full new state, and deleted.
    Sweeps {
        updated: Vec<SweepInfo>,
        deleted: Vec<SweepId>,
    },
    /// Optimizations created or changed, with their full new state, and
    /// deleted.
    Optimizations {
        updated: Vec<OptimizationInfo>,
        deleted: Vec<OptimizationId>,
    },
    /// The part models after one was set or removed, all of them.
    PartModels {
        part_models: Vec<odezva_core::data::part_model::PartModelInfo>,
    },
    /// The footprint files after one was kept or removed, all of them.
    Footprints {
        footprints: Vec<odezva_core::data::footprints::FootprintInfo>,
    },
    Model {
        model: Model,
    },
}

//! A project definition: what the user edits and what gets saved.
//!
//! Every edit goes through a [`Project`] method, which keeps the expression
//! Engine evaluated, bumps the edit revision and marks the computed [`Model`]
//! dirty when the edit affects it. The model itself is only rebuilt by
//! [`Project::update_model`].

use crate::{
    Real,
    data::{
        anchors::{Placing, Spot},
        board::{
            self, BoardFile, BoardFiles, BoardImport, BoardImported, BoardReimport, BoardText,
        },
        domain::{Dimension, Domain, DomainInfo, DomainPatch},
        element::{ElementId, ElementInfo, ElementInput, ElementPatch, Elements},
        excitation::{ExcitationId, ExcitationInfo, ExcitationInput, ExcitationPatch, Excitations},
        field::{ExprField, ExprInfo, FieldError, FieldSpec, Quantity},
        geometry::{Anchor, Point},
        mask::{Mask, MaskId, MaskInfo, MaskPatch, Masks},
        material::{MaterialId, MaterialInfo, MaterialInput, MaterialPatch, Materials},
        mesh::{self, MeshData, MeshFile, MeshFiles, MeshImport, MeshImported, MeshReimport},
        model::Model,
        node::{
            GeometryEdit, NodeCopies, NodeId, NodeInfo, NodeInput, NodeKind, NodePatch, NodeRef,
            NodeTree, Nodes, TagInfo, check_tag,
        },
        object::{ObjectInput, ObjectPatch},
        optimization::{
            Optimization, OptimizationId, OptimizationInfo, OptimizationPatch, Optimizations,
        },
        order::Order,
        output::{OutputId, OutputInfo, OutputInput, OutputKind, OutputPatch, Outputs},
        part_model::{
            PartData, PartModel, PartModelInfo, PartModelInput, PartModelPatch, PartModels,
            PartState, PartStateInfo, PartStateInput, read_spice_diode, read_touchstone,
        },
        placing::{AnchorPoint, End, end_of},
        setup::{SetupId, SetupInfo, SetupInput, SetupPatch, Setups, SolverSetup, Switchable},
        signal::{SignalId, SignalInfo, SignalInput, SignalPatch, Signals},
        sweep::{Sweep, SweepId, SweepInfo, SweepPatch, Sweeps},
        table::{TableInfo, TableInput, TablePatch},
        units::{Interval, Units},
    },
    expressions::{
        ExpressionId, ParameterId, TableId,
        engine::{ChangeSet, Engine, EngineError, ExpressionErrorKind, ExpressionValue, TableEdit},
        numeric::check_key_column,
    },
};
use odezva_migrations_derive::Migrations;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use std::collections::{BTreeMap, HashSet};

pub static FREQUENCY_START: FieldSpec =
    FieldSpec::constant("start", Quantity::Frequency).non_negative();
pub static FREQUENCY_END: FieldSpec = FieldSpec::constant("end", Quantity::Frequency);

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProjectId(uuid::Uuid);

impl ProjectId {
    pub fn random() -> Self {
        Self(uuid::Uuid::new_v4())
    }
}

impl From<uuid::Uuid> for ProjectId {
    fn from(value: uuid::Uuid) -> Self {
        ProjectId(value)
    }
}

impl std::fmt::Display for ProjectId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    #[error("project name must not be empty")]
    EmptyName,

    #[error("parameter {0} not found")]
    ParameterNotFound(ParameterId),

    #[error("material {0} not found")]
    MaterialNotFound(MaterialId),

    #[error("geometry node {0} not found")]
    NodeNotFound(NodeId),

    /// A request refers to a geometry node that does not exist.
    #[error("there is no geometry node {0}")]
    UnknownNode(NodeRef),

    #[error("{0}")]
    InvalidNode(String),

    #[error("part model: {0}")]
    InvalidPartModel(String),

    #[error("there is no model of part number '{0}'")]
    PartModelNotFound(String),

    #[error("footprint file: {0}")]
    InvalidFootprint(String),

    #[error("there is no footprint '{0}' in the project")]
    FootprintNotFound(String),

    /// A point's anchor, a parent or a gap that cannot be.
    #[error("{0}")]
    InvalidAnchor(String),

    #[error("signal {0} not found")]
    SignalNotFound(SignalId),

    #[error("excitation {0} not found")]
    ExcitationNotFound(ExcitationId),

    #[error("element {0} not found")]
    ElementNotFound(ElementId),

    #[error("output {0} not found")]
    OutputNotFound(OutputId),

    #[error("setup {0} not found")]
    SetupNotFound(SetupId),

    /// A request refers to an excitation that does not exist.
    #[error("there is no excitation {0}")]
    UnknownExcitation(ExcitationId),

    /// A request refers to a signal that does not exist.
    #[error("there is no signal {0}")]
    UnknownSignal(SignalId),

    /// A request refers to a material that does not exist.
    #[error("there is no material {0}")]
    UnknownMaterial(MaterialId),

    /// Deleting an entity that others refer to; `users` lists them.
    #[error("{entity} is used by {}", .users.join(", "))]
    InUse { entity: String, users: Vec<String> },

    /// Deleting a parameter that fields or other parameters use, without
    /// putting its value in their place.
    #[error(
        "parameter '{name}' is used by {}; delete it with inline to put its value in their place",
        .users.join(", ")
    )]
    ParameterUsed { name: String, users: Vec<String> },

    #[error("{entity} is built in and cannot be {action}")]
    Builtin {
        entity: String,
        action: &'static str,
    },

    #[error("{0} name must not be empty")]
    EmptyEntityName(&'static str),

    #[error("the name '{name}' is already used by another {collection}")]
    DuplicateName {
        collection: &'static str,
        name: String,
    },

    #[error("{0}")]
    InvalidSetup(String),

    #[error("sweep {0} not found")]
    SweepNotFound(SweepId),

    #[error("{0}")]
    InvalidSweep(String),

    #[error("mask {0} not found")]
    MaskNotFound(MaskId),

    #[error("table {0} not found")]
    TableNotFound(TableId),

    /// Deleting a table that expressions read.
    #[error("table '{name}' is used by {}", .users.join(", "))]
    TableUsed { name: String, users: Vec<String> },

    #[error("{0}")]
    InvalidMask(String),

    #[error("optimization {0} not found")]
    OptimizationNotFound(OptimizationId),

    #[error("{0}")]
    InvalidOptimization(String),

    #[error("{0}")]
    DimensionMismatch(String),

    #[error("{0}")]
    InvalidExcitation(String),

    #[error("{0}")]
    InvalidElement(String),

    #[error("{0}")]
    InvalidShape(String),

    #[error(transparent)]
    Field(#[from] FieldError),

    #[error(transparent)]
    Engine(#[from] EngineError),
}

/// What fills a point of the geometry.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PointContent {
    /// The object or boolean in front there; none in the background.
    pub node: Option<NodeId>,
    pub path: Option<String>,
    pub material: MaterialId,
    pub material_name: String,
}

/// A parameter as clients see it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParameterInfo {
    pub id: ParameterId,
    pub name: String,
    pub description: String,
    pub expression: String,
    pub value: ExpressionValue,
}

/// Fields to change on a parameter; absent fields are kept.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParameterUpdate {
    pub name: Option<String>,
    pub description: Option<String>,
    pub expression: Option<String>,
}

/// Parameters affected by an edit: created, edited, or whose value may have
/// changed through their dependencies.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ParameterChanges {
    pub updated: Vec<ParameterInfo>,
    pub deleted: Vec<ParameterId>,
    /// The expressions a deletion put the parameter's value in: creating
    /// the parameter again with them as `restore` puts it back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inlined: Vec<InlinedExpression>,
}

/// An expression a parameter's value was put in, as it was and is.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InlinedExpression {
    pub expression: ExpressionId,
    pub before: String,
    pub after: String,
}

/// An open project: its saved definition plus editing state.
#[derive(Debug)]
pub struct Project {
    definition: ProjectDefinition,

    /// Increases with every edit, so clients can tell whether they missed one.
    revision: u64,
    dirty: bool,
    model: Option<Model>,
    saved_fingerprint: Option<String>,
}

/// What a project file stores. Saved files carry a `version` field; loading an
/// older version migrates it (see `book/src/design/project-model.md`, "Saved files").
///
/// Until the first release the format stays at version 1 and changes in place.
/// After it, to change this format: bump `version`, freeze the previous layout
/// as `ProjectDefinitionV{n}` (including any nested types that change) and
/// implement `From<ProjectDefinitionV{n}> for ProjectDefinitionV{n + 1}`.
#[derive(Debug, Clone, Migrations)]
#[cfg_attr(feature = "openapi", migrations(version = 1, version_type = u32))]
#[cfg_attr(
    not(feature = "openapi"),
    migrations(version = 1, version_type = u32, schema = false)
)]
#[cfg_attr(feature = "openapi", schema(as = Project))]
pub struct ProjectDefinition {
    pub(crate) name: String,

    /// When the project was created; missing in files written without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) created: Option<chrono::DateTime<chrono::Utc>>,

    pub(crate) units: Units,
    /// In the project's frequency unit.
    pub(crate) frequencies_of_interest: Interval<ExprField>,
    pub(crate) expressions: Engine,
    pub(crate) materials: Materials,
    pub(crate) domain: Domain,
    /// The geometry tree's nodes.
    pub(crate) geometry: Nodes,
    /// The geometry tree's order, as its list shows it: the last in front.
    #[serde(default, skip_serializing_if = "Order::is_empty")]
    pub(crate) order: Order,
    /// Lumped elements.
    #[serde(default)]
    pub(crate) elements: Elements,
    pub(crate) signals: Signals,
    pub(crate) excitations: Excitations,
    pub(crate) outputs: Outputs,
    pub(crate) setups: Setups,
    /// Grids of cell states that masked arrays read.
    #[serde(default, skip_serializing_if = "Masks::is_empty")]
    pub(crate) masks: Masks,
    /// Parameter sweeps, each running a setup at several points.
    #[serde(default, skip_serializing_if = "Sweeps::is_empty")]
    pub(crate) sweeps: Sweeps,
    /// Optimizations, each seeking parameter values that meet goals.
    #[serde(default, skip_serializing_if = "Optimizations::is_empty")]
    pub(crate) optimizations: Optimizations,
    /// The KiCad board files board nodes use, by their hash.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) boards: BoardFiles,
    /// The triangle meshes mesh nodes use, by their hash.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) meshes: MeshFiles,
    /// Networks makers measured, by part number, that elements run as.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) part_models: PartModels,
    /// Footprint files drawn boards' parts take pads from, by the name
    /// their footprint gives.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) footprints: crate::data::footprints::FootprintFiles,

    #[serde(default)]
    pub(crate) next_ids: NextIds,
}

/// The id each collection gives its next entity. Saved, so that a deleted
/// entity's id stays unused after the project is reopened.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NextIds {
    #[serde(skip_serializing_if = "is_zero")]
    pub materials: usize,

    #[serde(skip_serializing_if = "is_zero")]
    pub geometry: usize,

    #[serde(skip_serializing_if = "is_zero")]
    pub elements: usize,

    #[serde(skip_serializing_if = "is_zero")]
    pub signals: usize,

    #[serde(skip_serializing_if = "is_zero")]
    pub excitations: usize,

    #[serde(skip_serializing_if = "is_zero")]
    pub outputs: usize,

    #[serde(skip_serializing_if = "is_zero")]
    pub setups: usize,

    #[serde(skip_serializing_if = "is_zero")]
    pub sweeps: usize,

    #[serde(skip_serializing_if = "is_zero")]
    pub optimizations: usize,

    #[serde(skip_serializing_if = "is_zero")]
    pub masks: usize,
}

/// What switching a tag changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagChanges {
    pub nodes: Vec<NodeId>,
    pub elements: Vec<ElementId>,
    pub excitations: Vec<ExcitationId>,
    pub outputs: Vec<OutputId>,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

/// Every geometry node's parent.
fn parents(nodes: &Nodes) -> impl Fn(NodeId) -> Option<NodeId> + '_ {
    move |node| nodes.parent(node)
}

/// A part model as clients see it.
fn part_model_info(number: &str, model: &PartModel, elements: &Elements) -> PartModelInfo {
    let band = |network: &crate::data::part_model::Network| {
        [
            network.frequencies[0],
            *network.frequencies.last().expect("two at least"),
        ]
    };
    let mut info = PartModelInfo {
        part_number: number.to_owned(),
        file_name: model.file_name.clone(),
        ports: None,
        band: None,
        diode: None,
        measured: None,
        problem: None,
        pads: model.pads.clone(),
        reference: model.reference.clone(),
        states: std::iter::once((model.state.as_deref(), &model.file_name, &model.data))
            .chain(
                model
                    .states
                    .iter()
                    .map(|state| (Some(state.name.as_str()), &state.file_name, &state.data)),
            )
            .filter_map(|(name, file_name, data)| match (name, data) {
                (Some(name), PartData::Network(network)) => Some(PartStateInfo {
                    name: name.to_owned(),
                    file_name: file_name.clone(),
                    band: band(network),
                }),
                _ => None,
            })
            .collect(),
        elements: elements
            .iter()
            .filter(|(_, element)| element.model() == Some(number))
            .map(|(_, element)| element.name().to_owned())
            .collect(),
    };
    match &model.data {
        PartData::Network(network) => {
            // A network of a port per pad is no two-pad part.
            match network.element_block() {
                Ok((_, measured)) => info.measured = Some(measured),
                Err(_) if !model.pads.is_empty() => {}
                Err(_) if network.ports > 2 => {
                    info.problem = Some(format!(
                        "it has {} ports: give it the pad of each port",
                        network.ports
                    ));
                }
                Err(problem) => info.problem = Some(problem),
            }
            info.ports = Some(network.ports);
            info.band = Some(band(network));
        }
        PartData::Diode(diode) => info.diode = Some(diode.clone()),
    }
    info
}

impl ProjectDefinition {
    fn geometry_tags(&self) -> Vec<TagInfo> {
        let mut tags: BTreeMap<String, TagInfo> = BTreeMap::new();
        for id in self.geometry.ids() {
            let node = self.geometry.get(id).expect("listed");
            for tag in node.tags() {
                tags.entry(tag.clone())
                    .or_insert_with(|| TagInfo::new(tag))
                    .nodes
                    .push(id);
            }
        }
        for load in self.loads() {
            for tag in &load.tags {
                let info = tags.entry(tag.clone()).or_insert_with(|| TagInfo::new(tag));
                match load.entity {
                    Switchable::Element(id) => info.elements.push(id),
                    Switchable::Excitation(id) => info.excitations.push(id),
                    Switchable::Output(id) => info.outputs.push(id),
                    Switchable::Node(_) => {}
                }
            }
        }
        tags.into_values().collect()
    }

    /// The nodes of `tag`.
    fn tagged(&self, tag: &str) -> Vec<NodeId> {
        self.geometry.tagged(tag)
    }

    fn set_tag_enabled(&mut self, tag: &str, enabled: bool) -> Result<TagChanges, ProjectError> {
        check_tag(tag)?;
        let carried = self.geometry.ids().into_iter().any(|id| {
            self.geometry
                .get(id)
                .is_some_and(|node| node.tags().iter().any(|own| own == tag))
        });
        let loads: Vec<_> = self
            .loads()
            .into_iter()
            .filter(|load| load.tags.iter().any(|own| own == tag))
            .collect();
        if !carried && loads.is_empty() {
            return Err(ProjectError::InvalidNode(format!(
                "nothing has the tag '{tag}'"
            )));
        }
        let mut changes = TagChanges {
            nodes: self.geometry.set_enabled(tag, enabled),
            ..TagChanges::default()
        };
        changes.nodes.sort();
        for load in loads.into_iter().filter(|load| load.enabled != enabled) {
            match load.entity {
                Switchable::Element(id) => {
                    self.elements
                        .items
                        .get_mut(id)
                        .expect("listed")
                        .placing_mut()
                        .enabled = enabled;
                    changes.elements.push(id);
                }
                Switchable::Excitation(id) => {
                    self.excitations
                        .items
                        .get_mut(id)
                        .expect("listed")
                        .placing_mut()
                        .enabled = enabled;
                    changes.excitations.push(id);
                }
                Switchable::Output(id) => {
                    self.outputs
                        .items
                        .get_mut(id)
                        .expect("listed")
                        .placing_mut()
                        .enabled = enabled;
                    changes.outputs.push(id);
                }
                Switchable::Node(_) => {}
            }
        }
        Ok(changes)
    }

    /// The collections' counters as they stand.
    fn counted_next_ids(&self) -> NextIds {
        NextIds {
            materials: self.materials.items.next_id(),
            geometry: self.geometry.items.next_id(),
            elements: self.elements.items.next_id(),
            signals: self.signals.items.next_id(),
            excitations: self.excitations.items.next_id(),
            outputs: self.outputs.items.next_id(),
            setups: self.setups.items.next_id(),
            sweeps: self.sweeps.items.next_id(),
            optimizations: self.optimizations.items.next_id(),
            masks: self.masks.items.next_id(),
        }
    }

    /// Continues the collections' counters from the loaded ones.
    fn resume_next_ids(&mut self) -> Result<(), String> {
        let next = self.next_ids;
        self.materials.items.resume_from(next.materials)?;
        self.geometry.items.resume_from(next.geometry)?;
        self.elements.items.resume_from(next.elements)?;
        self.signals.items.resume_from(next.signals)?;
        self.excitations.items.resume_from(next.excitations)?;
        self.outputs.items.resume_from(next.outputs)?;
        self.setups.items.resume_from(next.setups)?;
        self.sweeps.items.resume_from(next.sweeps)?;
        self.optimizations.items.resume_from(next.optimizations)?;
        self.masks.items.resume_from(next.masks)?;
        self.next_ids = self.counted_next_ids();
        Ok(())
    }

    /// Whether `name` is a parameter's or a mask's: a value sweeps and
    /// optimizations may vary.
    pub(crate) fn has_value_name(&self, name: &str) -> bool {
        self.expressions.parameter_id(name).is_some() || self.masks.by_name(name).is_some()
    }

    /// Whether the entity a setup may leave out exists.
    pub(crate) fn contains(&self, entity: Switchable) -> bool {
        match entity {
            Switchable::Node(id) => self.geometry.contains(id),
            Switchable::Element(id) => self.elements.get(id).is_some(),
            Switchable::Excitation(id) => self.excitations.get(id).is_some(),
            Switchable::Output(id) => self.outputs.get(id).is_some(),
        }
    }

    fn node_index(&self, node: NodeId) -> usize {
        self.order.index(node, parents(&self.geometry))
    }

    /// Puts a node among its parent's children at `index`, last without one.
    fn place(&mut self, node: NodeId, parent: Option<NodeId>, index: Option<usize>) {
        self.order
            .insert(node, parent, index, parents(&self.geometry));
    }

    /// The children of `parent` (none: the top) in the tree's order.
    pub(crate) fn children(&self, parent: Option<NodeId>) -> Vec<NodeId> {
        self.order.children(parent, parents(&self.geometry))
    }

    fn check_material(&self, material: Option<MaterialId>) -> Result<(), ProjectError> {
        match material {
            Some(id) if !self.materials.contains(id) => Err(ProjectError::UnknownMaterial(id)),
            _ => Ok(()),
        }
    }

    /// Checks a node kind's materials and, for a board, its file.
    fn check_kind<F>(&self, kind: &NodeKind<F>) -> Result<(), ProjectError> {
        for material in kind.materials() {
            self.check_material(Some(material))?;
        }
        match kind {
            NodeKind::Board {
                source: Some(source),
                outline,
                clearance,
            } => {
                if outline.is_some() {
                    return Err(ProjectError::InvalidNode(
                        "a board has its file or an outline, not both: a KiCad board's \
                         outline is its file's"
                            .into(),
                    ));
                }
                if clearance.is_some() {
                    return Err(ProjectError::InvalidNode(
                        "a KiCad board keeps the clearances checked there: `clearance` is \
                         for a drawn board"
                            .into(),
                    ));
                }
                if !self.boards.contains_key(source) {
                    return Err(ProjectError::InvalidNode(format!(
                        "the project has no board file '{source}': import the board instead"
                    )));
                }
            }
            NodeKind::Board {
                source: None,
                outline: None,
                ..
            } => {
                return Err(ProjectError::InvalidNode(
                    "a board needs `outline`, a plane shape in x and y, to be drawn here; \
                     a KiCad board is imported"
                        .into(),
                ));
            }
            _ => {}
        }
        if let NodeKind::Mesh { source, .. } = kind
            && !self.meshes.contains_key(source)
        {
            return Err(ProjectError::InvalidNode(format!(
                "the project has no mesh '{source}': import the mesh instead"
            )));
        }
        Ok(())
    }

    /// The triangles of mesh node `id`.
    pub(crate) fn mesh_of(&self, id: NodeId) -> Result<&MeshFile, String> {
        let node = self
            .geometry
            .get(id)
            .ok_or_else(|| format!("there is no node {id}"))?;
        let NodeKind::Mesh { source, .. } = node.kind() else {
            return Err(format!(
                "'{}' is a {}, not a mesh",
                self.geometry.path(id),
                node.kind().name()
            ));
        };
        self.meshes
            .get(source)
            .ok_or_else(|| format!("mesh '{}' has lost its triangles", self.geometry.path(id)))
    }

    /// Keeps an STL file's triangles; refused when it does not read.
    fn store_mesh(
        &mut self,
        name: &str,
        content: &mesh::MeshContent,
    ) -> Result<(String, Vec<String>), ProjectError> {
        let invalid =
            |error: String| ProjectError::InvalidNode(format!("mesh file '{name}': {error}"));
        let (triangles, mut notes) =
            mesh::read_stl(&content.bytes().map_err(invalid)?).map_err(invalid)?;
        notes.extend(triangles.defects().notes());
        let key = triangles.hash();
        self.meshes.insert(
            key.clone(),
            MeshFile {
                name: name.to_owned(),
                mesh: MeshData(std::sync::Arc::new(triangles)),
            },
        );
        Ok((key, notes))
    }

    /// Imports an STL file as a new mesh node.
    fn import_mesh(&mut self, input: MeshImport) -> Result<MeshImported, ProjectError> {
        let (source, notes) = self.store_mesh(&input.file_name, &input.content)?;
        let material = match input.material {
            Some(material) => material,
            None => self
                .materials
                .find_builtin(crate::data::material::BuiltinMaterial::Pec)
                .ok_or_else(|| ProjectError::InvalidNode("the project has no PEC".into()))?,
        };
        let mut node = NodeInput::new(
            input.name,
            NodeKind::Mesh {
                source,
                material,
                scale: input.scale,
            },
        );
        node.parent = input.parent;
        let id = self.create_node(node, None)?;
        Ok(MeshImported { node: id, notes })
    }

    /// Replaces mesh node `id`'s triangles, keeping its settings.
    fn reimport_mesh(
        &mut self,
        id: NodeId,
        input: MeshReimport,
    ) -> Result<MeshImported, ProjectError> {
        if !matches!(
            self.geometry.get(id).map(|node| node.kind()),
            Some(NodeKind::Mesh { .. })
        ) {
            return Err(ProjectError::InvalidNode(format!(
                "'{}' is not a mesh",
                self.geometry.path(id)
            )));
        }
        let (source, notes) = self.store_mesh(&input.file_name, &input.content)?;
        if let NodeKind::Mesh {
            source: own_source, ..
        } = self.geometry.get_mut(id).expect("checked").kind_mut()
        {
            *own_source = source;
        }
        Ok(MeshImported { node: id, notes })
    }

    /// The board file of board node `id`, read.
    pub(crate) fn board_of(
        &self,
        id: NodeId,
    ) -> Result<std::sync::Arc<crate::data::kicad::Board>, String> {
        let node = self
            .geometry
            .get(id)
            .ok_or_else(|| format!("there is no node {id}"))?;
        let NodeKind::Board {
            source: Some(source),
            ..
        } = node.kind()
        else {
            if crate::data::drawn_board::is_drawn(node.kind()) {
                return Err(format!(
                    "'{}' is a drawn board, with no file",
                    self.geometry.path(id)
                ));
            }
            return Err(format!(
                "'{}' is a {}, not a board",
                self.geometry.path(id),
                node.kind().name()
            ));
        };
        let file = self
            .boards
            .get(source)
            .ok_or_else(|| format!("board '{}' has lost its file", self.geometry.path(id)))?;
        let board = board::read(file)
            .map_err(|error| format!("board '{}': {error}", self.geometry.path(id)))?;
        let stackup: BTreeMap<&str, _> = self
            .children(Some(id))
            .into_iter()
            .filter_map(|child| {
                let node = self.geometry.get(child)?;
                match node.kind() {
                    NodeKind::BoardLayer {
                        thickness: Some(thickness),
                        ..
                    } => Some((node.name(), thickness)),
                    _ => None,
                }
            })
            .collect();
        if stackup.is_empty() {
            return Ok(board);
        }
        // The layers' thicknesses, mm, where their fields give them; a
        // field without a value keeps the file's, and the model reports it.
        let mm = self.units.si_factor(Quantity::Length) / 1e-3;
        let thickness = |layer: &str| {
            let field = stackup.get(layer)?;
            match field
                .info(&crate::data::node::LAYER_THICKNESS, &self.expressions)
                .value
            {
                ExpressionValue::Value { value } if value.is_finite() && value > 0.0 => {
                    Some(value * mm)
                }
                _ => None,
            }
        };
        let mut board = (*board).clone();
        for layer in &mut board.stack {
            match layer {
                crate::data::kicad::Layer::Copper { name, thickness: t } => {
                    if let Some(value) = thickness(name) {
                        *t = Some(value);
                    }
                }
                crate::data::kicad::Layer::Dielectric {
                    name, thickness: t, ..
                } => {
                    if let Some(value) = thickness(name) {
                        *t = value;
                    }
                }
            }
        }
        Ok(std::sync::Arc::new(board))
    }

    /// Sets board parameter `name` to `value`, in project units: creates
    /// it, or updates one that still holds a plain number; one made an
    /// expression of is kept, with a note. Answers its name.
    fn board_parameter(
        &mut self,
        name: &str,
        value: Real,
        description: &str,
        notes: &mut Vec<String>,
    ) -> Result<String, ProjectError> {
        let text = tidy(value);
        match self.expressions.parameter_id(name) {
            None => {
                self.expressions
                    .create_parameter(name.to_owned(), description.to_owned(), text)?;
            }
            Some(id) => {
                let expression_id = self
                    .expressions
                    .parameter(id)
                    .expect("found")
                    .expression_id();
                let source = self
                    .expressions
                    .expression(expression_id)
                    .expect("a parameter's expression")
                    .source()
                    .trim()
                    .to_owned();
                match source.parse::<Real>() {
                    Ok(old) if tidy(old) != text => {
                        self.expressions.set_expression(expression_id, text)?;
                    }
                    Ok(_) => {}
                    Err(_) => notes.push(format!(
                        "parameter '{name}' is an expression, so it kept it rather than the board's {text}"
                    )),
                }
            }
        }
        Ok(name.to_owned())
    }

    /// The board parameter a field names, when its whole expression is a
    /// parameter's name that starts with `prefix`, such as `pcb_h_`.
    fn own_parameter(&self, source: &str, prefix: &str) -> Option<String> {
        let source = source.trim();
        (source.starts_with(prefix) && self.expressions.parameter_id(source).is_some())
            .then(|| source.to_owned())
    }

    /// `base`, or `base_2` and on when a parameter has that name: a second
    /// board's parameters are its own.
    fn fresh_parameter(&self, base: &str) -> String {
        let mut name = base.to_owned();
        let mut n = 1;
        while self.expressions.parameter_id(&name).is_some() {
            n += 1;
            name = format!("{base}_{n}");
        }
        name
    }

    /// Deletes the board parameters a re-import stopped using; one that
    /// something else uses stays, noted.
    fn drop_board_parameters(
        &mut self,
        names: Vec<String>,
        notes: &mut Vec<String>,
    ) -> Result<(), ProjectError> {
        for name in names {
            let Some(id) = self.expressions.parameter_id(&name) else {
                continue;
            };
            if self.expressions.references_to(id).is_empty() {
                self.expressions.delete_parameter(id)?;
            } else {
                notes.push(format!("parameter '{name}' is used elsewhere, so it stays"));
            }
        }
        Ok(())
    }

    /// The board's stackup with parameters: each layer's thickness as
    /// `pcb_h_<layer>` for a dielectric and `pcb_t_<layer>` for copper.
    /// `keep` is the stackup before, by layer. Parameters of the kinds
    /// `choice` asks for are added where missing; of those it leaves out,
    /// removed, their names put in `removed`, the layer then of the file's
    /// thickness; without a choice, those there follow the file. A layer
    /// of the user's own expression keeps it.
    fn stackup_parameters(
        &mut self,
        board: &crate::data::kicad::Board,
        keep: &BTreeMap<String, String>,
        choice: Option<board::BoardParameters>,
        notes: &mut Vec<String>,
        removed: &mut Vec<String>,
    ) -> Result<BTreeMap<String, String>, ProjectError> {
        use crate::data::kicad::Layer;
        let per_mm = 1e-3 / self.units.si_factor(Quantity::Length);
        let mut stackup = BTreeMap::new();
        for layer in &board.stack {
            let (name, prefix, thickness, what, wanted) = match layer {
                Layer::Copper {
                    name,
                    thickness: Some(thickness),
                } => (
                    name,
                    "pcb_t_",
                    *thickness,
                    "copper thickness",
                    choice.map(|c| c.copper),
                ),
                Layer::Copper { .. } => continue,
                Layer::Dielectric {
                    name, thickness, ..
                } => (
                    name,
                    "pcb_h_",
                    *thickness,
                    "thickness",
                    choice.map(|c| c.thickness),
                ),
            };
            let value = thickness * per_mm;
            let parameter = match keep.get(name) {
                Some(source) => match self.own_parameter(source, prefix) {
                    Some(parameter) if wanted == Some(false) => {
                        removed.push(parameter);
                        continue;
                    }
                    Some(parameter) => parameter,
                    None => {
                        stackup.insert(name.clone(), source.clone());
                        continue;
                    }
                },
                None if wanted == Some(true) => {
                    self.fresh_parameter(&format!("{prefix}{}", slug(name)))
                }
                None => continue,
            };
            let description = format!("Board layer {name}: {what}, from the board file");
            let parameter = self.board_parameter(&parameter, value, &description, notes)?;
            stackup.insert(name.clone(), parameter);
        }
        Ok(stackup)
    }

    /// Keeps a board file, read; refused when it does not read.
    fn store_board(
        &mut self,
        name: &str,
        content: String,
    ) -> Result<(String, std::sync::Arc<crate::data::kicad::Board>), ProjectError> {
        let file = BoardFile {
            name: name.to_owned(),
            content: BoardText(content.into()),
        };
        let board = board::read(&file)
            .map_err(|error| ProjectError::InvalidNode(format!("board file '{name}': {error}")))?;
        let key = board::hash(&file.content.0);
        self.boards.insert(key.clone(), file);
        Ok((key, board))
    }

    /// Each dielectric layer's material: `keep`'s where it names one that
    /// exists, else a project material of the stackup's material name and
    /// values, else a new one.
    ///
    /// With `choice`, a new material takes εr and tan δ from parameters
    /// `pcb_er_<material>` and `pcb_tand_<material>`, and a kept one gains
    /// them; without, a kept one's are removed, their names put in
    /// `removed`, the material then of the file's values. With no choice,
    /// a kept one's follow the file.
    fn dielectric_materials(
        &mut self,
        board: &crate::data::kicad::Board,
        keep: &BTreeMap<String, MaterialId>,
        choice: Option<bool>,
        notes: &mut Vec<String>,
        removed: &mut Vec<String>,
    ) -> Result<BTreeMap<String, MaterialId>, ProjectError> {
        use crate::data::material::{MaterialKind, NormalMaterial, loss_tangent::LossTangent};
        let mut chosen = BTreeMap::new();
        // The materials this import made, by name and values.
        let mut made: BTreeMap<(String, String, String), MaterialId> = BTreeMap::new();
        for layer in &board.stack {
            let crate::data::kicad::Layer::Dielectric {
                name,
                material,
                epsilon_r,
                loss_tangent,
                ..
            } = layer
            else {
                continue;
            };
            let descriptions = [
                format!("Board dielectric {material}: εr, from the board file"),
                format!("Board dielectric {material}: tan δ at 1 GHz, from the board file"),
            ];
            if let Some(&id) = keep.get(name)
                && self.materials.contains(id)
            {
                let MaterialKind::Normal(normal) = self.materials.get(id).expect("kept").kind()
                else {
                    chosen.insert(name.clone(), id);
                    continue;
                };
                let fields = [
                    Some((normal.epsilon_r, "pcb_er_", *epsilon_r)),
                    normal
                        .loss_tangent
                        .as_ref()
                        .map(|tangent| (tangent.tan_delta, "pcb_tand_", *loss_tangent)),
                ];
                for ((field, prefix, value), description) in
                    fields.into_iter().flatten().zip(&descriptions)
                {
                    let source = field.source(&self.expressions).to_owned();
                    match (self.own_parameter(&source, prefix), choice) {
                        (Some(parameter), Some(false)) => {
                            self.expressions
                                .set_expression(field.expression_id(), tidy(value))?;
                            removed.push(parameter);
                        }
                        (Some(parameter), _) => {
                            self.board_parameter(&parameter, value, description, notes)?;
                        }
                        // A number from the file, not the user's expression.
                        (None, Some(true)) if source.trim().parse::<Real>().is_ok() => {
                            let parameter =
                                self.fresh_parameter(&format!("{prefix}{}", slug(material)));
                            self.board_parameter(&parameter, value, description, notes)?;
                            self.expressions
                                .set_expression(field.expression_id(), parameter)?;
                        }
                        (None, _) => {}
                    }
                }
                chosen.insert(name.clone(), id);
                continue;
            }
            // Named by the stackup's material alone, `FR4`, so the name
            // stays true when its parameters change; `FR4 2` for another
            // FR4 of other values.
            let base = match material.trim() {
                "" => "Dielectric",
                material => material,
            };
            let key = (base.to_owned(), tidy(*epsilon_r), tidy(*loss_tangent));
            let found = made
                .get(&key)
                .copied()
                .or_else(|| self.matching_dielectric(base, *epsilon_r, *loss_tangent));
            let id = match found {
                Some(id) => id,
                None => {
                    // KiCad gives no frequency for its loss tangents: 1 GHz.
                    let ghz = 1e9 / self.units.si_factor(Quantity::Frequency);
                    let (epsilon_r, tan_delta) = if choice == Some(true) {
                        let er = self.fresh_parameter(&format!("pcb_er_{}", slug(material)));
                        let er = self.board_parameter(&er, *epsilon_r, &descriptions[0], notes)?;
                        let tand = self.fresh_parameter(&format!("pcb_tand_{}", slug(material)));
                        let tand =
                            self.board_parameter(&tand, *loss_tangent, &descriptions[1], notes)?;
                        (er, Some(tand))
                    } else {
                        let tan_delta = (*loss_tangent > 0.0).then(|| tidy(*loss_tangent));
                        (tidy(*epsilon_r), tan_delta)
                    };
                    let input = MaterialInput {
                        name: self.fresh_material_name(base),
                        preview_color: None,
                        kind: MaterialKind::Normal(NormalMaterial {
                            epsilon_r,
                            mu_r: "1".into(),
                            sigma: "0".into(),
                            sigma_m: "0".into(),
                            electric_dispersion: Vec::new(),
                            magnetic_dispersion: Vec::new(),
                            loss_tangent: tan_delta.map(|tan_delta| LossTangent {
                                tan_delta,
                                frequency: ghz.to_string(),
                            }),
                            magnetic_loss_tangent: None,
                            dispersion_table: None,
                            magnetic_dispersion_table: None,
                            anisotropy: None,
                            nonlinear: None,
                            ferrite: None,
                        }),
                    };
                    let id = self.materials.create(input, &mut self.expressions)?.0;
                    made.insert(key, id);
                    id
                }
            };
            chosen.insert(name.clone(), id);
        }
        Ok(chosen)
    }

    /// A project material named `base` or `base 2` and on that has a
    /// dielectric's values: εr and tan δ, none when it is 0.
    fn matching_dielectric(
        &self,
        base: &str,
        epsilon_r: Real,
        loss_tangent: Real,
    ) -> Option<MaterialId> {
        use crate::data::material::MaterialKind;
        let value = |field: crate::data::field::ExprField| {
            self.expressions
                .expression(field.expression_id())
                .and_then(|expression| expression.evaluation())
                .and_then(Result::ok)
        };
        let close = |a: Option<Real>, b: Real| a.is_some_and(|a| (a - b).abs() <= 1e-9 * b.abs());
        self.materials
            .iter()
            .find(|(_, existing)| {
                let named = existing.name() == base
                    || existing
                        .name()
                        .strip_prefix(base)
                        .and_then(|rest| rest.strip_prefix(' '))
                        .is_some_and(|n| n.parse::<u32>().is_ok());
                let MaterialKind::Normal(normal) = existing.kind() else {
                    return false;
                };
                let tangent = match &normal.loss_tangent {
                    Some(tangent) => close(value(tangent.tan_delta), loss_tangent),
                    None => loss_tangent == 0.0,
                };
                named && close(value(normal.epsilon_r), epsilon_r) && tangent
            })
            .map(|(id, _)| id)
    }

    /// `base`, or `base 2` and on when a material has that name.
    fn fresh_material_name(&self, base: &str) -> String {
        let taken = |name: &str| self.materials.iter().any(|(_, m)| m.name() == name);
        let mut name = base.to_owned();
        let mut n = 1;
        while taken(&name) {
            n += 1;
            name = format!("{base} {n}");
        }
        name
    }

    /// The part node of board `id` for `reference`.
    fn board_part(&self, id: NodeId, reference: &str) -> Option<NodeId> {
        let parts = self.board_child(id, board::PARTS, |kind| {
            matches!(kind, NodeKind::BoardParts)
        })?;
        self.board_child(parts, reference, |kind| {
            matches!(kind, NodeKind::BoardPart { .. })
        })
    }

    /// The child of `parent` named `name` whose kind `is`.
    fn board_child(
        &self,
        parent: NodeId,
        name: &str,
        is: impl Fn(&NodeKind<ExprField>) -> bool,
    ) -> Option<NodeId> {
        self.children(Some(parent)).into_iter().find(|&child| {
            self.geometry
                .get(child)
                .is_some_and(|node| node.name() == name && is(node.kind()))
        })
    }

    /// Deletes the elements board `id`'s import made, those on its parts or
    /// on the board itself named by a component of `boards`, but for the
    /// parts in `keep`; their `pcb_` parameters go in `removed`.
    fn drop_board_elements(
        &mut self,
        id: NodeId,
        boards: &[&crate::data::kicad::Board],
        keep: &HashSet<String>,
        removed: &mut Vec<String>,
    ) -> Result<(), ProjectError> {
        let references: HashSet<String> = boards
            .iter()
            .flat_map(|board| {
                board::components(board)
                    .0
                    .into_iter()
                    .map(|component| component.reference)
                    .chain(
                        board::multipins(board)
                            .into_iter()
                            .map(|part| part.reference),
                    )
            })
            .collect();
        let made: Vec<ElementId> = self
            .elements
            .iter()
            .filter(|(_, element)| {
                let on = match element.placing().parent {
                    Some(NodeRef::Id(parent)) => {
                        parent == id
                            || self
                                .geometry
                                .parent(parent)
                                .and_then(|parts| self.geometry.parent(parts))
                                == Some(id)
                    }
                    _ => false,
                };
                on && references.contains(element.name()) && !keep.contains(element.name())
            })
            .map(|(element, _)| element)
            .collect();
        for element in made {
            removed.extend(self.part_parameters(element));
            self.elements.delete(element, &mut self.expressions)?;
            self.setups.forget(Switchable::Element(element));
        }
        Ok(())
    }

    /// The `pcb_` parameters an element's values name.
    fn part_parameters(&self, element: ElementId) -> Vec<String> {
        use crate::data::element::Circuit;
        let Some(Circuit::Rlc {
            resistance,
            inductance,
            capacitance,
            ..
        }) = self.elements.get(element).map(|element| element.circuit())
        else {
            return Vec::new();
        };
        [resistance, inductance, capacitance]
            .into_iter()
            .flatten()
            .filter_map(|field| self.own_parameter(field.source(&self.expressions), "pcb_"))
            .collect()
    }

    /// The element of board `id`'s part `reference`: on its part node,
    /// named by it.
    fn part_element(&self, id: NodeId, reference: &str) -> Option<ElementId> {
        let part = self.board_part(id, reference)?;
        self.elements
            .iter()
            .find(|(_, element)| {
                element.name() == reference && element.placing().parent == Some(NodeRef::Id(part))
            })
            .map(|(element, _)| element)
    }

    /// Gives board `id`'s two-pad resistors, inductors and capacitors their
    /// elements, each on its part node: keeps the one there, its pads and
    /// value now the file's, or makes it. With `choice`, the values are
    /// `pcb_<reference>` parameters, or plain numbers, their parameters
    /// then put in `removed`; without, a part there keeps what it has and a
    /// new one follows the others. Answers notes on the parts it could not
    /// give one.
    fn board_elements(
        &mut self,
        id: NodeId,
        board: &crate::data::kicad::Board,
        choice: Option<bool>,
        removed: &mut Vec<String>,
    ) -> Result<Vec<String>, ProjectError> {
        use crate::data::{
            element::{Circuit, Topology},
            field::FieldSet,
        };
        let (found, mut notes) = board::components(board);
        let si = |quantity| self.units.si_factor(quantity);
        let (henry, farad) = (si(Quantity::Inductance), si(Quantity::Capacitance));
        // Without a choice, new parts follow those with parameters.
        let others = found.iter().any(|component| {
            self.part_element(id, &component.reference)
                .is_some_and(|element| !self.part_parameters(element).is_empty())
        });
        for component in found {
            let Some(part) = self.board_part(id, &component.reference) else {
                continue;
            };
            let reference = component.reference.clone();
            let kept = self.part_element(id, &reference);
            if kept.is_none() && self.elements.iter().any(|(_, e)| e.name() == reference) {
                notes.push(format!(
                    "{reference}: an element of that name exists, so it was left out"
                ));
                continue;
            }
            if component.kind == 'D' {
                self.board_diode((id, part), &component, kept, (&mut notes, removed))?;
                continue;
            }
            if component.value <= 0.0 && component.kind != 'R' {
                notes.push(format!("{reference} has no value: left out"));
                continue;
            }
            // A 0 Ω resistor is a link, not a value to tune.
            let link = component.kind == 'R' && component.value <= 0.0;
            if link {
                notes.push(format!(
                    "{reference} is 0 Ω: a 1 mΩ resistor joins its pads"
                ));
            }
            let (value, what) = match component.kind {
                'R' if link => (1e-3, "resistance"),
                'R' => (component.value, "resistance"),
                'L' => (component.value / henry, "inductance"),
                _ => (component.value / farad, "capacitance"),
            };
            let pick = |circuit: &Circuit<String>| -> Option<String> {
                match (circuit, component.kind) {
                    (
                        Circuit::Rlc {
                            resistance: Some(v),
                            ..
                        },
                        'R',
                    )
                    | (
                        Circuit::Rlc {
                            inductance: Some(v),
                            ..
                        },
                        'L',
                    )
                    | (
                        Circuit::Rlc {
                            capacitance: Some(v),
                            ..
                        },
                        'C',
                    ) => Some(v.clone()),
                    _ => None,
                }
            };
            let mut circuit = None;
            if let Some(element) = kept {
                let own = self
                    .elements
                    .get(element)
                    .expect("found")
                    .circuit()
                    .clone()
                    .map(&mut |_, field: ExprField| field.source(&self.expressions).to_owned());
                if pick(&own).is_some() {
                    circuit = Some(own);
                } else {
                    notes.push(format!(
                        "{reference} is now a{} {what}: its element was made again",
                        if component.kind == 'L' { "n" } else { "" }
                    ));
                    removed.extend(self.part_parameters(element));
                    self.elements.delete(element, &mut self.expressions)?;
                    self.setups.forget(Switchable::Element(element));
                }
            }
            let kept = circuit.is_some().then_some(kept).flatten();
            let source = circuit.as_ref().and_then(pick);
            let text = tidy(value);
            // The value's new source.
            let source = match source.as_deref().map(str::trim) {
                Some(source) => match self.own_parameter(source, "pcb_") {
                    Some(parameter) if link || choice == Some(false) => {
                        removed.push(parameter);
                        text
                    }
                    Some(parameter) => {
                        let description =
                            format!("Board part {reference}: {what}, from the board file");
                        self.board_parameter(&parameter, value, &description, &mut notes)?
                    }
                    None if source.parse::<Real>().is_ok() => {
                        if choice == Some(true) && !link {
                            let parameter =
                                self.fresh_parameter(&format!("pcb_{}", slug(&reference)));
                            let description =
                                format!("Board part {reference}: {what}, from the board file");
                            self.board_parameter(&parameter, value, &description, &mut notes)?
                        } else {
                            text
                        }
                    }
                    None => {
                        notes.push(format!(
                            "{reference}'s {what} is an expression, so it kept it rather than the board's {text}"
                        ));
                        source.to_owned()
                    }
                },
                None if !link && choice.unwrap_or(others) => {
                    let parameter = self.fresh_parameter(&format!("pcb_{}", slug(&reference)));
                    let description =
                        format!("Board part {reference}: {what}, from the board file");
                    self.board_parameter(&parameter, value, &description, &mut notes)?
                }
                None => text,
            };
            let circuit = match circuit {
                Some(Circuit::Rlc {
                    topology,
                    resistance,
                    inductance,
                    capacitance,
                }) => {
                    let set = |kind: char, old: Option<String>| {
                        if kind == component.kind {
                            Some(source.clone())
                        } else {
                            old
                        }
                    };
                    Circuit::Rlc {
                        topology,
                        resistance: set('R', resistance),
                        inductance: set('L', inductance),
                        capacitance: set('C', capacitance),
                    }
                }
                _ => {
                    let only = |kind: char| (kind == component.kind).then(|| source.clone());
                    Circuit::Rlc {
                        topology: Topology::Series,
                        resistance: only('R'),
                        inductance: only('L'),
                        capacitance: only('C'),
                    }
                }
            };
            self.place_part_element((id, part), &component, kept, circuit)?;
        }
        let placed = self.board_multipins(id, board, &mut notes)?;
        // A part made a multiport block needs no word on its pads.
        notes.retain(|note| {
            !placed
                .iter()
                .any(|reference| note.starts_with(&format!("{reference} ")))
        });
        Ok(notes)
    }

    /// Gives board `id`'s parts of more than two pads whose part model has
    /// a pad per port their multiport elements, each on its part node:
    /// keeps the one there, its paths, part number and block now the
    /// model's and its state kept, or makes it; removes the multiport
    /// element of a part whose model is gone or can't place it. Answers the
    /// parts placed; notes why a part with a network model could not be.
    fn board_multipins(
        &mut self,
        id: NodeId,
        board: &crate::data::kicad::Board,
        notes: &mut Vec<String>,
    ) -> Result<Vec<String>, ProjectError> {
        use crate::data::element::{Circuit, ElementPort};
        let mut placed = Vec::new();
        for multipin in board::multipins(board) {
            let Some(part) = self.board_part(id, &multipin.reference) else {
                continue;
            };
            let reference = multipin.reference.clone();
            let kept = self.part_element(id, &reference);
            let kept_block = kept.filter(|&element| {
                self.elements
                    .get(element)
                    .is_some_and(|element| !element.ports().is_empty())
            });
            let model = multipin
                .part_number
                .as_deref()
                .and_then(|number| Some((number, self.part_models.get(number)?)));
            let plan = match model {
                Some((number, model)) if model.ports().is_some() => {
                    let has = |pad: &str| multipin.pads.iter().any(|(number, _)| number == pad);
                    let ground = multipin.reference_pad(model.reference.as_deref(), &model.pads);
                    if model.pads.is_empty() {
                        Err(format!(
                            "{reference}: part model '{number}' has {} ports: give it the pad \
                             of each port to place it",
                            model.ports().unwrap_or_default()
                        ))
                    } else if let Some(pad) = model.pads.iter().find(|pad| !has(pad)) {
                        Err(format!(
                            "{reference} has no pad '{pad}', which part model '{number}' names: \
                             left out"
                        ))
                    } else {
                        match ground {
                            Some(ground) if has(&ground) => {
                                Ok((number.to_owned(), model.pads.clone(), ground))
                            }
                            Some(ground) => Err(format!(
                                "{reference} has no pad '{ground}', the reference part model \
                                 '{number}' names: left out"
                            )),
                            None => Err(format!(
                                "{reference}: part model '{number}' names no reference pad, and \
                                 none of its pads is on a GND net: left out"
                            )),
                        }
                    }
                }
                _ => {
                    // Connectors and ICs have no model: no word on them.
                    if let Some(element) = kept_block {
                        self.drop_element(element)?;
                    }
                    continue;
                }
            };
            let (number, pads, ground) = match plan {
                Ok(plan) => plan,
                Err(note) => {
                    notes.push(note);
                    if let Some(element) = kept_block {
                        self.drop_element(element)?;
                    }
                    continue;
                }
            };
            if kept.is_none() && self.elements.iter().any(|(_, e)| e.name() == reference) {
                notes.push(format!(
                    "{reference}: an element of that name exists, so it was left out"
                ));
                continue;
            }
            let state = kept
                .and_then(|element| self.elements.get(element))
                .and_then(|element| element.state().map(str::to_owned));
            let model = &self.part_models[&number];
            let (file_name, data, _) = model.pick(state.as_deref());
            let PartData::Network(network) = data else {
                continue;
            };
            let mut block = network.block();
            block.source = Some(file_name.to_owned());
            let anchor = |pad: &str| Point {
                anchor: Some(Anchor {
                    node: NodeRef::Id(id),
                    at: Some(multipin.anchor(pad)),
                }),
                x: None,
                y: None,
                z: None,
            };
            let ports: Vec<ElementPort<String>> = pads[1..]
                .iter()
                .map(|pad| ElementPort {
                    position: anchor(pad),
                    end: anchor(&ground),
                })
                .collect();
            let circuit: Circuit<String> = Circuit::Touchstone(Box::new(block));
            match kept {
                Some(element) => {
                    let patch = ElementPatch {
                        position: Some(anchor(&pads[0])),
                        end: Some(Some(anchor(&ground))),
                        ports: Some(ports),
                        circuit: Some(circuit),
                        model: Some(Some(number.clone())),
                        ..ElementPatch::default()
                    };
                    self.elements.update(
                        element,
                        patch,
                        self.domain.dimension(),
                        &mut self.expressions,
                    )?;
                }
                None => {
                    let input = ElementInput {
                        name: reference.clone(),
                        position: anchor(&pads[0]),
                        end: Some(anchor(&ground)),
                        ports,
                        circuit,
                        model: Some(number.clone()),
                        state: None,
                        placing: Placing {
                            parent: Some(NodeRef::Id(part)),
                            ..Placing::default()
                        },
                    };
                    self.elements
                        .create(input, self.domain.dimension(), &mut self.expressions)?;
                }
            }
            placed.push(reference);
        }
        Ok(placed)
    }

    /// Places every board's multipin parts again, after their part models
    /// changed.
    fn refresh_multipins(&mut self) -> Result<(), ProjectError> {
        let boards: Vec<NodeId> = self
            .geometry
            .ids()
            .into_iter()
            .filter(|&id| {
                self.geometry
                    .get(id)
                    .is_some_and(|node| matches!(node.kind(), NodeKind::Board { .. }))
            })
            .collect();
        for id in boards {
            let board = self.board_of(id).map_err(ProjectError::InvalidNode)?;
            self.board_multipins(id, &board, &mut Vec::new())?;
        }
        Ok(())
    }

    /// Deletes an element and forgets it in setups.
    fn drop_element(&mut self, element: ElementId) -> Result<(), ProjectError> {
        self.elements.delete(element, &mut self.expressions)?;
        self.setups.forget(Switchable::Element(element));
        Ok(())
    }

    /// Gives part node `part` of board `board` its element between the
    /// component's pads with `circuit`: updates `kept`, or makes it.
    fn place_part_element(
        &mut self,
        (board, part): (NodeId, NodeId),
        component: &board::Component,
        kept: Option<ElementId>,
        circuit: crate::data::element::Circuit<String>,
    ) -> Result<(), ProjectError> {
        let anchor = |at: &str| Point {
            anchor: Some(Anchor {
                node: NodeRef::Id(board),
                at: Some(at.to_owned()),
            }),
            x: None,
            y: None,
            z: None,
        };
        match kept {
            Some(element) => {
                let patch = ElementPatch {
                    position: Some(anchor(&component.pads[0])),
                    end: Some(Some(anchor(&component.pads[1]))),
                    circuit: Some(circuit),
                    // A part number in the file replaces the one set.
                    model: component.part_number.clone().map(Some),
                    ..ElementPatch::default()
                };
                self.elements.update(
                    element,
                    patch,
                    self.domain.dimension(),
                    &mut self.expressions,
                )?;
            }
            None => {
                let input = ElementInput {
                    state: None,
                    ports: Vec::new(),
                    model: component.part_number.clone(),
                    name: component.reference.clone(),
                    position: anchor(&component.pads[0]),
                    end: Some(anchor(&component.pads[1])),
                    circuit,
                    placing: Placing {
                        parent: Some(NodeRef::Id(part)),
                        ..Placing::default()
                    },
                };
                self.elements
                    .create(input, self.domain.dimension(), &mut self.expressions)?;
            }
        }
        Ok(())
    }

    /// Gives diode part `component` of board `board` its diode element on
    /// part node `part`: keeps `kept`, its pads and each parameter that is
    /// a plain number now the file's, or makes it.
    fn board_diode(
        &mut self,
        (board, part): (NodeId, NodeId),
        component: &board::Component,
        kept: Option<ElementId>,
        (notes, removed): (&mut Vec<String>, &mut Vec<String>),
    ) -> Result<(), ProjectError> {
        use crate::data::{
            element::{Circuit, Diode},
            field::FieldSet,
        };
        let reference = &component.reference;
        let file = component.diode.clone().unwrap_or_default();
        let mut own = None;
        if let Some(element) = kept {
            let circuit = self
                .elements
                .get(element)
                .expect("found")
                .circuit()
                .clone()
                .map(&mut |_, field: ExprField| field.source(&self.expressions).to_owned());
            match circuit {
                Circuit::Diode(diode) => own = Some(*diode),
                _ => {
                    notes.push(format!(
                        "{reference} is now a diode: its element was made again"
                    ));
                    removed.extend(self.part_parameters(element));
                    self.elements.delete(element, &mut self.expressions)?;
                    self.setups.forget(Switchable::Element(element));
                }
            }
        }
        let kept = own.is_some().then_some(kept).flatten();
        let mut diode = own.unwrap_or_else(|| Diode::at_rest("0".into(), "1".into()));
        for (spec, field) in diode.spice_parameters_mut() {
            let new = file
                .get(spec.name)
                .map(|value| tidy(value / self.units.si_factor(spec.quantity)));
            match field.as_deref().map(str::trim) {
                Some(source) if source.parse::<Real>().is_err() => {
                    if new.as_deref() != Some(source) {
                        notes.push(format!(
                            "{reference}'s {} is an expression, so it kept it rather than the board's {}",
                            spec.name,
                            new.as_deref().unwrap_or("default")
                        ));
                    }
                }
                _ => *field = new,
            }
        }
        self.place_part_element(
            (board, part),
            component,
            kept,
            Circuit::Diode(Box::new(diode)),
        )
    }

    /// Board `id`'s layers' settings, by layer name: the dielectrics'
    /// materials, every layer's thickness as its expression.
    fn board_settings(
        &self,
        id: NodeId,
    ) -> (BTreeMap<String, MaterialId>, BTreeMap<String, String>) {
        let mut materials = BTreeMap::new();
        let mut thicknesses = BTreeMap::new();
        for child in self.children(Some(id)) {
            let Some(node) = self.geometry.get(child) else {
                continue;
            };
            if let NodeKind::BoardLayer { material, .. } = node.kind() {
                materials.insert(node.name().to_owned(), *material);
            }
            if let NodeKind::BoardLayer {
                thickness: Some(info),
                ..
            } = crate::data::field::field_infos(node.kind(), &self.expressions)
            {
                thicknesses.insert(node.name().to_owned(), info.expression);
            }
        }
        (materials, thicknesses)
    }

    /// Makes board `id`'s children what `board` has, keeping those still
    /// there with their settings: its layers, top down, a dielectric of
    /// its material in `dielectrics`, a new copper layer of `copper`, each
    /// of its thickness in `stackup`; their nets; its vias; its parts.
    /// Notes what is gone.
    fn board_children(
        &mut self,
        id: NodeId,
        board: &crate::data::kicad::Board,
        dielectrics: &BTreeMap<String, MaterialId>,
        copper: MaterialId,
        stackup: &BTreeMap<String, String>,
        notes: &mut Vec<String>,
    ) -> Result<(), ProjectError> {
        let mut wanted = Vec::new();
        for (layer, is_copper) in board::layer_names(board) {
            let existing = self.board_child(id, &layer, |kind| {
                matches!(kind, NodeKind::BoardLayer { .. })
            });
            let material = if is_copper {
                existing
                    .and_then(|child| self.geometry.get(child)?.kind().material())
                    .unwrap_or(copper)
            } else {
                *dielectrics.get(&layer).ok_or_else(|| {
                    ProjectError::InvalidNode(format!("board layer '{layer}' has no material"))
                })?
            };
            let thickness = stackup.get(&layer).cloned();
            let child = match existing {
                Some(child) => {
                    let patch = NodePatch {
                        material: Some(Some(material)),
                        thickness: Some(thickness),
                        ..Default::default()
                    };
                    self.geometry.update(
                        child,
                        patch,
                        None,
                        self.domain.dimension(),
                        &mut self.expressions,
                    )?;
                    child
                }
                None => self.board_node(
                    id,
                    &layer,
                    NodeKind::BoardLayer {
                        material,
                        thickness,
                        copper: is_copper,
                    },
                    Some(format!("{}{layer}", board::LAYER_TAG)),
                )?,
            };
            wanted.push(child);
            if is_copper {
                self.board_nets(child, &board::layer_nets(board, &layer), notes)?;
            }
        }
        let nets = board::via_nets(board);
        if !nets.is_empty() {
            let vias = match self
                .board_child(id, board::VIAS, |kind| matches!(kind, NodeKind::BoardVias))
            {
                Some(vias) => vias,
                None => self.board_node(id, board::VIAS, NodeKind::BoardVias, None)?,
            };
            wanted.push(vias);
            self.board_nets(vias, &nets, notes)?;
        }
        let references = board::part_references(board);
        if !references.is_empty() {
            let parts = match self.board_child(id, board::PARTS, |kind| {
                matches!(kind, NodeKind::BoardParts)
            }) {
                Some(parts) => parts,
                None => self.board_node(id, board::PARTS, NodeKind::BoardParts, None)?,
            };
            wanted.push(parts);
            let mut kept = Vec::new();
            for reference in &references {
                let part = match self.board_child(parts, reference, |kind| {
                    matches!(kind, NodeKind::BoardPart { .. })
                }) {
                    Some(part) => part,
                    None => self.board_node(
                        parts,
                        reference,
                        NodeKind::BoardPart { footprint: None },
                        None,
                    )?,
                };
                kept.push(part);
            }
            self.keep_board_children(parts, &kept, notes)?;
        }
        self.keep_board_children(id, &wanted, notes)
    }

    /// Makes `parent`'s nets those of `nets`, keeping those still there.
    fn board_nets(
        &mut self,
        parent: NodeId,
        nets: &[String],
        notes: &mut Vec<String>,
    ) -> Result<(), ProjectError> {
        let mut kept = Vec::new();
        for net in nets {
            let existing = self.children(Some(parent)).into_iter().find(|&child| {
                self.geometry.get(child).is_some_and(
                    |node| matches!(node.kind(), NodeKind::BoardNet { net: own } if own == net),
                )
            });
            let child = match existing {
                Some(child) => child,
                None => {
                    // Nets whose names differ by their separators alone
                    // get numbers.
                    let base = board::net_node_name(net);
                    let mut name = base.clone();
                    let mut number = 1;
                    while self.board_child(parent, &name, |_| true).is_some() {
                        number += 1;
                        name = format!("{base} {number}");
                    }
                    let tag = (!net.is_empty()).then(|| format!("{}{net}", board::NET_TAG));
                    self.board_node(parent, &name, NodeKind::BoardNet { net: net.clone() }, tag)?
                }
            };
            kept.push(child);
        }
        self.keep_board_children(parent, &kept, notes)
    }

    /// Creates a child of a board's, last in `parent`, with `tag` when it
    /// makes one.
    fn board_node(
        &mut self,
        parent: NodeId,
        name: &str,
        kind: NodeKind<String>,
        tag: Option<String>,
    ) -> Result<NodeId, ProjectError> {
        let mut input = NodeInput::new(name, kind);
        input.tags = tag
            .into_iter()
            .filter(|tag| check_tag(tag).is_ok())
            .collect();
        let (child, _) = self.geometry.create(
            input,
            Some(parent),
            self.domain.dimension(),
            &mut self.expressions,
        )?;
        self.place(child, Some(parent), None);
        Ok(child)
    }

    /// Deletes `parent`'s children other than `kept`, with what is on
    /// them, noting each, and orders `kept` as listed.
    fn keep_board_children(
        &mut self,
        parent: NodeId,
        kept: &[NodeId],
        notes: &mut Vec<String>,
    ) -> Result<(), ProjectError> {
        for child in self.children(Some(parent)) {
            if !kept.contains(&child) {
                notes.push(format!(
                    "the board has no '{}' any more: removed",
                    self.geometry.path(child)
                ));
                self.remove_node(child, true)?;
            }
        }
        for (index, &child) in kept.iter().enumerate() {
            self.place(child, Some(parent), Some(index));
        }
        Ok(())
    }

    /// Stores the anchors of a drawn board's copper, via or part by node
    /// id.
    fn check_board_anchors(&self, kind: &mut NodeKind<String>) -> Result<(), ProjectError> {
        let anchors: Vec<&mut Anchor> = match kind {
            NodeKind::Copper { start, end, .. } => start.iter_mut().chain(end.iter_mut()).collect(),
            NodeKind::Via { position, .. } => position.anchor.iter_mut().collect(),
            NodeKind::BoardPart {
                footprint: Some(footprint),
            } => footprint.position.anchor.iter_mut().collect(),
            _ => Vec::new(),
        };
        for anchor in anchors {
            self.check_board_anchor(anchor)?;
        }
        if let NodeKind::ViaFence { along, .. } = kind {
            let id = self.geometry.resolve(along)?;
            *along = NodeRef::Id(id);
            if !matches!(
                self.geometry.get(id).map(|node| node.kind()),
                Some(NodeKind::Copper { .. })
            ) {
                return Err(ProjectError::InvalidNode(format!(
                    "'{}' is no copper: a via fence runs along a copper path",
                    self.geometry.path(id)
                )));
            }
        }
        Ok(())
    }

    /// An anchor in a drawn board, stored by id: on a board's pad, or on
    /// copper or a via.
    fn check_board_anchor(&self, anchor: &mut Anchor) -> Result<(), ProjectError> {
        let id = self.geometry.resolve(&anchor.node)?;
        anchor.node = NodeRef::Id(id);
        match self.geometry.get(id).map(|node| node.kind()) {
            Some(NodeKind::Board { .. } | NodeKind::Copper { .. } | NodeKind::Via { .. }) => Ok(()),
            _ => Err(ProjectError::InvalidNode(format!(
                "'{}' is no board, copper or via: an anchor in a drawn board names the \
                 board's pads (`C1.1`), or its copper's or vias' features",
                self.geometry.path(id)
            ))),
        }
    }

    /// The board `id` is or is in, when it is a drawn board.
    fn drawn_board_of(&self, id: NodeId) -> Option<NodeId> {
        let mut at = Some(id);
        while let Some(current) = at {
            let node = self.geometry.get(current)?;
            if let NodeKind::Board { .. } = node.kind() {
                return crate::data::drawn_board::is_drawn(node.kind()).then_some(current);
            }
            at = self.geometry.parent(current);
        }
        None
    }

    /// Whether a node of `kind` may go in `parent`, in a drawn board.
    fn drawn_fits<G>(
        &self,
        parent: Option<NodeId>,
        kind: &NodeKind<G>,
    ) -> Result<(), ProjectError> {
        let Some((id, node)) = parent.and_then(|id| self.geometry.get(id).map(|n| (id, n))) else {
            return Ok(());
        };
        let under_vias = self
            .geometry
            .parent(id)
            .and_then(|up| self.geometry.get(up))
            .is_some_and(|up| matches!(up.kind(), NodeKind::BoardVias));
        crate::data::drawn_board::fits(node.kind(), under_vias, kind).map_err(|reason| {
            ProjectError::InvalidNode(format!(
                "{reason}; '{}' is a {}",
                self.geometry.path(id),
                node.kind().name()
            ))
        })
    }

    /// Refuses an edit that would make, delete, move or rename a KiCad
    /// board's child, or put a node in one: its import does that. In a
    /// drawn board, each kind goes where it belongs.
    fn check_board_edit(
        &self,
        node: Option<NodeId>,
        kind: Option<&NodeKind<String>>,
        parent: Option<NodeId>,
    ) -> Result<(), ProjectError> {
        let refuse = |what: String| {
            Err(ProjectError::InvalidNode(format!(
                "{what}: a board's layers, nets, vias and parts come from its file; \
                 re-import it to change them, or disable them"
            )))
        };
        let parent_node = parent.and_then(|id| self.geometry.get(id).map(|n| (id, n)));
        let in_board = parent_node.is_some_and(|(_, n)| {
            n.kind().of_board() || matches!(n.kind(), NodeKind::Board { .. })
        });
        let drawn_parent = parent.and_then(|id| self.drawn_board_of(id));
        if let Some(kind) = kind
            && (kind.of_board() || in_board)
        {
            if drawn_parent.is_none() {
                return refuse(format!("a {} cannot be made here", kind.name()));
            }
            self.drawn_fits(parent, kind)?;
        }
        if let Some((id, own)) = node.and_then(|id| self.geometry.get(id).map(|n| (id, n))) {
            if own.kind().of_board() {
                let Some(board) = self.drawn_board_of(id) else {
                    return refuse(format!("'{}' cannot be changed so", self.geometry.path(id)));
                };
                if parent.is_some() {
                    if drawn_parent != Some(board) {
                        return Err(ProjectError::InvalidNode(format!(
                            "'{}' stays in its board",
                            self.geometry.path(id)
                        )));
                    }
                    self.drawn_fits(parent, own.kind())?;
                }
                return Ok(());
            }
        }
        if kind.is_none() && in_board {
            let (id, _) = parent_node.expect("in a board");
            if drawn_parent.is_none() {
                return refuse(format!(
                    "nothing can be put in '{}'",
                    self.geometry.path(id)
                ));
            }
            if let Some(own) = node.and_then(|id| self.geometry.get(id)) {
                self.drawn_fits(parent, own.kind())?;
            } else {
                return Err(ProjectError::InvalidNode(format!(
                    "a board goes in no board; '{}' is in one",
                    self.geometry.path(id)
                )));
            }
        }
        Ok(())
    }

    /// Imports a KiCad board as a new board node.
    fn import_board(&mut self, input: BoardImport) -> Result<BoardImported, ProjectError> {
        let (source, board) = self.store_board(&input.file_name, input.content)?;
        let mut notes = board.notes.clone();
        let choice = input.parameters;
        let mut removed = Vec::new();
        let dielectrics = self.dielectric_materials(
            &board,
            &BTreeMap::new(),
            Some(choice.dielectric),
            &mut notes,
            &mut removed,
        )?;
        let stackup = self.stackup_parameters(
            &board,
            &BTreeMap::new(),
            Some(choice),
            &mut notes,
            &mut removed,
        )?;
        let copper = match input.copper {
            Some(copper) => copper,
            None => self.pec()?,
        };
        self.check_material(Some(copper))?;
        let mut node = NodeInput::new(
            input.name,
            NodeKind::Board {
                source: Some(source),
                outline: None,
                clearance: None,
            },
        );
        node.parent = input.parent;
        // Not as `create_node` makes a board: with what was asked for.
        self.check_kind(&node.kind)?;
        let parent = self.geometry.check_parent(None, node.parent.as_ref())?;
        self.check_board_edit(None, None, parent)?;
        let index = node.index;
        let (id, _) =
            self.geometry
                .create(node, parent, self.domain.dimension(), &mut self.expressions)?;
        self.place(id, parent, index);
        self.board_children(id, &board, &dielectrics, copper, &stackup, &mut notes)?;
        notes.extend(self.board_elements(id, &board, Some(choice.parts), &mut removed)?);
        Ok(BoardImported { node: id, notes })
    }

    fn pec(&self) -> Result<MaterialId, ProjectError> {
        self.materials
            .find_builtin(crate::data::material::BuiltinMaterial::Pec)
            .ok_or_else(|| ProjectError::InvalidNode("the project has no PEC".into()))
    }

    /// Replaces board node `id`'s file, keeping its children's settings by
    /// name: whether each is enabled, its tags, a layer's material and
    /// thickness, and each part's element.
    fn reimport_board(
        &mut self,
        id: NodeId,
        input: BoardReimport,
    ) -> Result<BoardImported, ProjectError> {
        if !matches!(
            self.geometry.get(id).map(|node| node.kind()),
            Some(NodeKind::Board { .. })
        ) {
            return Err(ProjectError::InvalidNode(format!(
                "'{}' is not a board",
                self.geometry.path(id)
            )));
        }
        let old = self.board_of(id).ok();
        let (materials, stackup_before) = self.board_settings(id);
        // A new copper layer takes the copper of those there.
        let copper = match self.children(Some(id)).into_iter().find_map(|child| {
            let node = self.geometry.get(child)?;
            let is_copper = old.as_ref().is_some_and(|old| {
                board::layer_names(old)
                    .iter()
                    .any(|(name, copper)| *copper && name == node.name())
            });
            is_copper.then(|| node.kind().material()).flatten()
        }) {
            Some(copper) => copper,
            None => self.pec()?,
        };
        let (source, board) = self.store_board(&input.file_name, input.content)?;
        let mut notes = board.notes.clone();
        let choice = input.parameters;
        let mut removed = Vec::new();
        let dielectrics = self.dielectric_materials(
            &board,
            &materials,
            choice.map(|choice| choice.dielectric),
            &mut notes,
            &mut removed,
        )?;
        let stackup =
            self.stackup_parameters(&board, &stackup_before, choice, &mut notes, &mut removed)?;
        let boards: Vec<&crate::data::kicad::Board> =
            old.as_deref().into_iter().chain([&*board]).collect();
        let keep: HashSet<String> = board::components(&board)
            .0
            .into_iter()
            .map(|component| component.reference)
            .chain(
                board::multipins(&board)
                    .into_iter()
                    .map(|part| part.reference),
            )
            .collect();
        self.drop_board_elements(id, &boards, &keep, &mut removed)?;
        if let NodeKind::Board { source: own, .. } =
            self.geometry.get_mut(id).expect("checked").kind_mut()
        {
            *own = Some(source);
        }
        self.board_children(id, &board, &dielectrics, copper, &stackup, &mut notes)?;
        notes.extend(self.board_elements(
            id,
            &board,
            choice.map(|choice| choice.parts),
            &mut removed,
        )?);
        self.drop_board_parameters(removed, &mut notes)?;
        Ok(BoardImported { node: id, notes })
    }

    /// Creates `input` and its children; `parent` overrides its own, for
    /// children.
    fn create_node(
        &mut self,
        mut input: NodeInput,
        parent: Option<NodeId>,
    ) -> Result<NodeId, ProjectError> {
        self.check_kind(&input.kind)?;
        let parent = match parent {
            Some(parent) => Some(parent),
            None => self.geometry.check_parent(None, input.parent.as_ref())?,
        };
        self.check_board_edit(None, Some(&input.kind), parent)?;
        self.check_board_anchors(&mut input.kind)?;
        if let Some(place) = &mut input.place {
            self.check_place(place)?;
        }
        let index = input.index;
        let children = std::mem::take(&mut input.children);
        if !children.is_empty() && !input.kind.holds_nodes() {
            return Err(ProjectError::InvalidNode(format!(
                "{} '{}' holds no nodes; put children in a group or a boolean",
                input.kind.name(),
                input.name
            )));
        }
        let (id, _) = self.geometry.create(
            input,
            parent,
            self.domain.dimension(),
            &mut self.expressions,
        )?;
        self.place(id, parent, index);
        for child in children {
            if child.parent.is_some() {
                return Err(ProjectError::InvalidNode(format!(
                    "'{}': a child given in `children` takes its parent from there",
                    child.name
                )));
            }
            self.create_node(child, Some(id))?;
        }
        if let Some(NodeKind::Board {
            source: Some(_), ..
        }) = self.geometry.get(id).map(|node| node.kind())
        {
            self.fill_board(id)?;
        }
        Ok(id)
    }

    /// Makes new board `id`'s children from its file, as an import with
    /// nothing asked for makes them, and its parts' elements.
    fn fill_board(&mut self, id: NodeId) -> Result<(), ProjectError> {
        let board = self.board_of(id).map_err(ProjectError::InvalidNode)?;
        let (mut notes, mut removed) = (Vec::new(), Vec::new());
        let dielectrics =
            self.dielectric_materials(&board, &BTreeMap::new(), None, &mut notes, &mut removed)?;
        let copper = self.pec()?;
        self.board_children(
            id,
            &board,
            &dielectrics,
            copper,
            &BTreeMap::new(),
            &mut notes,
        )?;
        self.board_elements(id, &board, None, &mut removed)?;
        Ok(())
    }

    fn update_node(&mut self, id: NodeId, mut patch: NodePatch) -> Result<(), ProjectError> {
        if !self.geometry.contains(id) {
            return Err(ProjectError::NodeNotFound(id));
        }
        if let Some(Some(place)) = &mut patch.place {
            self.check_place(place)?;
        }
        if let Some(material) = patch.material {
            self.check_material(material)?;
        }
        for anchor in [&mut patch.start, &mut patch.end]
            .into_iter()
            .filter_map(|anchor| anchor.as_mut().and_then(Option::as_mut))
            .chain(patch.position.as_mut().and_then(|p| p.anchor.as_mut()))
            .chain(
                patch
                    .footprint
                    .as_mut()
                    .and_then(|footprint| footprint.position.anchor.as_mut()),
            )
        {
            self.check_board_anchor(anchor)?;
        }
        if let Some(along) = &mut patch.along {
            let mut probe = NodeKind::ViaFence {
                along: along.clone(),
                pitch: String::new(),
                offset: String::new(),
                rows: Default::default(),
                drill: String::new(),
                size: String::new(),
                from: String::new(),
                to: String::new(),
                clearance: None,
            };
            self.check_board_anchors(&mut probe)?;
            if let NodeKind::ViaFence { along: id, .. } = probe {
                *along = id;
            }
        }
        if patch.clearance.is_some()
            && let Some(node) = self.geometry.get(id)
            && matches!(node.kind(), NodeKind::Board { .. })
            && !crate::data::drawn_board::is_drawn(node.kind())
        {
            return Err(ProjectError::InvalidNode(format!(
                "'{}' takes no clearance: a KiCad board keeps the clearances checked there",
                self.geometry.path(id)
            )));
        }
        if patch.outline.is_some()
            && let Some(node) = self.geometry.get(id)
            && matches!(node.kind(), NodeKind::Board { .. })
            && !crate::data::drawn_board::is_drawn(node.kind())
        {
            return Err(ProjectError::InvalidNode(format!(
                "'{}' takes no outline: only a drawn board has one",
                self.geometry.path(id)
            )));
        }
        if patch
            .transform
            .as_ref()
            .is_some_and(|transform| !transform.is_identity())
            && self
                .geometry
                .get(id)
                .is_some_and(|node| node.kind().of_board())
        {
            return Err(ProjectError::InvalidNode(format!(
                "'{}' takes no transform: a board's contents move with it",
                self.geometry.path(id)
            )));
        }
        let parent = match &patch.parent {
            Some(parent) => Some(self.geometry.check_parent(Some(id), parent.as_ref())?),
            None => None,
        };
        if patch.name.is_some()
            || patch.parent.is_some()
            || patch.index.is_some()
            || patch.transform.is_some()
            || patch.net.is_some()
            || patch.copper.is_some()
            || patch.footprint.is_some()
        {
            self.check_board_edit(Some(id), None, parent.flatten())?;
        }
        let before = self.geometry.parent(id);
        let index = patch.index;
        self.geometry.update(
            id,
            patch,
            parent,
            self.domain.dimension(),
            &mut self.expressions,
        )?;
        let after = self.geometry.parent(id);
        if after != before || index.is_some() {
            self.place(id, after, index);
        }
        Ok(())
    }

    fn wire_to_tube(&mut self, id: NodeId) -> Result<(), ProjectError> {
        self.check_board_edit(Some(id), None, None)?;
        self.geometry.wire_to_tube(id, &mut self.expressions)?;
        Ok(())
    }

    fn delete_node(&mut self, id: NodeId, with_contents: bool) -> Result<(), ProjectError> {
        if !self.geometry.contains(id) {
            return Err(ProjectError::NodeNotFound(id));
        }
        self.check_board_edit(Some(id), None, None)?;
        // A board goes with its children: they are its file's.
        let board = matches!(
            self.geometry.get(id).map(|node| node.kind()),
            Some(NodeKind::Board { .. })
        );
        self.remove_node(id, with_contents || board)
    }

    /// Deletes a node, one holding others only `with_contents`.
    fn remove_node(&mut self, id: NodeId, with_contents: bool) -> Result<(), ProjectError> {
        let children = self.children(Some(id));
        if !children.is_empty() && !with_contents {
            return Err(ProjectError::InUse {
                entity: format!("'{}'", self.geometry.path(id)),
                users: self.geometry.children(id),
            });
        }
        let subtree: std::collections::BTreeSet<NodeId> = self
            .geometry
            .ids()
            .into_iter()
            .filter(|&node| self.geometry.ancestors(Some(node)).contains(&id))
            .collect();
        let what = format!("'{}'", self.geometry.path(id));
        let placed = self.placed_on(&subtree);
        if !placed.is_empty() {
            return Err(ProjectError::InUse {
                entity: what,
                users: placed,
            });
        }
        let mut loads = self.loads_in(&subtree, with_contents, &what)?;
        // Outputs first, as they may list the excitations going too.
        loads.sort_by_key(|load| !matches!(load, Switchable::Output(_)));
        for load in loads {
            self.delete_load(load)?;
        }
        self.delete_subtree(id)
    }

    /// Deletes an element, excitation or output that sits in a deleted
    /// node; an excitation only while no other output lists it.
    fn delete_load(&mut self, load: Switchable) -> Result<(), ProjectError> {
        match load {
            Switchable::Element(id) => {
                self.elements.delete(id, &mut self.expressions)?;
            }
            Switchable::Output(id) => {
                self.outputs.delete(id, &mut self.expressions)?;
            }
            Switchable::Excitation(id) => {
                let users = self.outputs.using_excitation(id);
                if !users.is_empty() {
                    let name = self.excitations.get(id).map(|e| e.name().to_owned());
                    return Err(ProjectError::InUse {
                        entity: format!("excitation '{}'", name.unwrap_or_default()),
                        users: users
                            .into_iter()
                            .map(|name| format!("output '{name}'"))
                            .collect(),
                    });
                }
                self.excitations.delete(id, &mut self.expressions)?;
            }
            Switchable::Node(_) => unreachable!("loads are not nodes"),
        }
        self.setups.forget(load);
        Ok(())
    }

    fn delete_subtree(&mut self, id: NodeId) -> Result<(), ProjectError> {
        for child in self.children(Some(id)) {
            self.delete_subtree(child)?;
        }
        self.geometry.delete(id, &mut self.expressions)?;
        self.order.remove(id);
        self.setups.forget(Switchable::Node(id));
        Ok(())
    }

    fn edit_geometry(&mut self, edit: GeometryEdit) -> Result<NodeId, ProjectError> {
        match edit {
            GeometryEdit::Create { node } => self.create_node(*node, None),
            GeometryEdit::Update { node, patch } => {
                let id = self.geometry.resolve(&node)?;
                self.update_node(id, *patch)?;
                Ok(id)
            }
            GeometryEdit::Delete {
                node,
                with_contents,
            } => {
                let id = self.geometry.resolve(&node)?;
                self.delete_node(id, with_contents)?;
                Ok(id)
            }
        }
    }

    pub fn materials(&self) -> &Materials {
        &self.materials
    }

    pub fn elements(&self) -> &Elements {
        &self.elements
    }

    pub fn excitations(&self) -> &Excitations {
        &self.excitations
    }

    /// Expressions owned by project sections, with the owning section's name.
    /// Every section with expression fields must list its fields here.
    fn owned_expressions(&self) -> impl Iterator<Item = (ExpressionId, &'static str)> + '_ {
        let frequencies_of_interest = [
            self.frequencies_of_interest.start,
            self.frequencies_of_interest.end,
        ]
        .map(|field| (field.expression_id(), "frequencies of interest"));
        frequencies_of_interest
            .into_iter()
            .chain(self.materials.expression_ids().map(|id| (id, "materials")))
            .chain(
                self.domain
                    .expression_ids()
                    .into_iter()
                    .map(|id| (id, "domain")),
            )
            .chain(self.geometry.expression_ids().map(|id| (id, "geometry")))
            .chain(self.elements.expression_ids().map(|id| (id, "elements")))
            .chain(self.signals.expression_ids().map(|id| (id, "signals")))
            .chain(
                self.excitations
                    .expression_ids()
                    .map(|id| (id, "excitations")),
            )
            .chain(self.outputs.expression_ids().map(|id| (id, "outputs")))
            .chain(self.setups.expression_ids().map(|id| (id, "setups")))
    }

    /// Each field's expression with what owns it, as `object 'patch'`.
    fn expression_owners(&self) -> impl Iterator<Item = (ExpressionId, String)> + '_ {
        [
            self.frequencies_of_interest.start,
            self.frequencies_of_interest.end,
        ]
        .map(|field| {
            (
                field.expression_id(),
                "the frequencies of interest".to_owned(),
            )
        })
        .into_iter()
        .chain(self.materials.expression_owners())
        .chain(
            self.domain
                .expression_ids()
                .into_iter()
                .map(|id| (id, "the domain".to_owned())),
        )
        .chain(self.geometry.expression_owners())
        .chain(self.elements.expression_owners())
        .chain(self.signals.expression_owners())
        .chain(self.excitations.expression_owners())
        .chain(self.outputs.expression_owners())
        .chain(self.setups.expression_owners())
    }

    /// Drops the expressions no field and no parameter owns: those of a
    /// field a later format left out, which the file still holds.
    fn drop_unowned_expressions(&mut self) {
        let owned: HashSet<_> = self.owned_expressions().map(|(id, _)| id).collect();
        let unowned: Vec<_> = self
            .expressions
            .expressions()
            .filter(|(id, expression)| {
                expression.parameter_id().is_none()
                    && expression.table_id().is_none()
                    && !owned.contains(id)
            })
            .map(|(id, _)| id)
            .collect();
        for id in unowned {
            self.expressions
                .delete_expression(id)
                .expect("an unowned expression has no parameter");
        }
    }

    /// Checks everything a loaded definition must satisfy: valid settings,
    /// and every non-parameter expression owned by exactly one field.
    fn validate(&self) -> Result<(), String> {
        check_name(&self.name).map_err(|error| error.to_string())?;

        self.materials.validate()?;
        self.domain.validate()?;
        self.geometry.validate(self.domain.dimension())?;
        self.elements.validate(self.domain.dimension())?;
        self.signals.validate()?;
        self.excitations.validate(self.domain.dimension())?;
        self.outputs.validate(self.domain.dimension())?;
        self.validate_places()?;
        self.setups.validate()?;
        self.masks.validate()?;
        for (_, mask) in self.masks.iter() {
            if self.expressions.parameter_id(&mask.name).is_some() {
                return Err(format!("mask '{}' has the name of a parameter", mask.name));
            }
            if self.expressions.table_id(&mask.name).is_some() {
                return Err(format!("mask '{}' has the name of a table", mask.name));
            }
        }
        self.sweeps.validate()?;
        for (_, sweep) in self.sweeps.iter() {
            if self.setups.get(sweep.setup).is_none() {
                return Err(format!(
                    "sweep '{}' runs setup {}, which does not exist",
                    sweep.name, sweep.setup
                ));
            }
            if let Some(swept) = sweep
                .parameters
                .iter()
                .find(|swept| !self.has_value_name(&swept.parameter))
            {
                return Err(format!(
                    "sweep '{}' sweeps `{}`, which is no parameter or mask",
                    sweep.name, swept.parameter
                ));
            }
        }
        self.optimizations.validate()?;
        for (_, optimization) in self.optimizations.iter() {
            if self.setups.get(optimization.setup).is_none() {
                return Err(format!(
                    "optimization '{}' runs setup {}, which does not exist",
                    optimization.name, optimization.setup
                ));
            }
            if let Some(verify) = &optimization.verify
                && self.setups.get(verify.setup).is_none()
            {
                return Err(format!(
                    "optimization '{}' verifies on setup {}, which does not exist",
                    optimization.name, verify.setup
                ));
            }
            if let Some(varied) = optimization
                .parameters
                .iter()
                .find(|varied| self.expressions.parameter_id(&varied.parameter).is_none())
            {
                return Err(format!(
                    "optimization '{}' varies `{}`, which is no parameter",
                    optimization.name, varied.parameter
                ));
            }
            if let Some(varied) = optimization
                .masks
                .iter()
                .find(|varied| self.masks.by_name(&varied.mask).is_none())
            {
                return Err(format!(
                    "optimization '{}' varies `{}`, which is no mask",
                    optimization.name, varied.mask
                ));
            }
        }
        for (_, setup) in self.setups.iter() {
            if let Some(missing) = setup
                .setup()
                .named_excitations()
                .into_iter()
                .find(|&id| self.excitations.get(id).is_none())
            {
                return Err(format!(
                    "setup '{}' lists missing excitation {missing}",
                    setup.name()
                ));
            }
            setup
                .setup()
                .check_disabled(|entity| self.contains(entity))
                .map_err(|error| format!("setup '{}': {error}", setup.name()))?;
            if let Some(signal) = setup
                .setup()
                .simultaneous()
                .and_then(|simultaneous| simultaneous.reference_signal)
                .filter(|&signal| !self.signals.contains(signal))
            {
                return Err(format!(
                    "setup '{}' refers to missing signal {signal}",
                    setup.name()
                ));
            }
        }
        for (_, output) in self.outputs.iter() {
            if let Some(missing) = output
                .kind()
                .excitations()
                .iter()
                .find(|&&id| self.excitations.get(id).is_none())
            {
                return Err(format!(
                    "output '{}' lists missing excitation {missing}",
                    output.name()
                ));
            }
        }
        for (_, excitation) in self.excitations.iter() {
            if !self.signals.contains(excitation.signal()) {
                return Err(format!(
                    "excitation '{}' uses missing signal {}",
                    excitation.name(),
                    excitation.signal()
                ));
            }
        }
        if !self.materials.contains(self.domain.background()) {
            return Err(format!(
                "the domain background is missing material {}",
                self.domain.background()
            ));
        }
        for (id, node) in self.geometry.iter() {
            for material in node.kind().materials() {
                if !self.materials.contains(material) {
                    return Err(format!(
                        "'{}' uses missing material {material}",
                        self.geometry.path(id)
                    ));
                }
            }
            if let NodeKind::Board {
                source: Some(source),
                ..
            } = node.kind()
                && !self.boards.contains_key(source)
            {
                return Err(format!(
                    "board '{}' uses missing board file {source}",
                    self.geometry.path(id)
                ));
            }
            if let NodeKind::Mesh { source, .. } = node.kind()
                && !self.meshes.contains_key(source)
            {
                return Err(format!(
                    "mesh '{}' uses missing triangles {source}",
                    self.geometry.path(id)
                ));
            }
        }

        let mut owned = HashSet::new();
        for (id, section) in self.owned_expressions() {
            let expression = self
                .expressions
                .expression(id)
                .ok_or_else(|| format!("{section} refers to missing expression {id}"))?;
            if expression.parameter_id().is_some()
                || expression.table_id().is_some()
                || !owned.insert(id)
            {
                return Err(format!("{section} expression {id} has more than one owner"));
            }
        }

        for (id, expression) in self.expressions.expressions() {
            if expression.parameter_id().is_none()
                && expression.table_id().is_none()
                && !owned.contains(&id)
            {
                return Err(format!("expression {id} belongs to nothing"));
            }
        }

        Ok(())
    }
}

impl Serialize for Project {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        debug_assert_eq!(
            self.definition.next_ids,
            self.definition.counted_next_ids(),
            "an edit did not record the id counters"
        );
        // Board files and meshes no node uses are kept while the project
        // is open, for undo, and not saved.
        let used: HashSet<&str> = self
            .definition
            .geometry
            .iter()
            .filter_map(|(_, node)| match node.kind() {
                NodeKind::Board {
                    source: Some(source),
                    ..
                }
                | NodeKind::Mesh { source, .. } => Some(source.as_str()),
                _ => None,
            })
            .collect();
        let definition = &self.definition;
        if definition
            .boards
            .keys()
            .chain(definition.meshes.keys())
            .all(|key| used.contains(key.as_str()))
        {
            return definition.serialize(serializer);
        }
        let mut saved = definition.clone();
        saved.boards.retain(|key, _| used.contains(key.as_str()));
        saved.meshes.retain(|key, _| used.contains(key.as_str()));
        saved.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Project {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut definition = ProjectDefinition::deserialize(deserializer)?;
        definition.drop_unowned_expressions();
        definition.validate().map_err(D::Error::custom)?;
        definition.resume_next_ids().map_err(D::Error::custom)?;
        let mut project = Self::from_definition(definition);
        project.mark_saved();
        Ok(project)
    }
}

impl Project {
    /// Creates a project. The frequencies of interest are written in `units`; the
    /// dimension cannot change later.
    pub fn new(
        name: String,
        dimension: Dimension,
        units: Units,
        frequencies_of_interest: Interval<String>,
    ) -> Result<Self, ProjectError> {
        check_name(&name)?;
        FREQUENCY_START.check(&frequencies_of_interest.start)?;
        FREQUENCY_END.check(&frequencies_of_interest.end)?;

        let mut expressions = Engine::default();
        let (start, _) = ExprField::create(
            &FREQUENCY_START,
            frequencies_of_interest.start,
            &mut expressions,
        )?;
        let (end, _) = ExprField::create(
            &FREQUENCY_END,
            frequencies_of_interest.end,
            &mut expressions,
        )?;
        let (materials, _) = Materials::with_builtins(&mut expressions);
        let (domain, _) = Domain::new(dimension, &materials, &mut expressions);

        Ok(Self::from_definition(ProjectDefinition {
            name,
            created: Some(chrono::SubsecRound::trunc_subsecs(chrono::Utc::now(), 0)),
            units,
            frequencies_of_interest: Interval::new(start, end),
            expressions,
            materials,
            domain,
            geometry: Nodes::default(),
            order: Order::default(),
            elements: Elements::default(),
            signals: Signals::with_builtin(),
            excitations: Excitations::default(),
            outputs: Outputs::default(),
            setups: Setups::default(),
            masks: Masks::default(),
            sweeps: Sweeps::default(),
            optimizations: Optimizations::default(),
            boards: BoardFiles::default(),
            meshes: MeshFiles::default(),
            part_models: PartModels::default(),
            footprints: Default::default(),
            next_ids: NextIds::default(),
        }))
    }

    fn from_definition(mut definition: ProjectDefinition) -> Self {
        definition.expressions.evaluate_pending();
        // Files without an order list nodes in id order, the later in front.
        let nodes = definition.geometry.ids();
        definition.order.normalize(nodes);
        definition.next_ids = definition.counted_next_ids();
        Self {
            definition,
            revision: 0,
            dirty: true,
            model: None,
            saved_fingerprint: None,
        }
    }

    pub fn name(&self) -> &str {
        &self.definition.name
    }

    pub fn created(&self) -> Option<chrono::DateTime<chrono::Utc>> {
        self.definition.created
    }

    pub fn units(&self) -> Units {
        self.definition.units
    }

    /// The frequencies of interest in the project's frequency unit.
    pub fn frequencies_of_interest(&self) -> Interval<ExprInfo> {
        let range = &self.definition.frequencies_of_interest;
        let engine = &self.definition.expressions;
        Interval::new(
            range.start.info(&FREQUENCY_START, engine),
            range.end.info(&FREQUENCY_END, engine),
        )
    }

    /// A hash of the saved form: equal fingerprints mean equal projects.
    /// Stable across runs and builds (64-bit FNV-1a over the JSON), so it can
    /// be stored, unlike the revision, which restarts when a project opens.
    /// A hash of the project as saved, less its id counters: an edit undone
    /// gives back the same fingerprint, though it took ids meanwhile.
    pub fn fingerprint(&self) -> String {
        let mut value = serde_json::to_value(self).expect("a project always serializes");
        if let Some(object) = value.as_object_mut() {
            object.remove("next_ids");
        }
        let json = serde_json::to_vec(&value).expect("a project always serializes");
        let hash = json.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        format!("{hash:016x}")
    }

    pub fn definition(&self) -> &ProjectDefinition {
        &self.definition
    }

    pub fn expressions(&self) -> &Engine {
        &self.definition.expressions
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_unsaved(&self) -> bool {
        self.saved_fingerprint.as_deref() != Some(self.fingerprint().as_str())
    }

    /// A copy under `name`, as a project of its own: created now, with no
    /// undo history, its model built and its content as this one has it.
    pub fn copy_as(&self, name: String) -> Result<Project, ProjectError> {
        check_name(&name)?;
        let text = serde_json::to_string(self).expect("a project serializes");
        let mut copy: Project = serde_json::from_str(&text).expect("a saved project loads");
        copy.definition.name = name;
        copy.definition.created = Some(chrono::SubsecRound::trunc_subsecs(chrono::Utc::now(), 0));
        Ok(copy)
    }

    pub fn mark_saved(&mut self) {
        self.saved_fingerprint = Some(self.fingerprint());
    }

    /// Whether edits since the last [`Project::update_model`] affect the model.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// The last built model; it may be outdated when the project is dirty.
    pub fn model(&self) -> Option<&Model> {
        self.model.as_ref()
    }

    pub fn set_name(&mut self, name: String) -> Result<(), ProjectError> {
        check_name(&name)?;
        self.definition.name = name;
        self.record_edit();
        Ok(())
    }

    /// Changes the display units. Stored expressions are not rescaled: their
    /// numbers keep their text and change meaning.
    pub fn set_units(&mut self, units: Units) {
        if units != self.definition.units {
            self.definition.units = units;
            self.record_edit();
            self.dirty = true;
        }
    }

    /// Changes the units and rewrites every field so that it keeps its
    /// value: numbers are converted, expressions keep their text with their
    /// variables in the old units and a factor around them (see
    /// [`rescale_source`](crate::data::rescale::rescale_source)). Parameters
    /// are not rewritten, since they have no quantity. A setup setting's
    /// quantity is `setting_quantity(solver, key)`; a setting it does not
    /// know keeps its text, and is named in the list returned.
    pub fn rescale_units(
        &mut self,
        units: Units,
        setting_quantity: &dyn Fn(&str, &str) -> Option<Quantity>,
    ) -> Result<Vec<String>, ProjectError> {
        let old = self.definition.units;
        if units == old {
            return Ok(Vec::new());
        }
        let ratio = |quantity| units.si_factor(quantity) / old.si_factor(quantity);
        let (length, time) = (ratio(Quantity::Length), ratio(Quantity::Time));
        let definition = &self.definition;
        let interval = definition.frequencies_of_interest;
        let mut fields: Vec<(ExprField, &'static FieldSpec, Option<Quantity>, String)> = [
            (interval.start, &FREQUENCY_START),
            (interval.end, &FREQUENCY_END),
        ]
        .into_iter()
        .chain(definition.materials.field_specs())
        .chain(definition.domain.field_specs())
        .chain(definition.geometry.field_specs())
        .chain(definition.elements.field_specs())
        .chain(definition.signals.field_specs())
        .chain(definition.excitations.field_specs())
        .chain(definition.outputs.field_specs())
        .map(|(field, spec)| (field, spec, Some(spec.quantity), String::new()))
        .collect();
        fields.extend(definition.setups.rescaled_fields(setting_quantity));
        let engine = &mut self.definition.expressions;
        let mut unscaled = Vec::new();
        let mut rewrites = Vec::new();
        for (field, spec, quantity, label) in fields {
            let Some(quantity) = quantity else {
                unscaled.push(label);
                continue;
            };
            let source = field.source(engine);
            let rewritten =
                crate::data::rescale::rescale_source(source, 1.0 / ratio(quantity), length, time);
            if rewritten != source {
                rewrites.push((field, spec, rewritten));
            }
        }
        // All or nothing: a field set before another is rejected would
        // keep its new value under the old units.
        for (_, spec, rewritten) in &rewrites {
            spec.check(rewritten)?;
        }
        let mut changes = ChangeSet::default();
        for (field, spec, rewritten) in rewrites {
            changes.merge(field.set(spec, rewritten, engine)?);
        }
        self.definition.units = units;
        self.finish_edit(&changes);
        if changes.is_empty() {
            self.record_edit();
        }
        // The model carries the units.
        self.dirty = true;
        Ok(unscaled)
    }

    /// Sets both bounds of the frequencies of interest, in the project's
    /// frequency unit.
    /// Nothing changes if either bound is rejected.
    pub fn set_frequencies_of_interest(
        &mut self,
        frequencies_of_interest: Interval<String>,
    ) -> Result<(), ProjectError> {
        FREQUENCY_START.check(&frequencies_of_interest.start)?;
        FREQUENCY_END.check(&frequencies_of_interest.end)?;

        let range = self.definition.frequencies_of_interest;
        let engine = &mut self.definition.expressions;
        let mut changes =
            range
                .start
                .set(&FREQUENCY_START, frequencies_of_interest.start, engine)?;
        changes.merge(
            range
                .end
                .set(&FREQUENCY_END, frequencies_of_interest.end, engine)?,
        );
        self.finish_edit(&changes);
        Ok(())
    }

    pub fn parameters(&self) -> Vec<ParameterInfo> {
        self.definition
            .expressions
            .parameter_views()
            .into_iter()
            .map(|view| {
                self.parameter_info(view.id)
                    .expect("listed parameter exists")
            })
            .collect()
    }

    pub fn parameter_info(&self, id: ParameterId) -> Option<ParameterInfo> {
        let view = self.definition.expressions.parameter_view(id)?;
        Some(ParameterInfo {
            id,
            name: view.name.to_owned(),
            description: view.description.to_owned(),
            expression: view.expression_source.to_owned(),
            value: self
                .definition
                .expressions
                .expression_value(view.expression_id)
                .expect("parameter expression exists"),
        })
    }

    pub fn create_parameter(
        &mut self,
        name: String,
        description: String,
        expression: String,
    ) -> Result<(ParameterId, ParameterChanges), ProjectError> {
        self.check_parameter_name(&name)?;
        let (id, changes) =
            self.definition
                .expressions
                .create_parameter(name, description, expression)?;
        Ok((id, self.finish_parameter_edit(changes)))
    }

    /// Applies an update atomically: if any field is rejected, nothing changes.
    pub fn update_parameter(
        &mut self,
        id: ParameterId,
        update: ParameterUpdate,
    ) -> Result<ParameterChanges, ProjectError> {
        if self.definition.expressions.parameter(id).is_none() {
            return Err(ProjectError::ParameterNotFound(id));
        }

        // Renaming is the only step that can fail, so it goes first.
        let old_name = self
            .definition
            .expressions
            .parameter(id)
            .map(|parameter| parameter.name().to_owned());
        let mut changes = match update.name {
            Some(name) => {
                self.check_parameter_name(&name)?;
                let changes = self
                    .definition
                    .expressions
                    .set_parameter_name(id, name.clone())?;
                // Sweeps name the parameters they sweep.
                if let Some(old) = old_name {
                    self.definition.sweeps.rename_parameter(&old, &name);
                    self.definition.optimizations.rename_parameter(&old, &name);
                }
                changes
            }
            None => ChangeSet::default(),
        };
        if let Some(description) = update.description {
            changes.merge(
                self.definition
                    .expressions
                    .set_parameter_description(id, description)?,
            );
        }
        if let Some(expression) = update.expression {
            changes.merge(
                self.definition
                    .expressions
                    .set_parameter_expression(id, expression)?,
            );
        }

        Ok(self.finish_parameter_edit(changes))
    }

    /// A parameter's or table's name must not be a mask's.
    fn check_parameter_name(&self, name: &str) -> Result<(), ProjectError> {
        if self.definition.masks.by_name(name.trim()).is_some() {
            return Err(ProjectError::DuplicateName {
                collection: "mask",
                name: name.trim().to_owned(),
            });
        }
        Ok(())
    }

    /// What uses parameter `id` through expressions, each once: the fields'
    /// owners, as `object 'patch'`, and the parameters that name it.
    pub fn parameter_users(&self, id: ParameterId) -> Vec<String> {
        let referencing: HashSet<_> = self
            .definition
            .expressions
            .references_to(id)
            .into_iter()
            .collect();
        let mut users: Vec<String> = Vec::new();
        let mut add = |user: String| {
            if !users.contains(&user) {
                users.push(user);
            }
        };
        for (_, parameter) in self.definition.expressions.parameters() {
            if referencing.contains(&parameter.expression_id()) {
                add(format!("parameter '{}'", parameter.name()));
            }
        }
        for (expression_id, owner) in self.definition.expression_owners() {
            if referencing.contains(&expression_id) {
                add(owner);
            }
        }
        users
    }

    /// Deletes parameter `id`. Sweeps and optimizations that use it refuse;
    /// expressions that use it refuse unless `inline`, which puts its value
    /// in their place so they keep their values.
    pub fn delete_parameter(
        &mut self,
        id: ParameterId,
        inline: bool,
    ) -> Result<ParameterChanges, ProjectError> {
        if let Some(parameter) = self.definition.expressions.parameter(id) {
            let mut users = self.definition.sweeps.using_parameter(parameter.name());
            users.extend(
                self.definition
                    .optimizations
                    .using_parameter(parameter.name()),
            );
            if !users.is_empty() {
                return Err(ProjectError::InUse {
                    entity: format!("parameter '{}'", parameter.name()),
                    users,
                });
            }
        }
        let users = self.parameter_users(id);
        if !users.is_empty() && !inline {
            let name = self
                .definition
                .expressions
                .parameter(id)
                .map(|parameter| parameter.name().to_owned())
                .unwrap_or_default();
            return Err(ProjectError::ParameterUsed { name, users });
        }
        let expressions = &mut self.definition.expressions;
        let deleted = if users.is_empty() {
            expressions
                .delete_parameter(id)
                .map(|changes| (changes, Vec::new()))
        } else {
            expressions.inline_parameter(id)
        };
        let (changes, rewritten) = deleted.map_err(|error| match error {
            EngineError::InvalidParameterId => ProjectError::ParameterNotFound(id),
            error => error.into(),
        })?;
        let mut changes = self.finish_parameter_edit(changes);
        changes.inlined = rewritten
            .into_iter()
            .map(|(expression, before, after)| InlinedExpression {
                expression,
                before,
                after,
            })
            .collect();
        Ok(changes)
    }

    /// Puts back the expressions an inlining deletion rewrote, once the
    /// parameter is there again: each that still reads as the deletion
    /// left it; one edited since stays as it is.
    pub fn restore_inlined(
        &mut self,
        restore: &[InlinedExpression],
    ) -> Result<ParameterChanges, ProjectError> {
        let mut changes = ChangeSet::default();
        for item in restore {
            let unchanged = self
                .definition
                .expressions
                .expression(item.expression)
                .is_some_and(|expression| expression.source() == item.after);
            if unchanged {
                changes.merge(
                    self.definition
                        .expressions
                        .set_expression(item.expression, item.before.clone())?,
                );
            }
        }
        Ok(self.finish_parameter_edit(changes))
    }

    pub fn materials(&self) -> Vec<MaterialInfo> {
        self.definition
            .materials
            .infos(&self.definition.expressions)
    }

    pub fn material(&self, id: MaterialId) -> Option<MaterialInfo> {
        self.definition
            .materials
            .info(id, &self.definition.expressions)
    }

    pub fn create_material(&mut self, input: MaterialInput) -> Result<MaterialId, ProjectError> {
        let definition = &mut self.definition;
        let (id, changes) = definition
            .materials
            .create(input, &mut definition.expressions)?;
        self.finish_entity_edit(&changes);
        Ok(id)
    }

    /// Applies a patch, all of it or nothing. Built-in materials accept only
    /// a new name and color.
    pub fn update_material(
        &mut self,
        id: MaterialId,
        patch: MaterialPatch,
    ) -> Result<(), ProjectError> {
        let definition = &mut self.definition;
        let changes = definition
            .materials
            .update(id, patch, &mut definition.expressions)?;
        self.finish_entity_edit(&changes);
        Ok(())
    }

    /// Deletes a material. Rejected for built-in materials and for materials
    /// in use; the error lists the users.
    pub fn delete_material(&mut self, id: MaterialId) -> Result<(), ProjectError> {
        let definition = &mut self.definition;
        let material = definition
            .materials
            .get(id)
            .ok_or(ProjectError::MaterialNotFound(id))?;
        let mut users = definition.geometry.using_material(id);
        if definition.domain.background() == id {
            users.insert(0, "the domain background".to_owned());
        }
        if !users.is_empty() {
            return Err(ProjectError::InUse {
                entity: format!("material '{}'", material.name()),
                users,
            });
        }
        let changes = definition
            .materials
            .delete(id, &mut definition.expressions)?;
        self.finish_entity_edit(&changes);
        Ok(())
    }

    pub fn domain(&self) -> DomainInfo {
        let definition = &self.definition;
        let engine = &definition.expressions;
        let units = &definition.units;
        let band = &definition.frequencies_of_interest;
        let hz = |field: ExprField, spec| {
            field
                .value(spec, engine)
                .constant()
                .map(|value| value * units.si_factor(Quantity::Frequency))
        };
        let auto = match (
            hz(band.start, &FREQUENCY_START),
            hz(band.end, &FREQUENCY_END),
        ) {
            (Some(start), Some(end)) if start > 0.0 && end >= start => ExpressionValue::Value {
                value: crate::data::domain::auto_padding(Interval { start, end })
                    / units.si_factor(Quantity::Length),
            },
            _ => ExpressionValue::Error {
                error: ExpressionErrorKind::Invalid,
                message: "automatic padding needs valid frequencies of interest".into(),
            },
        };
        definition.domain.info(engine, auto)
    }

    /// Applies a patch, all of it or nothing.
    pub fn update_domain(&mut self, patch: DomainPatch) -> Result<(), ProjectError> {
        let definition = &mut self.definition;
        let changes =
            definition
                .domain
                .update(patch, &definition.materials, &mut definition.expressions)?;
        self.finish_entity_edit(&changes);
        Ok(())
    }

    /// Every geometry node, in id order.
    pub fn geometry(&self) -> Vec<NodeInfo> {
        let placer = self.placer();
        self.definition
            .geometry
            .ids()
            .into_iter()
            .filter_map(|id| self.node_info(id, &placer))
            .collect()
    }

    fn placer(&self) -> crate::data::placing::Placer {
        let units = self.definition.units;
        crate::data::placing::Placer::new(&self.definition, &|quantity| units.si_factor(quantity))
    }

    /// The node with its placed map and bounds from `placer`.
    fn node_info(&self, id: NodeId, placer: &crate::data::placing::Placer) -> Option<NodeInfo> {
        let definition = &self.definition;
        let mut info =
            definition
                .geometry
                .info(id, &definition.expressions, definition.node_index(id))?;
        let length = definition.units.si_factor(Quantity::Length);
        let (placed_map, bounds) = placer.node_frame(id, length);
        info.placed_map = placed_map;
        info.bounds = bounds;
        Some(info)
    }

    /// Every tag of the geometry, in order, with the nodes that carry it
    /// and the boards whose content does.
    pub fn geometry_tags(&self) -> Vec<TagInfo> {
        self.definition.geometry_tags()
    }

    /// The nodes of `tag`, with all in them, and the boards whose content
    /// carries it, in id order.
    pub fn tagged_nodes(&self, tag: &str) -> Vec<NodeInfo> {
        let placer = self.placer();
        self.definition
            .tagged(tag)
            .into_iter()
            .filter_map(|id| self.node_info(id, &placer))
            .collect()
    }

    /// Enables or disables the nodes, elements, excitations and outputs
    /// that carry `tag`; what it changed. What is in a node follows it, as
    /// ever.
    pub fn set_tag_enabled(
        &mut self,
        tag: &str,
        enabled: bool,
    ) -> Result<TagChanges, ProjectError> {
        self.atomically(|definition| definition.set_tag_enabled(tag, enabled))
    }

    pub fn node(&self, id: NodeId) -> Option<NodeInfo> {
        self.definition.geometry.get(id)?;
        self.node_info(id, &self.placer())
    }

    /// The geometry as a tree: the top's nodes in order, each with its
    /// children.
    pub fn geometry_tree(&self) -> Vec<NodeTree> {
        self.subtree(None)
    }

    /// The nodes whose fields use copy indices, with their fields per copy.
    /// Each masked array's copy states.
    pub fn cell_states(&self) -> Vec<crate::data::node::ArrayCells> {
        self.definition
            .geometry
            .cell_states(&self.definition.expressions, &self.definition.masks)
    }

    pub fn graded_copies(&self) -> Vec<NodeCopies> {
        self.definition
            .geometry
            .graded_copies(&self.definition.expressions, &self.definition.masks)
    }

    fn subtree(&self, parent: Option<NodeId>) -> Vec<NodeTree> {
        self.definition
            .children(parent)
            .into_iter()
            .filter_map(|id| {
                Some(NodeTree {
                    node: self.node(id)?,
                    children: self.subtree(Some(id)),
                })
            })
            .collect()
    }

    /// The node a reference names.
    pub fn resolve_node(&self, reference: &NodeRef) -> Result<NodeId, ProjectError> {
        self.definition.geometry.resolve(reference)
    }

    pub fn object_ids(&self) -> Vec<NodeId> {
        self.definition
            .geometry
            .iter()
            .filter(|(_, node)| matches!(node.kind(), NodeKind::Object { .. }))
            .map(|(id, _)| id)
            .collect()
    }

    /// Runs `edit`, keeping its changes only if it succeeds: then it is one
    /// edit of the project.
    fn atomically<T>(
        &mut self,
        edit: impl FnOnce(&mut ProjectDefinition) -> Result<T, ProjectError>,
    ) -> Result<T, ProjectError> {
        let before = self.definition.clone();
        match edit(&mut self.definition) {
            Ok(result) => {
                self.finish_entity_edit(&ChangeSet::default());
                Ok(result)
            }
            Err(error) => {
                self.definition = before;
                Err(error)
            }
        }
    }

    /// The part models, each with the elements that name it.
    pub fn part_models(&self) -> Vec<PartModelInfo> {
        let definition = &self.definition;
        definition
            .part_models
            .iter()
            .map(|(number, model)| part_model_info(number, model, &definition.elements))
            .collect()
    }

    /// Reads a Touchstone file as a block for an element of this project,
    /// fitted, without changing the project. A project in 1D or 2D takes
    /// one-port blocks only, which a note says of a block of more.
    pub fn read_block(
        &self,
        input: &crate::data::part_model::BlockReadInput,
    ) -> Result<crate::data::part_model::BlockRead, ProjectError> {
        let mut read = crate::data::part_model::read_block(input).map_err(|error| {
            ProjectError::InvalidElement(format!("'{}': {error}", input.file_name))
        })?;
        let dimension = self.definition.domain.dimension();
        if read.fit.ports > 1 && dimension != Dimension::Three {
            read.notes.push(format!(
                "a {} project takes one-port blocks only: keep one terminal",
                match dimension {
                    Dimension::One => "1D",
                    _ => "2D",
                }
            ));
        }
        Ok(read)
    }

    /// Keeps a Touchstone file as part number `number`'s model, replacing
    /// the one it had.
    pub fn set_part_model(
        &mut self,
        number: &str,
        input: PartModelInput,
    ) -> Result<PartModelInfo, ProjectError> {
        let number = number.trim();
        if number.is_empty() {
            return Err(ProjectError::InvalidPartModel(
                "a part number is not empty".into(),
            ));
        }
        // A SPICE library has `.model` lines; a Touchstone file has none.
        let spice = input
            .content
            .lines()
            .any(|line| line.trim_start().to_ascii_lowercase().starts_with(".model"));
        let data = if spice {
            read_spice_diode(&input.content, number).map(PartData::Diode)
        } else {
            read_touchstone(&input.content, &input.file_name).map(PartData::Network)
        }
        .map_err(|error| {
            ProjectError::InvalidPartModel(format!("'{}': {error}", input.file_name))
        })?;
        let model = PartModel {
            pads: input.pads,
            reference: input.reference,
            ..PartModel::plain(input.file_name, data)
        };
        self.store_part_model(number, model)
    }

    /// Changes part number `number`'s pads or reference pad.
    pub fn update_part_model(
        &mut self,
        number: &str,
        patch: PartModelPatch,
    ) -> Result<PartModelInfo, ProjectError> {
        let mut model = self
            .definition
            .part_models
            .get(number)
            .ok_or_else(|| ProjectError::PartModelNotFound(number.to_owned()))?
            .clone();
        if let Some(pads) = patch.pads {
            model.pads = pads;
        }
        if let Some(reference) = patch.reference {
            model.reference = reference;
        }
        self.store_part_model(number, model)
    }

    /// Keeps a Touchstone file as named state `name` of part number
    /// `number`'s model: replaces the state of that name, or adds it last;
    /// makes the model when there is none. A model of one file, without
    /// states, is refused.
    pub fn set_part_state(
        &mut self,
        (number, name): (&str, &str),
        input: PartStateInput,
    ) -> Result<PartModelInfo, ProjectError> {
        let (number, name) = (number.trim(), name.trim());
        if number.is_empty() || name.is_empty() {
            return Err(ProjectError::InvalidPartModel(
                "a part number and a state's name are not empty".into(),
            ));
        }
        let data = read_touchstone(&input.content, &input.file_name)
            .map(PartData::Network)
            .map_err(|error| {
                ProjectError::InvalidPartModel(format!("'{}': {error}", input.file_name))
            })?;
        let model = match self.definition.part_models.get(number) {
            None => PartModel {
                state: Some(name.to_owned()),
                ..PartModel::plain(input.file_name, data)
            },
            Some(model) if model.state.is_none() => {
                return Err(ProjectError::InvalidPartModel(format!(
                    "part model '{number}' is one file, '{}', without states: delete it to \
                     give it states",
                    model.file_name
                )));
            }
            Some(model) => {
                let mut model = model.clone();
                if model.state.as_deref() == Some(name) {
                    model.file_name = input.file_name;
                    model.data = data;
                } else if let Some(state) = model.states.iter_mut().find(|s| s.name == name) {
                    state.file_name = input.file_name;
                    state.data = data;
                } else {
                    model.states.push(PartState {
                        name: name.to_owned(),
                        file_name: input.file_name,
                        data,
                    });
                }
                model
            }
        };
        self.store_part_model(number, model)
    }

    /// Removes named state `name` of part number `number`'s model; its
    /// last state removes the model.
    pub fn delete_part_state(&mut self, number: &str, name: &str) -> Result<(), ProjectError> {
        let mut model = self
            .definition
            .part_models
            .get(number)
            .ok_or_else(|| ProjectError::PartModelNotFound(number.to_owned()))?
            .clone();
        if model.state.as_deref() == Some(name) {
            if model.states.is_empty() {
                return self.delete_part_model(number);
            }
            let next = model.states.remove(0);
            model.state = Some(next.name);
            model.file_name = next.file_name;
            model.data = next.data;
        } else {
            let before = model.states.len();
            model.states.retain(|state| state.name != name);
            if model.states.len() == before {
                return Err(ProjectError::PartModelNotFound(format!(
                    "{number}, state '{name}'"
                )));
            }
        }
        self.store_part_model(number, model).map(|_| ())
    }

    /// Checks and keeps `model` as part number `number`'s, and places the
    /// boards' multipin parts again.
    fn store_part_model(
        &mut self,
        number: &str,
        model: PartModel,
    ) -> Result<PartModelInfo, ProjectError> {
        model
            .check()
            .map_err(|error| ProjectError::InvalidPartModel(format!("'{number}': {error}")))?;
        self.atomically(|definition| {
            definition.part_models.insert(number.to_owned(), model);
            definition.refresh_multipins()?;
            Ok(part_model_info(
                number,
                &definition.part_models[number],
                &definition.elements,
            ))
        })
    }

    /// The footprint files, each with the parts that use it.
    pub fn footprints(&self) -> Vec<crate::data::footprints::FootprintInfo> {
        self.definition
            .footprints
            .iter()
            .map(|(name, file)| self.footprint_info(name, file))
            .collect()
    }

    fn footprint_info(
        &self,
        name: &str,
        file: &crate::data::footprints::FootprintFile,
    ) -> crate::data::footprints::FootprintInfo {
        let read = crate::data::footprints::read(&file.content.0).ok();
        crate::data::footprints::FootprintInfo {
            name: name.to_owned(),
            file_name: file.file_name.clone(),
            source: board::hash(&file.content.0),
            pads: read
                .as_ref()
                .map(|read| crate::data::footprints::pad_numbers(&read.1))
                .unwrap_or_default(),
            notes: read.map(|read| read.2.clone()).unwrap_or_default(),
            parts: self.footprint_users(name),
        }
    }

    /// The drawn boards' parts whose package is `name`.
    fn footprint_users(&self, name: &str) -> Vec<NodeId> {
        self.definition
            .geometry
            .iter()
            .filter(|(_, node)| {
                matches!(node.kind(), NodeKind::BoardPart { footprint: Some(f) } if f.package == name)
            })
            .map(|(id, _)| id)
            .collect()
    }

    /// Reads and keeps a footprint file under the name its footprint gives,
    /// replacing a file of that name: every part of that package changes.
    pub fn set_footprint(
        &mut self,
        input: crate::data::footprints::FootprintInput,
    ) -> Result<crate::data::footprints::FootprintInfo, ProjectError> {
        let read = crate::data::footprints::read(&input.content).map_err(|error| {
            ProjectError::InvalidFootprint(format!("{}: {error}", input.file_name))
        })?;
        let name = read.0.clone();
        if crate::data::drawn_board::package(&name).is_some() {
            return Err(ProjectError::InvalidFootprint(format!(
                "'{name}' is a built-in chip size; rename the footprint in the file"
            )));
        }
        let file = crate::data::footprints::FootprintFile {
            file_name: input.file_name,
            content: board::BoardText(input.content.into()),
        };
        self.atomically(|definition| {
            definition.footprints.insert(name.clone(), file);
            Ok(())
        })?;
        Ok(self.footprint_info(&name, &self.definition.footprints[&name]))
    }

    /// Removes footprint `name`; refused while a part uses it.
    pub fn delete_footprint(&mut self, name: &str) -> Result<(), ProjectError> {
        if !self.definition.footprints.contains_key(name) {
            return Err(ProjectError::FootprintNotFound(name.to_owned()));
        }
        let users = self.footprint_users(name);
        if !users.is_empty() {
            return Err(ProjectError::InUse {
                entity: format!("footprint '{name}'"),
                users: users
                    .iter()
                    .map(|&id| format!("'{}'", self.definition.geometry.path(id)))
                    .collect(),
            });
        }
        self.atomically(|definition| {
            definition.footprints.remove(name);
            Ok(())
        })
    }

    /// Removes part number `number`'s model: its elements run as their
    /// circuits, but multipin parts', which go.
    pub fn delete_part_model(&mut self, number: &str) -> Result<(), ProjectError> {
        if !self.definition.part_models.contains_key(number) {
            return Err(ProjectError::PartModelNotFound(number.to_owned()));
        }
        self.atomically(|definition| {
            definition.part_models.remove(number);
            definition.refresh_multipins()
        })
    }

    /// Imports a KiCad board as a new board node, with materials for its
    /// dielectrics and, when asked, elements for its components.
    pub fn import_board(&mut self, input: BoardImport) -> Result<BoardImported, ProjectError> {
        self.atomically(|definition| definition.import_board(input))
    }

    /// Replaces a board node's file, keeping its settings.
    pub fn reimport_board(
        &mut self,
        id: NodeId,
        input: BoardReimport,
    ) -> Result<BoardImported, ProjectError> {
        if !self.definition.geometry.contains(id) {
            return Err(ProjectError::NodeNotFound(id));
        }
        self.atomically(|definition| definition.reimport_board(id, input))
    }

    /// A board file as the GUI shows it, in project units, without
    /// importing it: what an import would bring.
    pub fn preview_board(
        &self,
        file_name: String,
        content: String,
    ) -> Result<board::BoardView, ProjectError> {
        let file = BoardFile {
            name: file_name,
            content: BoardText(content.into()),
        };
        let board = board::read(&file).map_err(|error| {
            ProjectError::InvalidNode(format!("board file '{}': {error}", file.name))
        })?;
        Ok(board::view(
            &file,
            &board,
            self.definition.units.si_factor(Quantity::Length),
        ))
    }

    /// Drawn board `id` as KiCad files: a footprint holding each net's
    /// copper as pads, a symbol with a pin per net, and its parts to place.
    pub fn export_kicad(
        &self,
        id: NodeId,
    ) -> Result<crate::data::kicad_export::KicadExport, ProjectError> {
        let node = self
            .definition
            .geometry
            .get(id)
            .ok_or(ProjectError::NodeNotFound(id))?;
        if !crate::data::drawn_board::is_drawn(node.kind()) {
            return Err(ProjectError::InvalidNode(format!(
                "'{}' is not a drawn board: only a board drawn here is exported",
                self.definition.geometry.path(id)
            )));
        }
        let units = &self.definition.units;
        let drawn =
            crate::data::drawn_board::evaluate(&self.definition, id, &|q| units.si_factor(q))
                .map_err(ProjectError::InvalidNode)?;
        if let Some((node, message)) = drawn.issues.first() {
            return Err(ProjectError::InvalidNode(format!(
                "'{}': {message}; fix it before exporting",
                self.definition.geometry.path(*node)
            )));
        }
        let mut values = BTreeMap::new();
        for element in self.elements() {
            let Some(NodeRef::Id(parent)) = element.placing.parent else {
                continue;
            };
            let value = |info: &Option<ExprInfo>, unit: &str, factor: Real| {
                info.as_ref()
                    .and_then(|info| info.value.constant())
                    .map(|v| {
                        format!(
                            "{}{unit}",
                            crate::data::kicad_export::engineering(v * factor)
                        )
                    })
            };
            let text = element.model.clone().or_else(|| match &element.circuit {
                crate::data::element::Circuit::Rlc {
                    resistance,
                    inductance,
                    capacitance,
                    ..
                } => [
                    value(resistance, "Ω", 1.0),
                    value(inductance, "H", units.si_factor(Quantity::Inductance)),
                    value(capacitance, "F", units.si_factor(Quantity::Capacitance)),
                ]
                .into_iter()
                .flatten()
                .reduce(|a, b| format!("{a} {b}")),
                _ => None,
            });
            if let Some(text) = text {
                values.insert(parent, text);
            }
        }
        crate::data::kicad_export::export(&self.definition, id, &drawn, &values)
            .map_err(ProjectError::InvalidNode)
    }

    /// A board node's board as the GUI shows it, in project units.
    pub fn board_view(&self, id: NodeId) -> Result<board::BoardView, ProjectError> {
        if let Some(node) = self.definition.geometry.get(id)
            && crate::data::drawn_board::is_drawn(node.kind())
        {
            let units = &self.definition.units;
            let drawn =
                crate::data::drawn_board::evaluate(&self.definition, id, &|q| units.si_factor(q))
                    .map_err(ProjectError::InvalidNode)?;
            return Ok(crate::data::drawn_board::view(
                &self.definition,
                id,
                &drawn,
                units.si_factor(Quantity::Length),
            ));
        }
        let board = self.board(id)?;
        let definition = &self.definition;
        let Some(NodeKind::Board {
            source: Some(source),
            ..
        }) = definition.geometry.get(id).map(|n| n.kind())
        else {
            unreachable!("read");
        };
        let file = &definition.boards[source];
        Ok(board::view(
            file,
            &board,
            definition.units.si_factor(Quantity::Length),
        ))
    }

    /// Imports an STL file as a new mesh node.
    pub fn import_mesh(&mut self, input: MeshImport) -> Result<MeshImported, ProjectError> {
        self.atomically(|definition| definition.import_mesh(input))
    }

    /// Replaces a mesh node's triangles, keeping its settings.
    pub fn reimport_mesh(
        &mut self,
        id: NodeId,
        input: MeshReimport,
    ) -> Result<MeshImported, ProjectError> {
        if !self.definition.geometry.contains(id) {
            return Err(ProjectError::NodeNotFound(id));
        }
        self.atomically(|definition| definition.reimport_mesh(id, input))
    }

    /// A mesh node's triangles as the GUI shows them.
    pub fn mesh_view(&self, id: NodeId) -> Result<mesh::MeshView, ProjectError> {
        if !self.definition.geometry.contains(id) {
            return Err(ProjectError::NodeNotFound(id));
        }
        self.definition
            .mesh_of(id)
            .map(mesh::view)
            .map_err(ProjectError::InvalidNode)
    }

    /// The surface the server makes of a boolean with bevels, an offset or
    /// a shell, as the model has it now.
    pub fn surface_view(
        &self,
        id: NodeId,
    ) -> Result<crate::data::edge_bevels::SurfaceView, ProjectError> {
        use crate::data::model::{Body, IssueTarget};

        let node = self
            .definition
            .geometry
            .get(id)
            .ok_or(ProjectError::NodeNotFound(id))?;
        let nodes = &self.definition.geometry;
        let beveled = matches!(node.kind(), NodeKind::Boolean { bevels, .. } if !bevels.is_empty());
        let holds_wraps = matches!(node.kind(), NodeKind::Boolean { .. })
            && nodes.ids().into_iter().any(|inner| {
                nodes.get(inner).is_some_and(|inner| inner.kind().wraps())
                    && nodes.ancestors(Some(inner)).contains(&id)
            });
        let lofts = matches!(node.kind(), NodeKind::Loft { .. });
        let holds_lofts = matches!(node.kind(), NodeKind::Boolean { .. })
            && nodes.ids().into_iter().any(|inner| {
                nodes
                    .get(inner)
                    .is_some_and(|inner| matches!(inner.kind(), NodeKind::Loft { .. }))
                    && nodes.ancestors(Some(inner)).contains(&id)
            });
        if !beveled && !holds_wraps && !node.kind().wraps() && !lofts && !holds_lofts {
            return Err(ProjectError::InvalidNode(
                "only an offset, a shell, a loft, or a boolean with bevels or one of those in \
                 it has a surface the server makes"
                    .into(),
            ));
        }
        fn find<'a>(body: &'a Body, id: NodeId, out: &mut Vec<&'a Body>) {
            match body {
                Body::Beveled { id: own, .. }
                | Body::Offset { id: own, .. }
                | Body::Shell { id: own, .. }
                    if *own == id =>
                {
                    out.push(body)
                }
                Body::Beveled { inner, .. }
                | Body::Offset { inner, .. }
                | Body::Shell { inner, .. } => find(inner, id, out),
                Body::Boolean { operands, .. } => {
                    operands.iter().for_each(|operand| find(operand, id, out))
                }
                Body::Shape { id: own, .. } if *own == id => out.push(body),
                Body::Shape { .. } | Body::Mesh { .. } => {}
            }
        }
        let model = Model::build(0, &self.definition);
        let issues: Vec<String> = model
            .issues
            .iter()
            .filter(|issue| issue.target == IssueTarget::Node { id })
            .map(|issue| issue.message.clone())
            .collect();
        // Each copy, when it is in copy nodes.
        let mut bodies = Vec::new();
        for object in &model.geometry {
            if beveled || node.kind().wraps() || lofts {
                find(&object.body, id, &mut bodies);
            } else if object.id == id {
                bodies.push(&object.body);
            }
        }
        if bodies.is_empty() {
            return Err(ProjectError::InvalidNode(match issues.first() {
                Some(issue) => issue.clone(),
                None => format!(
                    "the {} is not in the model, or fills nothing",
                    node.kind().name()
                ),
            }));
        }
        let outlines = bodies
            .iter()
            .map(|body| body.outline(self.definition.domain.dimension()))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| {
                ProjectError::InvalidNode("a field of it has no constant value yet".into())
            })?;
        let bounds = outlines[0].bounds();
        let corner = |p: &Point<Real>| [p.x.unwrap_or(0.0), p.y.unwrap_or(0.0), p.z.unwrap_or(0.0)];
        let (low, high) = (corner(&bounds.min), corner(&bounds.max));
        let diagonal = (0..3)
            .map(|i| (high[i] - low[i]).powi(2))
            .sum::<Real>()
            .sqrt();
        let step = match bodies[0] {
            Body::Beveled { bevels, .. } => {
                let smallest = bevels
                    .iter()
                    .filter_map(|bevel| bevel.size.constant())
                    .fold(Real::INFINITY, Real::min);
                (smallest / 4.0).clamp(diagonal / 400.0, diagonal / 40.0)
            }
            _ => diagonal / 120.0,
        };
        let unit = self.definition.units.si_factor(Quantity::Length);
        Ok(crate::data::edge_bevels::view(
            &outlines, step, unit, issues,
        ))
    }

    /// A board node's board as read from its file.
    pub fn board(
        &self,
        id: NodeId,
    ) -> Result<std::sync::Arc<crate::data::kicad::Board>, ProjectError> {
        if !self.definition.geometry.contains(id) {
            return Err(ProjectError::NodeNotFound(id));
        }
        self.definition
            .board_of(id)
            .map_err(ProjectError::InvalidNode)
    }

    /// Creates a node and its children; none if any is rejected.
    pub fn create_node(&mut self, input: NodeInput) -> Result<NodeId, ProjectError> {
        self.atomically(|definition| {
            let id = definition.create_node(input, None)?;
            definition.check_placements()?;
            Ok(id)
        })
    }

    /// Applies a patch, all of it or nothing.
    pub fn update_node(&mut self, id: NodeId, patch: NodePatch) -> Result<(), ProjectError> {
        self.atomically(|definition| {
            definition.update_node(id, patch)?;
            definition.check_placements()
        })
    }

    /// Replaces a wire by an object of a tube on its points, of its radius
    /// and material, keeping its id, name, place, transform and tags.
    pub fn wire_to_tube(&mut self, id: NodeId) -> Result<(), ProjectError> {
        self.atomically(|definition| {
            definition.wire_to_tube(id)?;
            definition.check_placements()
        })
    }

    /// Deletes a node; one holding others only `with_contents`.
    pub fn delete_node(&mut self, id: NodeId, with_contents: bool) -> Result<(), ProjectError> {
        self.atomically(|definition| definition.delete_node(id, with_contents))
    }

    /// Applies `edits` in order, all or none, as one edit; returns the node
    /// each acted on (a created one's new id).
    pub fn edit_geometry(&mut self, edits: Vec<GeometryEdit>) -> Result<Vec<NodeId>, ProjectError> {
        self.atomically(|definition| {
            edits
                .into_iter()
                .enumerate()
                .map(|(index, edit)| {
                    definition.edit_geometry(edit).map_err(|error| {
                        ProjectError::InvalidNode(format!("edit {index}: {error}"))
                    })
                })
                .collect()
        })
    }

    /// The model `edits` would give, without applying them: what a dry run
    /// reports.
    pub fn try_geometry_edits(
        &self,
        edits: Vec<GeometryEdit>,
    ) -> Result<(Vec<NodeId>, Model), ProjectError> {
        let mut trial = Project {
            definition: self.definition.clone(),
            revision: self.revision,
            dirty: true,
            model: None,
            saved_fingerprint: None,
        };
        let ids = trial.edit_geometry(edits)?;
        let model = trial.update_model().clone();
        Ok((ids, model))
    }

    /// The node's origin and its shape's features, where they are now, in
    /// the project's length unit.
    pub fn anchor_points(&self, id: NodeId) -> Result<Vec<AnchorPoint>, ProjectError> {
        self.definition.anchor_points(id)
    }

    /// What fills `point`, in the project's length unit, as the solvers
    /// would see it: the front object or boolean there, or the background.
    pub fn content_at(&self, point: Point<Real>) -> PointContent {
        let definition = &self.definition;
        let length = definition.units.si_factor(Quantity::Length);
        let point = Point {
            anchor: None,
            x: point.x.map(|x| x * length),
            y: point.y.map(|y| y * length),
            z: point.z.map(|z| z * length),
        };
        let model = Model::build(self.revision, definition);
        let dimension = definition.domain.dimension();
        let front = model.geometry.iter().rev().find(|object| {
            object
                .outline(dimension)
                .is_some_and(|outline| outline.contains(&point))
        });
        let material = front.map_or(definition.domain.background(), |object| object.material);
        PointContent {
            node: front.map(|object| object.id),
            path: front.map(|object| object.name.clone()),
            material,
            material_name: definition
                .materials
                .get(material)
                .map(|material| material.name().to_owned())
                .unwrap_or_default(),
        }
    }

    pub fn create_object(&mut self, input: ObjectInput) -> Result<NodeId, ProjectError> {
        self.create_node(input.into())
    }

    /// Applies a patch, all of it or nothing.
    pub fn update_object(&mut self, id: NodeId, patch: ObjectPatch) -> Result<(), ProjectError> {
        self.update_node(id, patch.into())
    }

    pub fn delete_object(&mut self, id: NodeId) -> Result<(), ProjectError> {
        self.delete_node(id, false)
    }

    pub fn elements(&self) -> Vec<ElementInfo> {
        self.definition.elements.infos(&self.definition.expressions)
    }

    pub fn element(&self, id: ElementId) -> Option<ElementInfo> {
        self.definition
            .elements
            .info(id, &self.definition.expressions)
    }

    pub fn create_element(&mut self, mut input: ElementInput) -> Result<ElementId, ProjectError> {
        let definition = &mut self.definition;
        definition.check_spots(element_spots(&mut input.position, input.end.as_mut()))?;
        let ends = [
            Some(end_of(&input.position)),
            input.end.as_ref().map(end_of),
        ];
        definition.check_placing(&mut input.placing, Some(ends))?;
        let (id, changes) = definition.elements.create(
            input,
            definition.domain.dimension(),
            &mut definition.expressions,
        )?;
        self.finish_entity_edit(&changes);
        Ok(id)
    }

    /// Applies a patch, all of it or nothing.
    pub fn update_element(
        &mut self,
        id: ElementId,
        mut patch: ElementPatch,
    ) -> Result<(), ProjectError> {
        let definition = &mut self.definition;
        let stored = definition
            .elements
            .get(id)
            .ok_or(ProjectError::ElementNotFound(id))?;
        let position = match &patch.position {
            Some(position) => end_of(position),
            None => end_of(stored.position()),
        };
        let end = match &patch.end {
            Some(end) => end.as_ref().map(end_of),
            None => stored.end().map(end_of),
        };
        let mut placing = patch.placing.applied(stored.placing());
        let mut position_point = patch.position.take();
        let mut end_point = patch.end.take();
        if let Some(position) = &mut position_point {
            definition.check_spots(element_spots(position, None))?;
        }
        if let Some(Some(end)) = &mut end_point {
            definition.check_spots(vec![Spot::Point {
                path: "end".into(),
                point: end,
                axes: Vec::new(),
            }])?;
        }
        let resolve = |point: &Option<Point<String>>, (offset, _): (bool, Option<Anchor>)| {
            (
                offset,
                point.as_ref().and_then(|point| point.anchor.clone()),
            )
        };
        let ends = [
            Some(match &position_point {
                Some(_) => resolve(&position_point, position),
                None => end_of(stored.position()),
            }),
            match &end_point {
                Some(point) => end.map(|end| resolve(point, end)),
                None => end,
            },
        ];
        definition.check_placing(&mut placing, Some(ends))?;
        patch.position = position_point;
        patch.end = end_point;
        if patch.placing.parent.is_some() {
            patch.placing.parent = Some(placing.parent);
        }
        if patch.placing.tags.is_some() {
            patch.placing.tags = Some(placing.tags);
        }
        let changes = definition.elements.update(
            id,
            patch,
            definition.domain.dimension(),
            &mut definition.expressions,
        )?;
        self.finish_entity_edit(&changes);
        Ok(())
    }

    pub fn delete_element(&mut self, id: ElementId) -> Result<(), ProjectError> {
        let definition = &mut self.definition;
        let changes = definition
            .elements
            .delete(id, &mut definition.expressions)?;
        definition.setups.forget(Switchable::Element(id));
        self.finish_entity_edit(&changes);
        Ok(())
    }

    /// Replaces the whole geometry with `inputs` and their children. The
    /// new nodes get new ids; setups forget the nodes they left out.
    /// Nothing changes if any node is rejected.
    pub fn replace_geometry(&mut self, inputs: Vec<NodeInput>) -> Result<(), ProjectError> {
        self.atomically(|definition| {
            let placed: Vec<String> = definition
                .loads()
                .into_iter()
                .filter(|load| load.parent.is_some() || !load.anchors.is_empty())
                .map(|load| load.label)
                .collect();
            if !placed.is_empty() {
                return Err(ProjectError::InUse {
                    entity: "the geometry".into(),
                    users: placed,
                });
            }
            let changes = definition.geometry.clear(&mut definition.expressions);
            drop(changes);
            definition.order = Order::default();
            definition.setups.forget_geometry();
            for input in inputs {
                definition.create_node(input, None)?;
            }
            Ok(())
        })
    }

    pub fn signals(&self) -> Vec<SignalInfo> {
        self.definition.signals.infos(&self.definition.expressions)
    }

    pub fn signal(&self, id: SignalId) -> Option<SignalInfo> {
        self.definition
            .signals
            .info(id, &self.definition.expressions)
    }

    pub fn create_signal(&mut self, input: SignalInput) -> Result<SignalId, ProjectError> {
        let definition = &mut self.definition;
        let (id, changes) = definition
            .signals
            .create(input, &mut definition.expressions)?;
        self.finish_entity_edit(&changes);
        Ok(id)
    }

    /// Applies a patch, all of it or nothing. The built-in signal accepts
    /// only a new name.
    pub fn update_signal(&mut self, id: SignalId, patch: SignalPatch) -> Result<(), ProjectError> {
        let definition = &mut self.definition;
        let changes = definition
            .signals
            .update(id, patch, &mut definition.expressions)?;
        self.finish_entity_edit(&changes);
        Ok(())
    }

    /// Deletes a signal. Rejected for the built-in signal and for signals in
    /// use; the error lists the users.
    pub fn delete_signal(&mut self, id: SignalId) -> Result<(), ProjectError> {
        let definition = &mut self.definition;
        let signal = definition
            .signals
            .get(id)
            .ok_or(ProjectError::SignalNotFound(id))?;
        let users: Vec<_> = definition
            .excitations
            .using_signal(id)
            .into_iter()
            .map(|name| format!("excitation '{name}'"))
            .chain(
                definition
                    .setups
                    .using_signal(id)
                    .into_iter()
                    .map(|name| format!("setup '{name}'")),
            )
            .collect();
        if !users.is_empty() {
            return Err(ProjectError::InUse {
                entity: format!("signal '{}'", signal.name()),
                users,
            });
        }
        let changes = definition.signals.delete(id, &mut definition.expressions)?;
        self.finish_entity_edit(&changes);
        Ok(())
    }

    pub fn excitations(&self) -> Vec<ExcitationInfo> {
        self.definition
            .excitations
            .infos(&self.definition.expressions)
    }

    pub fn excitation(&self, id: ExcitationId) -> Option<ExcitationInfo> {
        self.definition
            .excitations
            .info(id, &self.definition.expressions)
    }

    /// Creates an excitation, driven by the built-in signal unless the input
    /// names one.
    pub fn create_excitation(
        &mut self,
        input: ExcitationInput,
    ) -> Result<ExcitationId, ProjectError> {
        let signal = match input.signal {
            Some(signal) => self.check_signal(signal)?,
            None => self.definition.signals.builtin(),
        };
        let mut input = input;
        let definition = &mut self.definition;
        definition.check_spots(input.kind.spots(definition.domain.dimension()))?;
        let ends = kind_ends(input.kind.clone().ends_mut());
        definition.check_placing(&mut input.placing, ends)?;
        let (id, changes) = definition.excitations.create(
            &input.name,
            signal,
            input.kind,
            input.placing,
            definition.domain.dimension(),
            &mut definition.expressions,
        )?;
        self.finish_entity_edit(&changes);
        Ok(id)
    }

    /// Applies a patch, all of it or nothing.
    pub fn update_excitation(
        &mut self,
        id: ExcitationId,
        mut patch: ExcitationPatch,
    ) -> Result<(), ProjectError> {
        if let Some(signal) = patch.signal {
            self.check_signal(signal)?;
        }
        let definition = &mut self.definition;
        let stored = definition
            .excitations
            .get(id)
            .ok_or(ProjectError::ExcitationNotFound(id))?;
        let dimension = definition.domain.dimension();
        let mut placing = patch.placing.applied(stored.placing());
        let ends = match &mut patch.kind {
            Some(kind) => {
                let ends = kind_ends(kind.clone().ends_mut());
                definition.check_spots(kind.spots(dimension))?;
                ends
            }
            None => kind_ends(stored.kind().clone().ends_mut()),
        };
        let ends = ends.map(|ends| ends.map(|end| end.map(|end| resolved(definition, end))));
        definition.check_placing(&mut placing, ends)?;
        if patch.placing.parent.is_some() {
            patch.placing.parent = Some(placing.parent);
        }
        if patch.placing.tags.is_some() {
            patch.placing.tags = Some(placing.tags);
        }
        let changes = definition.excitations.update(
            id,
            patch,
            definition.domain.dimension(),
            &mut definition.expressions,
        )?;
        self.finish_entity_edit(&changes);
        Ok(())
    }

    /// Deletes an excitation. Rejected when an output lists it.
    pub fn delete_excitation(&mut self, id: ExcitationId) -> Result<(), ProjectError> {
        let definition = &mut self.definition;
        let excitation = definition
            .excitations
            .get(id)
            .ok_or(ProjectError::ExcitationNotFound(id))?;
        let users: Vec<_> = definition
            .outputs
            .using_excitation(id)
            .into_iter()
            .map(|name| format!("output '{name}'"))
            .chain(
                definition
                    .setups
                    .using_excitation(id)
                    .into_iter()
                    .map(|name| format!("setup '{name}'")),
            )
            .collect();
        if !users.is_empty() {
            return Err(ProjectError::InUse {
                entity: format!("excitation '{}'", excitation.name()),
                users,
            });
        }
        let changes = definition
            .excitations
            .delete(id, &mut definition.expressions)?;
        definition.setups.forget(Switchable::Excitation(id));
        self.finish_entity_edit(&changes);
        Ok(())
    }

    pub fn outputs(&self) -> Vec<OutputInfo> {
        self.definition.outputs.infos(&self.definition.expressions)
    }

    pub fn output(&self, id: OutputId) -> Option<OutputInfo> {
        self.definition
            .outputs
            .info(id, &self.definition.expressions)
    }

    pub fn create_output(&mut self, mut input: OutputInput) -> Result<OutputId, ProjectError> {
        self.check_excitations(&input.kind)?;
        let definition = &mut self.definition;
        definition.check_spots(input.kind.spots(definition.domain.dimension()))?;
        let ends = kind_ends(input.kind.clone().ends_mut());
        definition.check_placing(&mut input.placing, ends)?;
        let (id, changes) = definition.outputs.create(
            input,
            definition.domain.dimension(),
            &mut definition.expressions,
        )?;
        self.finish_entity_edit(&changes);
        Ok(id)
    }

    /// Applies a patch, all of it or nothing.
    pub fn update_output(
        &mut self,
        id: OutputId,
        mut patch: OutputPatch,
    ) -> Result<(), ProjectError> {
        if let Some(kind) = &patch.kind {
            self.check_excitations(kind)?;
        }
        let definition = &mut self.definition;
        let stored = definition
            .outputs
            .get(id)
            .ok_or(ProjectError::OutputNotFound(id))?;
        let dimension = definition.domain.dimension();
        let mut placing = patch.placing.applied(stored.placing());
        let ends = match &mut patch.kind {
            Some(kind) => {
                let ends = kind_ends(kind.clone().ends_mut());
                definition.check_spots(kind.spots(dimension))?;
                ends
            }
            None => kind_ends(stored.kind().clone().ends_mut()),
        };
        let ends = ends.map(|ends| ends.map(|end| end.map(|end| resolved(definition, end))));
        definition.check_placing(&mut placing, ends)?;
        if patch.placing.parent.is_some() {
            patch.placing.parent = Some(placing.parent);
        }
        if patch.placing.tags.is_some() {
            patch.placing.tags = Some(placing.tags);
        }
        let changes = definition.outputs.update(
            id,
            patch,
            definition.domain.dimension(),
            &mut definition.expressions,
        )?;
        self.finish_entity_edit(&changes);
        Ok(())
    }

    pub fn delete_output(&mut self, id: OutputId) -> Result<(), ProjectError> {
        let definition = &mut self.definition;
        let changes = definition.outputs.delete(id, &mut definition.expressions)?;
        definition.setups.forget(Switchable::Output(id));
        self.finish_entity_edit(&changes);
        Ok(())
    }

    pub fn setups(&self) -> Vec<SetupInfo> {
        self.definition.setups.infos(&self.definition.expressions)
    }

    pub fn setup(&self, id: SetupId) -> Option<SetupInfo> {
        self.definition
            .setups
            .info(id, &self.definition.expressions)
    }

    pub fn create_setup(&mut self, input: SetupInput) -> Result<SetupId, ProjectError> {
        self.check_setup_excitations(&input.setup)?;
        let definition = &mut self.definition;
        let (id, changes) = definition
            .setups
            .create(input, &mut definition.expressions)?;
        self.finish_entity_edit(&changes);
        Ok(id)
    }

    /// Applies a patch, all of it or nothing.
    pub fn update_setup(&mut self, id: SetupId, patch: SetupPatch) -> Result<(), ProjectError> {
        if let Some(setup) = &patch.setup {
            self.check_setup_excitations(setup)?;
        }
        let definition = &mut self.definition;
        let changes = definition
            .setups
            .update(id, patch, &mut definition.expressions)?;
        self.finish_entity_edit(&changes);
        Ok(())
    }

    pub fn delete_setup(&mut self, id: SetupId) -> Result<(), ProjectError> {
        let mut users = self.definition.sweeps.using_setup(id);
        users.extend(self.definition.optimizations.using_setup(id));
        if let Some(setup) = self.definition.setups.get(id)
            && !users.is_empty()
        {
            return Err(ProjectError::InUse {
                entity: format!("setup '{}'", setup.name()),
                users,
            });
        }
        let definition = &mut self.definition;
        let changes = definition.setups.delete(id, &mut definition.expressions)?;
        self.finish_entity_edit(&changes);
        Ok(())
    }

    pub fn sweeps(&self) -> Vec<SweepInfo> {
        self.definition.sweeps.infos()
    }

    pub fn sweep(&self, id: SweepId) -> Option<SweepInfo> {
        self.definition.sweeps.info(id)
    }

    pub fn create_sweep(&mut self, sweep: Sweep) -> Result<SweepId, ProjectError> {
        self.check_sweep_references(&sweep)?;
        let id = self.definition.sweeps.create(sweep)?;
        self.record_edit();
        Ok(id)
    }

    /// Applies a patch, all of it or nothing.
    pub fn update_sweep(&mut self, id: SweepId, patch: SweepPatch) -> Result<(), ProjectError> {
        let mut sweep = self
            .definition
            .sweeps
            .get(id)
            .ok_or(ProjectError::SweepNotFound(id))?
            .clone();
        if let Some(setup) = patch.setup {
            sweep.setup = setup;
        }
        if let Some(parameters) = &patch.parameters {
            sweep.parameters = parameters.clone();
        }
        self.check_sweep_references(&sweep)?;
        self.definition.sweeps.update(id, patch)?;
        self.record_edit();
        Ok(())
    }

    pub fn delete_sweep(&mut self, id: SweepId) -> Result<(), ProjectError> {
        self.definition.sweeps.delete(id)?;
        self.record_edit();
        Ok(())
    }

    /// A sweep's setup and parameters, which must exist. Sweeping changes
    /// no model, so a sweep edit leaves the project clean.
    fn check_sweep_references(&self, sweep: &Sweep) -> Result<(), ProjectError> {
        if self.definition.setups.get(sweep.setup).is_none() {
            return Err(ProjectError::InvalidSweep(format!(
                "there is no setup {}",
                sweep.setup
            )));
        }
        for swept in &sweep.parameters {
            if !self.definition.has_value_name(&swept.parameter) {
                return Err(ProjectError::InvalidSweep(format!(
                    "there is no parameter or mask `{}`",
                    swept.parameter
                )));
            }
        }
        Ok(())
    }

    pub fn masks(&self) -> Vec<MaskInfo> {
        self.definition.masks.infos()
    }

    pub fn mask(&self, id: MaskId) -> Option<MaskInfo> {
        self.definition.masks.info(id)
    }

    /// A mask's name must not be a parameter's: sweeps and optimizations
    /// name both alike. Nor a table's, which shares their names.
    fn check_mask_name(&self, name: &str) -> Result<(), ProjectError> {
        let expressions = &self.definition.expressions;
        for (collection, taken) in [
            ("parameter", expressions.parameter_id(name.trim()).is_some()),
            ("table", expressions.table_id(name.trim()).is_some()),
        ] {
            if taken {
                return Err(ProjectError::DuplicateName {
                    collection,
                    name: name.trim().to_owned(),
                });
            }
        }
        Ok(())
    }

    pub fn tables(&self) -> Vec<TableInfo> {
        let mut ids: Vec<_> = self
            .definition
            .expressions
            .tables()
            .map(|(id, _)| id)
            .collect();
        ids.sort_unstable();
        ids.into_iter().filter_map(|id| self.table(id)).collect()
    }

    pub fn table(&self, id: TableId) -> Option<TableInfo> {
        let engine = &self.definition.expressions;
        let table = engine.table(id)?;
        let rows: Vec<Vec<ExprInfo>> = table
            .rows()
            .iter()
            .map(|row| {
                row.iter()
                    .map(|&cell| ExprInfo {
                        expression: engine
                            .expression(cell)
                            .expect("a table's cell exists")
                            .source()
                            .to_owned(),
                        value: engine
                            .expression_value(cell)
                            .expect("a table's cell exists"),
                    })
                    .collect()
            })
            .collect();
        let keys = (0..table.columns().len())
            .map(|c| {
                let values: Option<Vec<_>> =
                    rows.iter().map(|row| row[c].value.constant()).collect();
                values.is_some_and(|values| check_key_column(&values).is_ok())
            })
            .collect();
        Some(TableInfo {
            id,
            name: table.name().to_owned(),
            description: table.description().to_owned(),
            columns: table.columns().to_vec(),
            rows,
            keys,
        })
    }

    pub fn create_table(&mut self, table: TableInput) -> Result<TableId, ProjectError> {
        self.check_parameter_name(&table.name)?;
        let (id, changes) = self.definition.expressions.create_table(
            table.name.trim(),
            table.description,
            table.columns,
            table.rows,
        )?;
        self.finish_entity_edit(&changes);
        Ok(id)
    }

    /// Applies a patch, all of it or nothing. A rename, of the table or of
    /// its columns in place, follows into the expressions that read it.
    pub fn update_table(&mut self, id: TableId, patch: TablePatch) -> Result<(), ProjectError> {
        if self.definition.expressions.table(id).is_none() {
            return Err(ProjectError::TableNotFound(id));
        }
        if let Some(name) = &patch.name {
            self.check_parameter_name(name)?;
        }
        let changes = self.definition.expressions.update_table(
            id,
            TableEdit {
                name: patch.name.map(|name| name.trim().to_owned()),
                description: patch.description,
                columns: patch.columns,
                rows: patch.rows,
            },
        )?;
        self.finish_entity_edit(&changes);
        Ok(())
    }

    /// Deletes table `id`; refused while expressions read it.
    pub fn delete_table(&mut self, id: TableId) -> Result<(), ProjectError> {
        let engine = &self.definition.expressions;
        let table = engine.table(id).ok_or(ProjectError::TableNotFound(id))?;
        let readers: HashSet<_> = engine.references_to_table(id).into_iter().collect();
        let mut users: Vec<String> = Vec::new();
        let mut add = |user: String| {
            if !users.contains(&user) {
                users.push(user);
            }
        };
        for (_, parameter) in engine.parameters() {
            if readers.contains(&parameter.expression_id()) {
                add(format!("parameter '{}'", parameter.name()));
            }
        }
        for (other, table) in engine.tables() {
            if other != id
                && table
                    .rows()
                    .iter()
                    .flatten()
                    .any(|cell| readers.contains(cell))
            {
                add(format!("table '{}'", table.name()));
            }
        }
        for (expression_id, owner) in self.definition.expression_owners() {
            if readers.contains(&expression_id) {
                add(owner);
            }
        }
        if !users.is_empty() {
            return Err(ProjectError::TableUsed {
                name: table.name().to_owned(),
                users,
            });
        }
        let changes = self.definition.expressions.delete_table(id)?;
        self.finish_entity_edit(&changes);
        Ok(())
    }

    pub fn create_mask(&mut self, mask: Mask) -> Result<MaskId, ProjectError> {
        self.check_mask_name(&mask.name)?;
        let id = self.definition.masks.create(mask)?;
        self.finish_entity_edit(&ChangeSet::default());
        Ok(id)
    }

    /// Applies a patch, all of it or nothing. A rename follows into the
    /// arrays, sweeps and optimizations that name the mask.
    pub fn update_mask(&mut self, id: MaskId, patch: MaskPatch) -> Result<(), ProjectError> {
        if let Some(name) = &patch.name {
            self.check_mask_name(name)?;
        }
        let mask = self.definition.masks.patched(id, &patch)?;
        let old = self.definition.masks.get(id).expect("patched").name.clone();
        if mask.name != old {
            self.definition.geometry.rename_mask(&old, &mask.name);
            self.definition.sweeps.rename_parameter(&old, &mask.name);
            self.definition
                .optimizations
                .rename_parameter(&old, &mask.name);
        }
        self.definition.masks.replace(id, mask);
        self.finish_entity_edit(&ChangeSet::default());
        Ok(())
    }

    pub fn delete_mask(&mut self, id: MaskId) -> Result<(), ProjectError> {
        let mask = self
            .definition
            .masks
            .get(id)
            .ok_or(ProjectError::MaskNotFound(id))?;
        let mut users = self.definition.geometry.using_mask(&mask.name);
        users.extend(self.definition.sweeps.using_parameter(&mask.name));
        users.extend(self.definition.optimizations.using_parameter(&mask.name));
        if !users.is_empty() {
            return Err(ProjectError::InUse {
                entity: format!("mask '{}'", mask.name),
                users,
            });
        }
        self.definition.masks.delete(id)?;
        self.finish_entity_edit(&ChangeSet::default());
        Ok(())
    }

    pub fn optimizations(&self) -> Vec<OptimizationInfo> {
        self.definition.optimizations.infos()
    }

    pub fn optimization(&self, id: OptimizationId) -> Option<OptimizationInfo> {
        self.definition.optimizations.info(id)
    }

    pub fn create_optimization(
        &mut self,
        optimization: Optimization,
    ) -> Result<OptimizationId, ProjectError> {
        self.check_optimization_references(&optimization)?;
        let id = self.definition.optimizations.create(optimization)?;
        self.record_edit();
        Ok(id)
    }

    /// Applies a patch, all of it or nothing.
    pub fn update_optimization(
        &mut self,
        id: OptimizationId,
        patch: OptimizationPatch,
    ) -> Result<(), ProjectError> {
        let optimization = self.definition.optimizations.patched(id, patch)?;
        self.check_optimization_references(&optimization)?;
        self.definition.optimizations.replace(id, optimization);
        self.record_edit();
        Ok(())
    }

    pub fn delete_optimization(&mut self, id: OptimizationId) -> Result<(), ProjectError> {
        self.definition.optimizations.delete(id)?;
        self.record_edit();
        Ok(())
    }

    /// An optimization's setup and parameters, which must exist. Like a
    /// sweep, it changes no model.
    fn check_optimization_references(
        &self,
        optimization: &Optimization,
    ) -> Result<(), ProjectError> {
        if self.definition.setups.get(optimization.setup).is_none() {
            return Err(ProjectError::InvalidOptimization(format!(
                "there is no setup {}",
                optimization.setup
            )));
        }
        if let Some(verify) = &optimization.verify
            && self.definition.setups.get(verify.setup).is_none()
        {
            return Err(ProjectError::InvalidOptimization(format!(
                "there is no setup {} to verify on",
                verify.setup
            )));
        }
        for varied in &optimization.parameters {
            if self
                .definition
                .expressions
                .parameter_id(&varied.parameter)
                .is_none()
            {
                return Err(ProjectError::InvalidOptimization(format!(
                    "there is no parameter `{}`",
                    varied.parameter
                )));
            }
        }
        for varied in &optimization.masks {
            if self.definition.masks.by_name(&varied.mask).is_none() {
                return Err(ProjectError::InvalidOptimization(format!(
                    "there is no mask `{}`",
                    varied.mask
                )));
            }
        }
        Ok(())
    }

    fn check_setup_excitations(&self, setup: &SolverSetup<String>) -> Result<(), ProjectError> {
        self.check_excitation_ids(&setup.named_excitations())?;
        setup.check_disabled(|entity| self.definition.contains(entity))?;
        if let Some(signal) = setup.simultaneous().and_then(|s| s.reference_signal) {
            self.check_signal(signal)?;
        }
        Ok(())
    }

    fn check_excitations(&self, kind: &OutputKind<String>) -> Result<(), ProjectError> {
        self.check_excitation_ids(kind.excitations())
    }

    fn check_excitation_ids(&self, ids: &[ExcitationId]) -> Result<(), ProjectError> {
        match ids
            .iter()
            .find(|&&id| self.definition.excitations.get(id).is_none())
        {
            Some(&missing) => Err(ProjectError::UnknownExcitation(missing)),
            None => Ok(()),
        }
    }

    fn check_signal(&self, id: SignalId) -> Result<SignalId, ProjectError> {
        if self.definition.signals.contains(id) {
            Ok(id)
        } else {
            Err(ProjectError::UnknownSignal(id))
        }
    }

    /// Rebuilds the model from the current definition and clears the dirty
    /// flag.
    pub fn update_model(&mut self) -> &Model {
        let revision = self.model.as_ref().map_or(1, |model| model.revision + 1);
        self.dirty = false;
        self.model.insert(Model::build(revision, &self.definition))
    }

    /// Counts an edit, and keeps the saved id counters up with the ones
    /// a creation advanced.
    fn record_edit(&mut self) {
        self.revision += 1;
        self.definition.next_ids = self.definition.counted_next_ids();
    }

    /// Evaluates the Engine after an edit and records it. Any edit that changes
    /// expressions can change the model.
    fn finish_edit(&mut self, changes: &ChangeSet) {
        self.definition.expressions.evaluate_pending();
        if !changes.is_empty() {
            self.record_edit();
        }
        if !changes.invalidated_expressions().is_empty()
            || !changes.deleted_expressions().is_empty()
        {
            self.dirty = true;
        }
    }

    /// Records an edit of a material or object. Such edits always change
    /// the model, even when no expression changed (a rename, a new material).
    fn finish_entity_edit(&mut self, _changes: &ChangeSet) {
        self.definition.expressions.evaluate_pending();
        self.record_edit();
        self.dirty = true;
    }

    fn finish_parameter_edit(&mut self, changes: ChangeSet) -> ParameterChanges {
        self.finish_edit(&changes);

        let mut updated: Vec<_> = changes
            .created_parameters()
            .iter()
            .chain(changes.updated_parameters())
            .chain(changes.invalidated_parameters())
            .copied()
            .collect();
        updated.sort_unstable();
        updated.dedup();

        ParameterChanges {
            updated: updated
                .into_iter()
                .filter_map(|id| self.parameter_info(id))
                .collect(),
            deleted: changes.deleted_parameters().to_vec(),
            inlined: Vec::new(),
        }
    }
}

/// What a saved project's list shows, read without loading the rest of it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectPreview {
    pub name: String,
    #[serde(default)]
    pub created: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(default)]
    pub domain: Option<DomainPreview>,
}

/// The part of a saved project's domain its list shows.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DomainPreview {
    pub dimension: Dimension,
}

fn check_name(name: &str) -> Result<(), ProjectError> {
    if name.trim().is_empty() {
        return Err(ProjectError::EmptyName);
    }
    Ok(())
}

/// An element's points as spots.
fn element_spots<'a, F>(
    position: &'a mut Point<F>,
    end: Option<&'a mut Point<F>>,
) -> Vec<Spot<'a, F>> {
    let mut spots = vec![Spot::Point {
        path: "position".into(),
        point: position,
        axes: Vec::new(),
    }];
    if let Some(end) = end {
        spots.push(Spot::Point {
            path: "end".into(),
            point: end,
            axes: Vec::new(),
        });
    }
    spots
}

/// A kind's two ends, for gap checks.
fn kind_ends<F>(ends: Option<(&mut Point<F>, Option<&mut Point<F>>)>) -> Option<[Option<End>; 2]> {
    ends.map(|(position, end)| [Some(end_of(position)), end.map(|end| end_of(end))])
}

/// An end with its anchor's node stored by id, when it names one.
fn resolved(definition: &ProjectDefinition, (offset, anchor): End) -> End {
    let anchor = anchor.map(|mut anchor| {
        if let Ok(id) = definition.geometry.resolve(&anchor.node) {
            anchor.node = NodeRef::Id(id);
        }
        anchor
    });
    (offset, anchor)
}

/// A value as a board parameter's text: twelve digits, so a unit change
/// gives no 0.035000000000000003.
fn tidy(value: Real) -> String {
    let value: Real = format!("{value:.11e}").parse().expect("a number");
    format!("{value}")
}

/// A board layer's or material's name as part of a parameter name:
/// `In1.Cu` → `in1_cu`, `dielectric 1` → `dielectric_1`.
fn slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('_') {
            slug.push('_');
        }
    }
    let slug = slug.trim_end_matches('_');
    if slug.is_empty() {
        "layer".into()
    } else {
        slug.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Real,
        data::{
            domain::{Boundary, Face, Faces},
            element::{Circuit, Topology},
            excitation::ExcitationKind,
            geometry::{Axis, Point, Region},
            material::{
                BuiltinMaterial, ColorInput, DispersionTerm, LossTangent, MaterialColor,
                MaterialKind, NormalMaterial, PreviewColorInput, Rgba,
            },
            model::{Body, IssueCode, IssueTarget, ModelIssue, ModelObject, SetupIssues},
            object::Shape,
            output::{Band, Component, Conversion, MonitorField, Orders, ProbeField, Sampling},
            setup::{Disabled, SettingValue},
            signal::SignalKind,
            transform::{Scale, Transform},
            units::{FrequencyUnit, LengthUnit},
        },
        expressions::engine::ExpressionValue,
        jobs::{JobSpec, ParameterValue, SubmitError},
    };

    const VACUUM: MaterialId = MaterialId(0);
    const PEC: MaterialId = MaterialId(1);

    /// Adds a vacuum interval object with a generated unique name.
    fn add(project: &mut Project, start: &str, end: &str) -> NodeId {
        let name = format!("object {}", project.revision());
        project
            .create_object(ObjectInput::new(name, VACUUM, Shape::interval(start, end)))
            .unwrap()
    }

    fn end(object: &ModelObject) -> Option<Real> {
        let Body::Shape { shape, .. } = &object.body else {
            unreachable!()
        };
        let Shape::Box { max, .. } = &**shape else {
            unreachable!()
        };
        max.z.as_ref()?.constant()
    }

    fn normal(epsilon_r: &str) -> NormalMaterial<String> {
        NormalMaterial {
            epsilon_r: epsilon_r.into(),
            mu_r: "1".into(),
            sigma: "0".into(),
            sigma_m: "0".into(),
            electric_dispersion: Vec::new(),
            magnetic_dispersion: Vec::new(),
            loss_tangent: None,
            magnetic_loss_tangent: None,
            dispersion_table: None,
            magnetic_dispersion_table: None,
            anisotropy: None,
            nonlinear: None,
            ferrite: None,
        }
    }

    fn material_input(name: &str, kind: NormalMaterial<String>) -> MaterialInput {
        MaterialInput {
            name: name.into(),
            preview_color: None,
            kind: MaterialKind::Normal(kind),
        }
    }

    fn project() -> Project {
        let mut project = Project::new(
            "test".into(),
            Dimension::One,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(DomainPatch {
                padding: Some(Faces::all(Dimension::One, "0".to_owned())),
                ..Default::default()
            })
            .unwrap();
        project
    }

    /// Whether two JSON values match, numbers to a relative 1e-9.
    fn close(a: &serde_json::Value, b: &serde_json::Value) -> bool {
        use serde_json::Value;
        match (a, b) {
            (Value::Number(a), Value::Number(b)) => {
                let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
                (a - b).abs() <= 1e-9 * a.abs().max(b.abs())
            }
            (Value::Array(a), Value::Array(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| close(a, b))
            }
            (Value::Object(a), Value::Object(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .all(|(key, a)| b.get(key).is_some_and(|b| close(a, b)))
            }
            _ => a == b,
        }
    }

    #[test]
    fn a_parameter_in_use_is_deleted_only_with_its_value_in_place() {
        let mut project = project();
        let w = project
            .create_parameter("w".into(), String::new(), "-0.5".into())
            .unwrap()
            .0;
        project
            .create_parameter("h".into(), String::new(), "2 * w".into())
            .unwrap();
        let object = add(&mut project, "w", "w + 4");
        let name = project
            .geometry()
            .into_iter()
            .find(|n| n.id == object)
            .unwrap()
            .name;

        let Err(ProjectError::ParameterUsed { users, .. }) = project.delete_parameter(w, false)
        else {
            panic!("a used parameter was deleted");
        };
        assert_eq!(
            users,
            ["parameter 'h'".to_owned(), format!("object '{name}'")]
        );

        let deleted = project.delete_parameter(w, true).unwrap();
        assert_eq!(deleted.inlined.len(), 3);
        let sources = serde_json::to_string(&project.geometry()).unwrap();
        assert!(sources.contains("\"(-0.5) + 4\""), "{sources}");
        let h = project
            .parameters()
            .into_iter()
            .find(|p| p.name == "h")
            .unwrap();
        assert_eq!(h.expression, "2 * (-0.5)");
        assert_eq!(h.value, ExpressionValue::Value { value: -1.0 });
        assert!(project.update_model().issues.is_empty());

        // Undone: the parameter again, and its name where its value went.
        project
            .create_parameter("w".into(), String::new(), "-0.5".into())
            .unwrap();
        project.restore_inlined(&deleted.inlined).unwrap();
        let sources = serde_json::to_string(&project.geometry()).unwrap();
        assert!(sources.contains("\"w + 4\""), "{sources}");
        let h = project
            .parameters()
            .into_iter()
            .find(|p| p.name == "h")
            .unwrap();
        assert_eq!(h.expression, "2 * w");
    }

    #[test]
    fn every_owned_expression_has_its_owner_named() {
        let definition = &project().definition;
        let owned: HashSet<_> = definition.owned_expressions().map(|(id, _)| id).collect();
        let named: HashSet<_> = definition.expression_owners().map(|(id, _)| id).collect();
        assert_eq!(owned, named);
    }

    #[test]
    fn rescaling_units_keeps_every_value_and_rescaling_back_the_text() {
        let mut project = project();
        project
            .create_parameter("w".into(), String::new(), "3".into())
            .unwrap();
        add(&mut project, "0", "w + 2");
        add(&mut project, "w + 2", "40");
        project
            .create_material(material_input(
                "lossy",
                NormalMaterial {
                    sigma: "0.5".into(),
                    ..normal("2")
                },
            ))
            .unwrap();
        let si = |project: &mut Project| {
            let model = project.update_model().clone();
            assert!(model.issues.is_empty(), "{:?}", model.issues);
            serde_json::json!({
                "frequencies": model.frequencies_of_interest,
                "materials": model.materials,
                "geometry": model.geometry,
                "domain": model.domain,
            })
        };
        let mut setup = SolverSetup::new("fdtd_1d");
        for (key, value) in [("min_cell", "0.01"), ("level", "-40")] {
            setup
                .settings
                .insert(key.into(), SettingValue::Expression(value.into()));
        }
        let setup = project
            .create_setup(SetupInput {
                name: "td".into(),
                setup,
            })
            .unwrap();
        let before = si(&mut project);
        let sources = |project: &Project| serde_json::to_string(&project.geometry()).unwrap();
        let written = sources(&project);

        let units = Units {
            length: LengthUnit::Centimeter,
            frequency: FrequencyUnit::Megahertz,
            ..Units::default()
        };
        let lengths = |solver: &str, key: &str| {
            ((solver, key) == ("fdtd_1d", "min_cell")).then_some(Quantity::Length)
        };
        let unscaled = project.rescale_units(units, &lengths).unwrap();
        assert_eq!(unscaled, ["setup 'td' settings.level"]);
        let settings = &project.setup(setup).unwrap().setup.settings;
        let setting = |key: &str| match &settings[key] {
            SettingValue::Expression(info) => info.expression.clone(),
            SettingValue::Choice { .. } => unreachable!(),
        };
        assert_eq!(
            (setting("min_cell"), setting("level")),
            ("0.001".into(), "-40".into())
        );
        let after = si(&mut project);
        assert!(close(&before, &after), "{before}\n{after}");
        let ends: Vec<_> = project
            .geometry()
            .iter()
            .map(|object| {
                let NodeKind::Object {
                    shape: Shape::Box { max, .. },
                    ..
                } = &object.kind
                else {
                    unreachable!()
                };
                max.z.as_ref().unwrap().expression.clone()
            })
            .collect();
        assert_eq!(ends, ["(w + 2) * 0.1", "4"]);

        project.rescale_units(Units::default(), &lengths).unwrap();
        assert_eq!(sources(&project), written);
    }

    #[test]
    fn edits_mark_the_model_dirty_until_it_is_updated() {
        let mut project = project();
        assert!(project.is_dirty());
        assert!(project.model().is_none());

        let (width, _) = project
            .create_parameter("w".into(), String::new(), "0.5".into())
            .unwrap();
        let layer = add(&mut project, "0", "w");

        let model = project.update_model();
        assert_eq!(model.revision, 1);
        assert!(model.is_valid());
        // 0.5 mm, in meters.
        assert_eq!(end(&model.geometry[0]), Some(0.5e-3));
        assert!(!project.is_dirty());

        project.set_name("renamed".into()).unwrap();
        assert!(!project.is_dirty(), "renaming does not affect the model");

        let changes = project
            .update_parameter(
                width,
                ParameterUpdate {
                    expression: Some("2".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(changes.updated.len(), 1);
        assert_eq!(changes.updated[0].value.constant(), Some(2.0));
        assert!(project.is_dirty());
        assert_eq!(end(&project.model().unwrap().geometry[0]), Some(0.5e-3));

        let model = project.update_model();
        assert_eq!(model.revision, 2);
        assert_eq!(model.geometry[0].id, layer);
        assert_eq!(end(&model.geometry[0]), Some(2e-3));
    }

    #[test]
    fn a_job_specs_values_stand_in_for_its_parameters() {
        let mut project = project();
        let (width, _) = project
            .create_parameter("w".into(), String::new(), "0.5".into())
            .unwrap();
        project
            .create_parameter("h".into(), String::new(), "2 * w".into())
            .unwrap();
        add(&mut project, "0", "h");
        let snapshot = |project: &Project| -> Project {
            serde_json::from_value(serde_json::to_value(project).unwrap()).unwrap()
        };
        let value = |parameter: &str, value: &str| ParameterValue {
            parameter: parameter.into(),
            value: value.into(),
        };
        let mut spec = JobSpec {
            project: snapshot(&project),
            setup: crate::data::setup::SetupId(0),
            project_id: None,
            excitations: None,
            part_of: None,
            band: None,
            values: Some(vec![value("w", "1.5")]),
            mesh_lines: None,
            priority: 0,
        };

        // As if `w` were edited, `h` following it; the snapshot unchanged.
        project
            .update_parameter(
                width,
                ParameterUpdate {
                    expression: Some("1.5".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        let edited = project.update_model();
        let valued = spec.build_model();
        assert_eq!(end(&valued.geometry[0]), Some(3e-3));
        assert_eq!(end(&valued.geometry[0]), end(&edited.geometry[0]));
        assert_eq!(spec.project().unwrap().fingerprint(), project.fingerprint());
        assert_ne!(spec.project.fingerprint(), project.fingerprint());

        for (values, refused) in [
            (vec![value("x", "1")], "there is no parameter or mask `x`"),
            (vec![value("w", "1"), value("w", "2")], "`w` is given twice"),
            (vec![value("w", "1 +")], "`w`: "),
        ] {
            spec.values = Some(values);
            let error = spec.project().err().unwrap().to_string();
            assert!(error.contains(refused), "{error}");
        }
    }

    #[test]
    fn a_preview_reads_the_dimension() {
        let project = Project::new(
            "plane".into(),
            Dimension::Two,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();
        let json = serde_json::to_string(&project).unwrap();
        let preview: ProjectPreview = serde_json::from_str(&json).unwrap();
        assert_eq!(preview.domain.unwrap().dimension, Dimension::Two);
    }

    #[test]
    fn optimizations_follow_their_parameters_and_give_goals_in_hertz() {
        use crate::jobs::{goals::Measure, study::StudySpec};
        let mut project = project();
        let (width, _) = project
            .create_parameter("w".into(), String::new(), "0.5".into())
            .unwrap();
        let setup = project
            .create_setup(SetupInput {
                name: "run".into(),
                setup: SolverSetup::new("fdtd_1d"),
            })
            .unwrap();
        let optimization = |parameter: &str| -> Optimization {
            serde_json::from_value(serde_json::json!({
                "name": "match",
                "setup": setup,
                "parameters": [{"parameter": parameter, "min": 0.1, "max": 1, "start": 0.5}],
                "goals": [
                    {"measure": {"type": "network", "row": 0, "column": 0,
                                 "band": {"start": 2, "end": 3}},
                     "operator": "below", "target": -10},
                    {"measure": {"type": "resonance", "output": 0},
                     "operator": "equal", "target": 2.4}
                ],
                "drive": "assisted"
            }))
            .unwrap()
        };
        assert!(matches!(
            project.create_optimization(optimization("x")),
            Err(ProjectError::InvalidOptimization(_))
        ));
        let id = project.create_optimization(optimization("w")).unwrap();
        project
            .update_parameter(
                width,
                ParameterUpdate {
                    name: Some("width".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        let info = project.optimization(id).unwrap();
        assert_eq!(info.optimization.parameters[0].parameter, "width");
        assert!(matches!(
            project.delete_parameter(width, true),
            Err(ProjectError::InUse { .. })
        ));
        assert!(matches!(
            project.delete_setup(setup),
            Err(ProjectError::InUse { .. })
        ));
        assert!(
            project
                .update_optimization(
                    id,
                    OptimizationPatch {
                        budget: Some(0),
                        ..Default::default()
                    },
                )
                .is_err()
        );
        assert_eq!(project.optimization(id).unwrap().optimization.budget, 100);
        let fine = project
            .create_setup(SetupInput {
                name: "fine".into(),
                setup: SolverSetup::new("fdtd_1d"),
            })
            .unwrap();
        let verify = |setup| OptimizationPatch {
            verify: Some(Some(crate::data::optimization::Verify { setup, count: 1 })),
            ..Default::default()
        };
        assert!(
            project
                .update_optimization(id, verify(SetupId(99)))
                .is_err()
        );
        project.update_optimization(id, verify(fine)).unwrap();
        assert!(matches!(
            project.delete_setup(fine),
            Err(ProjectError::InUse { .. })
        ));

        // The project's unit is GHz; a study takes Hz.
        let stored = &project.optimization(id).unwrap().optimization;
        let goals = StudySpec::goals(&project, stored);
        let Measure::Network {
            band: Some(band), ..
        } = &goals[0].measure
        else {
            panic!("{:?}", goals[0]);
        };
        assert_eq!((band.start.value(), band.end.value()), (2e9, 3e9));
        assert_eq!(goals[0].target, (-10.0).into());
        assert_eq!(goals[1].target, 2.4e9.into());
        let search = StudySpec::search(&project, stored).unwrap();
        assert!(search.assisted);
        assert_eq!(search.start(), vec![(0.5 - 0.1) / 0.9]);
        let values = search.values(&[1.0]);
        assert_eq!(
            (values[0].parameter.as_str(), values[0].value.as_str()),
            ("width", "1")
        );
        assert_eq!(search.point(&values), Some(vec![1.0]));

        // Saved and loaded with the project.
        let saved = serde_json::to_string(&project).unwrap();
        let loaded: Project = serde_json::from_str(&saved).unwrap();
        assert_eq!(loaded.optimizations(), project.optimizations());
        project.delete_optimization(id).unwrap();
        project.delete_setup(setup).unwrap();
    }

    #[test]
    fn sweeps_follow_their_parameters_and_setups() {
        use crate::data::sweep::{Combine, SweepValues, SweptParameter};
        let mut project = project();
        let (width, _) = project
            .create_parameter("w".into(), String::new(), "0.5".into())
            .unwrap();
        let setup = project
            .create_setup(SetupInput {
                name: "run".into(),
                setup: SolverSetup::new("fdtd_1d"),
            })
            .unwrap();
        let swept = |parameter: &str| SweptParameter {
            parameter: parameter.into(),
            values: SweepValues::Count {
                from: 1.0,
                to: 2.0,
                count: 3,
                spacing: Default::default(),
            },
        };
        let sweep = |parameter: &str| Sweep {
            name: "widths".into(),
            setup,
            parameters: vec![swept(parameter)],
            combine: Combine::All,
        };
        assert!(matches!(
            project.create_sweep(sweep("x")),
            Err(ProjectError::InvalidSweep(_))
        ));
        let id = project.create_sweep(sweep("w")).unwrap();
        assert_eq!(project.sweep(id).unwrap().points, 3);

        // A rename follows into the sweep; a swept parameter and a swept
        // setup stay.
        project
            .update_parameter(
                width,
                ParameterUpdate {
                    name: Some("width".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(
            project.sweep(id).unwrap().sweep.parameters[0].parameter,
            "width"
        );
        assert!(matches!(
            project.delete_parameter(width, true),
            Err(ProjectError::InUse { .. })
        ));
        assert!(matches!(
            project.delete_setup(setup),
            Err(ProjectError::InUse { .. })
        ));
        assert!(
            project
                .update_sweep(
                    id,
                    SweepPatch {
                        combine: Some(Combine::Together),
                        parameters: Some(vec![
                            swept("width"),
                            SweptParameter {
                                parameter: "width".into(),
                                values: SweepValues::List {
                                    list: vec!["1".into()],
                                },
                            },
                        ]),
                        ..Default::default()
                    },
                )
                .is_err()
        );
        assert_eq!(project.sweep(id).unwrap().sweep.combine, Combine::All);

        // Saved and loaded alike, the id counter kept.
        let json = serde_json::to_value(&project).unwrap();
        assert_eq!(json["sweeps"]["0"]["parameters"][0]["values"]["count"], 3);
        let mut loaded: Project = serde_json::from_value(json).unwrap();
        assert_eq!(loaded.sweeps(), project.sweeps());
        loaded.delete_sweep(id).unwrap();
        let next = loaded.create_sweep(sweep("width")).unwrap();
        assert_ne!(next, id);
        loaded.delete_sweep(next).unwrap();
        loaded.delete_setup(setup).unwrap();
    }

    #[test]
    fn rejected_parameter_update_changes_nothing() {
        let mut project = project();
        let (a, _) = project
            .create_parameter("a".into(), String::new(), "1".into())
            .unwrap();
        project
            .create_parameter("b".into(), String::new(), "2".into())
            .unwrap();
        let revision = project.revision();

        let result = project.update_parameter(
            a,
            ParameterUpdate {
                name: Some("b".into()),
                expression: Some("5".into()),
                description: None,
            },
        );
        assert!(matches!(
            result,
            Err(ProjectError::Engine(EngineError::NameAlreadyExists))
        ));
        let info = project.parameter_info(a).unwrap();
        assert_eq!(info.name, "a");
        assert_eq!(info.expression, "1");
        assert_eq!(project.revision(), revision);
    }

    #[test]
    fn model_reports_object_issues() {
        let mut project = project();
        project
            .create_parameter("v".into(), String::new(), "$t".into())
            .unwrap();
        let varying = add(&mut project, "0", "1 + v");
        let reversed = add(&mut project, "3", "2");
        add(&mut project, "10", "20");
        // Overlaps are no issue: the later object wins.
        add(&mut project, "15", "25");
        let broken = add(&mut project, "missing", "1");

        let model = project.update_model();
        let issues: Vec<_> = model
            .issues
            .iter()
            .map(
                |ModelIssue {
                     target,
                     field,
                     code,
                     ..
                 }| (*target, field.as_deref(), *code),
            )
            .collect();
        let layer = |id| IssueTarget::Node { id };
        assert_eq!(
            issues,
            [
                (layer(varying), Some("max.z"), IssueCode::VariableNotAllowed),
                (layer(reversed), None, IssueCode::InvalidInterval),
                (layer(broken), Some("min.z"), IssueCode::Unevaluable),
            ]
        );
    }

    #[test]
    fn shapes_and_positions_take_the_axes_of_the_dimension() {
        let mut project = project();
        let flat = Shape::Box {
            min: Point {
                x: Some("0".into()),
                ..Point::z("0".into())
            },
            max: Point::z("1".into()),
            bevels: Vec::new(),
        };
        let error = project
            .create_object(ObjectInput::new("flat", VACUUM, flat))
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "min gives x, which 1D projects do not have"
        );
        let id = add(&mut project, "0", "1");
        let error = project
            .update_object(
                id,
                ObjectPatch {
                    shape: Some(Shape::Box {
                        min: Point::z("0".into()),
                        max: Point {
                            anchor: None,
                            x: None,
                            y: None,
                            z: None,
                        },
                        bevels: Vec::new(),
                    }),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert_eq!(error.to_string(), "max needs z");

        let mut input = probe("p", Component::X, "0");
        let OutputKind::FieldProbe { position, .. } = &mut input.kind else {
            unreachable!()
        };
        position.y = Some("1".into());
        assert!(matches!(
            project.create_output(input),
            Err(ProjectError::DimensionMismatch(_))
        ));
    }

    #[test]
    fn disabled_objects_stay_out_of_the_model() {
        let mut project = project();
        let kept = add(&mut project, "0", "1");
        let off = add(&mut project, "0.5", "2");
        assert_eq!(project.update_model().geometry.len(), 2);

        let disable = ObjectPatch {
            enabled: Some(false),
            ..Default::default()
        };
        project.update_object(off, disable.clone()).unwrap();
        assert!(!project.node(off).unwrap().enabled);
        let model = project.update_model();
        assert!(model.is_valid(), "{:?}", model.issues);
        assert_eq!(model.geometry.len(), 1);
        assert_eq!(
            model
                .domain
                .extent
                .clone()
                .unwrap()
                .along(Axis::Z)
                .map(|z| z.end),
            Some(1e-3)
        );

        project.update_object(kept, disable).unwrap();
        let model = project.update_model();
        let empty = model
            .issues
            .iter()
            .find(|issue| issue.code == IssueCode::EmptyDomain)
            .unwrap();
        assert!(empty.message.contains("every object is disabled"));
    }

    #[test]
    fn materials_cannot_vary_along_missing_axes() {
        let mut project = project();
        let id = project
            .create_material(material_input("graded", normal("1 + $x")))
            .unwrap();
        project
            .create_object(ObjectInput::new("slab", id, Shape::interval("0", "1")))
            .unwrap();
        let model = project.update_model();
        let issue = model
            .issues
            .iter()
            .find(|issue| issue.code == IssueCode::DimensionMismatch)
            .unwrap();
        assert_eq!(issue.field.as_deref(), Some("epsilon_r"));
        assert_eq!(
            issue.message,
            "1D projects do not vary along x, so 'graded' epsilon_r cannot use $x"
        );
    }

    #[test]
    fn colors_are_fields_that_may_vary_and_only_warn() {
        let mut project = project();
        let baseline = project.expressions().expressions().count();
        let mut input = material_input("graded", normal("1 + 3 * $z / 10"));
        input.preview_color = Some(PreviewColorInput {
            parametrized: true,
            color: ColorInput::Rgb {
                r: "$z / 10".into(),
                g: "0.5 + 0.5 * tanh($t - 2)".into(),
                b: "2".into(),
                a: "1".into(),
            },
        });
        let id = project.create_material(input).unwrap();
        let slab = project
            .create_object(ObjectInput::new("slab", id, Shape::interval("0", "10")))
            .unwrap();

        let info = project.material(id).unwrap();
        let MaterialColor::Rgb { r, .. } = &info.preview_color.color else {
            panic!("an RGB color expected");
        };
        assert_eq!(r.expression, "$z / 10");
        assert!(matches!(r.value, ExpressionValue::Varying { .. }));
        // At $z = 0 and $t = 0: r 0, g 0.5 + 0.5 tanh(-2), b clamped to 1.
        assert_eq!(
            info.rgba,
            Rgba {
                r: 0,
                g: 5,
                b: 255,
                a: 255
            }
        );

        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        let color = &model
            .materials
            .iter()
            .find(|m| m.id == id)
            .unwrap()
            .preview_color;
        let MaterialColor::Rgb {
            g: ExpressionValue::Varying { variables, .. },
            ..
        } = color
        else {
            panic!("a varying green channel expected");
        };
        assert!(variables.time && !variables.z);
        let codes: Vec<_> = model
            .warnings
            .iter()
            .map(|warning| (warning.code, warning.field.as_deref()))
            .collect();
        assert_eq!(
            codes,
            [(IssueCode::ColorOutOfRange, Some("preview_color.b"))]
        );

        // A color along a missing axis, or one that does not evaluate,
        // still leaves the model runnable.
        project
            .update_material(
                id,
                MaterialPatch {
                    preview_color: Some(PreviewColorInput {
                        parametrized: true,
                        color: missing_axis(),
                    }),
                    ..Default::default()
                },
            )
            .unwrap();
        let model = project.update_model();
        assert!(model.is_valid(), "{:?}", model.issues);
        let codes: Vec<_> = model
            .warnings
            .iter()
            .map(|warning| (warning.code, warning.field.as_deref()))
            .collect();
        assert_eq!(
            codes,
            [
                (IssueCode::Unevaluable, Some("preview_color.g")),
                (IssueCode::DimensionMismatch, Some("preview_color.r")),
            ]
        );

        // Not parametrized, the color is drawn at its preview values: the
        // axis it names no longer matters.
        project
            .update_material(
                id,
                MaterialPatch {
                    preview_color: Some(missing_axis().into()),
                    ..Default::default()
                },
            )
            .unwrap();
        let model = project.update_model();
        let codes: Vec<_> = model
            .warnings
            .iter()
            .map(|warning| (warning.code, warning.field.as_deref()))
            .collect();
        assert_eq!(codes, [(IssueCode::Unevaluable, Some("preview_color.g"))]);
        let color = &model
            .materials
            .iter()
            .find(|m| m.id == id)
            .unwrap()
            .preview_color;
        assert!(matches!(
            color,
            MaterialColor::Rgb {
                r: ExpressionValue::Value { .. },
                ..
            }
        ));

        // Hue is an angle in degrees and wraps, so 480 is no warning; the
        // switch to another model replaces the channels.
        project
            .update_material(
                id,
                MaterialPatch {
                    preview_color: Some(
                        ColorInput::Hsv {
                            h: "480".into(),
                            s: "1".into(),
                            v: "1".into(),
                            a: "1".into(),
                        }
                        .into(),
                    ),
                    ..Default::default()
                },
            )
            .unwrap();
        let model = project.update_model();
        assert!(model.warnings.is_empty(), "{:?}", model.warnings);
        let preview = project.material(id).unwrap().rgba;
        assert_eq!(
            preview,
            Rgba {
                r: 0,
                g: 255,
                b: 0,
                a: 255
            }
        );

        project.delete_object(slab).unwrap();
        project.delete_material(id).unwrap();
        assert_eq!(project.expressions().expressions().count(), baseline);
    }

    fn missing_axis() -> ColorInput {
        ColorInput::Rgb {
            r: "$x".into(),
            g: "missing".into(),
            b: "0".into(),
            a: "1".into(),
        }
    }

    #[test]
    fn new_materials_get_constant_palette_colors() {
        let mut project = project();
        let id = project
            .create_material(material_input("glass", normal("4")))
            .unwrap();
        let info = project.material(id).unwrap();
        assert!(!info.preview_color.parametrized);
        let MaterialColor::Rgb { r, g, b, a } = info.preview_color.color else {
            panic!("an RGB color expected");
        };
        let sources = [r, g, b, a].map(|channel| channel.expression);
        assert_eq!(sources, ["0.349", "0.631", "0.31", "1"]);
    }

    #[test]
    fn object_shapes_reject_direct_variables() {
        let mut project = project();
        let revision = project.revision();
        assert!(matches!(
            project.create_object(ObjectInput::new(
                "bad",
                VACUUM,
                Shape::interval("0", "1 + $t")
            )),
            Err(ProjectError::Field(_))
        ));
        assert_eq!(project.revision(), revision);
        assert!(project.geometry().is_empty());
    }

    #[test]
    fn saved_projects_round_trip_and_reject_broken_geometry() {
        let mut project = project();
        project
            .create_parameter("w".into(), String::new(), "3".into())
            .unwrap();
        add(&mut project, "0", "w");
        let removed = add(&mut project, "1", "2");
        project.delete_object(removed).unwrap();

        let json = serde_json::to_string(&project).unwrap();
        let mut restored: Project = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.geometry(), project.geometry());
        assert!(restored.is_dirty());
        assert_eq!(end(&restored.update_model().geometry[0]), Some(3e-3));
        add(&mut restored, "5", "6");

        let load = |value: serde_json::Value| {
            serde_json::from_value::<Project>(value)
                .unwrap_err()
                .to_string()
        };
        let saved: serde_json::Value = serde_json::from_str(&json).unwrap();

        let mut broken = saved.clone();
        broken["geometry"]["0"]["shape"]["max"]["z"] = 99.into();
        assert!(load(broken).contains("missing expression 99"));

        let mut shared = saved.clone();
        let start = shared["geometry"]["0"]["shape"]["min"]["z"].clone();
        shared["geometry"]["0"]["shape"]["max"]["z"] = start;
        assert!(load(shared).contains("more than one owner"));

        let mut flat = saved.clone();
        flat["geometry"]["0"]["shape"]["min"]["x"] = 7.into();
        let name = saved["geometry"]["0"]["name"].as_str().unwrap().to_owned();
        let error = load(flat);
        assert!(
            error.contains(&format!(
                "object '{name}': min gives x, which 1D projects do not have"
            )),
            "{error}"
        );
    }

    #[test]
    fn loading_drops_expressions_no_field_owns() {
        // As a field a later format left out leaves its expression behind.
        let mut project = project();
        add(&mut project, "0", "1");
        let mut saved = serde_json::to_value(&project).unwrap();
        saved["expressions"]["expressions"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({ "id": 50, "source": "1", "parameter": null }));
        let loaded: Project = serde_json::from_value(saved).unwrap();
        let expressions = |project: &Project| {
            serde_json::to_value(project).unwrap()["expressions"]["expressions"].clone()
        };
        assert_eq!(expressions(&loaded), expressions(&project));
    }

    #[test]
    fn unsaved_follows_the_last_save() {
        let mut project = project();
        assert!(project.is_unsaved(), "a new project has no file");
        project.mark_saved();
        assert!(!project.is_unsaved());

        add(&mut project, "0", "1");
        assert!(project.is_unsaved());

        let json = serde_json::to_string(&project).unwrap();
        let loaded: Project = serde_json::from_str(&json).unwrap();
        assert!(!loaded.is_unsaved(), "a loaded project matches its file");
    }

    #[test]
    fn a_copy_keeps_the_content_and_edits_apart() {
        let (mut project, board) = matching_network();
        let patch = |v: serde_json::Value| -> NodePatch { serde_json::from_value(v).unwrap() };
        project
            .update_node(board, patch(serde_json::json!({"clearance": "0.1"})))
            .unwrap();
        assert!(project.copy_as(" ".into()).is_err());
        let mut copy = project.copy_as("match, v2".into()).unwrap();
        assert_eq!(copy.name(), "match, v2");
        assert!(copy.created().is_some());
        let content = |project: &Project| {
            let mut value = serde_json::to_value(project).unwrap();
            for key in ["name", "created"] {
                value.as_object_mut().unwrap().remove(key);
            }
            value
        };
        assert_eq!(content(&copy), content(&project), "the edit came along");
        copy.update_model();
        copy.update_node(board, patch(serde_json::json!({"clearance": "0.3"})))
            .unwrap();
        assert!(
            serde_json::to_string(&project.geometry())
                .unwrap()
                .contains("\"0.1\"")
        );
    }

    #[test]
    fn edits_undone_leave_the_project_saved() {
        let (mut project, board) = matching_network();
        project.mark_saved();
        let patch = |v: serde_json::Value| -> NodePatch { serde_json::from_value(v).unwrap() };
        let node = |v: serde_json::Value| -> NodeInput { serde_json::from_value(v).unwrap() };

        project
            .update_node(board, patch(serde_json::json!({"clearance": "0.1"})))
            .unwrap();
        assert!(project.is_unsaved());
        // A field added and taken away again makes the node's expressions
        // anew; they get their ids back.
        project
            .update_node(board, patch(serde_json::json!({"clearance": null})))
            .unwrap();
        assert!(!project.is_unsaved(), "a field set and cleared");

        let id = project
            .create_node(node(serde_json::json!({
                "name": "x", "kind": "copper", "parent": "match/F.Cu/RF_OUT",
                "shape": {"type": "path", "width": "0.2",
                          "points": [{"x": "2", "y": "1"}, {"x": "4", "y": "1"}]}
            })))
            .unwrap();
        assert!(project.is_unsaved());
        project.delete_node(id, true).unwrap();
        assert!(!project.is_unsaved(), "a node made and deleted");

        let (parameter, _) = project
            .create_parameter("k".into(), String::new(), "2".into())
            .unwrap();
        project.delete_parameter(parameter, false).unwrap();
        assert!(!project.is_unsaved(), "a parameter made and deleted");

        // The expressions a re-made field took still evaluate.
        project
            .update_node(board, patch(serde_json::json!({"clearance": "0.05"})))
            .unwrap();
        assert!(project.update_model().is_valid());
    }

    #[test]
    fn saved_projects_carry_a_version() {
        let json = serde_json::to_value(project()).unwrap();
        assert_eq!(json["version"], 1);

        let mut future = json.clone();
        future["version"] = 99.into();
        let error = serde_json::from_value::<Project>(future).unwrap_err();
        assert!(error.to_string().contains("unsupported version: 99"));

        let mut unversioned = json;
        unversioned.as_object_mut().unwrap().remove("version");
        assert!(serde_json::from_value::<Project>(unversioned).is_err());
    }

    #[test]
    fn the_model_is_in_si_units_and_units_change_meaning_not_text() {
        let mut project = project();
        add(&mut project, "0", "2");
        let model = project.update_model();
        assert_eq!(model.frequencies_of_interest.start.constant(), Some(1e9));
        assert_eq!(model.frequencies_of_interest.end.constant(), Some(2e9));
        assert_eq!(end(&model.geometry[0]), Some(2e-3));

        let revision = project.revision();
        project.set_units(Units {
            length: LengthUnit::Meter,
            frequency: FrequencyUnit::Megahertz,
            ..Units::default()
        });
        assert_eq!(project.revision(), revision + 1);
        assert!(project.is_dirty());
        assert_eq!(project.frequencies_of_interest().end.expression, "2");

        let model = project.update_model();
        assert_eq!(model.frequencies_of_interest.end.constant(), Some(2e6));
        assert_eq!(end(&model.geometry[0]), Some(2.0));

        project.set_units(project.units());
        assert_eq!(project.revision(), revision + 1);
    }

    #[test]
    fn frequencies_of_interest_is_a_constant_expression_checked_by_the_model() {
        let mut project = project();
        add(&mut project, "0", "1");
        project
            .create_parameter("f".into(), String::new(), "3".into())
            .unwrap();
        project
            .set_frequencies_of_interest(Interval::new("f - 1".into(), "f * 2".into()))
            .unwrap();
        assert_eq!(
            project.frequencies_of_interest().start.value.constant(),
            Some(2.0)
        );
        assert!(project.update_model().is_valid());

        let revision = project.revision();
        assert!(matches!(
            project.set_frequencies_of_interest(Interval::new("1".into(), "2 + $t".into())),
            Err(ProjectError::Field(_))
        ));
        assert_eq!(project.revision(), revision);
        assert_eq!(project.frequencies_of_interest().start.expression, "f - 1");

        let issues = |project: &mut Project| -> Vec<_> {
            project
                .update_model()
                .issues
                .iter()
                .map(|issue| (issue.target, issue.field.clone(), issue.code))
                .collect()
        };
        let target = IssueTarget::FrequenciesOfInterest;

        project
            .set_frequencies_of_interest(Interval::new("-f".into(), "f".into()))
            .unwrap();
        assert_eq!(
            issues(&mut project),
            [(target, Some("start".into()), IssueCode::OutOfRange)]
        );

        project
            .set_frequencies_of_interest(Interval::new("f".into(), "1".into()))
            .unwrap();
        assert_eq!(
            issues(&mut project),
            [(target, None, IssueCode::InvalidInterval)]
        );

        project
            .update_parameter(
                project.parameters()[0].id,
                ParameterUpdate {
                    expression: Some("$x".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(
            issues(&mut project),
            [(target, Some("start".into()), IssueCode::VariableNotAllowed)]
        );
    }

    #[test]
    fn projects_start_with_builtin_materials_that_resist_changes() {
        let mut project = project();
        let materials = project.materials();
        assert_eq!(materials.len(), 2);
        assert_eq!(materials[0].builtin, Some(BuiltinMaterial::Vacuum));
        assert_eq!(materials[1].kind, MaterialKind::Pec);

        project
            .update_material(
                VACUUM,
                MaterialPatch {
                    name: Some("Free space".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(project.material(VACUUM).unwrap().name, "Free space");

        assert!(matches!(
            project.update_material(
                VACUUM,
                MaterialPatch {
                    kind: Some(MaterialKind::Normal(normal("2"))),
                    ..Default::default()
                }
            ),
            Err(ProjectError::Builtin { .. })
        ));
        assert!(matches!(
            project.delete_material(PEC),
            Err(ProjectError::Builtin { .. })
        ));
    }

    #[test]
    fn material_edits_are_checked_atomic_and_leak_nothing() {
        let mut project = project();
        let baseline = project.expressions().expressions().count();

        let mut dispersive = normal("2 + $t * $x");
        dispersive.electric_dispersion.push(DispersionTerm::Debye {
            delta: "$t".into(),
            relaxation_time: "1".into(),
        });
        dispersive.loss_tangent = Some(LossTangent {
            tan_delta: "$t".into(),
            frequency: "1".into(),
        });
        let error = project
            .create_material(material_input("bad", dispersive))
            .unwrap_err();
        assert!(matches!(
            &error,
            ProjectError::Field(error) if error.field == "loss_tangent.tan_delta"
        ));
        assert_eq!(project.expressions().expressions().count(), baseline);

        let glass = project
            .create_material(material_input("glass", normal("4")))
            .unwrap();
        assert!(matches!(
            project.create_material(material_input(" glass ", normal("4"))),
            Err(ProjectError::DuplicateName { .. })
        ));

        // A rejected patch changes nothing, not even its valid parts.
        let revision = project.revision();
        assert!(
            project
                .update_material(
                    glass,
                    MaterialPatch {
                        name: Some("PEC".into()),
                        kind: Some(MaterialKind::Normal(normal("5"))),
                        ..Default::default()
                    }
                )
                .is_err()
        );
        assert_eq!(project.revision(), revision);
        let NormalMaterial { epsilon_r, .. } = match project.material(glass).unwrap().kind {
            MaterialKind::Normal(normal) => normal,
            _ => unreachable!(),
        };
        assert_eq!(epsilon_r.expression, "4");

        // Same fields: updated in place. Different fields: recreated.
        let count = project.expressions().expressions().count();
        let edit = |project: &mut Project, kind| {
            project
                .update_material(
                    glass,
                    MaterialPatch {
                        kind: Some(kind),
                        ..Default::default()
                    },
                )
                .unwrap();
            project.expressions().expressions().count()
        };
        assert_eq!(
            edit(&mut project, MaterialKind::Normal(normal("$t"))),
            count
        );
        let mut lossy = normal("2");
        lossy.magnetic_dispersion.push(DispersionTerm::Drude {
            plasma_frequency: "10".into(),
            collision_frequency: "0.1".into(),
        });
        assert_eq!(edit(&mut project, MaterialKind::Normal(lossy)), count + 2);
        assert_eq!(edit(&mut project, MaterialKind::Pec), count - 4);

        let user = project
            .create_object(ObjectInput::new("slab", glass, Shape::interval("0", "1")))
            .unwrap();
        let error = project.delete_material(glass).unwrap_err();
        assert_eq!(
            error.to_string(),
            "material 'glass' is used by object 'slab'"
        );
        assert!(matches!(
            project.create_object(ObjectInput::new(
                "x",
                MaterialId(9),
                Shape::interval("0", "1")
            )),
            Err(ProjectError::UnknownMaterial(MaterialId(9)))
        ));

        project.delete_object(user).unwrap();
        project.delete_material(glass).unwrap();
        assert_eq!(project.expressions().expressions().count(), baseline);
    }

    #[test]
    fn model_checks_used_materials_in_si_units() {
        let mut project = project();
        let mut dispersive = normal("2 + $t");
        dispersive.electric_dispersion.push(DispersionTerm::Debye {
            delta: "3".into(),
            relaxation_time: "0.5".into(),
        });
        let varying = project
            .create_material(material_input("varying", dispersive))
            .unwrap();
        let negative = project
            .create_material(material_input("negative", normal("-1")))
            .unwrap();
        project
            .create_object(ObjectInput::new("a", varying, Shape::interval("0", "1")))
            .unwrap();

        // Unused materials are not part of the model, even when broken; the
        // background is used.
        let model = project.update_model();
        assert!(model.is_valid(), "{:?}", model.issues);
        let ids: Vec<_> = model.materials.iter().map(|material| material.id).collect();
        assert_eq!(ids, [VACUUM, varying]);
        let MaterialKind::Normal(material) = &model.materials[1].kind else {
            panic!("normal material expected");
        };
        assert!(matches!(
            material.epsilon_r,
            ExpressionValue::Varying { .. }
        ));
        let DispersionTerm::Debye {
            relaxation_time, ..
        } = &material.electric_dispersion[0]
        else {
            panic!("Debye term expected");
        };
        assert_eq!(relaxation_time.constant(), Some(0.5e-9));

        project
            .create_object(ObjectInput::new("b", negative, Shape::interval("1", "2")))
            .unwrap();
        let model = project.update_model();
        assert_eq!(model.materials.len(), 3);
        assert_eq!(
            model
                .issues
                .iter()
                .map(|issue| (issue.target, issue.field.as_deref(), issue.code))
                .collect::<Vec<_>>(),
            [(
                IssueTarget::Material { id: negative },
                Some("epsilon_r"),
                IssueCode::OutOfRange
            )]
        );
    }

    #[test]
    fn a_dispersion_table_is_fitted_and_checked_in_the_model() {
        use crate::data::material::{DispersionTable, TablePoint};
        let mut project = project();
        // ε = 3 + 2/(1 + jωτ), τ = 0.1 ns.
        let table = DispersionTable {
            points: [0.5e9, 1e9, 2e9, 4e9, 8e9, 16e9]
                .into_iter()
                .map(|frequency: f64| {
                    let x = std::f64::consts::TAU * frequency * 1e-10;
                    TablePoint {
                        frequency,
                        real: 3.0 + 2.0 / (1.0 + x * x),
                        loss: 2.0 * x / (1.0 + x * x),
                        weight: 1.0,
                    }
                })
                .collect(),
            max_order: 4,
            error_limit: 1e-6,
        };
        let measured = project
            .create_material(material_input(
                "measured",
                NormalMaterial {
                    dispersion_table: Some(table.clone()),
                    ..normal("1")
                },
            ))
            .unwrap();
        project
            .create_object(ObjectInput::new(
                "slab",
                measured,
                Shape::interval("0", "1"),
            ))
            .unwrap();
        let model = project.update_model();
        assert!(model.is_valid(), "{:?}", model.issues);
        let fit = model.materials[1].dispersion_table_fit.as_ref().unwrap();
        assert_eq!(fit.order, 1);
        assert!((fit.infinite - 3.0).abs() < 1e-6, "{fit:?}");

        // Saved as numbers, in SI.
        let saved = serde_json::to_value(&project).unwrap();
        let point = &saved["materials"]["2"]["kind"]["dispersion_table"]["points"][1];
        assert_eq!(point["frequency"], 1e9);

        let mut broken = table;
        broken.points.swap(0, 1);
        project
            .update_material(
                measured,
                MaterialPatch {
                    kind: Some(MaterialKind::Normal(NormalMaterial {
                        dispersion_table: Some(broken),
                        electric_dispersion: vec![DispersionTerm::Debye {
                            delta: "1".into(),
                            relaxation_time: "1".into(),
                        }],
                        ..normal("1")
                    })),
                    ..Default::default()
                },
            )
            .unwrap();
        let model = project.update_model();
        assert_eq!(
            model
                .issues
                .iter()
                .map(|issue| (issue.field.as_deref(), issue.code))
                .collect::<Vec<_>>(),
            [
                (Some("dispersion_table"), IssueCode::Conflict),
                (Some("dispersion_table"), IssueCode::OutOfRange),
            ]
        );
        assert!(model.materials[1].dispersion_table_fit.is_none());
    }

    #[test]
    fn a_loss_tangent_is_fitted_and_checked_in_the_model() {
        let mut project = project();
        let laminate = |epsilon_r: &str, tan_delta: &str| NormalMaterial {
            loss_tangent: Some(LossTangent {
                tan_delta: tan_delta.into(),
                frequency: "1".into(),
            }),
            ..normal(epsilon_r)
        };
        let fr4 = project
            .create_material(material_input("fr4", laminate("4.4", "0.02")))
            .unwrap();
        project
            .create_object(ObjectInput::new("board", fr4, Shape::interval("0", "1")))
            .unwrap();

        let model = project.update_model();
        assert!(model.is_valid(), "{:?}", model.issues);
        let fit = model.materials[1].loss_tangent_fit.as_ref().unwrap();
        assert_eq!(fit.terms.len(), 12);
        let at = fit.at(1e9);
        assert!((at.re - 4.4).abs() < 1e-9 && (-at.im / at.re - 0.02).abs() < 1e-9);
        assert!(model.materials[0].loss_tangent_fit.is_none());

        // Saved as written, and the field paths name the loss tangent.
        let saved = serde_json::to_value(&project).unwrap();
        let loss = &saved["materials"]["2"]["kind"]["loss_tangent"];
        assert!(loss["tan_delta"].is_u64() && loss["frequency"].is_u64());
        assert!(
            saved["materials"]["0"]["kind"]
                .get("loss_tangent")
                .is_none()
        );

        let issues = |project: &mut Project| {
            project
                .update_model()
                .issues
                .iter()
                .map(|issue| (issue.field.clone().unwrap_or_default(), issue.code))
                .collect::<Vec<_>>()
        };
        let mut broken = laminate("4 + $t", "0.3");
        broken.electric_dispersion.push(DispersionTerm::Debye {
            delta: "1".into(),
            relaxation_time: "1".into(),
        });
        project
            .update_material(
                fr4,
                MaterialPatch {
                    kind: Some(MaterialKind::Normal(broken)),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(
            issues(&mut project),
            [
                ("epsilon_r".into(), IssueCode::VariableNotAllowed),
                ("loss_tangent".into(), IssueCode::Conflict),
            ]
        );

        for (tan_delta, expected) in [
            ("0.3", Some(IssueCode::OutOfRange)),
            ("-0.1", Some(IssueCode::OutOfRange)),
            ("0", None),
        ] {
            project
                .update_material(
                    fr4,
                    MaterialPatch {
                        kind: Some(MaterialKind::Normal(laminate("4", tan_delta))),
                        ..Default::default()
                    },
                )
                .unwrap();
            let found = issues(&mut project);
            assert_eq!(
                found,
                expected
                    .map(|code| ("loss_tangent.tan_delta".to_owned(), code))
                    .into_iter()
                    .collect::<Vec<_>>(),
                "tan δ {tan_delta}"
            );
        }
    }

    #[test]
    fn a_magnetic_loss_tangent_is_fitted_and_checked_like_the_electric_one() {
        let mut project = project();
        let loss = |tan_delta: &str| {
            Some(LossTangent {
                tan_delta: tan_delta.into(),
                frequency: "1".into(),
            })
        };
        let ferrite = |mu_r: &str, tan_delta: &str| NormalMaterial {
            mu_r: mu_r.into(),
            loss_tangent: loss("0.01"),
            magnetic_loss_tangent: loss(tan_delta),
            dispersion_table: None,
            magnetic_dispersion_table: None,
            ..normal("12")
        };
        let id = project
            .create_material(material_input("ferrite", ferrite("50", "0.05")))
            .unwrap();
        project
            .create_object(ObjectInput::new("tile", id, Shape::interval("0", "1")))
            .unwrap();

        let model = project.update_model();
        assert!(model.is_valid(), "{:?}", model.issues);
        let material = &model.materials[1];
        let electric = material.loss_tangent_fit.as_ref().unwrap().at(1e9);
        let magnetic = material.magnetic_loss_tangent_fit.as_ref().unwrap().at(1e9);
        assert!(
            (electric.re - 12.0).abs() < 1e-9 && (-electric.im / electric.re - 0.01).abs() < 1e-9
        );
        assert!(
            (magnetic.re - 50.0).abs() < 1e-9 && (-magnetic.im / magnetic.re - 0.05).abs() < 1e-9
        );

        let mut broken = ferrite("40 + $t", "0.05");
        broken.magnetic_dispersion.push(DispersionTerm::Debye {
            delta: "1".into(),
            relaxation_time: "1".into(),
        });
        for (kind, expected) in [
            (
                broken,
                vec![
                    ("mu_r", IssueCode::VariableNotAllowed),
                    ("magnetic_loss_tangent", IssueCode::Conflict),
                ],
            ),
            (
                ferrite("50", "0.3"),
                vec![("magnetic_loss_tangent.tan_delta", IssueCode::OutOfRange)],
            ),
        ] {
            project
                .update_material(
                    id,
                    MaterialPatch {
                        kind: Some(MaterialKind::Normal(kind)),
                        ..Default::default()
                    },
                )
                .unwrap();
            let found: Vec<_> = project
                .update_model()
                .issues
                .iter()
                .map(|issue| (issue.field.clone().unwrap_or_default(), issue.code))
                .collect();
            let expected: Vec<_> = expected
                .into_iter()
                .map(|(field, code)| (field.to_owned(), code))
                .collect();
            assert_eq!(found, expected);
        }
    }

    #[test]
    fn loading_rejects_objects_with_missing_materials() {
        let mut project = project();
        add(&mut project, "0", "1");
        let mut saved = serde_json::to_value(&project).unwrap();
        saved["geometry"]["0"]["material"] = 7.into();
        let error = serde_json::from_value::<Project>(saved).unwrap_err();
        assert!(error.to_string().contains("uses missing material 7"));
    }

    #[test]
    fn automatic_padding_is_an_eighth_wavelength_at_the_bands_middle() {
        let mut project = project();
        add(&mut project, "1", "3");
        let pad = |project: &mut Project, z_max: &str| {
            project
                .update_domain(DomainPatch {
                    padding: Some(Faces {
                        z_max: z_max.to_owned(),
                        ..Faces::both("0".to_owned())
                    }),
                    ..Default::default()
                })
                .unwrap();
        };
        pad(&mut project, "auto");
        // 1–2 GHz: λ/8 at 1.5 GHz.
        let expected = 299_792_458.0 / 1.5e9 / 8.0;
        let domain = project.domain();
        assert_eq!(domain.padding.z_max.expression, "auto");
        assert_eq!(domain.padding.z_min.expression, "0");
        let shown = domain.padding.z_max.value.constant().unwrap();
        assert!((shown - expected * 1e3).abs() < 1e-9, "{shown} mm");
        let model = project.update_model();
        assert!(model.is_valid(), "{:?}", model.issues);
        let extent = model.domain.extent.clone().unwrap().along(Axis::Z).unwrap();
        assert!((extent.end - (3e-3 + expected)).abs() < 1e-12);

        // It follows the band, and survives a save.
        project
            .set_frequencies_of_interest(Interval::new("2".into(), "4".into()))
            .unwrap();
        let mut loaded: Project =
            serde_json::from_value(serde_json::to_value(&project).unwrap()).unwrap();
        let model = loaded.update_model();
        let extent = model.domain.extent.clone().unwrap().along(Axis::Z).unwrap();
        assert!((extent.end - (3e-3 + expected / 2.0)).abs() < 1e-12);

        // A length typed in its place ends it.
        pad(&mut project, "2");
        assert_eq!(project.domain().padding.z_max.expression, "2");
        assert!(project.definition.domain.auto_padding().is_empty());
    }

    #[test]
    fn domain_defaults_edits_and_extent() {
        let fresh = Project::new(
            "test".into(),
            Dimension::One,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();
        let domain = fresh.domain();
        assert_eq!(domain.dimension, Dimension::One);
        assert_eq!(domain.background, VACUUM);
        assert_eq!(domain.boundaries, Faces::both(Boundary::Open));
        assert_eq!(domain.padding.z_min.expression, "auto");
        assert_eq!(domain.padding.z_max.expression, "auto");

        let mut project = project();

        let model = project.update_model();
        assert_eq!(
            model
                .issues
                .iter()
                .map(|issue| issue.code)
                .collect::<Vec<_>>(),
            [IssueCode::EmptyDomain]
        );
        assert_eq!(model.domain.extent, None);

        add(&mut project, "1", "3");
        add(&mut project, "3", "4");
        project
            .update_domain(DomainPatch {
                padding: Some(Faces {
                    y_min: None,
                    y_max: None,
                    x_min: None,
                    x_max: None,
                    z_min: "0.5".into(),
                    z_max: "2".into(),
                }),
                ..Default::default()
            })
            .unwrap();
        let model = project.update_model();
        assert!(model.is_valid(), "{:?}", model.issues);
        let extent = model.domain.extent.clone().unwrap().along(Axis::Z).unwrap();
        assert_eq!((extent.start, extent.end), (0.5e-3, 6e-3));

        // A rejected patch changes nothing.
        let revision = project.revision();
        let error = project
            .update_domain(DomainPatch {
                background: Some(PEC),
                padding: Some(Faces::both("$z".into())),
                ..Default::default()
            })
            .unwrap_err();
        assert!(matches!(error, ProjectError::Field(error) if error.field == "padding.z_min"));
        assert!(matches!(
            project.update_domain(DomainPatch {
                background: Some(MaterialId(9)),
                ..Default::default()
            }),
            Err(ProjectError::UnknownMaterial(_))
        ));
        assert_eq!(project.revision(), revision);
        assert_eq!(project.domain().background, VACUUM);

        project
            .update_domain(DomainPatch {
                padding: Some(Faces {
                    y_min: None,
                    y_max: None,
                    x_min: None,
                    x_max: None,
                    z_min: "-1".into(),
                    z_max: "0".into(),
                }),
                boundaries: Some(Faces {
                    y_min: None,
                    y_max: None,
                    x_min: None,
                    x_max: None,
                    z_min: Boundary::Periodic,
                    z_max: Boundary::Electric,
                }),
                ..Default::default()
            })
            .unwrap();
        let model = project.update_model();
        let issues: Vec<_> = model
            .issues
            .iter()
            .map(|issue| (issue.target, issue.field.as_deref(), issue.code))
            .collect();
        assert_eq!(
            issues,
            [
                (
                    IssueTarget::Domain,
                    Some("padding.z_min"),
                    IssueCode::OutOfRange
                ),
                (
                    IssueTarget::Domain,
                    Some("boundaries"),
                    IssueCode::BoundaryMismatch
                ),
            ]
        );
        assert_eq!(model.domain.extent, None);
    }

    #[test]
    fn the_background_material_is_in_use() {
        let mut project = project();
        let glass = project
            .create_material(material_input("glass", normal("4")))
            .unwrap();
        project
            .update_domain(DomainPatch {
                background: Some(glass),
                ..Default::default()
            })
            .unwrap();
        let error = project.delete_material(glass).unwrap_err();
        assert_eq!(
            error.to_string(),
            "material 'glass' is used by the domain background"
        );

        let mut saved = serde_json::to_value(&project).unwrap();
        saved["domain"]["background"] = 9.into();
        let error = serde_json::from_value::<Project>(saved).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("background is missing material 9")
        );
    }

    fn port(name: &str, face: Face) -> ExcitationInput {
        ExcitationInput {
            placing: Default::default(),
            name: name.into(),
            signal: None,
            kind: ExcitationKind::port(face),
        }
    }

    #[test]
    fn signals_have_a_builtin_gaussian_and_time_varying_waveforms() {
        let mut project = project();
        let signals = project.signals();
        assert_eq!(signals.len(), 1);
        assert!(signals[0].builtin);
        assert_eq!(signals[0].kind, SignalKind::Gaussian);
        let gaussian = signals[0].id;

        assert!(matches!(
            project.delete_signal(gaussian),
            Err(ProjectError::Builtin { .. })
        ));
        assert!(matches!(
            project.update_signal(
                gaussian,
                SignalPatch {
                    kind: Some(SignalKind::ModulatedGaussian {
                        center: "1".into(),
                        bandwidth: "1".into()
                    }),
                    ..Default::default()
                }
            ),
            Err(ProjectError::Builtin { .. })
        ));

        let error = project
            .create_signal(SignalInput {
                name: "chirp".into(),
                kind: SignalKind::Expression {
                    waveform: "sin($t * $x)".into(),
                    duration: "10".into(),
                },
            })
            .unwrap_err();
        assert!(matches!(error, ProjectError::Field(error) if error.field == "waveform"));
        let error = project
            .create_signal(SignalInput {
                name: "chirp".into(),
                kind: SignalKind::Expression {
                    waveform: "sin($t)".into(),
                    duration: "$t".into(),
                },
            })
            .unwrap_err();
        assert!(matches!(error, ProjectError::Field(error) if error.field == "duration"));

        let chirp = project
            .create_signal(SignalInput {
                name: "chirp".into(),
                kind: SignalKind::Expression {
                    waveform: "sin(2 * PI * $t)".into(),
                    duration: "10".into(),
                },
            })
            .unwrap();
        let excitation = project
            .create_excitation(ExcitationInput {
                signal: Some(chirp),
                ..port("p1", Face::ZMin)
            })
            .unwrap();
        assert_eq!(project.excitation(excitation).unwrap().signal, chirp);
        let error = project.delete_signal(chirp).unwrap_err();
        assert_eq!(
            error.to_string(),
            "signal 'chirp' is used by excitation 'p1'"
        );
        assert!(matches!(
            project.create_excitation(ExcitationInput {
                signal: Some(SignalId(9)),
                ..port("p2", Face::ZMax)
            }),
            Err(ProjectError::UnknownSignal(_))
        ));

        project.delete_excitation(excitation).unwrap();
        project.delete_signal(chirp).unwrap();
    }

    #[test]
    fn model_checks_ports_and_signal_bands() {
        let mut project = project();
        add(&mut project, "0", "1");
        let p1 = project.create_excitation(port("p1", Face::ZMin)).unwrap();
        let p2 = project.create_excitation(port("p2", Face::ZMax)).unwrap();

        let model = project.update_model();
        assert!(model.is_valid(), "{:?}", model.issues);
        assert_eq!(model.excitations.len(), 2);
        assert_eq!(model.signals.len(), 1);
        let band = model.signals[0].band.unwrap();
        assert_eq!((band.start, band.end), (1e9, 2e9));

        let pulse = project
            .create_signal(SignalInput {
                name: "pulse".into(),
                kind: SignalKind::ModulatedGaussian {
                    center: "1".into(),
                    bandwidth: "3".into(),
                },
            })
            .unwrap();
        project
            .update_excitation(
                p2,
                ExcitationPatch {
                    signal: Some(pulse),
                    kind: Some(ExcitationKind::port(Face::ZMin)),
                    ..Default::default()
                },
            )
            .unwrap();
        project
            .update_domain(DomainPatch {
                boundaries: Some(Faces {
                    y_min: None,
                    y_max: None,
                    x_min: None,
                    x_max: None,
                    z_min: Boundary::Electric,
                    z_max: Boundary::Open,
                }),
                ..Default::default()
            })
            .unwrap();
        project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: "wave".into(),
                signal: None,
                kind: ExcitationKind::plane_wave_z(true, "0", "1 + $t"),
            })
            .unwrap_err();

        let model = project.update_model();
        let issues: Vec<_> = model
            .issues
            .iter()
            .map(|issue| (issue.target, issue.field.as_deref(), issue.code))
            .collect();
        let excitation = |id| IssueTarget::Excitation { id };
        assert_eq!(
            issues,
            [
                (excitation(p1), Some("face"), IssueCode::BoundaryMismatch),
                (excitation(p2), Some("face"), IssueCode::BoundaryMismatch),
                (
                    excitation(p2),
                    Some("modes[0].polarization.angle"),
                    IssueCode::PortConflict
                ),
                (
                    IssueTarget::Signal { id: pulse },
                    Some("bandwidth"),
                    IssueCode::OutOfRange
                ),
            ]
        );
    }

    #[test]
    fn built_in_pulses_have_bands_and_sines_must_fit_their_ramps() {
        let mut project = project();
        add(&mut project, "0", "1");
        let port = project.create_excitation(port("p", Face::ZMin)).unwrap();
        // The built-in Gaussian covers the frequencies of interest exactly.
        assert_eq!(project.update_model().warnings, []);
        let mut model_of = |kind: SignalKind<String>| {
            let signal = project
                .create_signal(SignalInput {
                    name: format!("{kind:?}"),
                    kind,
                })
                .unwrap();
            project
                .update_excitation(
                    port,
                    ExcitationPatch {
                        signal: Some(signal),
                        ..Default::default()
                    },
                )
                .unwrap();
            let model = project.update_model();
            let band = model.signals[0].band.map(|band| (band.start, band.end));
            let issues: Vec<_> = model
                .issues
                .iter()
                .map(|issue| (issue.field.clone(), issue.code))
                .collect();
            let warnings: Vec<_> = model.warnings.iter().map(|issue| issue.code).collect();
            (band, issues, warnings)
        };
        let close = |band: Option<(f64, f64)>, (start, end): (f64, f64)| {
            let (low, high) = band.unwrap();
            assert!(
                (low - start).abs() < 1e6 && (high - end).abs() < 1e6,
                "{band:?}"
            );
        };

        // The frequencies of interest are 1–2 GHz.
        let (band, issues, warnings) = model_of(SignalKind::GaussianPulse {
            max_frequency: "5".into(),
        });
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(warnings, []);
        close(band, (0.0, 5e9));

        let (band, _, warnings) = model_of(SignalKind::Ricker { peak: "2".into() });
        assert_eq!(warnings, []);
        close(band, (0.391e9, 4.423e9));

        // 1.65 × 3 GHz / 5 cycles either side: above them.
        let (band, issues, warnings) = model_of(SignalKind::ToneBurst {
            frequency: "3".into(),
            cycles: "5".into(),
        });
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(warnings, [IssueCode::BandNotCovered]);
        close(band, (2.010e9, 3.990e9));

        // Covers only part of them, and runs all the same.
        let (band, issues, warnings) = model_of(SignalKind::Sine {
            frequency: "2".into(),
            ramp: "2".into(),
            duration: "10".into(),
        });
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(warnings, [IssueCode::BandNotCovered]);
        close(band, (1.5e9, 2.5e9));

        let (band, issues, _) = model_of(SignalKind::Sine {
            frequency: "2".into(),
            ramp: "2".into(),
            duration: "3".into(),
        });
        assert_eq!(band, None);
        assert_eq!(issues, [(Some("ramp".into()), IssueCode::OutOfRange)]);
    }

    #[test]
    fn modes_on_a_face_must_be_perpendicular() {
        let mut project = project();
        add(&mut project, "0", "1");
        let port = |name: &str, angles: &[&str]| ExcitationInput {
            placing: Default::default(),
            name: name.into(),
            signal: None,
            kind: ExcitationKind::port_with_angles(Face::ZMin, angles),
        };
        let dual = project
            .create_excitation(port("dual", &["0", "90"]))
            .unwrap();
        assert!(project.update_model().is_valid());

        // A second port on the face needs a mode perpendicular to all.
        project.delete_excitation(dual).unwrap();
        project.create_excitation(port("x", &["0"])).unwrap();
        project.create_excitation(port("y", &["-90"])).unwrap();
        assert!(project.update_model().is_valid());
        let tilted = project.create_excitation(port("tilted", &["45"])).unwrap();
        let model = project.update_model();
        assert_eq!(model.issues.len(), 1);
        let issue = &model.issues[0];
        assert_eq!(issue.target, IssueTarget::Excitation { id: tilted });
        assert_eq!(issue.field.as_deref(), Some("modes[0].polarization.angle"));
        assert_eq!(issue.code, IssueCode::PortConflict);
        assert_eq!(
            issue.message,
            "mode 1 of port 'tilted' (45°) is not perpendicular to mode 1 of port 'x' (0°) on z_min"
        );

        let error = project.create_excitation(port("none", &[])).unwrap_err();
        assert_eq!(error.to_string(), "a port needs at least one mode");
    }

    #[test]
    fn plane_waves_travel_along_z_in_1d() {
        let mut project = project();
        add(&mut project, "0", "1");
        let mut wave = ExcitationKind::plane_wave_z(false, "30", "1");
        project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: "back".into(),
                signal: None,
                kind: wave.clone(),
            })
            .unwrap();
        assert!(project.update_model().is_valid());

        let ExcitationKind::PlaneWave { direction, .. } = &mut wave else {
            unreachable!()
        };
        direction.theta = "45".into();
        let oblique = project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: "oblique".into(),
                signal: None,
                kind: wave,
            })
            .unwrap();
        let model = project.update_model();
        assert_eq!(model.issues.len(), 1);
        assert_eq!(
            model.issues[0].target,
            IssueTarget::Excitation { id: oblique }
        );
        assert_eq!(model.issues[0].code, IssueCode::DimensionMismatch);
        assert_eq!(
            model.issues[0].message,
            "1D plane waves travel along z: theta must be 0° or 180°, not 45°"
        );
    }

    #[test]
    fn plane_wave_vectors_follow_the_spherical_basis() {
        use crate::data::excitation::plane_wave_vectors;
        let close = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-12);
        let deg = f64::to_radians;
        let (k, e) = plane_wave_vectors(0.0, 0.0, 0.0);
        assert!(close(k, [0.0, 0.0, 1.0]) && close(e, [1.0, 0.0, 0.0]));
        let (_, e) = plane_wave_vectors(0.0, 0.0, deg(90.0));
        assert!(close(e, [0.0, 1.0, 0.0]));
        // Backwards, θ̂ is −x and φ̂ is +y.
        let (k, e) = plane_wave_vectors(deg(180.0), 0.0, 0.0);
        assert!(close(k, [0.0, 0.0, -1.0]) && close(e, [-1.0, 0.0, 0.0]));
        let (_, e) = plane_wave_vectors(deg(180.0), 0.0, deg(90.0));
        assert!(close(e, [0.0, 1.0, 0.0]));
    }

    #[test]
    fn bands_and_conversions_are_checked_and_reach_the_model_band() {
        let mut project = project();
        add(&mut project, "0", "10");
        project.create_excitation(port("p1", Face::ZMin)).unwrap();
        let converted = |band: Option<(&str, &str)>, modulation: &str, min: i32, max: i32| {
            let mut input = probe("converted", Component::X, "5");
            if let OutputKind::FieldProbe {
                band: wanted,
                conversion,
                ..
            } = &mut input.kind
            {
                *wanted = band.map(|(start, end)| Band {
                    start: start.into(),
                    end: end.into(),
                });
                *conversion = Some(Conversion {
                    modulation_frequency: modulation.into(),
                    orders: Orders { min, max },
                });
            }
            input.kind
        };
        let id = project
            .create_output(OutputInput {
                placing: Default::default(),
                name: "converted".into(),
                kind: converted(Some(("0", "5")), "2", -1, 3),
            })
            .unwrap();
        let model = project.update_model();
        assert!(
            model.is_valid() && model.warnings.is_empty(),
            "{:?}",
            model.warnings
        );
        // The band ends at 5 GHz; order 3 of 2 GHz reaches 2 + 3 · 2 GHz.
        assert_eq!(model.output_reach(), Some(8e9));

        let mut set = |kind| {
            project
                .update_output(
                    id,
                    OutputPatch {
                        kind: Some(kind),
                        ..Default::default()
                    },
                )
                .unwrap();
            let model = project.update_model();
            let codes = |issues: &[ModelIssue]| -> Vec<_> {
                issues
                    .iter()
                    .map(|issue| (issue.field.clone().unwrap_or_default(), issue.code))
                    .collect()
            };
            (codes(&model.issues), codes(&model.warnings))
        };
        assert_eq!(
            set(converted(Some(("3", "2")), "2", 2, 1)),
            (
                vec![
                    ("band".into(), IssueCode::InvalidInterval),
                    ("conversion.orders".into(), IssueCode::OutOfRange),
                ],
                Vec::new()
            )
        );
        // The built-in Gaussian spans the 1 GHz of interest: a 0.5 GHz
        // modulation makes its orders overlap.
        assert_eq!(
            set(converted(None, "0.5", -1, 1)),
            (
                Vec::new(),
                vec![(
                    "conversion.modulation_frequency".into(),
                    IssueCode::SidebandsOverlap
                )]
            )
        );
    }

    fn rlc(
        topology: Topology,
        r: Option<&str>,
        l: Option<&str>,
        c: Option<&str>,
    ) -> Circuit<String> {
        Circuit::Rlc {
            topology,
            resistance: r.map(Into::into),
            inductance: l.map(Into::into),
            capacitance: c.map(Into::into),
        }
    }

    fn element(name: &str, z: &str, circuit: Circuit<String>) -> ElementInput {
        ElementInput {
            state: None,
            ports: Vec::new(),
            model: None,
            placing: Default::default(),
            name: name.into(),
            position: Point::z(z.into()),
            end: None,
            circuit,
        }
    }

    #[test]
    fn copy_nodes_copy_excitations_when_asked_and_outputs_always() {
        use crate::data::{
            anchors::Placing,
            copies::LatticeStep,
            excitation::{ExcitationInput, ExcitationKind, Terminal},
            node::{ExcitationCopies, NodeKind},
            output::Component,
            setup::{SetupInput, SolverSetup},
        };
        let mut project = project();
        add(&mut project, "0", "40");
        let mut row = NodeInput::new(
            "row",
            NodeKind::Array {
                cells: None,
                steps: vec![LatticeStep {
                    count: "3".into(),
                    step: Point::z("10".into()),
                }],
            },
        );
        row.excitations = ExcitationCopies::Copy;
        let row = project.create_node(row).unwrap();
        let inside = Placing {
            parent: Some(row.into()),
            gap: false,
            ..Placing::default()
        };
        let feed = project
            .create_excitation(ExcitationInput {
                placing: inside.clone(),
                name: "feed".into(),
                signal: None,
                kind: ExcitationKind::discrete_port_z("5"),
            })
            .unwrap();
        let mut input = probe("p", Component::X, "6");
        input.placing = inside;
        project.create_output(input).unwrap();
        // Each copy driven a quarter period after the last.
        let mut setup = SolverSetup::new("fdtd_1d").with_drives(&[(feed, 0, "1", "0")]);
        setup.simultaneous.as_mut().unwrap().drives[0].phase = Some("90 * $i".into());
        project
            .create_setup(SetupInput {
                name: "steered".into(),
                setup,
            })
            .unwrap();

        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        assert!(model.warnings.is_empty(), "{:?}", model.warnings);
        let names: Vec<_> = model.excitations.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["feed[0]", "feed[1]", "feed[2]"]);
        let z = |kind: &ExcitationKind<ExpressionValue>| match kind {
            ExcitationKind::DiscretePort { position, .. } => position.z.as_ref()?.constant(),
            _ => None,
        };
        let length = Units::default().si_factor(Quantity::Length);
        assert_eq!(z(&model.excitations[2].kind), Some(25.0 * length));
        assert_eq!(model.excitations[2].indices.i, 2);
        assert_eq!(
            model.terminals(&[feed]),
            (0..3)
                .map(|copy| Terminal::of(feed, copy, 0))
                .collect::<Vec<_>>()
        );
        assert_eq!(Terminal::of(feed, 2, 0).to_string(), format!("e{feed}c2m0"));
        let probes: Vec<_> = model
            .outputs
            .iter()
            .map(|o| (o.name.as_str(), o.copy))
            .collect();
        assert_eq!(probes, [("p[0]", 0), ("p[1]", 1), ("p[2]", 2)]);
        let drives = model.setups[0].setup.drives();
        let phases: Vec<_> = drives
            .iter()
            .map(|drive| (drive.copy, drive.phase.as_ref().and_then(|p| p.constant())))
            .collect();
        let quarter = std::f64::consts::FRAC_PI_2;
        assert_eq!(
            phases,
            [
                (Some(0), Some(0.0)),
                (Some(1), Some(quarter)),
                (Some(2), Some(2.0 * quarter))
            ]
        );

        // A drive of one copy that is not there.
        let mut setup = SolverSetup::new("fdtd_1d").with_drives(&[(feed, 0, "1", "0")]);
        setup.simultaneous.as_mut().unwrap().drives[0].copy = Some(3);
        let missing = project
            .create_setup(SetupInput {
                name: "missing".into(),
                setup,
            })
            .unwrap();
        let model = project.update_model().clone();
        let report = model
            .setup_issues
            .iter()
            .find(|report| report.setup == missing)
            .unwrap();
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == IssueCode::OutOfRange
                    && issue.field.as_deref() == Some("simultaneous.drives[0].copy")),
            "{:?}",
            report.issues
        );

        // Without `excitations: "copy"` the feed stays in copy 0, while the
        // probe still copies.
        project
            .update_node(
                row,
                NodePatch {
                    excitations: Some(ExcitationCopies::First),
                    ..Default::default()
                },
            )
            .unwrap();
        let model = project.update_model().clone();
        assert_eq!(model.excitations.len(), 1);
        assert_eq!(model.excitations[0].name, "feed");
        assert_eq!(model.outputs.len(), 3);
        // The steered drive's $i is now 0, with a warning.
        assert!(
            model
                .warnings
                .iter()
                .any(|w| w.code == IssueCode::InvalidReference
                    && w.field.as_deref() == Some("simultaneous.drives[0]")),
            "{:?}",
            model.warnings
        );
    }

    #[test]
    fn discrete_ports_are_checked_like_elements() {
        use crate::data::excitation::{ExcitationInput, ExcitationKind, Mode, Polarization};
        let mut project = project();
        add(&mut project, "0", "10");
        project
            .create_element(element("screen", "5", Circuit::resistor("376.73")))
            .unwrap();
        let port = |z: &str| ExcitationInput {
            placing: Default::default(),
            name: format!("feed {z}"),
            signal: None,
            kind: ExcitationKind::discrete_port_z(z),
        };
        let inside = project.create_excitation(port("3")).unwrap();
        let on_screen = project.create_excitation(port("5")).unwrap();
        let outside = project.create_excitation(port("12")).unwrap();
        let mut kind = ExcitationKind::discrete_port_z("8");
        if let ExcitationKind::DiscretePort {
            modes, impedance, ..
        } = &mut kind
        {
            modes.push(Mode::Tem {
                voltage: None,
                current: None,
                polarization: Polarization { angle: "45".into() },
            });
            *impedance = Some("-5".into());
        }
        let crooked = project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: "crooked".into(),
                signal: None,
                kind,
            })
            .unwrap();
        let model = project.update_model();
        let issues: Vec<_> = model
            .issues
            .iter()
            .map(|issue| (issue.target, issue.field.as_deref(), issue.code))
            .collect();
        let target = |id| IssueTarget::Excitation { id };
        assert_eq!(
            issues,
            [
                (target(crooked), Some("impedance"), IssueCode::OutOfRange),
                (
                    target(crooked),
                    Some("modes[1].polarization.angle"),
                    IssueCode::PortConflict
                ),
                (target(on_screen), Some("position"), IssueCode::Overlap),
                (target(outside), Some("position"), IssueCode::OutsideDomain),
            ],
            "{:?}",
            model.issues
        );
        let _ = inside;

        // A load is a constant RLC circuit or a Touchstone block.
        for (circuit, field, code) in [
            (
                Circuit::Rlc {
                    topology: crate::data::element::Topology::Series,
                    resistance: Some("15 + t".into()),
                    inductance: None,
                    capacitance: Some("1.3".into()),
                },
                "load.circuit.resistance",
                IssueCode::VariableNotAllowed,
            ),
            (
                Circuit::Diode(Box::new(
                    serde_json::from_value(serde_json::json!({ "angle": "0", "pitch": "1" }))
                        .unwrap(),
                )),
                "load.circuit",
                IssueCode::Unsupported,
            ),
        ] {
            let mut kind = ExcitationKind::discrete_port_z("3");
            if let ExcitationKind::DiscretePort { load, .. } = &mut kind {
                *load = Some(crate::data::excitation::PortLoad { circuit });
            }
            project
                .update_excitation(
                    inside,
                    crate::data::excitation::ExcitationPatch {
                        kind: Some(kind),
                        ..Default::default()
                    },
                )
                .unwrap();
            let model = project.update_model();
            assert!(
                model
                    .issues
                    .iter()
                    .any(|issue| issue.target == target(inside)
                        && issue.field.as_deref() == Some(field)
                        && issue.code == code),
                "{field}: {:?}",
                model.issues
            );
        }

        // A position on an axis 1D does not have is refused.
        let mut kind = ExcitationKind::discrete_port_z("4");
        if let ExcitationKind::DiscretePort { position, .. } = &mut kind {
            position.x = Some("1".into());
        }
        let error = project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: "sideways".into(),
                signal: None,
                kind,
            })
            .unwrap_err();
        assert!(
            matches!(error, ProjectError::DimensionMismatch(_)),
            "{error}"
        );

        // Waveguide ports keep reading their former name.
        let old: ExcitationKind<String> = serde_json::from_value(serde_json::json!({
            "type": "port", "face": "z_min",
            "modes": [{ "type": "tem", "polarization": { "angle": "0" } }]
        }))
        .unwrap();
        assert!(matches!(old, ExcitationKind::WaveguidePort { .. }));
        assert_eq!(
            serde_json::to_value(&old).unwrap()["type"],
            "waveguide_port"
        );
    }

    #[test]
    fn simultaneous_drives_are_checked() {
        use crate::data::{
            capability::Capabilities,
            excitation::{ExcitationInput, ExcitationKind},
            output::{OutputInput, OutputKind},
            setup::{SetupInput, SolverSetup},
        };
        let mut project = project();
        add(&mut project, "0", "10");
        let mut excite = |name: &str, kind| {
            project
                .create_excitation(ExcitationInput {
                    placing: Default::default(),
                    name: name.into(),
                    signal: None,
                    kind,
                })
                .unwrap()
        };
        let low = excite("low", ExcitationKind::port(Face::ZMin));
        let high = excite("high", ExcitationKind::port(Face::ZMax));
        let drive = excite("drive", ExcitationKind::voltage_source_z("5", "1", "1"));
        // S-parameters of every port: a simultaneous run gives none, so it
        // need not excite them.
        project
            .create_output(OutputInput {
                placing: Default::default(),
                name: "S".into(),
                kind: OutputKind::SParameters {
                    ports: None,
                    conversion: None,
                },
            })
            .unwrap();
        let mut setup = |name: &str, setup: SolverSetup<String>| {
            project
                .create_setup(SetupInput {
                    name: name.into(),
                    setup,
                })
                .unwrap()
        };
        let good = setup(
            "together",
            SolverSetup::new("fdtd_1d").with_drives(&[(low, 0, "1", "0"), (drive, 0, "-2", "0.5")]),
        );
        let mut both = SolverSetup::new("fdtd_1d").with_drives(&[
            (low, 1, "1", "0"),
            (high, 0, "1", "-1"),
            (high, 0, "1", "0"),
        ]);
        both.excitations = Some(vec![low]);
        let bad = setup("bad", both);
        let empty = setup("empty", SolverSetup::new("fdtd_1d").with_drives(&[]));
        let model = project.update_model();
        let issues = |id| {
            model
                .setup_issues
                .iter()
                .find(|report| report.setup == id)
                .unwrap()
                .issues
                .iter()
                .map(|issue| (issue.field.clone().unwrap_or_default(), issue.code))
                .collect::<Vec<_>>()
        };
        assert_eq!(issues(good), [], "{:?}", model.setup_issues);
        assert_eq!(
            issues(bad),
            [
                ("simultaneous.drives[1].delay".into(), IssueCode::OutOfRange),
                ("excitations".into(), IssueCode::Conflict),
                ("simultaneous.drives[0].mode".into(), IssueCode::OutOfRange),
                ("simultaneous.drives[2]".into(), IssueCode::Conflict),
            ]
        );
        assert_eq!(
            issues(empty),
            [
                ("simultaneous.drives".into(), IssueCode::InvalidReference),
                ("excitations".into(), IssueCode::InvalidReference),
            ]
        );
        // The delay is in the project's time unit, ns.
        let delay = model
            .setups
            .iter()
            .find(|setup| setup.id == good)
            .unwrap()
            .setup
            .drives()[1]
            .delay
            .as_ref()
            .and_then(|value| value.constant());
        assert_eq!(delay, Some(0.5e-9));

        // A solver that cannot solve them together says so.
        let capabilities = Capabilities {
            dimensions: vec![crate::data::domain::Dimension::One],
            time_varying_materials: false,
            space_varying_materials: false,
            booleans: false,
            sheets: false,
            wires: false,
            meshes: false,
            dispersion: false,
            loss_tangent: false,
            anisotropic_materials: false,
            lossy_metal: false,
            ferrites: false,
            nonlinear_materials: false,
            dispersion_tables: false,
            touchstone_blocks: false,
            multiport_blocks: false,
            circuits: false,
            output_bands: false,
            conversion: false,
            lumped_elements: false,
            diodes: false,
            simultaneous: false,
            mesh_rules: false,
            fixed_mesh: false,
            boundaries: vec![crate::data::domain::Boundary::Open],
            shapes: vec![crate::data::object::ShapeKind::Box],
            excitations: vec![
                crate::data::capability::ExcitationType::WaveguidePort,
                crate::data::capability::ExcitationType::VoltageSource,
            ],
            signals: vec![crate::data::capability::SignalType::Gaussian],
            outputs: vec![crate::data::capability::OutputType::SParameters],
        };
        let unsupported = model.unsupported(good, "solver", &capabilities).unwrap();
        assert_eq!(
            unsupported
                .iter()
                .map(|issue| (issue.field.as_deref(), issue.message.as_str()))
                .collect::<Vec<_>>(),
            [(
                Some("simultaneous"),
                "solver does not solve excitations together"
            )]
        );

        // Driven excitations and the reference signal are in use.
        let error = project.delete_excitation(drive).unwrap_err();
        assert!(error.to_string().contains("setup 'together'"), "{error}");
        let mut referred = SolverSetup::new("fdtd_1d").with_drives(&[(high, 0, "1", "0")]);
        let signal = project.excitations()[0].signal;
        referred.simultaneous.as_mut().unwrap().reference_signal = Some(signal);
        project
            .create_setup(SetupInput {
                name: "referred".into(),
                setup: referred,
            })
            .unwrap();
        let error = project.delete_signal(signal).unwrap_err();
        assert!(error.to_string().contains("setup 'referred'"), "{error}");
    }

    #[test]
    fn sources_are_placed_like_discrete_ports_but_are_not_ports() {
        use crate::data::excitation::{ExcitationInput, ExcitationKind};
        let mut project = project();
        add(&mut project, "0", "10");
        project
            .create_element(element("screen", "5", Circuit::resistor("376.73")))
            .unwrap();
        let mut create = |name: &str, kind| {
            project
                .create_excitation(ExcitationInput {
                    placing: Default::default(),
                    name: name.into(),
                    signal: None,
                    kind,
                })
                .unwrap()
        };
        let inside = create("drive", ExcitationKind::voltage_source_z("3", "1", "1"));
        let on_screen = create("pump", ExcitationKind::current_source_z("5", "1e-3", "1"));
        let outside = create("far", ExcitationKind::voltage_source_z("12", "1", "1"));
        let flat = create("flat", ExcitationKind::current_source_z("7", "1", "0"));
        let model = project.update_model();
        let issues: Vec<_> = model
            .issues
            .iter()
            .map(|issue| (issue.target, issue.field.as_deref(), issue.code))
            .collect();
        let target = |id| IssueTarget::Excitation { id };
        assert_eq!(
            issues,
            [
                (target(flat), Some("pitch"), IssueCode::OutOfRange),
                (target(on_screen), Some("position"), IssueCode::Overlap),
                (target(outside), Some("position"), IssueCode::OutsideDomain),
            ],
            "{:?}",
            model.issues
        );
        let message = &model.issues[1].message;
        assert!(message.contains("current source 'pump'"), "{message}");

        // One terminal each, and no S-parameters.
        let kind = &model.excitations[0].kind;
        assert!(!kind.is_port());
        assert_eq!(kind.terminal_count(), 1);
        assert_eq!(model.terminals(&[inside]).len(), 1);

        // As written in projects and requests.
        let json = serde_json::to_value(ExcitationKind::voltage_source_z("3", "1", "1")).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "type": "voltage_source", "position": { "z": "3" },
                "polarization": { "angle": "0" }, "pitch": "1", "voltage": "1"
            })
        );
    }

    #[test]
    fn current_densities_need_a_region_inside_the_domain_and_space_only() {
        use crate::data::excitation::{ExcitationInput, ExcitationKind};
        let mut project = project();
        add(&mut project, "0", "10");
        let mut create = |name: &str, kind| {
            project
                .create_excitation(ExcitationInput {
                    placing: Default::default(),
                    name: name.into(),
                    signal: None,
                    kind,
                })
                .unwrap()
        };
        let good = create(
            "profile",
            ExcitationKind::current_density_z("2", "4", "1e3 * cos($z)"),
        );
        let flat = create("flat", ExcitationKind::current_density_z("5", "5", "1"));
        let outside = create("far", ExcitationKind::current_density_z("8", "12", "1"));
        let model = project.update_model();
        let issues: Vec<_> = model
            .issues
            .iter()
            .map(|issue| (issue.target, issue.field.as_deref(), issue.code))
            .collect();
        let target = |id| IssueTarget::Excitation { id };
        assert_eq!(
            issues,
            [
                (
                    target(flat),
                    Some("region.max.z"),
                    IssueCode::InvalidInterval
                ),
                (target(outside), Some("region"), IssueCode::OutsideDomain),
            ],
            "{:?}",
            model.issues
        );
        assert_eq!(model.terminals(&[good]).len(), 1);

        // The density may vary in space, not in time.
        let error = project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: "pulsing".into(),
                signal: None,
                kind: ExcitationKind::current_density_z("2", "4", "sin($t)"),
            })
            .unwrap_err();
        assert!(
            error.to_string().contains("density may not use $t"),
            "{error}"
        );

        let json = serde_json::to_value(ExcitationKind::current_density_z("2", "4", "1")).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "type": "current_density",
                "region": { "min": { "z": "2" }, "max": { "z": "4" } },
                "polarization": { "angle": "0" }, "density": "1"
            })
        );
    }

    #[test]
    fn field_sources_are_placed_like_sources_and_launch_along_z() {
        use crate::data::{
            excitation::{Direction, ExcitationInput, ExcitationKind, FieldData},
            geometry::Point,
        };
        let mut project = project();
        add(&mut project, "0", "10");
        let kind = |z: &str, theta: &str| ExcitationKind::FieldSource {
            position: Point::z(z.to_owned()),
            direction: Direction {
                theta: theta.to_owned(),
                phi: "0".to_owned(),
            },
            data: FieldData {
                start: 0.0,
                step: 1e-12,
                e: vec![[1.0, 0.0], [0.5, 0.0]],
                h: vec![[0.0, 0.002], [0.0, 0.001]],
            },
        };
        let mut create = |name: &str, kind| {
            project
                .create_excitation(ExcitationInput {
                    placing: Default::default(),
                    name: name.into(),
                    signal: None,
                    kind,
                })
                .unwrap()
        };
        let good = create("imported", kind("4", "180"));
        let sideways = create("sideways", kind("6", "90"));
        let outside = create("far", kind("12", "0"));
        let model = project.update_model();
        let issues: Vec<_> = model
            .issues
            .iter()
            .map(|issue| (issue.target, issue.field.as_deref(), issue.code))
            .collect();
        let target = |id| IssueTarget::Excitation { id };
        assert_eq!(
            issues,
            [
                (
                    target(sideways),
                    Some("direction.theta"),
                    IssueCode::DimensionMismatch
                ),
                (target(outside), Some("position"), IssueCode::OutsideDomain),
            ],
            "{:?}",
            model.issues
        );
        assert_eq!(model.terminals(&[good]).len(), 1);
        let json = serde_json::to_value(kind("4", "0")).unwrap();
        assert_eq!(
            json["data"],
            serde_json::json!({
                "start": 0.0, "step": 1e-12,
                "e": [[1.0, 0.0], [0.5, 0.0]], "h": [[0.0, 0.002], [0.0, 0.001]]
            })
        );
    }

    #[test]
    fn diodes_are_checked_and_reach_the_model_in_si() {
        use crate::data::element::{Diode, DiodeBias};
        let mut project = project();
        add(&mut project, "0", "10");
        let diode: Diode<String> = serde_json::from_value(serde_json::json!({
            "angle": "90", "pitch": "0.5", "junction_capacitance": "0.2",
            "transit_time": "0.01", "grading_coefficient": "1",
            "saturation_current": "1e-12 * (1 + 0.1 * sin($t))"
        }))
        .unwrap();
        let detector = project
            .create_element(element("detector", "5", Circuit::Diode(Box::new(diode))))
            .unwrap();
        let model = project.update_model();
        let issues: Vec<_> = model
            .issues
            .iter()
            .map(|issue| (issue.field.as_deref(), issue.code))
            .collect();
        assert_eq!(
            issues,
            [(Some("circuit.grading_coefficient"), IssueCode::OutOfRange)],
            "{:?}",
            model.issues
        );
        let Circuit::Diode(diode) = &model.elements[0].circuit else {
            panic!("a diode")
        };
        // Degrees, mm, pF and ns by default; absent parameters stay absent.
        let constant = |value: &ExpressionValue| value.constant().unwrap();
        assert!((constant(&diode.angle) - std::f64::consts::FRAC_PI_2).abs() < 1e-15);
        assert_eq!(constant(&diode.pitch), 5e-4);
        assert_eq!(
            constant(diode.junction_capacitance.as_ref().unwrap()),
            2e-13
        );
        assert!((constant(diode.transit_time.as_ref().unwrap()) - 1e-11).abs() < 1e-24);
        assert!(diode.breakdown_voltage.is_none());
        assert!(matches!(
            diode.saturation_current,
            Some(ExpressionValue::Varying { variables, .. }) if variables.time
        ));

        // Its direction and pitch are constant; parameters vary only in time.
        let mut refused = |circuit: serde_json::Value| {
            let diode: Diode<String> = serde_json::from_value(circuit).unwrap();
            project
                .update_element(
                    detector,
                    ElementPatch {
                        circuit: Some(Circuit::Diode(Box::new(diode))),
                        ..Default::default()
                    },
                )
                .unwrap_err()
                .to_string()
        };
        assert_eq!(
            refused(serde_json::json!({ "angle": "$t", "pitch": "1" })),
            "circuit.angle may not use $t"
        );
        assert_eq!(
            refused(serde_json::json!({ "angle": "0", "pitch": "1", "series_resistance": "$z" })),
            "circuit.series_resistance may not use $z"
        );
        let unknown = serde_json::from_value::<Circuit<String>>(serde_json::json!({
            "type": "diode", "angle": "0", "pitch": "1", "is": "1e-12"
        }));
        assert!(unknown.is_err());
        let written = serde_json::to_value(Circuit::Diode(Box::new(Diode {
            angle: "0".to_owned(),
            pitch: "1".to_owned(),
            saturation_current: None,
            emission_coefficient: Some("1.1".to_owned()),
            series_resistance: None,
            junction_capacitance: None,
            junction_potential: None,
            grading_coefficient: None,
            depletion_coefficient: None,
            transit_time: None,
            breakdown_voltage: None,
            breakdown_current: None,
            temperature: Some("290".to_owned()),
            shunt_conductance: None,
            parallel_capacitance: None,
            bias: Some(DiodeBias::Current("2e-5".to_owned())),
        })))
        .unwrap();
        assert_eq!(
            written,
            serde_json::json!({
                "type": "diode", "angle": "0", "pitch": "1", "emission_coefficient": "1.1",
                "temperature": "290",
                "bias": { "current": "2e-5" }
            })
        );

        // A bias is constant, and the model holds it in SI.
        assert_eq!(
            refused(serde_json::json!({ "angle": "0", "pitch": "1", "bias": { "voltage": "$t" } })),
            "circuit.bias.voltage may not use $t"
        );
        let diode: Diode<String> = serde_json::from_value(serde_json::json!({
            "angle": "0", "pitch": "1", "bias": { "voltage": "-3" }
        }))
        .unwrap();
        project
            .update_element(
                detector,
                ElementPatch {
                    circuit: Some(Circuit::Diode(Box::new(diode))),
                    ..Default::default()
                },
            )
            .unwrap();
        let model = project.update_model();
        let Circuit::Diode(diode) = &model.elements[0].circuit else {
            panic!("a diode")
        };
        assert!(matches!(
            &diode.bias,
            Some(DiodeBias::Voltage(value)) if value.constant() == Some(-3.0)
        ));
    }

    #[test]
    fn elements_are_checked_and_reach_the_model_in_si() {
        let mut project = project();
        add(&mut project, "0", "10");
        let screen = project
            .create_element(element("screen", "5", Circuit::resistor("376.73")))
            .unwrap();
        let tank = project
            .create_element(element(
                "tank",
                "7",
                rlc(
                    Topology::Series,
                    None,
                    Some("2"),
                    Some("0.5 + 0.1 * sin($t)"),
                ),
            ))
            .unwrap();
        let model = project.update_model();
        assert!(model.is_valid(), "{:?}", model.issues);
        assert_eq!(model.elements.len(), 2);
        let Circuit::Rlc {
            inductance,
            capacitance,
            ..
        } = &model.elements[1].circuit
        else {
            panic!("an RLC circuit")
        };
        // nH and pF by default.
        assert_eq!(inductance.as_ref().unwrap().constant(), Some(2e-9));
        assert!(matches!(
            capacitance,
            Some(ExpressionValue::Varying { variables, .. }) if variables.time
        ));
        assert_eq!(
            model.elements[0].position.z.as_ref().unwrap().constant(),
            Some(5e-3)
        );

        // Edits a circuit cannot take are refused.
        let refused = |result: Result<ElementId, ProjectError>| result.unwrap_err().to_string();
        assert_eq!(
            refused(project.create_element(element(
                "empty",
                "3",
                rlc(Topology::Series, None, None, None)
            ))),
            "an RLC circuit needs a resistance, an inductance or a capacitance"
        );
        assert_eq!(
            refused(project.create_element(element("wide", "3", Circuit::resistor("50 + $z")))),
            "circuit.resistance may not use $z"
        );
        assert_eq!(
            refused(project.create_element(ElementInput {
                state: None,
                ports: Vec::new(),
                model: None,
                placing: Default::default(),
                name: "flat".into(),
                position: Point {
                    anchor: None,
                    x: Some("1".into()),
                    y: None,
                    z: Some("3".into()),
                },
                end: None,
                circuit: Circuit::resistor("50"),
            })),
            "position gives x, which 1D projects do not have"
        );

        // On a face, at the same place as another, and not positive.
        project
            .update_element(
                screen,
                ElementPatch {
                    position: Some(Point::z("10".into())),
                    ..Default::default()
                },
            )
            .unwrap();
        project
            .update_element(
                tank,
                ElementPatch {
                    position: Some(Point::z("10".into())),
                    circuit: Some(rlc(Topology::Parallel, Some("-1"), None, None)),
                    ..Default::default()
                },
            )
            .unwrap();
        let model = project.update_model();
        let issues: Vec<_> = model
            .issues
            .iter()
            .map(|issue| (issue.target, issue.field.as_deref(), issue.code))
            .collect();
        let screen = IssueTarget::Element { id: screen };
        let tank = IssueTarget::Element { id: tank };
        assert_eq!(
            issues,
            [
                (tank, Some("circuit.resistance"), IssueCode::OutOfRange),
                (screen, Some("position"), IssueCode::OutsideDomain),
                (tank, Some("position"), IssueCode::OutsideDomain),
                (tank, Some("position"), IssueCode::Overlap),
            ]
        );

        project.delete_element(ElementId(0)).unwrap();
        assert_eq!(project.elements().len(), 1);
    }

    fn probe(name: &str, component: Component, position: &str) -> OutputInput {
        OutputInput {
            placing: Default::default(),
            name: name.into(),
            kind: OutputKind::FieldProbe {
                field: ProbeField::E,
                component,
                position: Point::z(position.into()),
                band: None,
                conversion: None,
            },
        }
    }

    #[test]
    fn a_reloaded_project_keeps_its_fingerprint_after_deletions() {
        let mut project = project();
        add(&mut project, "0", "10");
        let first = project
            .create_output(probe("a", Component::X, "1"))
            .unwrap();
        project
            .create_output(probe("b", Component::X, "2"))
            .unwrap();
        project
            .create_output(probe("c", Component::X, "3"))
            .unwrap();
        project.delete_output(first).unwrap();

        let json = serde_json::to_string(&project).unwrap();
        let loaded: Project = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.fingerprint(), project.fingerprint());
    }

    #[test]
    fn a_deleted_id_is_never_given_again() {
        let mut project = project();
        add(&mut project, "0", "10");
        project
            .create_output(probe("a", Component::X, "1"))
            .unwrap();
        let last = project
            .create_output(probe("b", Component::X, "2"))
            .unwrap();
        project.delete_output(last).unwrap();
        let next = project
            .create_output(probe("c", Component::X, "3"))
            .unwrap();
        assert!(next > last);
        project.delete_output(next).unwrap();

        let json = serde_json::to_string(&project).unwrap();
        let mut loaded: Project = serde_json::from_str(&json).unwrap();
        let reloaded = loaded.create_output(probe("d", Component::X, "4")).unwrap();
        assert!(reloaded > next);
    }

    #[test]
    fn outputs_are_checked_against_the_domain_and_ports() {
        let mut project = project();
        add(&mut project, "0", "10");
        let p1 = project.create_excitation(port("p1", Face::ZMin)).unwrap();
        let wave = project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: "wave".into(),
                signal: None,
                kind: ExcitationKind::plane_wave_z(true, "0", "1"),
            })
            .unwrap();

        project
            .create_output(probe("inside", Component::X, "5"))
            .unwrap();
        let s = project
            .create_output(OutputInput {
                placing: Default::default(),
                name: "s".into(),
                kind: OutputKind::SParameters {
                    ports: None,
                    conversion: None,
                },
            })
            .unwrap();
        project
            .create_output(OutputInput {
                placing: Default::default(),
                name: "movie".into(),
                kind: OutputKind::FieldMonitor {
                    field: MonitorField::E,
                    at: Sampling::Times {
                        start: "0".into(),
                        end: Some("2".into()),
                        every: Some("20".into()),
                    },
                    region: None,
                    precision: Default::default(),
                },
            })
            .unwrap();
        assert!(matches!(
            project.create_output(probe("bad", Component::X, "$z")),
            Err(ProjectError::Field(_))
        ));
        assert!(matches!(
            project.create_output(OutputInput {
                placing: Default::default(),
                name: "bad".into(),
                kind: OutputKind::SParameters {
                    ports: Some(vec![ExcitationId(9)]),
                    conversion: None,
                },
            }),
            Err(ProjectError::UnknownExcitation(_))
        ));

        let model = project.update_model();
        assert!(model.is_valid(), "{:?}", model.issues);
        let OutputKind::SParameters { ports, .. } = &model.outputs[1].kind else {
            panic!("S-parameters expected");
        };
        assert_eq!(ports.as_deref(), Some(&[p1][..]));

        project
            .update_output(
                s,
                OutputPatch {
                    kind: Some(OutputKind::SParameters {
                        ports: Some(vec![wave]),
                        conversion: None,
                    }),
                    ..Default::default()
                },
            )
            .unwrap();
        let error = project.delete_excitation(wave).unwrap_err();
        assert_eq!(error.to_string(), "excitation 'wave' is used by output 's'");
        let outside = project
            .create_output(probe("outside", Component::Z, "11"))
            .unwrap();

        let model = project.update_model();
        let issues: Vec<_> = model
            .issues
            .iter()
            .map(|issue| (issue.target, issue.field.as_deref(), issue.code))
            .collect();
        let output = |id| IssueTarget::Output { id };
        assert_eq!(
            issues,
            [
                (output(s), Some("ports"), IssueCode::InvalidReference),
                (
                    output(outside),
                    Some("component"),
                    IssueCode::DimensionMismatch
                ),
                (output(outside), Some("position"), IssueCode::OutsideDomain),
            ]
        );

        let mut saved = serde_json::to_value(&project).unwrap();
        saved["outputs"][s.0.to_string()]["kind"]["ports"] = serde_json::json!([42]);
        let error = serde_json::from_value::<Project>(saved).unwrap_err();
        assert!(error.to_string().contains("lists missing excitation 42"));
    }

    #[test]
    fn time_monitors_may_run_until_the_run_stops() {
        let mut project = project();
        add(&mut project, "0", "10");
        let movie = |name: &str, start: &str, end: Option<&str>| OutputInput {
            placing: Default::default(),
            name: name.into(),
            kind: OutputKind::FieldMonitor {
                field: MonitorField::E,
                at: Sampling::Times {
                    start: start.into(),
                    end: end.map(Into::into),
                    every: Some("20".into()),
                },
                region: Some(Region::z("2", "4")),
                precision: Default::default(),
            },
        };
        let open = project
            .create_output(movie("until the end", "1", None))
            .unwrap();
        let reversed = project
            .create_output(movie("reversed", "2", Some("1")))
            .unwrap();

        // No end is no field: it saves and reads back without one.
        let saved = serde_json::to_value(project.outputs()[0].kind.clone()).unwrap();
        assert_eq!(saved["at"].get("end"), None, "{saved}");
        let model = project.update_model();
        let issues: Vec<_> = model
            .issues
            .iter()
            .map(|issue| (issue.target, issue.code))
            .collect();
        assert_eq!(
            issues,
            [(
                IssueTarget::Output { id: reversed },
                IssueCode::InvalidInterval
            )]
        );
        assert!(
            !model
                .issues
                .iter()
                .any(|issue| issue.target == IssueTarget::Output { id: open })
        );
    }

    #[test]
    fn monitor_regions_lie_in_the_domain() {
        let mut project = project();
        add(&mut project, "0", "10");
        let monitor = |name: &str, region: Region<String>| OutputInput {
            placing: Default::default(),
            name: name.into(),
            kind: OutputKind::FieldMonitor {
                field: MonitorField::E,
                at: Sampling::Frequency {
                    frequency: "5".into(),
                },
                region: Some(region),
                precision: Default::default(),
            },
        };
        project
            .create_output(monitor("inside", Region::z("2", "4")))
            .unwrap();
        project
            .create_output(monitor("plane", Region::z("3", "3")))
            .unwrap();
        // 10.000000000000002 mm: on the domain's edge, but for rounding.
        project
            .create_output(monitor(
                "to the edge",
                Region::z("0", "10 * (0.1 * 3) / 0.3"),
            ))
            .unwrap();
        let reversed = project
            .create_output(monitor("reversed", Region::z("4", "2")))
            .unwrap();
        let outside = project
            .create_output(monitor("outside", Region::z("5", "12")))
            .unwrap();
        let mut in_x = monitor("in x", Region::z("2", "4"));
        let OutputKind::FieldMonitor {
            region: Some(region),
            ..
        } = &mut in_x.kind
        else {
            unreachable!()
        };
        region.min.x = Some("0".into());
        assert_eq!(
            project.create_output(in_x).unwrap_err().to_string(),
            "region.min gives x, which 1D projects do not have"
        );

        let model = project.update_model();
        let issues: Vec<_> = model
            .issues
            .iter()
            .map(|issue| (issue.target, issue.field.as_deref(), issue.code))
            .collect();
        let output = |id| IssueTarget::Output { id };
        assert_eq!(
            issues,
            [
                (
                    output(reversed),
                    Some("region.max.z"),
                    IssueCode::InvalidInterval
                ),
                (output(outside), Some("region"), IssueCode::OutsideDomain),
            ]
        );
        assert_eq!(
            model.issues[1].message,
            "the region, z = 5 mm to z = 12 mm, is not inside the domain, z = 0 m to z = 10 mm"
        );
    }

    fn setup(
        name: &str,
        settings: &[(&str, &str)],
        excitations: Option<Vec<ExcitationId>>,
    ) -> SetupInput {
        SetupInput {
            name: name.into(),
            setup: SolverSetup {
                solver: "fdtd_1d".into(),
                settings: settings
                    .iter()
                    .map(|(key, source)| {
                        let value = match source.strip_prefix('=') {
                            Some(choice) => SettingValue::Choice {
                                choice: choice.into(),
                            },
                            None => SettingValue::Expression((*source).to_owned()),
                        };
                        ((*key).to_owned(), value)
                    })
                    .collect(),
                excitations,
                simultaneous: None,
                diagnostics: Vec::new(),
                disabled: Disabled::default(),
                mesh_rules: Vec::new(),
            },
        }
    }

    #[test]
    fn setups_keep_solver_settings_as_written() {
        let mut project = project();
        let w = project
            .create_parameter("w".into(), String::new(), "20".into())
            .unwrap()
            .0;
        project
            .create_object(ObjectInput::new("slab", VACUUM, Shape::interval("0", "1")))
            .unwrap();
        let p1 = project.create_excitation(port("p1", Face::ZMin)).unwrap();

        let td = project
            .create_setup(setup(
                "td",
                &[
                    ("cells_per_wavelength", "w * 2"),
                    ("stop", "=duration"),
                    ("time", "2.5"),
                ],
                None,
            ))
            .unwrap();
        let model = project.update_model();
        assert!(model.can_run(td), "{:?}", model.setup_issues);
        let settings = &model.setups[0].setup.settings;
        // In project units: the job service knows the quantities.
        assert_eq!(
            settings["cells_per_wavelength"],
            SettingValue::Expression(ExpressionValue::Value { value: 40.0 })
        );
        assert_eq!(
            settings["time"],
            SettingValue::Expression(ExpressionValue::Value { value: 2.5 })
        );
        assert_eq!(
            settings["stop"],
            SettingValue::Choice {
                choice: "duration".into()
            }
        );
        assert_eq!(
            model.setups[0].setup.excitations.as_deref(),
            Some(&[p1][..])
        );

        // Settings are constant expressions, directly or through parameters.
        assert!(matches!(
            project.create_setup(setup("bad", &[("time", "$t")], None)),
            Err(ProjectError::Field(_))
        ));
        project
            .update_parameter(
                w,
                ParameterUpdate {
                    expression: Some("$t".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        let model = project.update_model();
        assert!(model.setup_issues[0].issues.iter().any(|issue| {
            issue.target == IssueTarget::Setup { id: td }
                && issue.field.as_deref() == Some("settings.cells_per_wavelength")
                && issue.code == IssueCode::VariableNotAllowed
        }));

        // Solver ids and keys must be identifiers.
        let mut odd = setup("odd", &[("Cells", "1")], None);
        assert!(matches!(
            project.create_setup(odd.clone()),
            Err(ProjectError::InvalidSetup(_))
        ));
        odd.setup.settings.clear();
        odd.setup.solver = "FDTD 1D".into();
        assert!(matches!(
            project.create_setup(odd),
            Err(ProjectError::InvalidSetup(_))
        ));

        // The excitation list is checked and protects its excitations.
        project
            .update_setup(
                td,
                SetupPatch {
                    setup: Some(setup("td", &[("stop", "=energy_decay")], Some(vec![p1])).setup),
                    ..Default::default()
                },
            )
            .unwrap();
        let error = project.delete_excitation(p1).unwrap_err();
        assert_eq!(error.to_string(), "excitation 'p1' is used by setup 'td'");
        assert!(matches!(
            project.create_setup(setup("x", &[], Some(vec![ExcitationId(9)]))),
            Err(ProjectError::UnknownExcitation(_))
        ));

        // Saved and loaded unchanged.
        let json = serde_json::to_string(&project).unwrap();
        let loaded: Project = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.setups(), project.setups());
    }

    #[test]
    fn three_dimensional_projects_take_solids_and_pad_six_faces() {
        let mut project = Project::new(
            "solid".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        let vacuum = project.materials()[0].id;
        let point = |x: &str, y: &str, z: &str| Point {
            anchor: None,
            x: Some(x.to_owned()),
            y: Some(y.to_owned()),
            z: Some(z.to_owned()),
        };
        project
            .create_object(ObjectInput::new(
                "ball",
                vacuum,
                Shape::Sphere {
                    center: point("0", "0", "0"),
                    radius: "10".into(),
                },
            ))
            .unwrap();
        // A plane shape on its own is no 3D shape.
        let flat = project.create_object(ObjectInput::new(
            "disk",
            vacuum,
            Shape::Circle {
                center: point("0", "0", "0"),
                radius: "1".into(),
            },
        ));
        assert!(matches!(flat, Err(ProjectError::DimensionMismatch(_))));
        project
            .update_domain(DomainPatch {
                padding: Some(Faces::all(Dimension::Three, "5".to_owned())),
                ..Default::default()
            })
            .unwrap();
        let model = project.update_model();
        assert!(model.issues.is_empty(), "{:?}", model.issues);
        let extent = model.domain.extent.as_ref().unwrap();
        assert_eq!(extent.min.y, Some(-0.015));
        assert_eq!(extent.max.z, Some(0.015));
        assert_eq!(project.domain().boundaries.iter().count(), 6);
    }

    #[test]
    fn voltage_paths_and_current_loops_are_checked() {
        use crate::data::{geometry::Region, output::OutputInput};
        let point = |x: &str, y: &str, z: &str| Point {
            anchor: None,
            x: Some(x.to_owned()),
            y: Some(y.to_owned()),
            z: Some(z.to_owned()),
        };
        let voltage = |position, end| OutputKind::Voltage {
            position,
            end,
            band: None,
            conversion: None,
        };
        let current = |min, max| OutputKind::Current {
            region: Region { min, max },
            band: None,
            conversion: None,
        };

        // In 1D neither has a path or loop to take.
        let mut project = project();
        add(&mut project, "0", "1");
        let flat = project
            .create_output(OutputInput {
                placing: Default::default(),
                name: "V".into(),
                kind: voltage(Point::z("0".into()), Point::z("1".into())),
            })
            .unwrap();
        let model = project.update_model();
        assert_eq!(model.issues.len(), 1, "{:?}", model.issues);
        assert_eq!(model.issues[0].target, IssueTarget::Output { id: flat });
        assert_eq!(model.issues[0].code, IssueCode::DimensionMismatch);

        let mut project = Project::new(
            "solid".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();

        // Tests set the padding they rely on.

        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),

                ..Default::default()
            })
            .unwrap();
        let vacuum = project.materials()[0].id;
        project
            .create_object(ObjectInput::new(
                "box",
                vacuum,
                Shape::Box {
                    min: point("-10", "-10", "-10"),
                    max: point("10", "10", "10"),
                    bevels: Vec::new(),
                },
            ))
            .unwrap();
        let mut add_output = |name: &str, kind| {
            project
                .create_output(OutputInput {
                    placing: Default::default(),
                    name: name.into(),
                    kind,
                })
                .unwrap()
        };
        add_output(
            "good V",
            voltage(point("0", "0", "0"), point("5", "2", "1")),
        );
        add_output(
            "good I",
            current(point("-5", "-5", "0"), point("5", "5", "0")),
        );
        let same = add_output("same", voltage(point("1", "1", "1"), point("1", "1", "1")));
        let thick = add_output(
            "thick",
            current(point("-5", "-5", "-5"), point("5", "5", "5")),
        );
        let outside = add_output(
            "outside",
            voltage(point("0", "0", "0"), point("20", "0", "0")),
        );
        let model = project.update_model();
        let issues: Vec<_> = model
            .issues
            .iter()
            .map(|issue| (issue.target, issue.code))
            .collect();
        assert_eq!(
            issues,
            [
                (IssueTarget::Output { id: same }, IssueCode::InvalidShape),
                (IssueTarget::Output { id: thick }, IssueCode::InvalidShape),
                (
                    IssueTarget::Output { id: outside },
                    IssueCode::OutsideDomain
                ),
            ]
        );
    }

    #[test]
    fn three_dimensional_ports_take_rectangles_and_numbered_modes() {
        use crate::data::{
            excitation::{Mode, PortRegion, System},
            geometry::Region,
        };
        let mut project = Project::new(
            "guide".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        let vacuum = project.materials()[0].id;
        project
            .create_object(ObjectInput::new(
                "ball",
                vacuum,
                Shape::Sphere {
                    center: Point {
                        anchor: None,
                        x: Some("0".into()),
                        y: Some("0".into()),
                        z: Some("0".into()),
                    },
                    radius: "10".into(),
                },
            ))
            .unwrap();
        let corner = |x: &str, y: &str| Point {
            anchor: None,
            x: Some(x.to_owned()),
            y: Some(y.to_owned()),
            z: None,
        };
        // The rectangle's corners, (x, y) each.
        type Corners<'a> = Option<((&'a str, &'a str), (&'a str, &'a str))>;
        let port = |name: &str, region: Corners, numbers: &[u32]| ExcitationInput {
            placing: Default::default(),
            name: name.into(),
            signal: None,
            kind: ExcitationKind::WaveguidePort {
                face: Face::ZMin,
                region: region.map(|((x0, y0), (x1, y1))| {
                    PortRegion::Rectangle(Region {
                        min: corner(x0, y0),
                        max: corner(x1, y1),
                    })
                }),
                modes: numbers
                    .iter()
                    .map(|&number| Mode::Eigenmode {
                        voltage: None,
                        current: None,
                        system: None,
                        number,
                    })
                    .collect(),
                reference_impedance: None,
                reference_plane: None,
                direction: None,
            },
        };
        let left = project
            .create_excitation(port("left", Some((("-8", "-4"), ("-1", "4"))), &[1, 2]))
            .unwrap();
        project
            .create_excitation(port("right", Some((("1", "-4"), ("8", "4"))), &[1]))
            .unwrap();
        let model = project.update_model();
        assert!(model.issues.is_empty(), "{:?}", model.issues);
        // A rectangle that overlaps, one past the domain, a mode twice.
        let middle = project
            .create_excitation(port("middle", Some((("-2", "-4"), ("2", "4"))), &[1, 1]))
            .unwrap();
        let outside = project
            .create_excitation(port("outside", Some((("12", "-4"), ("40", "4"))), &[1]))
            .unwrap();
        let model = project.update_model();
        let issues: Vec<_> = model
            .issues
            .iter()
            .map(|issue| (issue.target, issue.field.as_deref(), issue.code))
            .collect();
        let target = |id| IssueTarget::Excitation { id };
        assert_eq!(
            issues,
            [
                (target(middle), Some("modes[1]"), IssueCode::PortConflict),
                (target(middle), Some("region"), IssueCode::PortConflict),
                (target(outside), Some("region"), IssueCode::OutsideDomain),
            ],
            "{:?}",
            model.issues
        );
        // A region without z, a 2D span and a system are refused in 3D.
        let mut bad = port("bad", None, &[1]);
        if let ExcitationKind::WaveguidePort { region, modes, .. } = &mut bad.kind {
            *region = Some(PortRegion::Rectangle(Region {
                min: Point::z("1".into()),
                max: Point::z("2".into()),
            }));
            modes[0] = Mode::Eigenmode {
                voltage: None,
                current: None,
                system: Some(System::TeY),
                number: 1,
            };
        }
        assert!(matches!(
            project.create_excitation(bad),
            Err(ProjectError::DimensionMismatch(_))
        ));
        let mut systemic = port("systemic", None, &[1]);
        if let ExcitationKind::WaveguidePort { modes, .. } = &mut systemic.kind {
            modes[0] = Mode::Eigenmode {
                voltage: None,
                current: None,
                system: Some(System::TeY),
                number: 1,
            };
        }
        assert!(matches!(
            project.create_excitation(systemic),
            Err(ProjectError::DimensionMismatch(_))
        ));
        let _ = left;
    }

    #[test]
    fn a_port_line_leans_up_to_60_degrees_and_only_in_3d() {
        use crate::data::excitation::LineDirection;

        let direction = |x: &str, z: &str| LineDirection {
            x: x.to_owned(),
            y: "0".to_owned(),
            z: z.to_owned(),
        };
        let leaning = |name: &str, along: Option<LineDirection<String>>| {
            let mut input = port(name, Face::ZMin);
            if let ExcitationKind::WaveguidePort { direction, .. } = &mut input.kind {
                *direction = along;
            }
            input
        };
        let mut project = Project::new(
            "guide".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        let vacuum = project.materials()[0].id;
        project
            .create_object(ObjectInput::new(
                "ball",
                vacuum,
                Shape::Sphere {
                    center: Point {
                        anchor: None,
                        x: Some("0".into()),
                        y: Some("0".into()),
                        z: Some("0".into()),
                    },
                    radius: "10".into(),
                },
            ))
            .unwrap();
        // 30° and, either way along the line, 60° are taken.
        let ok = project
            .create_excitation(leaning("ok", Some(direction("1", "-1.7320508075688772"))))
            .unwrap();
        let edge = project
            .create_excitation(leaning("edge", Some(direction("-1.7320508075688772", "1"))))
            .unwrap();
        let steep = project
            .create_excitation(leaning("steep", Some(direction("3", "1"))))
            .unwrap();
        let flat = project
            .create_excitation(leaning("flat", Some(direction("0", "0"))))
            .unwrap();
        let model = project.update_model();
        let issues: Vec<_> = model
            .issues
            .iter()
            .filter(|issue| issue.field.as_deref() == Some("direction"))
            .map(|issue| (issue.target, issue.code))
            .collect();
        let target = |id| IssueTarget::Excitation { id };
        assert_eq!(
            issues,
            [
                (target(steep), IssueCode::OutOfRange),
                (target(flat), IssueCode::OutOfRange),
            ]
        );
        let _ = (ok, edge);
        // A 2D port's line runs across its face.
        let mut flat = project_2d();
        assert!(matches!(
            flat.create_excitation(leaning("p", Some(direction("1", "1")))),
            Err(ProjectError::DimensionMismatch(_))
        ));
    }

    fn project_2d() -> Project {
        let mut project = Project::new(
            "flat".into(),
            Dimension::Two,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(DomainPatch {
                padding: Some(Faces::all(Dimension::Two, "0".to_owned())),
                ..Default::default()
            })
            .unwrap();
        project
    }

    fn issue_codes(project: &mut Project) -> Vec<(IssueTarget, IssueCode)> {
        project
            .update_model()
            .issues
            .iter()
            .map(|issue| (issue.target, issue.code))
            .collect()
    }

    #[test]
    fn booleans_fill_what_their_operands_make_and_show_what_is_under_a_hole() {
        use crate::data::node::Operation;

        let mut project = project_2d();
        let rectangle =
            |(x0, z0): (&str, &str), (x1, z1): (&str, &str)| Shape::rectangle((x0, z0), (x1, z1));
        let plane = project
            .create_object(ObjectInput::new(
                "plane",
                PEC,
                rectangle(("0", "0"), ("10", "1")),
            ))
            .unwrap();
        // A block over the plane, bored through: the bore shows the plane.
        let block = project
            .create_node(NodeInput::boolean(
                "block",
                Operation::Subtract,
                VACUUM,
                vec![
                    NodeInput::operand("body", rectangle(("0", "0"), ("10", "5"))),
                    NodeInput::operand("bore", rectangle(("4", "0"), ("6", "5"))),
                ],
            ))
            .unwrap();
        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        assert!(model.warnings.is_empty(), "{:?}", model.warnings);
        assert_eq!(model.geometry.len(), 2);
        assert_eq!(model.geometry[1].name, "block");
        assert!(model.geometry[1].body.is_boolean());
        let at = |x: Real, z: Real| project.content_at(Point::xz(x, z));
        assert_eq!(at(5.0, 0.5).node, Some(plane));
        assert_eq!(at(5.0, 0.5).material, PEC);
        assert_eq!(at(2.0, 3.0).node, Some(block));
        assert_eq!(at(2.0, 3.0).path.as_deref(), Some("block"));
        assert_eq!(at(5.0, 3.0).node, None);

        // Paths name operands; operands with a material warn, booleans
        // without one fill nothing.
        let bore = project.resolve_node(&"block/bore".into()).unwrap();
        project
            .update_node(
                bore,
                NodePatch {
                    material: Some(Some(PEC)),
                    ..Default::default()
                },
            )
            .unwrap();
        project
            .update_node(
                block,
                NodePatch {
                    material: Some(None),
                    ..Default::default()
                },
            )
            .unwrap();
        let model = project.update_model().clone();
        let codes = |issues: &[ModelIssue]| -> Vec<_> {
            issues
                .iter()
                .map(|issue| (issue.target, issue.code))
                .collect()
        };
        assert_eq!(
            codes(&model.issues),
            [(IssueTarget::Node { id: block }, IssueCode::MissingMaterial)]
        );
        assert_eq!(
            codes(&model.warnings),
            [(IssueTarget::Node { id: bore }, IssueCode::UnusedMaterial)]
        );

        // Objects hold nothing; a boolean whose first operand is disabled
        // fills nothing.
        assert!(matches!(
            project.create_node(NodeInput::group("inside").in_parent("plane")),
            Err(ProjectError::InvalidNode(_))
        ));
        let body = project.resolve_node(&"block/body".into()).unwrap();
        for (id, patch) in [
            (
                block,
                NodePatch {
                    material: Some(Some(VACUUM)),
                    ..Default::default()
                },
            ),
            (
                body,
                NodePatch {
                    enabled: Some(false),
                    ..Default::default()
                },
            ),
        ] {
            project.update_node(id, patch).unwrap();
        }
        let model = project.update_model().clone();
        assert_eq!(model.geometry.len(), 1);
        assert!(
            codes(&model.warnings)
                .contains(&(IssueTarget::Node { id: block }, IssueCode::EmptyBoolean))
        );
    }

    #[test]
    fn sheets_and_wires_conduct_copy_and_anchor() {
        use crate::data::{
            copies::LatticeStep, geometry::Axis, material::lossy_metal::LossyMetal, node::NodeKind,
        };

        let mut project = Project::new(
            "conductors".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();

        // Tests set the padding they rely on.

        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),

                ..Default::default()
            })
            .unwrap();
        let p =
            |x: &str, y: &str, z: &str| Point::new(Some(x.into()), Some(y.into()), Some(z.into()));
        let square = |size: &str| Shape::Box {
            min: Point::new(Some("0".into()), Some("0".into()), None),
            max: Point::new(Some(size.into()), Some(size.into()), None),
            bevels: Vec::new(),
        };
        project
            .create_node(NodeInput::object(
                "space",
                VACUUM,
                Shape::Box {
                    min: p("-20", "-20", "-20"),
                    max: p("40", "40", "40"),
                    bevels: Vec::new(),
                },
            ))
            .unwrap();
        let metal = project
            .create_material(MaterialInput {
                name: "copper".into(),
                preview_color: None,
                kind: MaterialKind::LossyMetal(LossyMetal {
                    sigma: "5.8e7".into(),
                    mu_r: "1".into(),
                }),
            })
            .unwrap();
        // Two sheets in a row along x, and a wire bent once.
        project
            .create_node(
                NodeInput::new(
                    "row",
                    NodeKind::Array {
                        cells: None,
                        steps: vec![LatticeStep {
                            count: "2".into(),
                            step: Point::new(Some("15".into()), None, None),
                        }],
                    },
                )
                .with_children(vec![NodeInput::new(
                    "patch",
                    NodeKind::Sheet {
                        axis: Axis::Z,
                        at: "1".into(),
                        material: Some(metal),
                        profile: square("10"),
                        thickness: Some("0.035".into()),
                    },
                )]),
            )
            .unwrap();
        let wire = project
            .create_node(NodeInput::new(
                "feed",
                NodeKind::Wire {
                    material: PEC,
                    path: vec![
                        p("0", "0", "-10").into(),
                        p("0", "0", "0").into(),
                        p("6", "0", "0").into(),
                    ],
                    radius: "0.2".into(),
                    straight: false,
                },
            ))
            .unwrap();
        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        assert_eq!(model.sheets.len(), 2);
        assert_eq!(model.sheets[1].plane(), Some((Axis::Z, 1e-3)));
        // 35 µm of copper is far thicker than its skin depth at 2 GHz
        // (1.5 µm): opaque, a conductor's surface.
        assert_eq!(model.sheets[0].conductance(Some((5.8e7, 1.0)), 2e9), None);
        assert_eq!(model.wires.len(), 1);
        assert_eq!(model.wires[0].points.len(), 3);

        // The wire's middle is 8 mm along its 16, on the first run.
        let middle = project
            .anchor_points(wire)
            .unwrap()
            .into_iter()
            .find(|anchor| anchor.at.as_deref() == Some("middle"))
            .unwrap();
        assert_eq!(
            (middle.point.x, middle.point.y, middle.point.z),
            (Some(0.0), Some(0.0), Some(-2.0))
        );
        // A dielectric conducts nothing; a wire needs two points, and
        // three dimensions.
        project
            .update_node(
                wire,
                NodePatch {
                    material: Some(Some(VACUUM)),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(
            issue_codes(&mut project)
                .contains(&(IssueTarget::Node { id: wire }, IssueCode::InvalidReference))
        );
        assert!(
            project
                .update_node(
                    wire,
                    NodePatch {
                        path: Some(vec![p("0", "0", "0").into()]),
                        ..Default::default()
                    },
                )
                .is_err()
        );
        let mut flat = project_2d();
        assert!(
            flat.create_node(NodeInput::new(
                "wire",
                NodeKind::Wire {
                    material: PEC,
                    path: vec![
                        Point::xz("0".into(), "0".into()).into(),
                        Point::xz("1".into(), "0".into()).into()
                    ],
                    radius: "0.1".into(),
                    straight: false,
                },
            ))
            .is_err()
        );
    }

    #[test]
    fn extrudes_and_revolves_sweep_their_sheet_into_a_solid() {
        use crate::data::{geometry::Axis, node::NodeKind};

        let mut project = Project::new(
            "sweeps".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();

        // Tests set the padding they rely on.

        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),

                ..Default::default()
            })
            .unwrap();
        let p =
            |x: &str, y: &str, z: &str| Point::new(Some(x.into()), Some(y.into()), Some(z.into()));
        project
            .create_node(NodeInput::object(
                "space",
                VACUUM,
                Shape::Box {
                    min: p("-20", "-20", "-20"),
                    max: p("20", "20", "20"),
                    bevels: Vec::new(),
                },
            ))
            .unwrap();
        let profile = |name: &str, axis: Axis, min: Point<String>, max: Point<String>| {
            NodeInput::new(
                name,
                NodeKind::Sheet {
                    axis,
                    at: "0".into(),
                    material: None,
                    profile: Shape::Box {
                        min,
                        max,
                        bevels: Vec::new(),
                    },
                    thickness: None,
                },
            )
        };
        let xy = |x: &str, y: &str| Point::new(Some(x.into()), Some(y.into()), None);
        let slab = project
            .create_node(
                NodeInput::new(
                    "slab",
                    NodeKind::Extrude {
                        material: Some(PEC),
                        height: "2".into(),
                        taper: None,
                    },
                )
                .with_children(vec![profile(
                    "outline",
                    Axis::Z,
                    xy("0", "0"),
                    xy("4", "3"),
                )]),
            )
            .unwrap();
        project
            .create_node(
                NodeInput::new(
                    "ring",
                    NodeKind::Revolve {
                        material: Some(PEC),
                        axis: Axis::Y,
                        origin: None,
                        start_angle: None,
                        end_angle: None,
                    },
                )
                .with_children(vec![profile(
                    "section",
                    Axis::Z,
                    xy("8", "-1"),
                    xy("10", "1"),
                )]),
            )
            .unwrap();
        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        assert_eq!(model.geometry.len(), 3);
        assert!(model.sheets.is_empty());
        // The extrude names its cap and corners as the extrusion did.
        let anchors = project.anchor_points(slab).unwrap();
        let at = |name: &str| {
            let anchor = anchors
                .iter()
                .find(|anchor| anchor.at.as_deref() == Some(name))
                .unwrap_or_else(|| panic!("{name}"));
            (anchor.point.x, anchor.point.y, anchor.point.z)
        };
        assert_eq!(at("end"), (Some(2.0), Some(1.5), Some(2.0)));
        assert_eq!(at("end·corner 2"), (Some(4.0), Some(3.0), Some(2.0)));

        // Objects no longer take these shapes.
        let error = project
            .create_node(NodeInput::object(
                "old",
                PEC,
                Shape::Extrusion {
                    axis: Axis::Z,
                    from: "0".into(),
                    to: "1".into(),
                    profile: Box::new(Shape::Box {
                        min: xy("0", "0"),
                        max: xy("1", "1"),
                        bevels: Vec::new(),
                    }),
                    taper: None,
                },
            ))
            .unwrap_err();
        assert!(error.to_string().contains("extrude"), "{error}");

        // A sweep without its sheet, and a sheet left without a material,
        // are issues.
        let empty = project
            .create_node(NodeInput::new(
                "empty",
                NodeKind::Extrude {
                    material: Some(PEC),
                    height: "1".into(),
                    taper: None,
                },
            ))
            .unwrap();
        let loose = project
            .create_node(profile("loose", Axis::Z, xy("0", "0"), xy("1", "1")))
            .unwrap();
        let codes = issue_codes(&mut project);
        assert!(codes.contains(&(IssueTarget::Node { id: empty }, IssueCode::InvalidShape)));
        assert!(codes.contains(&(IssueTarget::Node { id: loose }, IssueCode::MissingMaterial)));
    }

    #[test]
    fn offsets_and_shells_wrap_one_child_exactly_or_refuse() {
        use crate::data::{
            geometry::Axis,
            node::{NodeKind, Operation, ShellSide},
        };

        let mut project = Project::new(
            "walls".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();

        // Tests set the padding they rely on.

        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),

                ..Default::default()
            })
            .unwrap();
        let p =
            |x: &str, y: &str, z: &str| Point::new(Some(x.into()), Some(y.into()), Some(z.into()));
        let cuboid = |name: &str, min: Point<String>, max: Point<String>| {
            NodeInput::new(
                name,
                NodeKind::Object {
                    material: None,
                    shape: Shape::Box {
                        min,
                        max,
                        bevels: Vec::new(),
                    },
                },
            )
        };
        let offset = |name: &str, distance: &str| {
            NodeInput::new(
                name,
                NodeKind::Offset {
                    material: Some(PEC),
                    distance: distance.into(),
                },
            )
        };
        let shell = |name: &str, side: ShellSide, open: &[&str]| {
            NodeInput::new(
                name,
                NodeKind::Shell {
                    material: Some(PEC),
                    thickness: "0.5".into(),
                    side,
                    open: open.iter().map(|face| face.to_string()).collect(),
                },
            )
        };
        let grown = project
            .create_node(offset("grown", "1").with_children(vec![cuboid(
                "core",
                p("0", "0", "0"),
                p("4", "2", "1"),
            )]))
            .unwrap();
        let guide =
            project
                .create_node(
                    shell("guide", ShellSide::Out, &["z_min", "z_max"])
                        .with_children(vec![cuboid("air", p("10", "0", "0"), p("12", "1", "10"))]),
                )
                .unwrap();
        let tube = project
            .create_node(shell("tube", ShellSide::In, &["start"]).with_children(vec![
                NodeInput::new(
                    "rod",
                    NodeKind::Object {
                        material: None,
                        shape: Shape::Cylinder {
                            start: p("20", "0", "0"),
                            end: p("20", "0", "5"),
                            radius: "2".into(),
                        },
                    },
                ),
            ]))
            .unwrap();
        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        let mm = 1e-3;
        let contains = |id: NodeId, x: Real, y: Real, z: Real| {
            let object = model
                .geometry
                .iter()
                .find(|object| object.id == id)
                .unwrap();
            object
                .outline(Dimension::Three)
                .unwrap()
                .contains(&Point::new(Some(x * mm), Some(y * mm), Some(z * mm)))
        };
        // Grown by 1 with round edges.
        assert!(contains(grown, 4.9, 1.0, 0.5));
        assert!(!contains(grown, 5.1, 1.0, 0.5));
        assert!(contains(grown, 4.5, 2.5, 1.5));
        assert!(!contains(grown, 4.8, 2.8, 1.8));
        // A guide's wall around its air, flush with its open ends.
        assert!(contains(guide, 12.25, 0.5, 5.0));
        assert!(!contains(guide, 11.0, 0.5, 5.0));
        assert!(!contains(guide, 12.25, 0.5, 10.2));
        assert!(contains(guide, 9.7, 1.3, 0.1));
        assert!(!contains(guide, 9.6, 1.4, 0.1));
        // A tube inside the rod, open at its start, closed at its end.
        assert!(contains(tube, 21.8, 0.0, 2.5));
        assert!(!contains(tube, 21.0, 0.0, 2.5));
        assert!(!contains(tube, 20.0, 0.0, 0.2));
        assert!(contains(tube, 20.0, 0.0, 4.8));

        // Patched: the guide closed at its start, the offset grown more.
        project
            .update_node(
                guide,
                NodePatch {
                    open: Some(vec!["z_max".into()]),
                    side: Some(ShellSide::Out),
                    ..NodePatch::default()
                },
            )
            .unwrap();
        project
            .update_node(
                grown,
                NodePatch {
                    distance: Some("1.5".into()),
                    ..NodePatch::default()
                },
            )
            .unwrap();
        assert!(
            project
                .update_node(
                    grown,
                    NodePatch {
                        side: Some(ShellSide::In),
                        ..NodePatch::default()
                    },
                )
                .is_err()
        );
        let patched = project.update_model().clone();
        let inside = |id: NodeId, x: Real, y: Real, z: Real| {
            let object = patched
                .geometry
                .iter()
                .find(|object| object.id == id)
                .unwrap();
            object
                .outline(Dimension::Three)
                .unwrap()
                .contains(&Point::new(Some(x * mm), Some(y * mm), Some(z * mm)))
        };
        assert!(inside(guide, 11.0, 0.5, -0.25));
        assert!(inside(grown, 5.4, 1.0, 0.5));

        // Their features are the child's, moved out with the surface.
        let at = |project: &Project, id: NodeId, name: &str| {
            let anchor = project
                .anchor_points(id)
                .unwrap()
                .into_iter()
                .find(|anchor| anchor.at.as_deref() == Some(name))
                .unwrap_or_else(|| panic!("{name}"));
            (anchor.point.x, anchor.point.y, anchor.point.z)
        };
        assert_eq!(
            at(&project, grown, "z_max"),
            (Some(2.0), Some(1.0), Some(2.5))
        );
        assert_eq!(
            at(&project, guide, "x_max"),
            (Some(12.5), Some(0.5), Some(5.0))
        );
        assert_eq!(
            at(&project, tube, "end"),
            (Some(20.0), Some(0.0), Some(5.0))
        );

        // The server draws the grown box: faces, quarter cylinders along
        // its edges and eighths of a sphere at its corners.
        let view = project.surface_view(grown).unwrap();
        let v = &view.vertices;
        let area: Real = view
            .triangles
            .chunks(3)
            .map(|t| {
                let at = |k: usize| -> [Real; 3] {
                    std::array::from_fn(|d| v[t[k] as usize * 3 + d] as Real)
                };
                let (a, b, c) = (at(0), at(1), at(2));
                let e1: [Real; 3] = std::array::from_fn(|d| b[d] - a[d]);
                let e2: [Real; 3] = std::array::from_fn(|d| c[d] - a[d]);
                let n = [
                    e1[1] * e2[2] - e1[2] * e2[1],
                    e1[2] * e2[0] - e1[0] * e2[2],
                    e1[0] * e2[1] - e1[1] * e2[0],
                ];
                0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
            })
            .sum();
        // Grown by 1.5 now.
        let exact = 28.0
            + 28.0 * std::f64::consts::FRAC_PI_2 * 1.5
            + 4.0 * std::f64::consts::PI * 1.5 * 1.5;
        assert!(
            (area - exact).abs() < 0.03 * exact,
            "{area} against {exact}"
        );

        // Growing an intersection, two children, open faces a sphere
        // lacks: issues. A shrink to nothing: a warning.
        let meet = project
            .create_node(offset("meet", "1").with_children(vec![
                    NodeInput::new(
                        "both",
                        NodeKind::Boolean {
                            operation: Operation::Intersect,
                            material: None,
                            bevels: Vec::new(),
                        },
                    )
                    .with_children(vec![
                        cuboid("a", p("30", "0", "0"), p("32", "2", "2")),
                        cuboid("b", p("31", "0", "0"), p("33", "2", "2")),
                    ]),
                ]))
            .unwrap();
        let pair = project
            .create_node(offset("pair", "1").with_children(vec![
                cuboid("a", p("40", "0", "0"), p("41", "1", "1")),
                cuboid("b", p("42", "0", "0"), p("43", "1", "1")),
            ]))
            .unwrap();
        let ball = project
            .create_node(
                shell("ball", ShellSide::Centered, &["x_min"]).with_children(vec![NodeInput::new(
                    "sphere",
                    NodeKind::Object {
                        material: None,
                        shape: Shape::Sphere {
                            center: p("50", "0", "0"),
                            radius: "1".into(),
                        },
                    },
                )]),
            )
            .unwrap();
        let gone = project
            .create_node(offset("gone", "-1").with_children(vec![cuboid(
                "thin",
                p("60", "0", "0"),
                p("61", "1", "1"),
            )]))
            .unwrap();
        // 0.8 thick, so a wall of 0.5 inward meets itself in the middle.
        let packed = project
            .create_node(
                shell("packed", ShellSide::In, &[]).with_children(vec![cuboid(
                    "slab",
                    p("70", "0", "0"),
                    p("74", "4", "0.8"),
                )]),
            )
            .unwrap();
        let codes = issue_codes(&mut project);
        assert!(codes.contains(&(IssueTarget::Node { id: meet }, IssueCode::Unsupported)));
        assert!(codes.contains(&(IssueTarget::Node { id: pair }, IssueCode::InvalidShape)));
        assert!(codes.contains(&(IssueTarget::Node { id: ball }, IssueCode::InvalidShape)));
        let model = project.update_model().clone();
        assert!(
            model
                .warnings
                .iter()
                .any(|warning| warning.target == IssueTarget::Node { id: gone }
                    && warning.code == IssueCode::EmptyBoolean)
        );
        let thick: Vec<_> = model
            .warnings
            .iter()
            .filter(|warning| warning.code == IssueCode::ThickWall)
            .map(|warning| warning.target)
            .collect();
        assert_eq!(thick, vec![IssueTarget::Node { id: packed }]);
        let _ = Axis::Z;
    }

    #[test]
    fn tubes_bend_along_their_points_and_wall_by_radius() {
        use crate::data::{
            node::{NodeKind, ShellSide},
            object::{PathEnds, Vertex},
        };

        let mut project = Project::new(
            "tubes".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();

        // Tests set the padding they rely on.

        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),

                ..Default::default()
            })
            .unwrap();
        let p =
            |x: &str, y: &str, z: &str| Point::new(Some(x.into()), Some(y.into()), Some(z.into()));
        let moved = |z: &str| Transform {
            translate: Some(p("0", "0", z)),
            rotate: None,
            axis: None,
            scale: None,
            origin: None,
        };
        let bend = |name: &str, radius: &str, ends: PathEnds, material: Option<MaterialId>| {
            let mut corner = Vertex::from(p("10", "0", "0"));
            corner.fillet = Some("3".into());
            NodeInput::new(
                name,
                NodeKind::Object {
                    material,
                    shape: Shape::Tube {
                        points: vec![
                            Vertex::from(p("0", "0", "0")),
                            corner,
                            Vertex::from(p("10", "10", "0")),
                        ],
                        radius: radius.into(),
                        ends,
                    },
                },
            )
        };
        let rod = project
            .create_node(bend("rod", "1", PathEnds::Round, Some(PEC)))
            .unwrap();
        let pipe = project
            .create_node(
                NodeInput::new(
                    "pipe",
                    NodeKind::Shell {
                        material: Some(PEC),
                        thickness: "0.5".into(),
                        side: ShellSide::In,
                        open: vec!["start".into(), "end".into()],
                    },
                )
                .with_transform(moved("20"))
                .with_children(vec![bend("bore", "2", PathEnds::Flat, None)]),
            )
            .unwrap();
        let grown = project
            .create_node(
                NodeInput::new(
                    "grown",
                    NodeKind::Offset {
                        material: Some(PEC),
                        distance: "0.5".into(),
                    },
                )
                .with_transform(moved("40"))
                .with_children(vec![bend("thin", "1", PathEnds::Round, None)]),
            )
            .unwrap();
        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        assert!(model.warnings.is_empty(), "{:?}", model.warnings);
        let mm = 1e-3;
        let contains = |id: NodeId, x: Real, y: Real, z: Real| {
            let object = model
                .geometry
                .iter()
                .find(|object| object.id == id)
                .unwrap();
            object
                .outline(Dimension::Three)
                .unwrap()
                .contains(&Point::new(Some(x * mm), Some(y * mm), Some(z * mm)))
        };
        // Along the legs, round at its start, around the bend's arc: its
        // corner (10, 0) lies outside, past the arc of radius 3.
        assert!(contains(rod, 5.0, 0.9, 0.0));
        assert!(contains(rod, -0.9, 0.0, 0.0));
        assert!(!contains(rod, 10.0, 0.0, 0.0));
        assert!(contains(rod, 7.0 + 3.0 * 0.7071, 3.0 - 3.0 * 0.7071, 0.9));
        // The pipe's wall from radius 1.5 to 2, open at its flat ends.
        assert!(contains(pipe, 5.0, 1.8, 20.0));
        assert!(!contains(pipe, 5.0, 1.2, 20.0));
        assert!(!contains(pipe, 0.0, 0.0, 20.0));
        assert!(contains(pipe, 0.0, 1.8, 20.0));
        assert!(!contains(pipe, -0.1, 1.8, 20.0));
        // Grown by half: radius 1.5.
        assert!(contains(grown, 5.0, 1.4, 40.0));
        assert!(!contains(grown, 5.0, 1.6, 40.0));

        // As a wire's: start, end and middle, along the line.
        let at = |id: NodeId, name: &str| {
            let anchor = project
                .anchor_points(id)
                .unwrap()
                .into_iter()
                .find(|anchor| anchor.at.as_deref() == Some(name))
                .unwrap_or_else(|| panic!("{name}"));
            [anchor.point.x, anchor.point.y, anchor.point.z]
                .map(|v| (v.unwrap() * 1e6).round() / 1e6)
        };
        assert_eq!(at(rod, "start"), [0.0, 0.0, 0.0]);
        assert_eq!(at(rod, "end"), [10.0, 10.0, 0.0]);
        let middle = at(rod, "middle");
        assert!(((middle[0] - 7.0).hypot(middle[1] - 3.0) - 3.0).abs() < 1e-3);
        // The pipe's end, moved out by nothing: its wall goes in.
        assert_eq!(at(pipe, "end"), [10.0, 10.0, 20.0]);
        // The offset's end, moved on by half along the line.
        assert_eq!(at(grown, "end"), [10.0, 10.5, 40.0]);

        // A helix whose turns touch warns; a ring may not be cut flat.
        let helix = project
            .create_node(NodeInput::new(
                "helix",
                NodeKind::Object {
                    material: Some(PEC),
                    shape: Shape::Tube {
                        points: vec![Vertex {
                            u: Some(crate::data::object::Stretch {
                                from: None,
                                to: None,
                                segments: Some(128),
                            }),
                            ..Vertex::from(p(
                                "5 * cos(4 * 2 * PI * $u)",
                                "5 * sin(4 * 2 * PI * $u) + 60",
                                "4 * $u",
                            ))
                        }],
                        radius: "1".into(),
                        ends: PathEnds::Round,
                    },
                },
            ))
            .unwrap();
        let ring = project
            .create_node(NodeInput::new(
                "ring",
                NodeKind::Object {
                    material: Some(PEC),
                    shape: Shape::Tube {
                        points: vec![
                            Vertex::from(p("0", "100", "0")),
                            Vertex::from(p("10", "100", "0")),
                            Vertex::from(p("10", "110", "0")),
                            Vertex::from(p("0", "100", "0")),
                        ],
                        radius: "1".into(),
                        ends: PathEnds::Flat,
                    },
                },
            ))
            .unwrap();
        let model = project.update_model().clone();
        assert!(
            model
                .warnings
                .iter()
                .any(|warning| warning.target == IssueTarget::Node { id: helix }
                    && warning.code == IssueCode::TubeCrossing)
        );
        assert!(
            model
                .issues
                .iter()
                .any(|issue| issue.target == IssueTarget::Node { id: ring }
                    && issue.code == IssueCode::InvalidShape)
        );
    }

    #[test]
    fn lofts_rule_between_their_sheets_and_twist() {
        use crate::data::{copies::LatticeStep, node::NodeKind};

        let mut project = Project::new(
            "lofts".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();

        // Tests set the padding they rely on.

        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),

                ..Default::default()
            })
            .unwrap();
        let flat = |x: &str, y: &str| Point::new(Some(x.into()), Some(y.into()), None);
        let sheet = |name: &str, at: &str, profile: Shape<String>| {
            NodeInput::new(
                name,
                NodeKind::Sheet {
                    axis: Axis::Z,
                    at: at.into(),
                    material: None,
                    profile,
                    thickness: None,
                },
            )
        };
        let rectangle = |w: &str, h: &str| Shape::Box {
            min: flat(&format!("-{w}"), &format!("-{h}")),
            max: flat(w, h),
            bevels: Vec::new(),
        };
        let loft = |name: &str, twist: Option<&str>, children: Vec<NodeInput>| {
            NodeInput::new(
                name,
                NodeKind::Loft {
                    material: Some(PEC),
                    twist: twist.map(Into::into),
                    origin: None,
                },
            )
            .with_children(children)
        };
        // A square 10 wide into a circle of radius 5, 10 up.
        let transition = project
            .create_node(loft(
                "transition",
                None,
                vec![
                    sheet("square", "0", rectangle("5", "5")),
                    sheet(
                        "round",
                        "10",
                        Shape::Circle {
                            center: flat("0", "0"),
                            radius: "5".into(),
                        },
                    ),
                ],
            ))
            .unwrap();
        // A bar 20 by 4 turned a quarter from 30 to 40.
        let twisted = project
            .create_node(loft(
                "twisted",
                Some("90"),
                vec![
                    sheet("low", "30", rectangle("10", "2")),
                    sheet("high", "40", rectangle("10", "2")),
                ],
            ))
            .unwrap();
        // Three circles from an array, radius 2, 3 and 4, 5 apart.
        let horn = project
            .create_node(loft(
                "horn",
                None,
                vec![
                    NodeInput::new(
                        "rings",
                        NodeKind::Array {
                            cells: None,
                            steps: vec![LatticeStep {
                                count: "3".into(),
                                step: Point::z("5".into()),
                            }],
                        },
                    )
                    .with_children(vec![sheet(
                        "ring",
                        "60",
                        Shape::Circle {
                            center: flat("0", "0"),
                            radius: "2 + $i".into(),
                        },
                    )]),
                ],
            ))
            .unwrap();
        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        assert!(model.warnings.is_empty(), "{:?}", model.warnings);
        let mm = 1e-3;
        let contains = |id: NodeId, x: Real, y: Real, z: Real| {
            let object = model
                .geometry
                .iter()
                .find(|object| object.id == id)
                .unwrap();
            object
                .outline(Dimension::Three)
                .unwrap()
                .contains(&Point::new(Some(x * mm), Some(y * mm), Some(z * mm)))
        };
        // The corners come in: (5, 5) at the start, on the circle at 10.
        assert!(contains(transition, 4.9, 4.9, 0.0));
        assert!(!contains(transition, 4.9, 4.9, 10.0));
        assert!(contains(transition, 3.5, 3.5, 10.0));
        assert!(!contains(transition, 0.0, 0.0, 10.1));
        // A quarter turn: along x below, along y above.
        assert!(contains(twisted, 9.0, 0.0, 30.0));
        assert!(!contains(twisted, 0.0, 9.0, 30.0));
        assert!(contains(twisted, 0.0, 9.0, 40.0));
        assert!(!contains(twisted, 9.0, 0.0, 40.0));
        // The horn widens from 2 at 60 to 4 at 70.
        assert!(contains(horn, 1.9, 0.0, 60.0));
        assert!(!contains(horn, 2.1, 0.0, 60.0));
        assert!(contains(horn, 2.9, 0.0, 65.0));
        assert!(!contains(horn, 3.1, 0.0, 65.0));
        assert!(contains(horn, 3.9, 0.0, 69.9));
        assert!(!contains(horn, 0.0, 0.0, 70.1));

        let at = |id: NodeId, name: &str| {
            let anchor = project
                .anchor_points(id)
                .unwrap()
                .into_iter()
                .find(|anchor| anchor.at.as_deref() == Some(name))
                .unwrap_or_else(|| panic!("{name}"));
            [anchor.point.x, anchor.point.y, anchor.point.z]
                .map(|v| (v.unwrap() * 1e6).round() / 1e6)
        };
        assert_eq!(at(transition, "start"), [0.0, 0.0, 0.0]);
        assert_eq!(at(transition, "end"), [0.0, 0.0, 10.0]);
        assert_eq!(at(horn, "end"), [0.0, 0.0, 70.0]);

        // Its sheets must match, rise and be sheets; their own material is
        // not used.
        let mismatched = project
            .create_node(loft(
                "mismatched",
                None,
                vec![
                    sheet("square", "100", rectangle("5", "5")),
                    sheet(
                        "triangle",
                        "110",
                        Shape::polygon([flat("0", "0"), flat("5", "0"), flat("0", "5")]),
                    ),
                ],
            ))
            .unwrap();
        let mut painted = sheet("painted", "120", rectangle("5", "5"));
        if let NodeKind::Sheet { material, .. } = &mut painted.kind {
            *material = Some(PEC);
        }
        let mixed = project
            .create_node(loft(
                "mixed",
                None,
                vec![
                    painted,
                    NodeInput::object(
                        "block",
                        PEC,
                        Shape::Box {
                            min: Point::new(Some("0".into()), Some("0".into()), Some("0".into())),
                            max: Point::new(Some("1".into()), Some("1".into()), Some("1".into())),
                            bevels: Vec::new(),
                        },
                    ),
                ],
            ))
            .unwrap();
        let model = project.update_model().clone();
        let refused = |id: NodeId, text: &str| {
            model.issues.iter().any(|issue| {
                issue.target == IssueTarget::Node { id } && issue.message.contains(text)
            })
        };
        assert!(refused(mismatched, "3 edges"), "{:?}", model.issues);
        assert!(
            refused(mixed, "'mixed/block' is neither"),
            "{:?}",
            model.issues
        );
    }

    #[test]
    fn a_wire_becomes_a_tube_on_its_points_and_its_staircase() {
        use crate::data::{node::NodeKind, object::Vertex};

        let mut project = Project::new(
            "wires".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();

        // Tests set the padding they rely on.

        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),

                ..Default::default()
            })
            .unwrap();
        let v = |x: &str, y: &str, z: &str| {
            Vertex::from(Point::new(Some(x.into()), Some(y.into()), Some(z.into())))
        };
        let wire = |name: &str, straight: bool| {
            let mut input = NodeInput::new(
                name,
                NodeKind::Wire {
                    material: PEC,
                    path: vec![v("0", "0", "0"), v("a", "0", "0"), v("a", "a", "a")],
                    radius: "0.1".into(),
                    straight,
                },
            );
            input.tags = vec!["feed".into()];
            input
        };
        project
            .create_parameter("a".into(), String::new(), "5".into())
            .unwrap();
        let axes = project.create_node(wire("axes", false)).unwrap();
        let straight = project.create_node(wire("straight", true)).unwrap();
        project.wire_to_tube(axes).unwrap();
        project.wire_to_tube(straight).unwrap();
        assert!(project.wire_to_tube(axes).is_err());
        let points = |id: NodeId| {
            let node = project.definition.geometry.get(id).unwrap();
            assert_eq!(node.name(), if id == axes { "axes" } else { "straight" });
            assert_eq!(node.tags(), ["feed"]);
            let NodeKind::Object {
                material: Some(PEC),
                shape: Shape::Tube { points, .. },
            } = crate::data::field::field_infos(node.kind(), &project.definition.expressions)
            else {
                panic!("not a tube");
            };
            points
                .iter()
                .map(|p| {
                    [&p.x, &p.y, &p.z]
                        .map(|c| c.as_ref().unwrap().expression.clone())
                        .join(" ")
                })
                .collect::<Vec<_>>()
        };
        // Along x, then y, then z: one corner where y and z both move.
        assert_eq!(points(axes), ["0 0 0", "a 0 0", "a a 0", "a a a"]);
        assert_eq!(points(straight), ["0 0 0", "a 0 0", "a a a"]);
        assert!(project.update_model().is_valid());
    }

    #[test]
    fn meshes_import_fill_their_solid_and_cut_booleans() {
        use crate::data::{
            mesh::{MeshContent, MeshImport, MeshReimport},
            model::Body,
            node::Operation,
        };

        // A unit cube, outward, as ASCII STL; `skip` facets left out.
        let cube = |skip: usize| {
            let p = |x: u8, y: u8, z: u8| [x, y, z];
            let quads = [
                [p(0, 0, 0), p(0, 1, 0), p(1, 1, 0), p(1, 0, 0)],
                [p(0, 0, 1), p(1, 0, 1), p(1, 1, 1), p(0, 1, 1)],
                [p(0, 0, 0), p(1, 0, 0), p(1, 0, 1), p(0, 0, 1)],
                [p(0, 1, 0), p(0, 1, 1), p(1, 1, 1), p(1, 1, 0)],
                [p(0, 0, 0), p(0, 0, 1), p(0, 1, 1), p(0, 1, 0)],
                [p(1, 0, 0), p(1, 1, 0), p(1, 1, 1), p(1, 0, 1)],
            ];
            let mut text = String::from("solid cube\n");
            for q in quads {
                for t in [[0, 1, 2], [0, 2, 3]] {
                    text.push_str("facet normal 0 0 0\nouter loop\n");
                    for k in t {
                        let [x, y, z] = q[k];
                        text.push_str(&format!("vertex {x} {y} {z}\n"));
                    }
                    text.push_str("endloop\nendfacet\n");
                }
            }
            let mut lines: Vec<&str> = text.split("facet normal").collect();
            lines.truncate(lines.len() - skip);
            lines.join("facet normal") + "endsolid cube\n"
        };
        let mut project = Project::new(
            "mesh".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "3".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        let p =
            |x: &str, y: &str, z: &str| Point::new(Some(x.into()), Some(y.into()), Some(z.into()));
        let block = |name: &str, max: &str| {
            NodeInput::object(
                name,
                VACUUM,
                Shape::Box {
                    min: p("0", "0", "0"),
                    max: p(max, max, max),
                    bevels: Vec::new(),
                },
            )
        };
        project.create_node(block("space", "40")).unwrap();
        let import = |name: &str, parent: Option<NodeRef>, skip: usize| MeshImport {
            name: name.into(),
            file_name: "cube.stl".into(),
            content: MeshContent::Text(cube(skip)),
            parent,
            material: None,
            scale: Some("10".into()),
        };
        let open = project.import_mesh(import("open", None, 1)).unwrap();
        assert!(
            open.notes.iter().any(|note| note.contains("holes")),
            "{:?}",
            open.notes
        );
        let model = project.update_model().clone();
        assert!(!model.is_valid());
        assert!(
            model
                .issues
                .iter()
                .any(|issue| issue.message.contains("bounds no solid")),
            "{:?}",
            model.issues
        );
        project
            .reimport_mesh(
                open.node,
                MeshReimport {
                    file_name: "cube.stl".into(),
                    content: MeshContent::Text(cube(0)),
                },
            )
            .unwrap();
        project
            .update_node(
                open.node,
                NodePatch {
                    transform: Some(crate::data::transform::Transform {
                        translate: Some(p("20", "20", "20")),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .unwrap();

        // A box with a mesh cut from it.
        let cut = project
            .create_node(NodeInput::new(
                "cut",
                NodeKind::Boolean {
                    operation: Operation::Subtract,
                    material: Some(PEC),
                    bevels: Vec::new(),
                },
            ))
            .unwrap();
        project
            .create_node(NodeInput {
                parent: Some(NodeRef::Id(cut)),
                ..block("block", "20")
            })
            .unwrap();
        project
            .import_mesh(import("hole", Some(NodeRef::Id(cut)), 0))
            .unwrap();

        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        let holds = |name: &str, at: [Real; 3]| {
            let object = model.geometry.iter().find(|o| o.name == name).unwrap();
            let outline = object.outline(Dimension::Three).unwrap();
            outline.contains(&Point::new(
                Some(at[0] * 1e-3),
                Some(at[1] * 1e-3),
                Some(at[2] * 1e-3),
            ))
        };
        let mesh = model.geometry.iter().find(|o| o.name == "open").unwrap();
        assert!(matches!(mesh.body, Body::Mesh { .. }));
        assert!(holds("open", [25.0, 25.0, 25.0]));
        assert!(!holds("open", [5.0, 5.0, 5.0]));
        assert!(!holds("cut", [5.0, 5.0, 5.0]));
        assert!(holds("cut", [15.0, 15.0, 15.0]));

        // The open file is not saved; two nodes share the closed one.
        let saved = serde_json::to_value(&project).unwrap()["meshes"].clone();
        assert_eq!(saved.as_object().map(|meshes| meshes.len()), Some(1));
        let reloaded: Project =
            serde_json::from_value(serde_json::to_value(&project).unwrap()).unwrap();
        assert_eq!(reloaded.definition.meshes.len(), 1);

        let mut flat = project_2d();
        assert!(flat.import_mesh(import("cube", None, 0)).is_err());
    }

    #[test]
    fn booleans_bevel_edges_where_their_operands_faces_meet() {
        use crate::data::{edge_bevels::BooleanBevel, model::Body, node::Operation};

        let mut project = Project::new(
            "bevels".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "3".into()),
        )
        .unwrap();

        // Tests set the padding they rely on.

        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),

                ..Default::default()
            })
            .unwrap();
        let p =
            |x: &str, y: &str, z: &str| Point::new(Some(x.into()), Some(y.into()), Some(z.into()));
        let boxed = |name: &str, min: Point<String>, max: Point<String>| {
            NodeInput::object(
                name,
                VACUUM,
                Shape::Box {
                    min,
                    max,
                    bevels: Vec::new(),
                },
            )
        };
        project
            .create_node(boxed("space", p("-5", "-5", "-5"), p("15", "15", "15")))
            .unwrap();
        let bevel = |a: &str, b: &str, fillet: &str| BooleanBevel {
            between: [a.into(), b.into()],
            fillet: Some(fillet.into()),
            chamfer: None,
        };
        let board = project
            .create_node(NodeInput::new(
                "board",
                NodeKind::Boolean {
                    operation: Operation::Subtract,
                    material: Some(PEC),
                    bevels: vec![bevel("plate.z_max", "hole.side", "0.3")],
                },
            ))
            .unwrap();
        project
            .create_node(NodeInput {
                parent: Some(NodeRef::Id(board)),
                ..boxed("plate", p("0", "0", "0"), p("10", "10", "1"))
            })
            .unwrap();
        // Two holes, by an array: both rims round.
        let holes = project
            .create_node(NodeInput {
                parent: Some(NodeRef::Id(board)),
                ..NodeInput::new(
                    "holes",
                    NodeKind::Array {
                        cells: None,
                        steps: vec![crate::data::copies::LatticeStep {
                            count: "2".into(),
                            step: Point::new(Some("4".into()), None, None),
                        }],
                    },
                )
            })
            .unwrap();
        project
            .create_node(NodeInput {
                parent: Some(NodeRef::Id(holes)),
                ..NodeInput::object(
                    "hole",
                    VACUUM,
                    Shape::Cylinder {
                        start: p("3", "5", "-1"),
                        end: p("3", "5", "2"),
                        radius: "1".into(),
                    },
                )
            })
            .unwrap();
        // An operand inside a copy node is named through it.
        project
            .update_node(
                board,
                NodePatch {
                    bevels: Some(vec![bevel("plate.z_max", "holes/hole.side", "0.3")]),
                    ..Default::default()
                },
            )
            .unwrap();

        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        let object = model.geometry.iter().find(|o| o.name == "board").unwrap();
        assert!(matches!(object.body, Body::Beveled { .. }));
        let outline = object.outline(Dimension::Three).unwrap();
        let holds = |at: [Real; 3]| {
            outline.contains(&Point::new(
                Some(at[0] * 1e-3),
                Some(at[1] * 1e-3),
                Some(at[2] * 1e-3),
            ))
        };
        for x in [3.0, 7.0] {
            assert!(!holds([x + 1.02, 5.0, 0.98]), "rim at {x} rounded");
            assert!(holds([x + 1.2, 5.0, 0.8]));
            assert!(holds([x + 1.02, 5.0, 0.02]), "bottom rim at {x} sharp");
        }

        // Faces that are not there, or meet in no edge, are issues.
        for (bevels, expected) in [
            (
                vec![bevel("plate.side", "holes/hole.side", "0.3")],
                "no face 'side'",
            ),
            (
                vec![bevel("slab.z_max", "holes/hole.side", "0.3")],
                "no operand 'slab'",
            ),
            (vec![bevel("plate.x_min", "plate.x_max", "0.3")], "parallel"),
        ] {
            project
                .update_node(
                    board,
                    NodePatch {
                        bevels: Some(bevels),
                        ..Default::default()
                    },
                )
                .unwrap();
            let model = project.update_model().clone();
            assert!(
                model
                    .issues
                    .iter()
                    .any(|issue| issue.message.contains(expected)),
                "{expected}: {:?}",
                model.issues
            );
        }
        let refused = project.update_node(
            board,
            NodePatch {
                bevels: Some(vec![BooleanBevel {
                    between: ["plate.z_max".into(), "plate.z_max".into()],
                    fillet: Some("1".into()),
                    chamfer: None,
                }]),
                ..Default::default()
            },
        );
        assert!(refused.is_err());
        let view = project.surface_view(board).unwrap();
        assert!(view.issues.iter().any(|issue| issue.contains("parallel")));
        assert!(project.surface_view(holes).is_err());
        project
            .update_node(
                board,
                NodePatch {
                    bevels: Some(vec![bevel("plate.z_max", "holes/hole.side", "0.3")]),
                    ..Default::default()
                },
            )
            .unwrap();
        let view = project.surface_view(board).unwrap();
        assert!(view.issues.is_empty(), "{:?}", view.issues);
        assert_eq!(view.vertices.len(), view.triangles.len() * 3);
        // In millimeters, and on the rounded rim.
        let rim = view.vertices.chunks(3).any(|v| {
            let rho = (v[0] as Real - 3.0).hypot(v[1] as Real - 5.0);
            rho > 1.05 && rho < 1.25 && v[2] > 0.75 && v[2] < 0.95
        });
        assert!(rim);
        let refused = project.update_node(
            holes,
            NodePatch {
                bevels: Some(Vec::new()),
                ..Default::default()
            },
        );
        assert!(refused.is_err());
    }

    #[test]
    fn a_boards_layers_and_nets_are_tagged_nodes() {
        use crate::data::{board::BoardImport, node::NodeKind};

        let mut project = Project::new(
            "board".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "3".into()),
        )
        .unwrap();

        // Tests set the padding they rely on.

        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),

                ..Default::default()
            })
            .unwrap();
        let board = project
            .import_board(BoardImport {
                name: "pcb".into(),
                file_name: "sample.kicad_pcb".into(),
                content: include_str!("kicad/sample.kicad_pcb").into(),
                parent: None,
                copper: None,
                parameters: Default::default(),
            })
            .unwrap()
            .node;
        // None asked for: the file's values, no parameters.
        assert!(project.parameters().is_empty());
        let geometry = &project.definition.geometry;
        let paths =
            |ids: &[NodeId]| -> Vec<String> { ids.iter().map(|&id| geometry.path(id)).collect() };
        let children = |id| paths(&project.definition.children(Some(id)));
        assert_eq!(
            children(board),
            [
                "pcb/F.Cu",
                "pcb/dielectric 1",
                "pcb/B.Cu",
                "pcb/vias",
                "pcb/parts"
            ]
        );
        let at = |path: &str| {
            geometry
                .ids()
                .into_iter()
                .find(|&id| geometry.path(id) == path)
                .unwrap_or_else(|| panic!("no {path}"))
        };
        assert!(children(at("pcb/F.Cu")).contains(&"pcb/F.Cu/RF".to_owned()));
        assert!(matches!(
            geometry.get(at("pcb/F.Cu/RF")).unwrap().kind(),
            NodeKind::BoardNet { net } if net == "/RF"
        ));
        assert_eq!(
            children(at("pcb/parts")),
            [
                "pcb/parts/AE1",
                "pcb/parts/C1",
                "pcb/parts/J1",
                "pcb/parts/R1"
            ]
        );
        let tags = project.geometry_tags();
        let tagged = |tag: &str| paths(&tags.iter().find(|info| info.tag == tag).expect(tag).nodes);
        assert_eq!(tagged("layer:B.Cu"), ["pcb/B.Cu"]);
        assert_eq!(
            tagged("net:/RF"),
            ["pcb/F.Cu/RF", "pcb/B.Cu/RF", "pcb/vias/RF"]
        );
        let ground = tagged("net:GND");
        assert!(ground.contains(&"pcb/B.Cu/GND".to_owned()));
        assert!(ground.contains(&"pcb/vias/GND".to_owned()));
        let layer = at("pcb/B.Cu");
        let gnd = |model: &Model| {
            model
                .sheets
                .iter()
                .any(|sheet| sheet.name.contains("/GND/"))
        };
        assert!(gnd(&project.update_model().clone()));

        // A setup leaves the net out of its model alone.
        let setup = project
            .create_setup(leaving_out(
                "no ground",
                Disabled {
                    tags: vec!["net:GND".into()],
                    ..Disabled::default()
                },
            ))
            .unwrap();
        let left = Model::build_for(1, project.definition(), setup);
        assert!(!gnd(&left));
        assert!(
            left.sheets
                .iter()
                .any(|sheet| sheet.name.starts_with("pcb/F.Cu/"))
        );

        // Disabling the tag disables the net's nodes.
        assert_eq!(
            project
                .set_tag_enabled("net:GND", false)
                .unwrap()
                .nodes
                .len(),
            ground.len()
        );
        assert!(!gnd(&project.update_model().clone()));
        project.set_tag_enabled("net:GND", true).unwrap();
        assert!(gnd(&project.update_model().clone()));
        assert!(project.set_tag_enabled("net:VCC", false).is_err());

        // The import makes and names a board's children.
        let renamed = project.update_node(
            layer,
            NodePatch {
                name: Some("bottom".into()),
                ..Default::default()
            },
        );
        assert!(renamed.is_err());
        assert!(project.delete_node(layer, true).is_err());
        let mut stray = NodeInput::new("stray", NodeKind::Group);
        stray.parent = Some(NodeRef::Id(board));
        assert!(project.create_node(stray).is_err());
        let mut layer_input = NodeInput::new("extra", NodeKind::BoardParts);
        layer_input.parent = None;
        assert!(project.create_node(layer_input).is_err());

        // A board made again, as undo does, makes its children again.
        let NodeKind::Board { source, .. } = project.definition.geometry.get(board).unwrap().kind()
        else {
            unreachable!("a board");
        };
        let source = source.clone();
        let again = project
            .create_node(NodeInput::new(
                "again",
                NodeKind::Board {
                    source,
                    outline: None,
                    clearance: None,
                },
            ))
            .unwrap();
        assert_eq!(project.definition.children(Some(again)).len(), 5);
        assert!(project.update_model().is_valid());
    }

    #[test]
    fn board_diodes_come_in_with_their_parameters_and_spice_models() {
        use crate::{
            data::{
                element::{Circuit, Diode, DiodeBias},
                field::FieldSet,
                model::IssueCode,
                part_model::PartModelInput,
            },
            expressions::engine::ExpressionValue,
        };

        let sample = include_str!("kicad/sample.kicad_pcb");
        let start = sample
            .find("\t(footprint \"Capacitor_SMD:C_0402_1005Metric\"")
            .unwrap();
        let end = start + sample[start..].find("\n\t)\n").unwrap() + 4;
        let capacitor = &sample[start..end];
        // A footprint like C1's, elsewhere, with these fields and pads.
        let footprint = |reference: &str, at: &str, fields: &str, pads: &[&str]| {
            let mut text = capacitor
                .replace("(at 120 110 90)", &format!("(at {at} 90)"))
                .replace(
                    "\"Reference\" \"C1\"",
                    &format!("\"Reference\" \"{reference}\""),
                )
                .replace("\"Value\" \"10pF\"", "\"Value\" \"BAT15-03W\"");
            text = text.replace("\t\t(attr smd)", &format!("{fields}\t\t(attr smd)"));
            for (k, pad) in pads.iter().enumerate().skip(2) {
                text = text.replace(
                    "\n\t)\n",
                    &format!(
                        "\n\t\t(pad \"{pad}\" smd rect (at 0 {} 90) (size 0.3 0.3) (layers \"F.Cu\"))\n\t)\n",
                        k as f64 * 0.4
                    ),
                );
            }
            text
        };
        let field = |name: &str, value: &str| format!("\t\t(property \"{name}\" \"{value}\")\n");
        let board = |params: &str| {
            let d1 = footprint(
                "D1",
                "130 110",
                &(field("Sim.Device", "D")
                    + &field("Sim.Params", params)
                    + &field("Sim.Pins", "1=A 2=K")
                    + &field("Sim.Name", "BAT15-03W")),
                &["1", "2"],
            );
            let d2 = footprint("D2", "135 110", "", &["1", "2"]);
            let d3 = footprint("D3", "140 110", &field("Sim.Device", "D"), &["1", "2", "3"]);
            let at = sample.rfind(')').unwrap();
            format!("{}{d1}{d2}{d3}{}", &sample[..at], &sample[at..])
        };
        let mut project = Project::new(
            "diodes".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "3".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        let imported = project
            .import_board(BoardImport {
                name: "pcb".into(),
                file_name: "diodes.kicad_pcb".into(),
                content: board("is=1.1e-7 rs=2.5 cjo=0.26p xti=2"),
                parent: None,
                copper: None,
                parameters: Default::default(),
            })
            .unwrap();
        let notes = imported.notes.join("\n");
        assert!(notes.contains("D1: xti is not modeled"), "{notes}");
        assert!(
            notes.contains("D3 is a diode, but it has 3 pads"),
            "{notes}"
        );
        let diode = |project: &Project, name: &str| {
            project
                .definition
                .elements
                .iter()
                .find(|(_, e)| e.name() == name)
                .map(|(id, e)| {
                    let circuit = e.circuit().clone().map(&mut |_, f: ExprField| {
                        f.source(&project.definition.expressions).to_owned()
                    });
                    let anode = e.position().anchor.clone().unwrap().at.unwrap();
                    match circuit {
                        Circuit::Diode(diode) => (id, *diode, anode),
                        _ => panic!("a diode"),
                    }
                })
        };
        let si = |project: &Project, quantity, text: &Option<String>| {
            text.as_deref().unwrap().parse::<Real>().unwrap()
                * project.definition.units.si_factor(quantity)
        };
        // D1 from its Sim.Params, anode by Sim.Pins; D2 SPICE's default,
        // pad 2 its anode; D3 left out.
        let (d1, d, anode) = diode(&project, "D1").unwrap();
        assert_eq!(anode, "D1.1");
        assert!((si(&project, Quantity::Current, &d.saturation_current) - 1.1e-7).abs() < 1e-18);
        assert!(
            (si(&project, Quantity::Capacitance, &d.junction_capacitance) - 0.26e-12).abs() < 1e-24
        );
        let (_, d2, anode) = diode(&project, "D2").unwrap();
        assert_eq!(anode, "D2.2");
        assert!(d2.saturation_current.is_none());
        assert!(diode(&project, "D3").is_none());
        let warnings = |project: &mut Project, code: IssueCode| -> Vec<String> {
            project
                .update_model()
                .warnings
                .iter()
                .filter(|w| w.code == code)
                .map(|w| w.message.clone())
                .collect()
        };
        let ideal = warnings(&mut project, IssueCode::IdealParts).join("\n");
        assert!(ideal.contains("D2") && !ideal.contains("D1"), "{ideal}");

        // Its own expression and bias stay through a re-import; a plain
        // number follows the file.
        let mut changed: Diode<String> = d.clone();
        changed.junction_capacitance = Some("0.2 + 0.06".into());
        changed.bias = Some(DiodeBias::Current("1e-5".into()));
        project
            .update_element(
                d1,
                ElementPatch {
                    circuit: Some(Circuit::Diode(Box::new(changed))),
                    ..ElementPatch::default()
                },
            )
            .unwrap();
        let reimported = project
            .reimport_board(
                imported.node,
                BoardReimport {
                    file_name: "diodes.kicad_pcb".into(),
                    content: board("is=2e-7 rs=2.5 cjo=0.3p"),
                    parameters: None,
                },
            )
            .unwrap();
        assert!(
            reimported
                .notes
                .iter()
                .any(|note| note.contains("D1's junction_capacitance is an expression")),
            "{:?}",
            reimported.notes
        );
        let (same, d, _) = diode(&project, "D1").unwrap();
        assert_eq!(same, d1);
        assert!((si(&project, Quantity::Current, &d.saturation_current) - 2e-7).abs() < 1e-18);
        assert_eq!(d.junction_capacitance.as_deref(), Some("0.2 + 0.06"));
        assert_eq!(d.bias, Some(DiodeBias::Current("1e-5".into())));

        // Its maker's SPICE model, by its Sim.Name, gives what it has.
        project
            .set_part_model(
                "BAT15-03W",
                PartModelInput {
                    pads: Vec::new(),
                    reference: None,
                    file_name: "bat15.lib".into(),
                    content: ".model BAT15-03W D(IS=5e-8 N=1.1)".into(),
                },
            )
            .unwrap();
        let model = project.update_model().clone();
        let element = model.elements.iter().find(|e| e.id == d1).unwrap();
        let Circuit::Diode(built) = &element.circuit else {
            panic!("a diode");
        };
        let value = |v: &Option<ExpressionValue>| match v {
            Some(ExpressionValue::Value { value }) => *value,
            other => panic!("{other:?}"),
        };
        assert_eq!(value(&built.saturation_current), 5e-8);
        assert_eq!(value(&built.emission_coefficient), 1.1);
        assert!((value(&built.series_resistance) - 2.5).abs() < 1e-12);

        // On a capacitor it isn't used.
        let c1 = project
            .definition
            .elements
            .iter()
            .find(|(_, e)| e.name() == "C1")
            .unwrap()
            .0;
        project
            .update_element(
                c1,
                ElementPatch {
                    model: Some(Some("BAT15-03W".into())),
                    ..ElementPatch::default()
                },
            )
            .unwrap();
        let unusable = warnings(&mut project, IssueCode::PartModelUnusable).join("\n");
        assert!(unusable.contains("it is no diode"), "{unusable}");
    }

    #[test]
    fn a_drawn_board_fills_zones_and_places_via_fences() {
        let mut project = Project::new(
            "zones".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "3".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        let node =
            |value: serde_json::Value| -> NodeInput { serde_json::from_value(value).unwrap() };
        // A grounded coplanar line along x at y = 5, 1 mm wide, its ground
        // 0.3 mm beside it on top, a ground plane below, and a fence.
        let board = project
            .create_node(node(serde_json::json!({
                "name": "board", "kind": "board",
                "outline": {"type": "box", "min": {"x": "0", "y": "0"},
                            "max": {"x": "20", "y": "10"}},
                "children": [
                    {"name": "F.Cu", "kind": "board_layer", "material": PEC, "copper": true,
                     "children": [
                        {"name": "RF", "kind": "board_net", "net": "RF", "children": [
                            {"name": "line", "kind": "copper", "shape": {
                                "type": "path", "width": "1", "ends": "flat",
                                "points": [{"x": "0", "y": "5"}, {"x": "20", "y": "5"}]}}
                        ]},
                        {"name": "GND", "kind": "board_net", "net": "GND", "children": [
                            {"name": "pour", "kind": "zone", "clearance": "0.3",
                             "connect": "thermal", "spoke_width": "0.25",
                             "thermal_gap": "0.4"}
                        ]}
                    ]},
                    {"name": "core", "kind": "board_layer", "material": VACUUM, "thickness": "0.5"},
                    {"name": "B.Cu", "kind": "board_layer", "material": PEC, "copper": true,
                     "children": [
                        {"name": "GND", "kind": "board_net", "net": "GND", "children": [
                            {"name": "plane", "kind": "zone", "clearance": "0.3"}
                        ]}
                    ]},
                    {"name": "vias", "kind": "board_vias", "children": [
                        {"name": "GND", "kind": "board_net", "net": "GND", "children": [
                            {"name": "fence", "kind": "via_fence", "along": "board/F.Cu/RF/line",
                             "pitch": "2", "offset": "1.5", "drill": "0.3", "size": "0.6",
                             "from": "F.Cu", "to": "B.Cu", "clearance": "0.2"}
                        ]}
                    ]},
                    {"name": "parts", "kind": "board_parts", "children": [
                        {"name": "C1", "kind": "board_part", "footprint": {
                            "package": "0603", "position": {"x": "10", "y": "8"},
                            "layer": "F.Cu", "pads": {"1": "GND", "2": "GND"}}}
                    ]}
                ]
            })))
            .unwrap();
        let units = project.definition.units.clone();
        let si = |q| units.si_factor(q);
        let drawn = crate::data::drawn_board::evaluate(&project.definition, board, &si).unwrap();
        assert!(drawn.issues.is_empty(), "{:?}", drawn.issues);
        let fill = |layer: &str| {
            crate::data::regions::Set::new(
                drawn
                    .copper
                    .iter()
                    .filter(|p| p.layer == layer && p.name.contains("/GND/"))
                    .flat_map(|p| crate::data::drawn_fill::areas_of(&p.shape)),
            )
        };
        let (top, bottom) = (fill("F.Cu"), fill("B.Cu"));
        let mm = |x: f64, y: f64| [x * 1e-3, y * 1e-3];
        // The gap beside the line is 0.3 mm, round at a via's pad.
        assert!(!top.contains(mm(3.0, 5.75)));
        assert!(top.contains(mm(3.0, 5.85)));
        assert!(!top.contains(mm(3.0, 5.0)));
        assert!(top.contains(mm(1.0, 1.0)));
        // Below, nothing of another net: the plane is whole.
        assert!(bottom.contains(mm(3.0, 5.0)));
        // The fence: every 2 mm, 1.5 mm off the line; of 11 vias a side
        // the two at the board's edges are left out, their pads off it.
        let fence: Vec<_> = drawn
            .holes
            .iter()
            .filter(|h| h.name.starts_with("fence"))
            .collect();
        assert_eq!(fence.len(), 18);
        assert!(fence.iter().all(|h| h.at[0] > 0.0 && h.at[0] < 20e-3));
        assert!(
            fence
                .iter()
                .all(|h| ((h.at[1] - 5e-3).abs() - 1.5e-3).abs() < 1e-9)
        );
        // The capacitor's pads join by spokes: the gap beside a pad's
        // corner is empty, its spoke crosses it.
        let pad = drawn
            .copper
            .iter()
            .find(|p| p.name == "C1.1 pad")
            .unwrap()
            .pad
            .unwrap();
        let (center, half) = (pad.0, pad.1);
        let beside = [center[0], center[1] + half[1] + 0.2e-3];
        assert!(top.contains(beside), "a spoke above the pad");
        let corner = [center[0] + half[0] * 0.7, center[1] + half[1] + 0.2e-3];
        assert!(!top.contains(corner), "the gap beside the spoke");
        // It builds, and the zone moves with what it clears: a wider line.
        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        // The line cuts the pour in two, one sheet each side.
        let pours = model
            .sheets
            .iter()
            .filter(|s| s.name.starts_with("board/F.Cu/GND/pour "));
        assert_eq!(pours.count(), 2);
        assert!(
            model
                .sheets
                .iter()
                .any(|s| s.name == "board/B.Cu/GND/plane")
        );
        let line = project
            .resolve_node(&NodeRef::Path("board/F.Cu/RF/line".into()))
            .unwrap();
        let patch: NodePatch = serde_json::from_value(serde_json::json!({"shape": {
            "type": "path", "width": "2", "ends": "flat",
            "points": [{"x": "0", "y": "5"}, {"x": "20", "y": "5"}]}}))
        .unwrap();
        project.update_node(line, patch).unwrap();
        let drawn = crate::data::drawn_board::evaluate(&project.definition, board, &si).unwrap();
        let top = crate::data::regions::Set::new(
            drawn
                .copper
                .iter()
                .filter(|p| p.layer == "F.Cu" && p.name.contains("/GND/"))
                .flat_map(|p| crate::data::drawn_fill::areas_of(&p.shape)),
        );
        assert!(!top.contains(mm(3.0, 6.25)));
        // A fence too near the line now places fewer vias: its pads would
        // come within 0.2 mm of the wider line. None, so it says so.
        let fence = project
            .resolve_node(&NodeRef::Path("board/vias/GND/fence".into()))
            .unwrap();
        let patch: NodePatch =
            serde_json::from_value(serde_json::json!({"offset": "1.2"})).unwrap();
        project.update_node(fence, patch).unwrap();
        let drawn = crate::data::drawn_board::evaluate(&project.definition, board, &si).unwrap();
        assert!(
            drawn
                .issues
                .iter()
                .any(|(_, m)| m.contains("places no via")),
            "{:?}",
            drawn.issues
        );
        // A disabled line is nothing the pour keeps clear of.
        project
            .update_node(
                line,
                serde_json::from_value(serde_json::json!({"enabled": false})).unwrap(),
            )
            .unwrap();
        let drawn = crate::data::drawn_board::evaluate(&project.definition, board, &si).unwrap();
        let top = crate::data::regions::Set::new(
            drawn
                .copper
                .iter()
                .filter(|p| p.layer == "F.Cu" && p.name.contains("/GND/"))
                .flat_map(|p| crate::data::drawn_fill::areas_of(&p.shape)),
        );
        assert!(top.contains(mm(3.0, 5.0)));
        // A fence has no connect.
        let refused: Result<NodePatch, _> =
            serde_json::from_value(serde_json::json!({"connect": "none"}));
        assert!(project.update_node(fence, refused.unwrap()).is_err());
    }

    #[test]
    fn a_drawn_board_builds_its_layers_copper_pads_and_vias() {
        let mut project = Project::new(
            "drawn".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "3".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        let node =
            |value: serde_json::Value| -> NodeInput { serde_json::from_value(value).unwrap() };
        let rectangle = |x: f64, y: f64| {
            serde_json::json!({"type": "box", "min": {"x": "0", "y": "0"},
                               "max": {"x": x.to_string(), "y": y.to_string()}})
        };
        // Without an outline a board is imported, not drawn.
        assert!(
            project
                .create_node(node(serde_json::json!({"name": "b", "kind": "board"})))
                .is_err()
        );
        let board = project
            .create_node(node(serde_json::json!({
                "name": "board", "kind": "board", "outline": rectangle(20.0, 10.0),
                "children": [
                    {"name": "F.Cu", "kind": "board_layer", "material": PEC, "copper": true},
                    {"name": "core", "kind": "board_layer", "material": VACUUM, "thickness": "1.6"},
                    {"name": "B.Cu", "kind": "board_layer", "material": PEC, "copper": true},
                    {"name": "parts", "kind": "board_parts", "children": [
                        {"name": "R1", "kind": "board_part", "footprint": {
                            "package": "0402", "position": {"x": "5", "y": "5"},
                            "layer": "F.Cu", "pads": {"1": "in", "2": "out"}}}
                    ]},
                    {"name": "vias", "kind": "board_vias"}
                ]
            })))
            .unwrap();
        let path = |p: &str| NodeRef::Path(format!("board/{p}"));
        let layer = project.resolve_node(&path("F.Cu")).unwrap();
        let net = project
            .create_node(NodeInput {
                parent: Some(NodeRef::Id(layer)),
                ..node(serde_json::json!({"name": "in", "kind": "board_net", "net": "in"}))
            })
            .unwrap();
        // A trace from (1, 5) mm to pad R1.1, 1 mm wide.
        project
            .create_node(NodeInput {
                parent: Some(NodeRef::Id(net)),
                ..node(serde_json::json!({
                    "name": "line", "kind": "copper",
                    "shape": {"type": "path", "width": "1",
                              "points": [{"x": "1", "y": "5"}, {"x": "0", "y": "0"}]},
                    "end": {"node": "board", "at": "R1.1"}
                }))
            })
            .unwrap();
        // Copper goes in a net of a copper layer only.
        let core = project.resolve_node(&path("core")).unwrap();
        let refused = project.create_node(NodeInput {
            parent: Some(NodeRef::Id(core)),
            ..node(serde_json::json!({"name": "x", "kind": "board_net", "net": "x"}))
        });
        assert!(refused.is_err());
        let vias = project.resolve_node(&path("vias")).unwrap();
        let ground = project
            .create_node(NodeInput {
                parent: Some(NodeRef::Id(vias)),
                ..node(serde_json::json!({"name": "in", "kind": "board_net", "net": "in"}))
            })
            .unwrap();
        project
            .create_node(NodeInput {
                parent: Some(NodeRef::Id(ground)),
                ..node(serde_json::json!({
                    "name": "v1", "kind": "via", "drill": "0.3", "size": "0.6",
                    "from": "F.Cu", "to": "B.Cu",
                    "position": {"anchor": {"node": "board/F.Cu/in/line", "at": "start"},
                                 "x": "0", "y": "0"}
                }))
            })
            .unwrap();

        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        let core = model
            .geometry
            .iter()
            .find(|o| o.name == "board/core")
            .unwrap();
        let outline = core.outline(Dimension::Three).unwrap();
        let at =
            |x: f64, y: f64, z: f64| Point::new(Some(x * 1e-3), Some(y * 1e-3), Some(z * 1e-3));
        assert!(outline.contains(&at(10.0, 5.0, 0.8)));
        assert!(!outline.contains(&at(10.0, 5.0, 1.7)));
        // Pad R1.1 sits at x = 5 − 0.51 mm, on top, and the line ends there.
        let line = model
            .sheets
            .iter()
            .find(|s| s.name == "board/F.Cu/in/line")
            .unwrap();
        assert_eq!(line.at.constant(), Some(1.6e-3));
        let Shape::Path { points, .. } =
            crate::data::shapes::constant_shape(&line.profile).unwrap()
        else {
            panic!("a path")
        };
        let last = points.last().unwrap();
        assert!((last.x.unwrap() - 4.49e-3).abs() < 1e-9, "{last:?}");
        assert!((last.y.unwrap() - 5e-3).abs() < 1e-9, "{last:?}");
        assert!(model.sheets.iter().any(|s| s.name == "board/R1.1 pad"));
        assert!(model.sheets.iter().any(|s| s.name == "board/R1.2 pad"));
        // The via goes down from the line's start, with a pad on each side.
        let via = model
            .geometry
            .iter()
            .find(|o| o.name == "board/vias/in/v1")
            .unwrap();
        let rod = via.outline(Dimension::Three).unwrap();
        assert!(rod.contains(&at(1.0, 5.0, 0.8)));
        // Its view draws the line, the pads and the via's pads.
        let view = project.board_view(board).unwrap();
        assert_eq!(view.layers.len(), 3);
        // The line's rectangle and its two round ends, two pads, a via's pad.
        assert_eq!(view.copper.iter().filter(|c| c.layer == "F.Cu").count(), 6);
        assert_eq!(view.barrels.len(), 1);
        assert!(view.anchors.iter().any(|a| a.name == "R1.2@B.Cu"));
        assert_eq!(view.footprints[0].pads, ["R1.1", "R1.2"]);
        // For the layout view: what each piece comes from, the line's
        // path and the anchors to snap to.
        let line_node = project.resolve_node(&path("F.Cu/in/line")).unwrap();
        assert!(view.copper.iter().all(|c| c.node.is_some()));
        assert!(view.barrels.iter().all(|b| b.node.is_some()));
        let drawn_view = view.drawn.as_ref().unwrap();
        let line_path = drawn_view
            .paths
            .iter()
            .find(|p| p.node == line_node)
            .unwrap();
        assert_eq!((line_path.layer.as_str(), line_path.width), ("F.Cu", 1.0));
        assert!(
            drawn_view
                .features
                .iter()
                .any(|f| f.node == line_node && f.name == "end")
        );

        // Its shape changes as copper's: a plane path, 2 mm wide.
        let line_id = project.resolve_node(&path("F.Cu/in/line")).unwrap();
        let patch: NodePatch = serde_json::from_value(serde_json::json!({"shape": {
            "type": "path", "width": "2", "points": [{"x": "1", "y": "5"}, {"x": "0", "y": "0"}]}}))
        .unwrap();
        project.update_node(line_id, patch).unwrap();
        // An 0603 moved to x = 6: the line's end follows its pad.
        let part = project.resolve_node(&path("parts/R1")).unwrap();
        let patch: NodePatch = serde_json::from_value(serde_json::json!({"footprint": {
            "package": "0603", "layer": "F.Cu", "position": {"x": "6", "y": "5"}}}))
        .unwrap();
        project.update_node(part, patch).unwrap();
        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        let line = model
            .sheets
            .iter()
            .find(|s| s.name == "board/F.Cu/in/line")
            .unwrap();
        let Shape::Path { points, .. } =
            crate::data::shapes::constant_shape(&line.profile).unwrap()
        else {
            panic!("a path")
        };
        let last = points.last().unwrap().x.unwrap();
        assert!((last - 5.175e-3).abs() < 1e-9, "{last}");
        assert_eq!(
            model
                .sheets
                .iter()
                .filter(|s| s.name.starts_with("board/vias/in/v1 "))
                .count(),
            2
        );
    }

    #[test]
    fn a_drawn_board_builds_as_the_same_board_imported() {
        // A 20 × 10 board, a 1 mm track across it and a via on it.
        let kicad = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
            (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
            (setup (stackup
                (layer "F.Cu" (type "copper"))
                (layer "dielectric 1" (type "core") (thickness 1.6) (material "FR4") (epsilon_r 4.3))
                (layer "B.Cu" (type "copper"))))
            (net 0 "") (net 1 "RF")
            (gr_rect (start 100 100) (end 120 110) (layer "Edge.Cuts"))
            (segment (start 102 105) (end 118 105) (width 1) (layer "F.Cu") (net 1))
            (via (at 110 105) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1)))"#;
        let new = || {
            Project::new(
                "boards".into(),
                Dimension::Three,
                Units::default(),
                Interval::new("1".into(), "3".into()),
            )
            .unwrap()
        };
        let mut imported = new();
        imported
            .import_board(BoardImport {
                name: "board".into(),
                file_name: "line.kicad_pcb".into(),
                content: kicad.into(),
                parent: None,
                copper: None,
                parameters: Default::default(),
            })
            .unwrap();
        // KiCad's y points down: the same board drawn has it up.
        let mut drawn = new();
        let node =
            |value: serde_json::Value| -> NodeInput { serde_json::from_value(value).unwrap() };
        drawn
            .create_node(node(serde_json::json!({
                "name": "board", "kind": "board",
                "outline": {"type": "box", "min": {"x": "100", "y": "-110"}, "max": {"x": "120", "y": "-100"}},
                "children": [
                    {"name": "F.Cu", "kind": "board_layer", "material": PEC, "copper": true, "children": [
                        {"name": "RF", "kind": "board_net", "net": "RF", "children": [
                            {"name": "track", "kind": "copper", "shape": {"type": "path", "width": "1",
                                "points": [{"x": "102", "y": "-105"}, {"x": "118", "y": "-105"}]}}]}]},
                    {"name": "core", "kind": "board_layer", "material": VACUUM, "thickness": "1.6"},
                    {"name": "B.Cu", "kind": "board_layer", "material": PEC, "copper": true},
                    {"name": "vias", "kind": "board_vias", "children": [
                        {"name": "RF", "kind": "board_net", "net": "RF", "children": [
                            {"name": "v", "kind": "via", "position": {"x": "110", "y": "-105"},
                             "drill": "0.3", "size": "0.6", "from": "F.Cu", "to": "B.Cu"}]}]}
                ]
            })))
            .unwrap();
        let sample = |project: &mut Project| {
            let model = project.update_model().clone();
            assert!(model.is_valid(), "{:?}", model.issues);
            let mut inside = Vec::new();
            for i in 0..=88 {
                for j in 0..=48 {
                    let (x, y) = (
                        (99.0 + 0.25 * i as f64) * 1e-3,
                        (-111.0 + 0.25 * j as f64) * 1e-3,
                    );
                    let solid = |z: f64| {
                        model.geometry.iter().any(|object| {
                            object
                                .outline(Dimension::Three)
                                .unwrap()
                                .contains(&Point::new(Some(x), Some(y), Some(z)))
                        })
                    };
                    let sheet = |top: bool| {
                        model.sheets.iter().any(|sheet| {
                            let at = sheet.at.constant().unwrap();
                            (at > 0.0) == top
                                && sheet
                                    .outline(Dimension::Three)
                                    .unwrap()
                                    .contains(&Point::new(Some(x), Some(y), Some(at)))
                        })
                    };
                    inside.push([solid(0.8e-3), solid(1.7e-3), sheet(true), sheet(false)]);
                }
            }
            inside
        };
        let (a, b) = (sample(&mut imported), sample(&mut drawn));
        let differ = a.iter().zip(&b).filter(|(a, b)| a != b).count();
        assert_eq!(differ, 0, "{differ} of {} points differ", a.len());
        // Something of each: the core, the track, the via's pad below.
        for k in 0..4 {
            if k != 1 {
                assert!(a.iter().any(|p| p[k]), "nothing at {k}");
            }
        }
    }

    #[test]
    fn a_fractured_zone_fill_imports_with_its_hole() {
        // KiCad writes a fill with a hole as one ring cut into the hole.
        let kicad = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
            (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
            (setup (stackup
                (layer "F.Cu" (type "copper"))
                (layer "dielectric 1" (type "core") (thickness 1) (material "FR4") (epsilon_r 4.3))
                (layer "B.Cu" (type "copper"))))
            (net 0 "") (net 1 "GND")
            (gr_rect (start 0 0) (end 10 10) (layer "Edge.Cuts"))
            (zone (net 1) (net_name "GND") (layer "F.Cu")
                (filled_polygon (layer "F.Cu") (pts
                    (xy 0 0) (xy 10 0) (xy 10 5) (xy 6 5) (xy 6 4) (xy 4 4) (xy 4 6) (xy 6 6)
                    (xy 6 5) (xy 10 5) (xy 10 10) (xy 0 10)))))"#;
        let mut project = Project::new(
            "fill".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "3".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        project
            .import_board(BoardImport {
                name: "board".into(),
                file_name: "fill.kicad_pcb".into(),
                content: kicad.into(),
                parent: None,
                copper: None,
                parameters: Default::default(),
            })
            .unwrap();
        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        let sheet = model
            .sheets
            .iter()
            .find(|s| s.at.constant().unwrap() > 0.0)
            .unwrap();
        let outline = sheet.outline(Dimension::Three).unwrap();
        let z = sheet.at.constant().unwrap();
        let at = |x: f64, y: f64| {
            outline.contains(&Point::new(Some(x * 1e-3), Some(-y * 1e-3), Some(z)))
        };
        assert!(at(2.0, 2.0) && at(8.0, 8.0));
        assert!(!at(5.0, 5.0), "the hole stays open");
    }

    #[test]
    fn a_footprint_file_places_its_pads_as_the_same_footprint_imported() {
        // Pads of our own: a rounded one, a turned one and a plated hole.
        let pads = r#"(pad "1" smd roundrect (at -0.95 1.1) (size 0.6 1.0) (layers "F.Cu" "F.Paste" "F.Mask") (roundrect_rratio 0.25){net1})
            (pad "2" smd rect (at 0.95 1.1) (size 0.6 1.0) (layers "F.Cu" "F.Mask"){net2})
            (pad "3" smd rect (at 0 -1.1 90) (size 0.6 1.4) (layers "F.Cu" "F.Mask"){net2})
            (pad "4" thru_hole circle (at 2.5 -1.1) (size 1.2 1.2) (drill 0.6) (layers "*.Cu" "*.Mask"){net2})
            (pad "" np_thru_hole circle (at -2.5 -1.1) (size 0.8 0.8) (drill 0.8) (layers "*.Cu"))"#;
        let file = format!(
            "(footprint \"Lib:SOT-test\" (layer \"F.Cu\") {} (fp_line (start -1 -2) (end 1 -2) (layer \"F.SilkS\") (width 0.1)))",
            pads.replace("{net1}", "").replace("{net2}", "")
        );
        let kicad = format!(
            r#"(kicad_pcb (version 20241229) (generator "pcbnew")
            (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
            (setup (stackup
                (layer "F.Cu" (type "copper"))
                (layer "dielectric 1" (type "core") (thickness 1.6) (material "FR4") (epsilon_r 4.3))
                (layer "B.Cu" (type "copper"))))
            (net 0 "") (net 1 "RF") (net 2 "GND")
            (gr_rect (start 100 100) (end 120 110) (layer "Edge.Cuts"))
            (footprint "Lib:SOT-test" (layer "F.Cu") (at 110 105)
                (property "Reference" "U1") {}))"#,
            pads.replace("{net1}", " (net 1 \"RF\")")
                .replace("{net2}", " (net 2 \"GND\")")
        );
        let new = || {
            Project::new(
                "footprints".into(),
                Dimension::Three,
                Units::default(),
                Interval::new("1".into(), "3".into()),
            )
            .unwrap()
        };
        let mut imported = new();
        imported
            .import_board(BoardImport {
                name: "board".into(),
                file_name: "sot.kicad_pcb".into(),
                content: kicad,
                parent: None,
                copper: None,
                parameters: Default::default(),
            })
            .unwrap();
        let mut drawn = new();
        let info = drawn
            .set_footprint(crate::data::footprints::FootprintInput {
                file_name: "SOT-test.kicad_mod".into(),
                content: file.clone(),
            })
            .unwrap();
        assert_eq!(info.name, "SOT-test");
        assert_eq!(info.pads, ["1", "2", "3", "4"]);
        assert!(
            info.notes.iter().any(|n| n.contains("unplated")),
            "{:?}",
            info.notes
        );
        let node =
            |value: serde_json::Value| -> NodeInput { serde_json::from_value(value).unwrap() };
        drawn
            .create_node(node(serde_json::json!({
                "name": "board", "kind": "board",
                "outline": {"type": "box", "min": {"x": "100", "y": "-110"}, "max": {"x": "120", "y": "-100"}},
                "children": [
                    {"name": "F.Cu", "kind": "board_layer", "material": PEC, "copper": true},
                    {"name": "core", "kind": "board_layer", "material": VACUUM, "thickness": "1.6"},
                    {"name": "B.Cu", "kind": "board_layer", "material": PEC, "copper": true},
                    {"name": "parts", "kind": "board_parts", "children": [
                        {"name": "U1", "kind": "board_part", "footprint": {
                            "package": "SOT-test", "layer": "F.Cu",
                            "position": {"x": "110", "y": "-105"},
                            "pads": {"1": "RF", "2": "GND", "3": "GND", "4": "GND"}}}]}
                ]
            })))
            .unwrap();
        let sample = |project: &mut Project| {
            let model = project.update_model().clone();
            assert!(model.is_valid(), "{:?}", model.issues);
            let mut inside = Vec::new();
            for i in 0..=80 {
                for j in 0..=60 {
                    let (x, y) = (
                        // Off the pads' edges, which sit on a 0.1 mm grid.
                        (106.013 + 0.1 * i as f64) * 1e-3,
                        (-107.987 + 0.1 * j as f64) * 1e-3,
                    );
                    let solid = |z: f64| {
                        model.geometry.iter().any(|object| {
                            object.name.contains("hole")
                                && object
                                    .outline(Dimension::Three)
                                    .unwrap()
                                    .contains(&Point::new(Some(x), Some(y), Some(z)))
                        })
                    };
                    let sheet = |top: bool| {
                        model.sheets.iter().any(|sheet| {
                            let at = sheet.at.constant().unwrap();
                            (at > 0.0) == top
                                && sheet
                                    .outline(Dimension::Three)
                                    .unwrap()
                                    .contains(&Point::new(Some(x), Some(y), Some(at)))
                        })
                    };
                    inside.push([solid(0.8e-3), sheet(true), sheet(false)]);
                }
            }
            inside
        };
        let (a, b) = (sample(&mut imported), sample(&mut drawn));
        let differ = a.iter().zip(&b).filter(|(a, b)| a != b).count();
        assert_eq!(differ, 0, "{differ} of {} points differ", a.len());
        // The barrel, the pads on top, the plated pad below.
        for k in 0..3 {
            assert!(b.iter().any(|p| p[k]), "nothing at {k}");
        }
        // Its pads are anchors, where the import puts them.
        let board = drawn.resolve_node(&NodeRef::Path("board".into())).unwrap();
        let view = drawn.board_view(board).unwrap();
        let other = imported
            .board_view(
                imported
                    .resolve_node(&NodeRef::Path("board".into()))
                    .unwrap(),
            )
            .unwrap();
        for name in ["U1.1", "U1.3", "U1.4"] {
            let at =
                |v: &board::BoardView| v.anchors.iter().find(|a| a.name == name).unwrap().point;
            let (p, q) = (at(&view), at(&other));
            assert!(
                (p[0] - q[0]).abs() < 1e-9 && (p[1] - q[1]).abs() < 1e-9,
                "{name}: {p:?} {q:?}"
            );
        }
        assert_eq!(view.footprints[0].pads, ["U1.1", "U1.2", "U1.3", "U1.4"]);
        // In use, it stays; a chip size's name is taken.
        assert!(matches!(
            drawn.delete_footprint("SOT-test"),
            Err(ProjectError::InUse { .. })
        ));
        let chip = file.replace("Lib:SOT-test", "0402");
        assert!(
            drawn
                .set_footprint(crate::data::footprints::FootprintInput {
                    file_name: "chip.kicad_mod".into(),
                    content: chip,
                })
                .is_err()
        );
        // On the bottom, mirrored: pad 1 goes to the right.
        let part = drawn
            .resolve_node(&NodeRef::Path("board/parts/U1".into()))
            .unwrap();
        let patch: NodePatch = serde_json::from_value(serde_json::json!({"footprint": {
            "package": "SOT-test", "layer": "B.Cu", "position": {"x": "110", "y": "-105"}}}))
        .unwrap();
        drawn.update_node(part, patch).unwrap();
        let view = drawn.board_view(board).unwrap();
        let one = view
            .anchors
            .iter()
            .find(|a| a.name == "U1.1")
            .unwrap()
            .point;
        assert!(
            (one[0] - 110.95).abs() < 1e-9 && one[2].abs() < 1e-9,
            "{one:?}"
        );
        // Saved and read back, it is kept.
        let saved = serde_json::to_value(&drawn.definition).unwrap();
        assert!(saved["footprints"]["SOT-test"]["content"].is_string());
    }

    /// A matching network: a feed, a 0402 in series, a line out with an
    /// open stub, a fenced ground pour on top and a ground plane below.
    fn matching_network() -> (Project, NodeId) {
        let mut project = Project::new(
            "match".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "6".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        let node =
            |value: serde_json::Value| -> NodeInput { serde_json::from_value(value).unwrap() };
        let board = project
            .create_node(node(serde_json::json!({
                "name": "match", "kind": "board",
                "outline": {"type": "box", "min": {"x": "0", "y": "0"},
                            "max": {"x": "20", "y": "10"}},
                "children": [
                    {"name": "F.Cu", "kind": "board_layer", "material": PEC, "copper": true,
                     "children": [
                        {"name": "RF_IN", "kind": "board_net", "net": "RF_IN", "children": [
                            {"name": "feed", "kind": "copper", "shape": {
                                "type": "path", "width": "1", "ends": "flat",
                                "points": [{"x": "0", "y": "5"}, {"x": "9.6", "y": "5"}]}}
                        ]},
                        {"name": "RF_OUT", "kind": "board_net", "net": "RF_OUT", "children": [
                            {"name": "line", "kind": "copper", "shape": {
                                "type": "path", "width": "1", "ends": "flat",
                                "points": [{"x": "10.4", "y": "5"}, {"x": "20", "y": "5"}]}},
                            {"name": "stub", "kind": "copper", "shape": {
                                "type": "path", "width": "0.8",
                                "points": [{"x": "15", "y": "5"}, {"x": "15", "y": "8"}]}}
                        ]},
                        {"name": "GND", "kind": "board_net", "net": "GND", "children": [
                            {"name": "pour", "kind": "zone", "clearance": "0.4"}
                        ]}
                    ]},
                    {"name": "core", "kind": "board_layer", "material": VACUUM, "thickness": "0.5"},
                    {"name": "B.Cu", "kind": "board_layer", "material": PEC, "copper": true,
                     "children": [
                        {"name": "GND", "kind": "board_net", "net": "GND", "children": [
                            {"name": "plane", "kind": "zone", "clearance": "0.3"}
                        ]}
                    ]},
                    {"name": "vias", "kind": "board_vias", "children": [
                        {"name": "GND", "kind": "board_net", "net": "GND", "children": [
                            {"name": "fence", "kind": "via_fence", "along": "match/F.Cu/RF_IN/feed",
                             "pitch": "2", "offset": "1.6", "drill": "0.3", "size": "0.6",
                             "from": "F.Cu", "to": "B.Cu", "clearance": "0.2"}
                        ]}
                    ]},
                    {"name": "parts", "kind": "board_parts", "children": [
                        {"name": "C1", "kind": "board_part", "footprint": {
                            "package": "0402", "position": {"x": "10", "y": "5"},
                            "layer": "F.Cu", "pads": {"1": "RF_IN", "2": "RF_OUT"}}}
                    ]}
                ]
            })))
            .unwrap();
        (project, board)
    }

    /// The model's clearance warnings, by message.
    fn clearance_warnings(project: &mut Project) -> Vec<String> {
        let model = project.update_model();
        assert!(model.is_valid(), "{:?}", model.issues);
        model
            .warnings
            .iter()
            .filter(|w| matches!(w.code, IssueCode::Clearance | IssueCode::PastOutline))
            .map(|w| w.message.clone())
            .collect()
    }

    #[test]
    fn copper_past_the_outline_is_a_warning_and_copper_up_to_it_none() {
        let (mut project, _) = matching_network();
        let node =
            |value: serde_json::Value| -> NodeInput { serde_json::from_value(value).unwrap() };
        // The feed and the line end flat on the edge; these reach past it.
        for (name, ends) in [("flat", "flat"), ("round", "round")] {
            project
                .create_node(node(serde_json::json!({
                    "name": name, "kind": "copper", "parent": "match/F.Cu/RF_OUT",
                    "shape": {"type": "path", "width": "1", "ends": ends,
                              "points": [{"x": "19", "y": "5"}, {"x": "20.3", "y": "5"}]}
                })))
                .unwrap();
        }
        let model = project.update_model();
        let past: Vec<_> = model
            .warnings
            .iter()
            .filter(|w| w.code == IssueCode::PastOutline)
            .map(|w| w.message.as_str())
            .collect();
        assert_eq!(past.len(), 2, "{past:#?}");
        assert!(
            past.contains(
                &"'match/F.Cu/RF_OUT/flat' of net RF_OUT reaches 0.3 mm past the board's \
                  outline on F.Cu; a made board ends at the outline"
            ),
            "{past:#?}"
        );
        assert!(
            past.iter()
                .any(|w| w.starts_with("'match/F.Cu/RF_OUT/round' of net RF_OUT reaches 0.")),
            "{past:#?}"
        );
    }

    #[test]
    fn a_clean_board_with_zones_fences_and_parts_warns_of_nothing() {
        let (mut project, _) = matching_network();
        assert_eq!(clearance_warnings(&mut project), Vec::<String>::new());
    }

    #[test]
    fn copper_of_two_nets_that_touches_is_a_short_and_closer_copper_a_warning() {
        let (mut project, board) = matching_network();
        let node =
            |value: serde_json::Value| -> NodeInput { serde_json::from_value(value).unwrap() };
        // The feed spans y 4.5 to 5.5: one strip overlaps it, one is 0.1
        // from it, and a via sits on it.
        for (name, y) in [("over", "5.5"), ("near", "5.7")] {
            project
                .create_node(node(serde_json::json!({
                    "name": name, "kind": "copper", "parent": "match/F.Cu/RF_OUT",
                    "shape": {"type": "path", "width": "0.2", "ends": "flat",
                              "points": [{"x": "2", "y": y}, {"x": "4", "y": y}]}
                })))
                .unwrap();
        }
        project
            .create_node(node(serde_json::json!({
                "name": "RF_OUT", "kind": "board_net", "net": "RF_OUT", "parent": "match/vias",
                "children": [{"name": "v", "kind": "via", "drill": "0.3", "size": "0.6",
                              "from": "F.Cu", "to": "B.Cu",
                              "position": {"x": "7", "y": "5"}}]
            })))
            .unwrap();
        let warnings = clearance_warnings(&mut project);
        let has = |text: &str| warnings.iter().any(|w| w.contains(text));
        assert!(
            has(
                "'match/F.Cu/RF_IN/feed' of net RF_IN touches 'match/F.Cu/RF_OUT/over' of net RF_OUT on F.Cu: a short"
            ),
            "{warnings:#?}"
        );
        assert!(
            has(
                "is 0.1 mm from 'match/F.Cu/RF_OUT/near' of net RF_OUT on F.Cu, under the board's clearance of 0.2 mm"
            ),
            "{warnings:#?}"
        );
        assert!(
            has("touches 'match/vias/RF_OUT/v' of net RF_OUT on F.Cu: a short"),
            "{warnings:#?}"
        );
        // The via's pad on B.Cu sits in the ground plane, which keeps clear
        // of it: no short there.
        assert!(!has("on B.Cu"), "{warnings:#?}");
        // A short comes first.
        assert!(warnings[0].contains("a short"), "{warnings:#?}");

        // A clearance under the gap clears that warning; the shorts stay.
        project
            .update_node(
                board,
                NodePatch {
                    clearance: Some(Some("0.05".into())),
                    ..Default::default()
                },
            )
            .unwrap();
        let warnings = clearance_warnings(&mut project);
        assert_eq!(warnings.len(), 2, "{warnings:#?}");
        assert!(warnings.iter().all(|w| w.contains("a short")));
    }

    #[test]
    fn a_kicad_board_takes_no_clearance() {
        let mut project = Project::new(
            "k".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "6".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        let input: NodeInput = serde_json::from_value(serde_json::json!({
            "name": "b", "kind": "board", "source": "x.kicad_pcb", "clearance": "0.2"
        }))
        .unwrap();
        let error = project.create_node(input).unwrap_err().to_string();
        assert!(error.contains("clearance"), "{error}");
    }

    #[test]
    fn a_drawn_board_exported_and_placed_in_kicad_imports_as_the_same_copper() {
        let (mut drawn, board) = matching_network();
        let export = drawn.export_kicad(board).unwrap();
        assert_eq!(export.file_name, "match.kicad_mod");
        let footprint = &export.footprint;
        assert!(
            footprint.contains("(attr smd exclude_from_bom)"),
            "{footprint}"
        );
        assert!(!footprint.contains("Mask"), "no mask opening");
        assert!(footprint.contains("(keepout"));
        assert_eq!(export.symbol.matches("(pin passive").count(), 3);
        assert_eq!(export.parts.len(), 1);
        let part = &export.parts[0];
        assert_eq!(
            (part.reference.as_str(), part.x, part.y),
            ("C1", 10.0, -5.0)
        );
        // KiCad places it: the footprint at (100, 100), each pad on the net
        // its number names, and the part where the list puts it.
        let nets = ["GND", "RF_IN", "RF_OUT"];
        let net = |name: &str| nets.iter().position(|n| *n == name).unwrap() + 1;
        let mut placed = footprint
            .replacen("(layer \"F.Cu\")", "(layer \"F.Cu\") (at 100 100)", 1)
            .replace("\"REF**\"", "\"B1\"");
        let mut at = 0;
        while let Some(k) = placed[at..].find("(pad \"") {
            let start = at + k + 6;
            let end = start + placed[start..].find('"').unwrap();
            let name = placed[start..end].to_owned();
            let layers = end + placed[end..].find("(layers").unwrap();
            let clause = format!("(net {} \"{name}\") ", net(&name));
            placed.insert_str(layers, &clause);
            at = layers + clause.len();
        }
        let kicad = format!(
            r#"(kicad_pcb (version 20241229) (generator "pcbnew")
            (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
            (setup (stackup
                (layer "F.Cu" (type "copper"))
                (layer "dielectric 1" (type "core") (thickness 0.5) (material "FR4") (epsilon_r 4.3))
                (layer "B.Cu" (type "copper"))))
            (net 0 "") (net 1 "GND") (net 2 "RF_IN") (net 3 "RF_OUT")
            (gr_rect (start 100 90) (end 120 100) (layer "Edge.Cuts"))
            {placed}
            (footprint "R_0402" (layer "F.Cu") (at {} {})
                (property "Reference" "C1") (property "Value" "1p")
                (pad "1" smd rect (at -0.51 0) (size 0.54 0.64) (layers "F.Cu" "F.Mask") (net 2 "RF_IN"))
                (pad "2" smd rect (at 0.51 0) (size 0.54 0.64) (layers "F.Cu" "F.Mask") (net 3 "RF_OUT"))))"#,
            100.0 + part.x,
            100.0 + part.y,
        );
        let mut imported = Project::new(
            "imported".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "6".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        imported
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        imported
            .import_board(BoardImport {
                name: "board".into(),
                file_name: "placed.kicad_pcb".into(),
                content: kicad,
                parent: None,
                copper: None,
                parameters: Default::default(),
            })
            .unwrap();
        // The imported board sits where KiCad has it: x + 100, y − 100.
        let sample = |project: &mut Project, dx: f64, dy: f64| {
            let model = project.update_model().clone();
            assert!(model.is_valid(), "{:?}", model.issues);
            let mut inside = Vec::new();
            for i in 0..=200 {
                for j in 0..=100 {
                    let (x, y) = (
                        (dx + 0.013 + 0.1 * i as f64) * 1e-3,
                        (dy + 0.017 + 0.1 * j as f64) * 1e-3,
                    );
                    let solid = |z: f64| {
                        model.geometry.iter().any(|object| {
                            (object.name.contains("hole") || object.name.contains("/vias/"))
                                && object
                                    .outline(Dimension::Three)
                                    .unwrap()
                                    .contains(&Point::new(Some(x), Some(y), Some(z)))
                        })
                    };
                    let sheet = |top: bool| {
                        model.sheets.iter().any(|sheet| {
                            let at = sheet.at.constant().unwrap();
                            (at > 0.0) == top
                                && sheet
                                    .outline(Dimension::Three)
                                    .unwrap()
                                    .contains(&Point::new(Some(x), Some(y), Some(at)))
                        })
                    };
                    inside.push([solid(0.25e-3), sheet(true), sheet(false)]);
                }
            }
            inside
        };
        let (a, b) = (
            sample(&mut drawn, 0.0, 0.0),
            sample(&mut imported, 100.0, -100.0),
        );
        let differ: Vec<usize> = (0..a.len()).filter(|&k| a[k] != b[k]).collect();
        assert!(
            differ.is_empty(),
            "{} of {} points differ, as at x {:.3} y {:.3}: drawn {:?} imported {:?}",
            differ.len(),
            a.len(),
            0.013 + 0.1 * (differ[0] / 101) as f64,
            0.017 + 0.1 * (differ[0] % 101) as f64,
            a[differ[0]],
            b[differ[0]],
        );
        for k in 0..3 {
            assert!(a.iter().any(|p| p[k]), "nothing at {k}");
        }
        // The same nets meet the part's pads.
        let view = imported
            .board_view(
                imported
                    .resolve_node(&NodeRef::Path("board".into()))
                    .unwrap(),
            )
            .unwrap();
        for name in nets {
            assert!(view.nets.iter().any(|n| n == name), "{:?}", view.nets);
        }
    }

    #[test]
    fn a_gap_between_a_boards_pads_is_refused_not_a_crash() {
        let (mut project, _) = matching_network();
        let input: ElementInput = serde_json::from_value(serde_json::json!({
            "name": "C1", "parent": "match/parts/C1", "gap": true,
            "position": {"anchor": {"node": "match", "at": "C1.1"}},
            "end": {"anchor": {"node": "match", "at": "C1.2"}},
            "circuit": {"type": "rlc", "topology": "series", "capacitance": "1"}
        }))
        .unwrap();
        let error = project.create_element(input).unwrap_err().to_string();
        assert!(error.contains("no face of a solid"), "{error}");
    }

    #[test]
    fn an_export_refuses_inner_copper_and_notes_what_it_leaves_out() {
        let (mut project, board) = matching_network();
        let node =
            |value: serde_json::Value| -> NodeInput { serde_json::from_value(value).unwrap() };
        let inner: NodeInput = node(serde_json::json!({
            "name": "In1.Cu", "kind": "board_layer", "material": PEC, "copper": true,
            "parent": board, "index": 2,
            "children": [{"name": "RF_IN", "kind": "board_net", "net": "RF_IN", "children": [
                {"name": "strip", "kind": "copper", "shape": {"type": "path", "width": "0.3",
                    "points": [{"x": "2", "y": "2"}, {"x": "5", "y": "2"}]}}]}]
        }));
        project.create_node(inner).unwrap();
        project
            .create_node(node(serde_json::json!({
                "name": "prepreg", "kind": "board_layer", "material": VACUUM,
                "thickness": "0.2", "parent": board, "index": 3
            })))
            .unwrap();
        let error = project.export_kicad(board).unwrap_err().to_string();
        assert!(error.contains("inner layer"), "{error}");
        // Not a drawn board: refused.
        let core = project
            .resolve_node(&NodeRef::Path("match/core".into()))
            .unwrap();
        assert!(project.export_kicad(core).is_err());
    }

    #[test]
    fn copper_layers_that_touch_are_refused() {
        let (mut project, board) = matching_network();
        let below: NodeInput = serde_json::from_value(serde_json::json!({
            "name": "X.Cu", "kind": "board_layer", "material": PEC, "copper": true, "parent": board
        }))
        .unwrap();
        project.create_node(below).unwrap();
        let error = project.export_kicad(board).unwrap_err().to_string();
        assert!(error.contains("'B.Cu' and 'X.Cu'"), "{error}");
        assert!(error.contains("dielectric layer between"), "{error}");
    }

    #[test]
    fn a_file_read_as_a_block_places_in_3d_and_warns_of_its_band() {
        use crate::data::{
            element::{ElementInput, ElementPort},
            model::IssueCode,
            part_model::BlockReadInput,
        };

        // A matched attenuator's two-port over 1 to 2 GHz.
        let mut content = "! Port 1: in\n! Port 2: out\n# GHz S RI R 50\n".to_owned();
        for f in [1.0, 1.5, 2.0] {
            content += &format!("{f} 0 0 0.5 0 0.5 0 0 0\n");
        }
        let input = BlockReadInput {
            file_name: "pad.s2p".into(),
            content,
            terminals: None,
        };
        let new = |dimension| {
            Project::new(
                "blocks".into(),
                dimension,
                Units::default(),
                Interval::new("1".into(), "3".into()),
            )
            .unwrap()
        };
        // 1D and 2D take one port: a note says so.
        let flat = new(Dimension::Two);
        let notes = flat.read_block(&input).unwrap().notes.join("\n");
        assert!(notes.contains("one-port blocks only"), "{notes}");
        let one = BlockReadInput {
            terminals: Some(vec![2]),
            ..input.clone()
        };
        assert_eq!(flat.read_block(&one).unwrap().fit.ports, 1);
        // In 3D it becomes an element as it is.
        let mut project = new(Dimension::Three);
        let read = project.read_block(&input).unwrap();
        let point = |x: &str, z: &str| Point::new(Some(x.into()), Some("0".into()), Some(z.into()));
        project
            .create_element(ElementInput {
                name: "pad".into(),
                position: point("0", "0"),
                end: Some(point("0", "1")),
                ports: vec![ElementPort {
                    position: point("2", "0"),
                    end: point("2", "1"),
                }],
                circuit: read.circuit,
                model: None,
                state: None,
                placing: Default::default(),
            })
            .unwrap();
        let model = project.update_model();
        let band: Vec<&str> = model
            .warnings
            .iter()
            .filter(|w| w.code == IssueCode::BlockBand)
            .map(|w| w.message.as_str())
            .collect();
        assert_eq!(band.len(), 1, "{:?}", model.warnings);
        assert!(
            band[0].contains("past them the fit is extrapolated"),
            "{}",
            band[0]
        );
        let built = model.elements.iter().find(|e| e.name == "pad").unwrap();
        assert_eq!(built.block_fit.as_ref().unwrap().ports, 2);
    }

    #[test]
    fn multipin_parts_become_multiport_blocks_by_their_models_pads_and_states() {
        use crate::data::{
            board::BoardReimport,
            element::{Circuit, ElementPatch},
            model::IssueCode,
            part_model::{PartModelInput, PartModelPatch, PartStateInput},
        };

        let sample = include_str!("kicad/sample.kicad_pcb");
        let start = sample
            .find("\t(footprint \"Capacitor_SMD:C_0402_1005Metric\"")
            .unwrap();
        let end = start + sample[start..].find("\n\t)\n").unwrap() + 4;
        // A filter like C1, elsewhere, with pads 3 on the line and 4 on GND.
        let mut filter = sample[start..end]
            .replace("(at 120 110 90)", "(at 130 110 90)")
            .replace("\"Reference\" \"C1\"", "\"Reference\" \"FL1\"")
            .replace("\"Value\" \"10pF\"", "\"Value\" \"LFB18\"")
            .replace(
                "\t\t(attr smd)",
                "\t\t(property \"MPN\" \"LFB18\")\n\t\t(attr smd)",
            );
        for (pad, net) in [("3", "2 \"/RF\""), ("4", "1 \"GND\"")] {
            filter = filter.replace(
                "\n\t)\n",
                &format!(
                    "\n\t\t(pad \"{pad}\" smd rect (at 0 {pad} 90) (size 0.3 0.3) (layers \"F.Cu\") \
                     (net {net}))\n\t)\n"
                ),
            );
        }
        let at = sample.rfind(')').unwrap();
        let content = format!("{}{filter}{}", &sample[..at], &sample[at..]);
        let mut project = Project::new(
            "multipins".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "3".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        let imported = project
            .import_board(BoardImport {
                name: "pcb".into(),
                file_name: "filter.kicad_pcb".into(),
                content: content.clone(),
                parent: None,
                copper: None,
                parameters: Default::default(),
            })
            .unwrap();
        let find = |project: &Project| {
            project
                .definition
                .elements
                .iter()
                .find(|(_, e)| e.name() == "FL1")
                .map(|(id, e)| (id, e.clone()))
        };
        // Without a model a multipin part has no element, and no note.
        assert!(find(&project).is_none());
        assert!(
            !imported.notes.join("\n").contains("FL1"),
            "{:?}",
            imported.notes
        );
        // An attenuator's two-port, S₁₁ 0.1 and S₂₁ 0.5, then one with S₂₁
        // 0.3 for a second state.
        let file = |s21: f64| {
            let mut text = "# GHz S RI R 50\n".to_owned();
            for f in [1.0, 2.0, 3.0] {
                text += &format!("{f} 0.1 0 {s21} 0 {s21} 0 0.1 0\n");
            }
            text
        };
        let plain = |pads: Vec<String>| PartModelInput {
            file_name: "lfb18.s2p".into(),
            content: file(0.5),
            pads,
            reference: None,
        };
        // A two-port without pads on a part of four is not placed.
        project.set_part_model("LFB18", plain(Vec::new())).unwrap();
        assert!(find(&project).is_none());
        let info = project
            .set_part_model("LFB18", plain(vec!["1".into(), "3".into()]))
            .unwrap();
        assert_eq!(info.pads, ["1", "3"]);
        // Port 1 from pad 1 and port 2 from pad 3, both to GND's pad 2.
        let (id, element) = find(&project).unwrap();
        let at = |point: &Point<ExprField>| point.anchor.clone().unwrap().at.unwrap();
        assert_eq!(at(element.position()), "FL1.1");
        assert_eq!(at(element.end().unwrap()), "FL1.2");
        assert_eq!(element.ports().len(), 1);
        assert_eq!(at(&element.ports()[0].position), "FL1.3");
        assert_eq!(at(&element.ports()[0].end), "FL1.2");
        assert!(matches!(element.circuit(), Circuit::Touchstone(block) if block.ports == 2));
        let model = project.update_model();
        let built = model.elements.iter().find(|e| e.name == "FL1").unwrap();
        assert_eq!(built.block_fit.as_ref().unwrap().ports, 2);
        assert!(
            !model
                .warnings
                .iter()
                .any(|w| w.code == IssueCode::PartModelUnusable),
            "{:?}",
            model.warnings
        );
        // Pad 4 as the reference instead.
        project
            .update_part_model(
                "LFB18",
                PartModelPatch {
                    reference: Some(Some("4".into())),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(at(find(&project).unwrap().1.end().unwrap()), "FL1.4");
        // A model of one file takes no states; without a model the part
        // has no element.
        let state = |s21: f64| PartStateInput {
            file_name: format!("lfb18_{s21}.s2p"),
            content: file(s21),
        };
        assert!(project.set_part_state(("LFB18", "A"), state(0.5)).is_err());
        project.delete_part_model("LFB18").unwrap();
        assert!(find(&project).is_none());
        // States: the element runs the first until it picks one.
        project.set_part_state(("LFB18", "A"), state(0.5)).unwrap();
        project.set_part_state(("LFB18", "B"), state(0.3)).unwrap();
        let info = project
            .update_part_model(
                "LFB18",
                PartModelPatch {
                    pads: Some(vec!["1".into(), "3".into()]),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(
            info.states
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>(),
            ["A", "B"]
        );
        let (id2, _) = find(&project).unwrap();
        assert_ne!(id, id2);
        let states = |project: &mut Project| -> Vec<String> {
            project
                .update_model()
                .warnings
                .iter()
                .filter(|w| w.code == IssueCode::PartModelState)
                .map(|w| w.message.clone())
                .collect()
        };
        assert!(states(&mut project)[0].contains("its first, 'A'"));
        project
            .update_element(
                id2,
                ElementPatch {
                    state: Some(Some("B".into())),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(states(&mut project).is_empty());
        let model = project.update_model();
        let built = model.elements.iter().find(|e| e.name == "FL1").unwrap();
        let Circuit::Touchstone(block) = &built.circuit else {
            panic!("a block");
        };
        assert_eq!(block.source.as_deref(), Some("lfb18_0.3.s2p"));
        // A re-import keeps the element and its state.
        let node = imported.node;
        project
            .reimport_board(
                node,
                BoardReimport {
                    file_name: "filter.kicad_pcb".into(),
                    content,
                    parameters: None,
                },
            )
            .unwrap();
        let (id3, element) = find(&project).unwrap();
        assert_eq!((id3, element.state()), (id2, Some("B")));
        // Removing state A leaves B first.
        project.delete_part_state("LFB18", "A").unwrap();
        assert_eq!(
            project.definition.part_models["LFB18"].state.as_deref(),
            Some("B")
        );
    }

    #[test]
    fn board_parts_run_as_their_part_models_and_ideal_ones_are_listed() {
        use crate::data::{
            element::Circuit,
            model::{IssueCode, IssueTarget},
            part_model::{Measured, PartModelInput, capacitor, two_port_file},
            setup::{SetupInput, SolverSetup},
            sweep::{Combine, Sweep, SweepValues, SweptParameter},
        };

        const NUMBER: &str = "GRM1555C1H100JA01";
        let sample = include_str!("kicad/sample.kicad_pcb");
        let tagged = sample.replacen(
            "(property \"Value\" \"10pF\"",
            &format!("(property \"MPN\" \"{NUMBER}\")\n\t\t(property \"Value\" \"10pF\""),
            1,
        );
        let mut project = Project::new(
            "models".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "3".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        let board = project
            .import_board(BoardImport {
                name: "pcb".into(),
                file_name: "sample.kicad_pcb".into(),
                content: tagged.clone(),
                parent: None,
                copper: None,
                parameters: crate::data::board::BoardParameters {
                    parts: true,
                    ..Default::default()
                },
            })
            .unwrap()
            .node;
        let c1 = |project: &Project| {
            project
                .definition
                .elements
                .iter()
                .find(|(_, e)| e.name() == "C1")
                .map(|(id, e)| (id, e.model().map(str::to_owned)))
                .unwrap()
        };
        let (c1_id, model) = c1(&project);
        assert_eq!(model.as_deref(), Some(NUMBER));
        let warnings = |project: &mut Project, code: IssueCode| -> Vec<(IssueTarget, String)> {
            project
                .update_model()
                .warnings
                .iter()
                .filter(|w| w.code == code)
                .map(|w| (w.target, w.message.clone()))
                .collect()
        };
        // No model yet: C1 is listed among the board's ideal parts.
        let ideal = warnings(&mut project, IssueCode::IdealParts);
        assert_eq!(ideal.len(), 1);
        assert_eq!(ideal[0].0, IssueTarget::Node { id: board });
        assert!(ideal[0].1.contains("C1"), "{}", ideal[0].1);

        // Its maker's series two-port, 0.5 to 10 GHz.
        let file = two_port_file(
            capacitor(10e-12, 0.4e-9),
            false,
            (1..=20).map(|k| k as f64 * 0.5),
        );
        let info = project
            .set_part_model(
                NUMBER,
                PartModelInput {
                    pads: Vec::new(),
                    reference: None,
                    file_name: format!("{NUMBER}.s2p"),
                    content: file,
                },
            )
            .unwrap();
        assert_eq!(info.measured, Some(Measured::Series));
        assert_eq!(info.elements, vec!["C1".to_owned()]);
        let model = project.update_model().clone();
        let element = model.elements.iter().find(|e| e.id == c1_id).unwrap();
        assert!(matches!(element.circuit, Circuit::Touchstone(_)));
        assert!(element.block_fit.is_some());
        let ideal = warnings(&mut project, IssueCode::IdealParts);
        assert!(ideal.iter().all(|(_, message)| !message.contains("C1")));
        assert!(warnings(&mut project, IssueCode::ModelBand).is_empty());

        // A sweep of pcb_c1 changes nothing in C1 now.
        let setup = project
            .create_setup(SetupInput {
                name: "run".into(),
                setup: SolverSetup::new("fdtd_3d"),
            })
            .unwrap();
        project
            .create_sweep(Sweep {
                name: "c1".into(),
                setup,
                parameters: vec![SweptParameter {
                    parameter: "pcb_c1".into(),
                    values: SweepValues::List {
                        list: vec!["8".into(), "12".into()],
                    },
                }],
                combine: Combine::All,
            })
            .unwrap();
        let ignored = warnings(&mut project, IssueCode::ModelIgnoresValue);
        assert_eq!(ignored.len(), 1);
        assert!(ignored[0].1.contains("sweep 'c1'"), "{}", ignored[0].1);

        // A re-import keeps the model, a file without the field too.
        project
            .reimport_board(
                board,
                BoardReimport {
                    file_name: "sample.kicad_pcb".into(),
                    content: sample.into(),
                    parameters: None,
                },
            )
            .unwrap();
        assert_eq!(c1(&project).1.as_deref(), Some(NUMBER));

        // A model short of the band warns; one measured in shunt is used
        // with a warning.
        let narrow = two_port_file(capacitor(10e-12, 0.4e-9), true, [1.5, 2.0, 2.5].into_iter());
        project
            .set_part_model(
                NUMBER,
                PartModelInput {
                    pads: Vec::new(),
                    reference: None,
                    file_name: "shunt.s2p".into(),
                    content: narrow,
                },
            )
            .unwrap();
        assert_eq!(warnings(&mut project, IssueCode::ModelBand).len(), 1);
        assert_eq!(warnings(&mut project, IssueCode::ShuntModel).len(), 1);

        // Removed, C1 is ideal again.
        project.delete_part_model(NUMBER).unwrap();
        assert!(matches!(
            project.delete_part_model(NUMBER),
            Err(ProjectError::PartModelNotFound(_))
        ));
        let ideal = warnings(&mut project, IssueCode::IdealParts);
        assert!(ideal[0].1.contains("C1"));
        let saved = serde_json::to_value(&project).unwrap();
        assert!(saved.get("part_models").is_none());
    }

    #[test]
    fn board_part_values_are_parameters_and_reimports_keep_their_elements() {
        use crate::data::{
            element::{Circuit, ElementPatch, Topology},
            field::FieldSet,
        };

        const SAMPLE: &str = include_str!("kicad/sample.kicad_pcb");
        let mut project = Project::new(
            "parts".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "3".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        let choice = |parts| crate::data::board::BoardParameters {
            parts,
            ..Default::default()
        };
        let imported = project
            .import_board(BoardImport {
                name: "pcb".into(),
                file_name: "sample.kicad_pcb".into(),
                content: SAMPLE.into(),
                parent: None,
                copper: None,
                parameters: choice(true),
            })
            .unwrap();
        let board = imported.node;
        let farad = project.definition.units.si_factor(Quantity::Capacitance);
        let parameter = |project: &Project, name: &str| {
            project.parameters().into_iter().find(|p| p.name == name)
        };
        let element = |project: &Project, name: &str| {
            project
                .definition
                .elements
                .iter()
                .find(|(_, e)| e.name() == name)
                .map(|(id, e)| {
                    let circuit = e.circuit().clone().map(&mut |_, f: ExprField| {
                        f.source(&project.definition.expressions).to_owned()
                    });
                    (id, circuit)
                })
        };
        let rlc = |circuit: &Circuit<String>| match circuit {
            Circuit::Rlc {
                topology,
                resistance,
                inductance,
                capacitance,
            } => (
                *topology,
                resistance.clone(),
                inductance.clone(),
                capacitance.clone(),
            ),
            _ => panic!("an RLC"),
        };
        // C1's 10 pF in pcb_c1; R1, 0 Ω, a plain 1 mΩ.
        let (c1, circuit) = element(&project, "C1").unwrap();
        assert_eq!(rlc(&circuit).3.as_deref(), Some("pcb_c1"));
        let value: Real = parameter(&project, "pcb_c1")
            .unwrap()
            .expression
            .parse()
            .unwrap();
        assert!((value * farad - 10e-12).abs() < 1e-24);
        assert_eq!(
            rlc(&element(&project, "R1").unwrap().1).1.as_deref(),
            Some("0.001")
        );
        assert!(parameter(&project, "pcb_r1").is_none());

        // An ESR in parallel stays through a re-import, the element the
        // same; the value follows the file.
        project
            .update_element(
                c1,
                ElementPatch {
                    circuit: Some(Circuit::Rlc {
                        topology: Topology::Parallel,
                        resistance: Some("0.1".into()),
                        inductance: None,
                        capacitance: Some("pcb_c1".into()),
                    }),
                    ..Default::default()
                },
            )
            .unwrap();
        let reimport = |project: &mut Project, content: &str, parts: Option<bool>| {
            project
                .reimport_board(
                    board,
                    BoardReimport {
                        file_name: "sample.kicad_pcb".into(),
                        content: content.into(),
                        parameters: parts.map(choice),
                    },
                )
                .unwrap()
                .notes
        };
        let changed = SAMPLE.replace("\"10pF\"", "\"22pF\"");
        reimport(&mut project, &changed, None);
        let (again, circuit) = element(&project, "C1").unwrap();
        assert_eq!(again, c1);
        assert_eq!(
            rlc(&circuit),
            (
                Topology::Parallel,
                Some("0.1".into()),
                None,
                Some("pcb_c1".into())
            )
        );
        let value: Real = parameter(&project, "pcb_c1")
            .unwrap()
            .expression
            .parse()
            .unwrap();
        assert!((value * farad - 22e-12).abs() < 1e-24);
        assert!(project.update_model().is_valid());

        // An expression of one's own stays, noted.
        let id = parameter(&project, "pcb_c1").unwrap().id;
        project
            .update_parameter(
                id,
                ParameterUpdate {
                    expression: Some("2 * 11".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        let notes = reimport(&mut project, SAMPLE, None);
        assert_eq!(parameter(&project, "pcb_c1").unwrap().expression, "2 * 11");
        assert!(notes.iter().any(|n| n.contains("pcb_c1")), "{notes:?}");

        // Without part values: a number, and the parameter gone.
        reimport(&mut project, SAMPLE, Some(false));
        let (again, circuit) = element(&project, "C1").unwrap();
        assert_eq!(again, c1);
        let value: Real = rlc(&circuit).3.unwrap().parse().unwrap();
        assert!((value * farad - 10e-12).abs() < 1e-24);
        assert!(parameter(&project, "pcb_c1").is_none());

        // Now an inductor: made again; a value that doesn't read: gone.
        let notes = reimport(
            &mut project,
            &SAMPLE.replace("\"10pF\"", "\"3nH\""),
            Some(true),
        );
        assert!(notes.iter().any(|n| n.contains("made again")), "{notes:?}");
        let (_, circuit) = element(&project, "C1").unwrap();
        assert_eq!(rlc(&circuit).2.as_deref(), Some("pcb_c1"));
        let notes = reimport(
            &mut project,
            &SAMPLE.replace("\"10pF\"", "\"TBD\""),
            Some(true),
        );
        assert!(
            notes
                .iter()
                .any(|n| n.contains("C1: value 'TBD' doesn't read as a capacitance")),
            "{notes:?}"
        );
        assert!(element(&project, "C1").is_none());
        assert!(parameter(&project, "pcb_c1").is_none());
        assert!(project.update_model().is_valid());
    }

    #[test]
    fn boards_import_model_anchor_and_reimport() {
        use crate::data::board::{BoardImport, BoardReimport};

        const SAMPLE: &str = include_str!("kicad/sample.kicad_pcb");
        let mut project = Project::new(
            "board".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "3".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        let p =
            |x: &str, y: &str, z: &str| Point::new(Some(x.into()), Some(y.into()), Some(z.into()));
        project
            .create_node(NodeInput::object(
                "space",
                VACUUM,
                Shape::Box {
                    min: p("90", "-140", "-10"),
                    max: p("150", "-90", "10"),
                    bevels: Vec::new(),
                },
            ))
            .unwrap();
        let imported = project
            .import_board(BoardImport {
                name: "pcb".into(),
                file_name: "sample.kicad_pcb".into(),
                content: SAMPLE.into(),
                parent: None,
                copper: None,
                parameters: crate::data::board::BoardParameters {
                    thickness: true,
                    copper: true,
                    dielectric: true,
                    parts: false,
                },
            })
            .unwrap();
        let board = imported.node;
        // C1 and R1 (0 Ω, so noted) become elements between their pads.
        assert!(
            imported.notes.iter().any(|note| note.contains("R1")),
            "{:?}",
            imported.notes
        );
        assert_eq!(project.definition.elements.iter().count(), 2);
        let path = |project: &Project, id: NodeId| project.definition.geometry.path(id);
        let parent_of = |project: &Project, name: &str| {
            let (_, element) = project
                .definition
                .elements
                .iter()
                .find(|(_, e)| e.name() == name)
                .unwrap();
            match element.placing().parent {
                Some(NodeRef::Id(parent)) => path(project, parent),
                _ => panic!("{name} has no parent"),
            }
        };
        assert_eq!(parent_of(&project, "C1"), "pcb/parts/C1");
        assert_eq!(project.definition.boards.len(), 1);
        assert!(
            project
                .definition
                .materials
                .iter()
                .any(|(_, material)| material.name() == "FR4")
        );

        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        let names: Vec<&str> = model.geometry.iter().map(|o| o.name.as_str()).collect();
        assert!(names.contains(&"pcb/dielectric 1"), "{names:?}");
        assert_eq!(model.geometry.len(), 1 + 1 + 2);
        assert!(model.sheets.iter().all(|sheet| sheet.id == board));
        assert!(
            model
                .sheets
                .iter()
                .any(|sheet| sheet.name == "pcb/B.Cu/GND/zone 1")
        );
        let c1 = model.elements.iter().find(|e| e.name == "C1").unwrap();
        let x = c1
            .position
            .x
            .as_ref()
            .and_then(ExpressionValue::constant)
            .unwrap();
        let z = c1
            .position
            .z
            .as_ref()
            .and_then(ExpressionValue::constant)
            .unwrap();
        assert!((x - 0.120).abs() < 1e-12 && (z - 1.6e-3).abs() < 1e-12);

        // The stackup as parameters: a thinner core moves C1 down.
        let parameter = |project: &Project, name: &str| {
            project
                .parameters()
                .into_iter()
                .find(|p| p.name == name)
                .unwrap_or_else(|| panic!("no parameter {name}"))
        };
        assert_eq!(parameter(&project, "pcb_h_dielectric_1").expression, "1.6");
        assert_eq!(parameter(&project, "pcb_t_f_cu").expression, "0.035");
        assert_eq!(parameter(&project, "pcb_er_fr4").expression, "4.3");
        assert_eq!(parameter(&project, "pcb_tand_fr4").expression, "0.02");
        let set = |project: &mut Project, name: &str, expression: &str| {
            let id = parameter(project, name).id;
            project
                .update_parameter(
                    id,
                    ParameterUpdate {
                        expression: Some(expression.into()),
                        ..Default::default()
                    },
                )
                .unwrap();
        };
        set(&mut project, "pcb_h_dielectric_1", "1");
        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        let c1 = model.elements.iter().find(|e| e.name == "C1").unwrap();
        let z = c1.position.z.as_ref().and_then(ExpressionValue::constant);
        assert!((z.unwrap() - 1e-3).abs() < 1e-12);
        set(&mut project, "pcb_h_dielectric_1", "1.6");
        set(&mut project, "pcb_er_fr4", "4 + 0.3");

        // A disabled part takes its element out.
        let part = |project: &Project, reference: &str| {
            let geometry = &project.definition.geometry;
            geometry
                .ids()
                .into_iter()
                .find(|&id| geometry.path(id) == format!("pcb/parts/{reference}"))
        };
        let c1 = part(&project, "C1").unwrap();
        let enable = |project: &mut Project, id, enabled| {
            project
                .update_node(
                    id,
                    NodePatch {
                        enabled: Some(enabled),
                        ..Default::default()
                    },
                )
                .unwrap()
        };
        enable(&mut project, c1, false);
        let model = project.update_model().clone();
        assert!(model.elements.iter().all(|e| e.name != "C1"));
        enable(&mut project, c1, true);

        // Leaving out the ground net and moving the board.
        project.set_tag_enabled("net:GND", false).unwrap();
        project
            .update_node(
                board,
                NodePatch {
                    transform: Some(crate::data::transform::Transform {
                        translate: Some(p("0", "0", "1")),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .unwrap();
        let model = project.update_model().clone();
        assert!(
            model
                .sheets
                .iter()
                .all(|sheet| !sheet.name.contains("/GND/"))
        );
        let c1 = model.elements.iter().find(|e| e.name == "C1").unwrap();
        let z = c1
            .position
            .z
            .as_ref()
            .and_then(ExpressionValue::constant)
            .unwrap();
        assert!((z - 2.6e-3).abs() < 1e-12);

        // A board with C1 gone and a thicker core: settings stay, C1 goes,
        // the old file with it.
        let changed = SAMPLE
            .replace("(thickness 1.6)", "(thickness 0.8)")
            .replace("\"C1\"", "\"C9\"");
        let again = project
            .reimport_board(
                board,
                BoardReimport {
                    file_name: "sample.kicad_pcb".into(),
                    content: changed.clone(),
                    parameters: None,
                },
            )
            .unwrap();
        assert_eq!(again.node, board);
        // A plain number follows the file; an expression stays, noted.
        assert_eq!(parameter(&project, "pcb_h_dielectric_1").expression, "0.8");
        assert_eq!(parameter(&project, "pcb_er_fr4").expression, "4 + 0.3");
        assert!(
            again.notes.iter().any(|note| note.contains("pcb_er_fr4")),
            "{:?}",
            again.notes
        );
        // Copper and dielectric parameters removed: the file's values.
        let has =
            |project: &Project, name: &str| project.parameters().iter().any(|p| p.name == name);
        let reimport = |project: &mut Project, thickness, copper, dielectric| {
            project
                .reimport_board(
                    board,
                    BoardReimport {
                        file_name: "sample.kicad_pcb".into(),
                        content: changed.clone(),
                        parameters: Some(crate::data::board::BoardParameters {
                            thickness,
                            copper,
                            dielectric,
                            parts: false,
                        }),
                    },
                )
                .unwrap()
        };
        reimport(&mut project, true, false, false);
        assert!(has(&project, "pcb_h_dielectric_1"));
        for gone in ["pcb_t_f_cu", "pcb_t_b_cu", "pcb_er_fr4", "pcb_tand_fr4"] {
            assert!(!has(&project, gone), "{gone}");
        }
        assert!(project.update_model().is_valid());
        // And added back.
        reimport(&mut project, true, true, true);
        for back in ["pcb_t_f_cu", "pcb_er_fr4", "pcb_tand_fr4"] {
            assert!(has(&project, back), "{back}");
        }
        assert_eq!(parameter(&project, "pcb_er_fr4").expression, "4.3");
        assert!(project.update_model().is_valid());

        let saved = |project: &Project| serde_json::to_value(project).unwrap()["boards"].clone();
        assert_eq!(
            saved(&project).as_object().map(|boards| boards.len()),
            Some(1)
        );
        let names: Vec<String> = project
            .definition
            .elements
            .iter()
            .map(|(_, e)| e.name().to_owned())
            .collect();
        assert!(names.contains(&"C9".to_owned()) && !names.contains(&"C1".to_owned()));
        assert_eq!(parent_of(&project, "C9"), "pcb/parts/C9");
        assert!(part(&project, "C1").is_none());
        assert!(
            again.notes.iter().any(|note| note.contains("pcb/parts/C1")),
            "{:?}",
            again.notes
        );
        // The ground net's nodes stay disabled.
        let ground = project.definition.geometry.tagged("net:GND");
        assert!(!ground.is_empty());
        assert!(
            ground
                .iter()
                .all(|&id| { !project.definition.geometry.get(id).unwrap().enabled() })
        );
        let model = project.update_model().clone();
        let c9 = model.elements.iter().find(|e| e.name == "C9").unwrap();
        let z = c9
            .position
            .z
            .as_ref()
            .and_then(ExpressionValue::constant)
            .unwrap();
        assert!((z - 1.8e-3).abs() < 1e-12);

        // A pad that is not there; a board in 2D.
        let error = project
            .create_element(ElementInput {
                state: None,
                ports: Vec::new(),
                model: None,
                name: "bad".into(),
                position: Point {
                    anchor: Some(Anchor {
                        node: NodeRef::Id(board),
                        at: Some("J7.1".into()),
                    }),
                    x: None,
                    y: None,
                    z: None,
                },
                end: None,
                circuit: crate::data::element::Circuit::Rlc {
                    topology: crate::data::element::Topology::Series,
                    resistance: Some("50".into()),
                    inductance: None,
                    capacitance: None,
                },
                placing: Default::default(),
            })
            .unwrap_err();
        assert!(error.to_string().contains("no pad 'J7.1'"), "{error}");
        let mut flat = project_2d();
        assert!(
            flat.import_board(BoardImport {
                name: "pcb".into(),
                file_name: "sample.kicad_pcb".into(),
                content: SAMPLE.into(),
                parent: None,
                copper: None,
                parameters: Default::default(),
            })
            .is_err()
        );
        assert!(flat.definition.boards.is_empty());

        // Deleting the board takes its elements; its file is not saved.
        project.delete_node(board, true).unwrap();
        assert!(saved(&project).is_null());
        assert_eq!(project.definition.elements.iter().count(), 0);
    }

    #[test]
    fn copy_indices_grade_copies_in_the_model() {
        use crate::data::{anchors::Placing, copies::LatticeStep, node::NodeKind};

        let mut project = project_2d();
        let xz = |x: &str, z: &str| Point::xz(x.to_owned(), z.to_owned());
        // Three bars along x, each 1 mm wider than the last, and a load on
        // each whose resistance grows with it.
        let row = project
            .create_node(
                NodeInput::new(
                    "row",
                    NodeKind::Array {
                        cells: None,
                        steps: vec![LatticeStep {
                            count: "3".into(),
                            step: Point::new(Some("10".into()), None, None),
                        }],
                    },
                )
                .with_children(vec![NodeInput::object(
                    "bar",
                    PEC,
                    Shape::rectangle(("0", "0"), ("1 + $i", "1")),
                )]),
            )
            .unwrap();
        let bar = project.resolve_node(&"row/bar".into()).unwrap();
        project
            .create_element(ElementInput {
                state: None,
                ports: Vec::new(),
                model: None,
                placing: Placing {
                    parent: Some(row.into()),
                    ..Placing::default()
                },
                name: "load".into(),
                position: xz("0.5", "0.5"),
                end: None,
                circuit: Circuit::resistor("50 + 10 * $i"),
            })
            .unwrap();
        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        assert!(model.warnings.is_empty(), "{:?}", model.warnings);
        assert!(model.copies[0].pattern);
        let at = |project: &Project, x: Real, z: Real| project.content_at(Point::xz(x, z)).node;
        assert_eq!(at(&project, 22.5, 0.5), Some(bar));
        assert_eq!(at(&project, 12.5, 0.5), None);
        let third = &model.elements[2];
        assert_eq!(third.name, "load[2]");
        assert_eq!(third.indices.i, 2);
        let Circuit::Rlc { resistance, .. } = &third.circuit else {
            panic!("an RLC load");
        };
        assert_eq!(resistance.as_ref().and_then(|r| r.constant()), Some(70.0));

        // The editor gives each copy's fields for drawing.
        let graded = project.graded_copies();
        assert_eq!(graded.len(), 1);
        assert_eq!(graded[0].id, bar);
        assert_eq!(graded[0].copies.len(), 3);
        assert_eq!(graded[0].copies[2].index, vec![vec![2]]);

        // $n where no mirror, polar or symmetric node sets it is 0, with a
        // warning; a copy node's own fields may not use the indices.
        project
            .create_node(NodeInput::object(
                "lone",
                PEC,
                Shape::rectangle(("40", "0"), ("41 + $n", "1")),
            ))
            .unwrap();
        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        assert!(
            model
                .warnings
                .iter()
                .any(|w| w.code == IssueCode::InvalidReference && w.message.contains("$n")),
            "{:?}",
            model.warnings
        );
        let refused = project.update_node(
            row,
            NodePatch {
                steps: Some(vec![LatticeStep {
                    count: "3".into(),
                    step: Point::new(Some("10 + $i".into()), None, None),
                }]),
                ..Default::default()
            },
        );
        assert!(refused.is_err());
    }

    #[test]
    fn cells_meeting_at_a_corner_are_joined_or_separated() {
        use crate::data::{
            copies::{Cells, CornerKind, Corners, LatticeStep},
            node::NodeKind,
        };

        let mut project = project_2d();
        let step = |x: Option<&str>, z: Option<&str>| LatticeStep {
            count: "2".into(),
            step: Point::new(x.map(Into::into), None, z.map(Into::into)),
        };
        let cells = |kind: Option<CornerKind>| Cells {
            mask: None,
            states: Some("1 - 2 * fract(($i + $j) / 2)".into()),
            absent: true,
            corners: kind.map(|kind| Corners {
                kind,
                width: "0.2".into(),
            }),
        };
        // Cells (0, 0) and (1, 1): squares meeting at (1, 1) mm.
        let grid = project
            .create_node(
                NodeInput::new(
                    "grid",
                    NodeKind::Array {
                        steps: vec![step(Some("1"), None), step(None, Some("1"))],
                        cells: Some(cells(None)),
                    },
                )
                .with_children(vec![NodeInput::object(
                    "pixel",
                    PEC,
                    Shape::rectangle(("0", "0"), ("1", "1")),
                )]),
            )
            .unwrap();
        let pixel = project.resolve_node(&"grid/pixel".into()).unwrap();
        let at = |project: &mut Project, x: Real, z: Real| {
            project.update_model();
            project.content_at(Point::xz(x, z)).node
        };
        assert_eq!(at(&mut project, 0.95, 0.95), Some(pixel));
        assert_eq!(at(&mut project, 1.05, 0.95), None);
        for (kind, bridged, corner) in [
            (CornerKind::Join, Some(pixel), Some(pixel)),
            (CornerKind::Separate, None, None),
        ] {
            project
                .update_node(
                    grid,
                    NodePatch {
                        cells: Some(Some(cells(Some(kind)))),
                        ..Default::default()
                    },
                )
                .unwrap();
            assert!(project.update_model().is_valid());
            assert_eq!(at(&mut project, 1.05, 0.95), bridged, "{kind:?}");
            assert_eq!(at(&mut project, 0.95, 0.95), corner, "{kind:?}");
            assert_eq!(at(&mut project, 0.5, 0.5), Some(pixel), "{kind:?}");
            // The fixed mesh holds the box's faces at every inner face,
            // whichever cells meet there.
            let planes = &project.update_model().mask_planes;
            let expected = [0.0, 0.9e-3, 1e-3, 1.1e-3, 2e-3];
            for (along, axis) in [(&planes.x, "x"), (&planes.z, "z")] {
                assert_eq!(along.len(), expected.len(), "{kind:?} {axis}: {along:?}");
                for (got, want) in along.iter().zip(expected) {
                    assert!((got - want).abs() < 1e-12, "{kind:?} {axis}: {along:?}");
                }
            }
        }
    }

    #[test]
    fn masks_leave_out_copies_and_set_their_states() {
        use crate::data::{
            anchors::Placing,
            copies::{Cells, LatticeStep},
            mask::{Mask, MaskPatch, Symmetry},
            node::NodeKind,
        };

        let mut project = project_2d();
        let xz = |x: &str, z: &str| Point::xz(x.to_owned(), z.to_owned());
        // A 3 × 2 grid of 1 mm cells, 2 mm apart, whose states make each
        // cell taller and grade its load.
        let mask = project
            .create_mask(Mask {
                name: "pixels".into(),
                size: vec![3, 2],
                levels: 3,
                symmetry: Symmetry::None,
                value: "102 012".into(),
            })
            .unwrap();
        assert_eq!(project.mask(mask).unwrap().mask.value, "102012");
        let step = |x: Option<&str>, z: Option<&str>| LatticeStep {
            count: if x.is_some() { "3" } else { "2" }.into(),
            step: Point::new(x.map(Into::into), None, z.map(Into::into)),
        };
        let grid = project
            .create_node(
                NodeInput::new(
                    "grid",
                    NodeKind::Array {
                        steps: vec![step(Some("2"), None), step(None, Some("2"))],
                        cells: Some(Cells {
                            mask: Some("pixels".into()),
                            states: None,
                            absent: true,
                            corners: None,
                        }),
                    },
                )
                .with_children(vec![NodeInput::object(
                    "pixel",
                    PEC,
                    Shape::rectangle(("0", "0"), ("1", "0.5 * $m")),
                )]),
            )
            .unwrap();
        project
            .create_element(ElementInput {
                state: None,
                ports: Vec::new(),
                model: None,
                placing: Placing {
                    parent: Some(grid.into()),
                    ..Placing::default()
                },
                name: "load".into(),
                position: xz("0.5", "0.1"),
                end: None,
                circuit: Circuit::resistor("10 * $m"),
            })
            .unwrap();
        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        assert!(model.warnings.is_empty(), "{:?}", model.warnings);
        let copies = &model.copies[0];
        assert!(copies.pattern);
        let listed: Vec<_> = copies
            .copies
            .iter()
            .map(|copy| (copy.index.clone(), copy.state))
            .collect();
        assert_eq!(
            listed,
            [
                (vec![0, 0], 1),
                (vec![1, 1], 1),
                (vec![2, 0], 2),
                (vec![2, 1], 2)
            ]
        );
        let names: Vec<_> = model.elements.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["load[0,0]", "load[1,1]", "load[2,0]", "load[2,1]"]);
        let Circuit::Rlc { resistance, .. } = &model.elements[2].circuit else {
            panic!("an RLC load");
        };
        assert_eq!(resistance.as_ref().and_then(|r| r.constant()), Some(20.0));
        let pixel = project.resolve_node(&"grid/pixel".into()).unwrap();
        let at = |project: &Project, x: Real, z: Real| project.content_at(Point::xz(x, z)).node;
        // Cell (2, 0) is in state 2: 1 mm tall; cell (1, 0) is left out.
        assert_eq!(at(&project, 4.5, 0.9), Some(pixel));
        assert_eq!(at(&project, 2.5, 0.2), None);
        assert_eq!(project.graded_copies()[0].copies.len(), 4);
        // The mesh sees every cell, at its top state's 1 mm height.
        let planes = &model.mask_planes;
        assert_eq!(planes.x, [0.0, 1e-3, 2e-3, 3e-3, 4e-3, 5e-3]);
        assert_eq!(planes.z, [0.0, 1e-3, 2e-3, 3e-3]);

        // Masks and parameters share names; a mask in use stays.
        assert!(
            project
                .create_parameter("pixels".into(), String::new(), "1".into())
                .is_err()
        );
        assert!(matches!(
            project.delete_mask(mask),
            Err(ProjectError::InUse { .. })
        ));
        // A rename follows into the array.
        project
            .update_mask(
                mask,
                MaskPatch {
                    name: Some("cells".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(project.node(grid).unwrap().kind.mask(), Some("cells"));

        // A job's values set the mask, as a sweep's point does.
        let mut spec = crate::jobs::JobSpec {
            project: serde_json::from_value(serde_json::to_value(&project).unwrap()).unwrap(),
            setup: SetupId(0),
            project_id: None,
            excitations: None,
            part_of: None,
            band: None,
            values: Some(vec![crate::jobs::ParameterValue {
                parameter: "cells".into(),
                value: "111 111".into(),
            }]),
            mesh_lines: None,
            priority: 0,
        };
        assert_eq!(spec.build_model().copies[0].copies.len(), 6);
        spec.values.as_mut().unwrap()[0].value = "11".into();
        assert!(spec.project().is_err());

        // Without a mask, states from the indices: a checkerboard.
        project
            .update_node(
                grid,
                NodePatch {
                    cells: Some(Some(Cells {
                        mask: None,
                        states: Some("2 * fract(($i + $j) / 2)".into()),
                        absent: true,
                        corners: None,
                    })),
                    ..Default::default()
                },
            )
            .unwrap();
        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        assert_eq!(model.copies[0].copies.len(), 3);
        // A mask whose size is not the array's is an issue.
        project
            .update_node(
                grid,
                NodePatch {
                    cells: Some(Some(Cells {
                        mask: Some("cells".into()),
                        states: None,
                        absent: false,
                        corners: None,
                    })),
                    steps: Some(vec![step(Some("2"), None)]),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(!project.update_model().is_valid());
    }

    #[test]
    fn copy_nodes_copy_objects_as_one_union_and_elements_by_name() {
        use crate::data::{
            anchors::Placing,
            copies::{LatticeStep, PointGroup},
            node::NodeKind,
        };

        let mut project = project_2d();
        let xz = |x: &str, z: &str| Point::xz(x.to_owned(), z.to_owned());
        // An arm right of (5, 5), and its C4v copies about y there.
        let cell = project
            .create_node(
                NodeInput::new(
                    "cell",
                    NodeKind::Symmetric {
                        group: PointGroup::C4v,
                        axis: None,
                        origin: Some(xz("5", "5")),
                    },
                )
                .with_children(vec![NodeInput::object(
                    "arm",
                    PEC,
                    Shape::rectangle(("6", "4.8"), ("8", "5.6")),
                )]),
            )
            .unwrap();
        let arm = project.resolve_node(&"cell/arm".into()).unwrap();
        project
            .create_element(ElementInput {
                state: None,
                ports: Vec::new(),
                model: None,
                placing: Placing {
                    parent: Some(cell.into()),
                    ..Placing::default()
                },
                name: "load".into(),
                position: xz("7", "5.2"),
                end: None,
                circuit: Circuit::resistor("50"),
            })
            .unwrap();
        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        assert_eq!(model.geometry.len(), 1);
        assert_eq!(model.geometry[0].body.leaves().len(), 8);
        assert_eq!(model.copies.len(), 1);
        assert_eq!(model.copies[0].group, Some(PointGroup::C4v));
        assert_eq!(model.copies[0].copies.len(), 8);
        let at = |project: &Project, x: Real, z: Real| project.content_at(Point::xz(x, z)).node;
        // Turned a quarter, from +x towards +z, and mirrored across z = 5.
        assert_eq!(at(&project, 7.0, 5.4), Some(arm));
        assert_eq!(at(&project, 4.6, 7.0), Some(arm));
        assert_eq!(at(&project, 7.0, 4.6), Some(arm));
        assert_eq!(at(&project, 7.0, 6.0), None);
        let loads: Vec<_> = model.elements.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(loads.len(), 8);
        assert_eq!(loads[0], "load[0]");
        assert_eq!(loads[7], "load[7]");
        let second = &model.elements[1].position;
        assert_eq!(
            (
                second.x.as_ref().unwrap().constant(),
                second.z.as_ref().unwrap().constant()
            ),
            (Some(4.8e-3), Some(7e-3))
        );

        // Arrays step on a lattice; nested in one, the cell's loads take
        // both places in their names.
        let row = project
            .create_node(NodeInput::new(
                "row",
                NodeKind::Array {
                    cells: None,
                    steps: vec![LatticeStep {
                        count: "3".into(),
                        step: Point::new(Some("10".into()), None, None),
                    }],
                },
            ))
            .unwrap();
        project
            .update_node(
                cell,
                NodePatch {
                    parent: Some(Some(row.into())),
                    ..Default::default()
                },
            )
            .unwrap();
        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        assert_eq!(model.geometry[0].body.leaves().len(), 24);
        assert_eq!(model.elements.len(), 24);
        assert_eq!(model.elements[9].name, "load[1][1]");
        assert_eq!(model.elements[9].index, vec![1, 1]);
        assert_eq!(at(&project, 27.0, 5.4), Some(arm));

        // Counts must be whole; fields of other kinds are refused.
        project
            .update_node(
                row,
                NodePatch {
                    steps: Some(vec![LatticeStep {
                        count: "2.5".into(),
                        step: Point::new(Some("10".into()), None, None),
                    }]),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(
            issue_codes(&mut project),
            [(IssueTarget::Node { id: row }, IssueCode::OutOfRange)]
        );
        assert!(matches!(
            project.update_node(
                row,
                NodePatch {
                    count: Some("2".into()),
                    ..Default::default()
                }
            ),
            Err(ProjectError::InvalidNode(_))
        ));
        assert!(matches!(
            project.create_node(NodeInput::new(
                "about z",
                NodeKind::Polar {
                    axis: Some(Axis::Z),
                    origin: None,
                    count: "3".into(),
                }
            )),
            Err(ProjectError::DimensionMismatch(_))
        ));
    }

    #[test]
    fn geometry_edits_apply_all_or_none_and_name_nodes_by_path() {
        use crate::data::node::{GeometryEdit, Operation};

        let mut project = project_2d();
        let square =
            |name: &str| NodeInput::object(name, VACUUM, Shape::rectangle(("0", "0"), ("1", "1")));
        let edits = vec![
            GeometryEdit::Create {
                node: Box::new(NodeInput::group("cell")),
            },
            GeometryEdit::Create {
                node: Box::new(square("patch").in_parent("cell")),
            },
            GeometryEdit::Create {
                node: Box::new(
                    NodeInput::boolean(
                        "slot",
                        Operation::Intersect,
                        PEC,
                        vec![square_operand("a"), square_operand("b")],
                    )
                    .in_parent("cell"),
                ),
            },
            GeometryEdit::Update {
                node: "cell/patch".into(),
                patch: Box::new(NodePatch {
                    name: Some("arm".into()),
                    index: Some(9),
                    ..Default::default()
                }),
            },
        ];
        // A dry run changes nothing and reports the model it would give.
        let revision = project.revision();
        let (ids, model) = project.try_geometry_edits(edits.clone()).unwrap();
        assert_eq!(project.revision(), revision);
        assert!(project.geometry().is_empty());
        assert_eq!(ids.len(), 4);
        assert!(model.is_valid(), "{:?}", model.issues);
        assert_eq!(model.geometry.len(), 2);

        let ids = project.edit_geometry(edits).unwrap();
        assert_eq!(project.revision(), revision + 1);
        let arm = project.resolve_node(&"cell/arm".into()).unwrap();
        assert_eq!(ids[3], arm);
        assert_eq!(project.node(arm).unwrap().index, 1);
        let tree = project.geometry_tree();
        assert_eq!(tree.len(), 1);
        let names: Vec<_> = tree[0]
            .children
            .iter()
            .map(|child| child.node.path.as_str())
            .collect();
        assert_eq!(names, ["cell/slot", "cell/arm"]);

        // A failing edit undoes the batch, and says which edit failed.
        let error = project
            .edit_geometry(vec![
                GeometryEdit::Delete {
                    node: "cell/arm".into(),
                    with_contents: false,
                },
                GeometryEdit::Delete {
                    node: "cell".into(),
                    with_contents: false,
                },
            ])
            .unwrap_err();
        assert!(error.to_string().starts_with("edit 1: "), "{error}");
        assert!(project.node(arm).is_some());
        project.delete_node(ids[0], true).unwrap();
        assert!(project.geometry().is_empty());
    }

    fn square_operand(name: &str) -> NodeInput {
        NodeInput::operand(name, Shape::rectangle(("0", "0"), ("1", "1")))
    }

    #[test]
    fn two_dimensional_domains_have_x_faces_and_pad_them() {
        let mut project = project_2d();
        let domain = project.domain();
        assert_eq!(domain.dimension, Dimension::Two);
        assert_eq!(
            domain.boundaries,
            Faces::all(Dimension::Two, Boundary::Open)
        );
        assert!(domain.padding.x_min.is_some() && domain.padding.x_max.is_some());

        project
            .create_object(ObjectInput::new(
                "disk",
                VACUUM,
                Shape::Circle {
                    center: Point::xz("1".into(), "2".into()),
                    radius: "1".into(),
                },
            ))
            .unwrap();
        project
            .update_domain(DomainPatch {
                padding: Some(Faces {
                    y_min: None,
                    y_max: None,
                    x_min: Some("1".into()),
                    x_max: Some("2".into()),
                    z_min: "3".into(),
                    z_max: "4".into(),
                }),
                ..Default::default()
            })
            .unwrap();
        let model = project.update_model();
        assert!(model.is_valid(), "{:?}", model.issues);
        let extent = model.domain.extent.clone().unwrap();
        let along = |axis| extent.along(axis).map(|range| (range.start, range.end));
        let (x, z) = (along(Axis::X).unwrap(), along(Axis::Z).unwrap());
        assert!((x.0 + 1e-3).abs() < 1e-12 && (x.1 - 4e-3).abs() < 1e-12);
        assert!((z.0 + 2e-3).abs() < 1e-12 && (z.1 - 7e-3).abs() < 1e-12);

        // Padding without the x faces is refused; 1D refuses x faces.
        let error = project
            .update_domain(DomainPatch {
                padding: Some(Faces::both("1".into())),
                ..Default::default()
            })
            .unwrap_err();
        assert_eq!(error.to_string(), "padding needs x_min and x_max");
        let mut flat = super::tests::project();
        let error = flat
            .update_domain(DomainPatch {
                boundaries: Some(Faces::all(Dimension::Two, Boundary::Open)),
                ..Default::default()
            })
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "boundaries gives x faces, which 1D projects do not have"
        );

        // A periodic x face needs its partner.
        project
            .update_domain(DomainPatch {
                boundaries: Some(Faces {
                    x_min: Some(Boundary::Periodic),
                    ..Faces::all(Dimension::Two, Boundary::Open)
                }),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            issue_codes(&mut project),
            [(IssueTarget::Domain, IssueCode::BoundaryMismatch)]
        );

        // Saved and loaded, the x faces stay.
        let json = serde_json::to_string(&project).unwrap();
        let loaded: Project = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.domain(), project.domain());
    }

    #[test]
    fn one_dimensional_projects_keep_boxes_without_rotation() {
        let mut project = project();
        let circle = Shape::Circle {
            center: Point::z("0".into()),
            radius: "1".into(),
        };
        assert_eq!(
            project
                .create_object(ObjectInput::new("c", VACUUM, circle))
                .unwrap_err()
                .to_string(),
            "circle shapes need a 2D project; 1D has boxes only"
        );
        let turned = ObjectInput {
            transform: Transform {
                rotate: Some("10".into()),
                ..Default::default()
            },
            ..ObjectInput::new("t", VACUUM, Shape::interval("0", "1"))
        };
        assert_eq!(
            project.create_object(turned).unwrap_err().to_string(),
            "transform rotates, which 1D projects cannot"
        );
        assert!(matches!(
            project.create_excitation(port("side", Face::XMin)),
            Err(ProjectError::DimensionMismatch(_))
        ));
        // The JSON of a 1D project keeps only what 1D uses: no x faces, no
        // transform, no groups; the list's order, as in every dimension.
        add(&mut project, "0", "1");
        let json = serde_json::to_value(&project).unwrap().to_string();
        assert!(!json.contains("x_min") && !json.contains("transform"));
        assert!(!json.contains("groups") && !json.contains("parent"));
        assert!(json.contains("\"order\""));
    }

    #[test]
    fn shapes_are_checked_in_the_model() {
        let mut project = project_2d();
        let crossed = project
            .create_object(ObjectInput::new(
                "bow tie",
                VACUUM,
                Shape::polygon(
                    [("0", "0"), ("2", "2"), ("2", "0"), ("0", "1")]
                        .map(|(x, z)| Point::xz(x.into(), z.into()))
                        .to_vec(),
                ),
            ))
            .unwrap();
        let ring = project
            .create_object(ObjectInput::new(
                "ring",
                VACUUM,
                Shape::Ring {
                    center: Point::xz("0".into(), "0".into()),
                    inner_radius: "2".into(),
                    outer_radius: "1".into(),
                    start_angle: None,
                    end_angle: None,
                },
            ))
            .unwrap();
        let empty = project
            .create_object(ObjectInput::new(
                "empty",
                VACUUM,
                Shape::rectangle(("0", "0"), ("0", "1")),
            ))
            .unwrap();
        let object = |id| IssueTarget::Node { id };
        assert_eq!(
            issue_codes(&mut project),
            [
                (object(crossed), IssueCode::InvalidShape),
                (object(ring), IssueCode::InvalidShape),
                (object(empty), IssueCode::InvalidInterval),
            ]
        );

        // Requests that fields cannot check are refused at once.
        let two_points = Shape::polygon(vec![Point::xz("0".into(), "0".into()); 2]);
        assert!(matches!(
            project.create_object(ObjectInput::new("line", VACUUM, two_points)),
            Err(ProjectError::InvalidShape(_))
        ));
        let half_sector = Shape::Ring {
            center: Point::xz("0".into(), "0".into()),
            inner_radius: "0".into(),
            outer_radius: "1".into(),
            start_angle: Some("0".into()),
            end_angle: None,
        };
        assert!(matches!(
            project.create_object(ObjectInput::new("half", VACUUM, half_sector)),
            Err(ProjectError::InvalidShape(_))
        ));
    }

    #[test]
    fn profiles_with_arcs_holes_bevels_and_paths_are_checked_in_the_model() {
        let mut project = project_2d();
        fn add(
            project: &mut Project,
            name: &str,
            shape: serde_json::Value,
        ) -> Result<NodeId, ProjectError> {
            let shape = serde_json::from_value(shape).unwrap();
            project.create_object(ObjectInput::new(name, VACUUM, shape))
        }
        let square = |h: f64, at: f64| {
            serde_json::json!([
                { "x": (at - h).to_string(), "z": (at - h).to_string() },
                { "x": (at + h).to_string(), "z": (at - h).to_string() },
                { "x": (at + h).to_string(), "z": (at + h).to_string(), "fillet": "0.1" },
                { "x": (at - h).to_string(), "z": (at + h).to_string() },
            ])
        };
        add(
            &mut project,
            "plate",
            serde_json::json!({ "type": "polygon", "points": [
                { "x": "0", "z": "0" }, { "x": "8", "z": "0", "chamfer": "1" },
                { "x": "8", "z": "8" },
                { "x": "0", "z": "8", "through": { "x": "4", "z": "9" } } ],
                "holes": [square(1.0, 4.0)] }),
        )
        .unwrap();
        add(
            &mut project,
            "track",
            serde_json::json!({ "type": "path", "width": "0.5", "ends": "flat", "points": [
                { "x": "10", "z": "0" }, { "x": "14", "z": "0" },
                { "x": "16", "z": "2", "through": { "x": "15.4", "z": "0.6" } } ] }),
        )
        .unwrap();
        let outside = add(
            &mut project,
            "outside",
            serde_json::json!({ "type": "polygon", "points": square(2.0, 0.0),
                "holes": [square(1.0, 5.0)] }),
        )
        .unwrap();
        let too_round = add(
            &mut project,
            "too round",
            serde_json::json!({ "type": "polygon", "points": [
                { "x": "0", "z": "0" }, { "x": "1", "z": "0", "fillet": "5" },
                { "x": "1", "z": "1" } ] }),
        )
        .unwrap();
        let object = |id| IssueTarget::Node { id };
        assert_eq!(
            issue_codes(&mut project),
            [
                (object(outside), IssueCode::InvalidShape),
                (object(too_round), IssueCode::InvalidShape),
            ]
        );

        // A path's first point has no edge to bend, and its bends no corner.
        for points in [
            serde_json::json!([{ "x": "0", "z": "0", "through": { "x": "1", "z": "1" } },
                { "x": "2", "z": "0" }]),
            serde_json::json!([{ "x": "0", "z": "0" }, { "x": "2", "z": "0", "fillet": "1" },
                { "x": "2", "z": "2" }]),
        ] {
            let shape = serde_json::json!({ "type": "path", "width": "1", "points": points });
            assert!(matches!(
                add(&mut project, "bent", shape),
                Err(ProjectError::InvalidShape(_))
            ));
        }
    }

    #[test]
    fn stretches_are_sampled_and_anchors_count_entries() {
        let mut project = project_2d();
        project
            .create_parameter("r".into(), String::new(), "2".into())
            .unwrap();
        let add = |project: &mut Project, name: &str, points: serde_json::Value| {
            let shape = serde_json::json!({ "type": "polygon", "points": points });
            let shape = serde_json::from_value(shape).unwrap();
            project.create_object(ObjectInput::new(name, VACUUM, shape))
        };
        // A half disk: the arc from (r, 0) to (−r, 0) in 4 steps, then a
        // point below the middle.
        let half = add(
            &mut project,
            "half",
            serde_json::json!([
                { "x": "r * cos(PI * $u)", "z": "r * sin(PI * $u)", "u": { "segments": 4 } },
                { "x": "0", "z": "-1" } ]),
        )
        .unwrap();
        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        let Body::Shape { shape, .. } = &model.geometry[0].body else {
            panic!("a shape");
        };
        let Shape::Polygon { points, .. } = shape.as_ref() else {
            panic!("a polygon");
        };
        let value = |v: &Option<ExpressionValue>| match v {
            Some(ExpressionValue::Value { value }) => *value,
            other => panic!("{other:?}"),
        };
        let xz: Vec<[f64; 2]> = points.iter().map(|v| [value(&v.x), value(&v.z)]).collect();
        assert_eq!(xz.len(), 6);
        let r = xz[0][0];
        assert!(r > 0.0);
        assert!(xz[2][0].abs() < 1e-12 * r.max(1.0) && (xz[2][1] - r).abs() < 1e-12);
        assert!((xz[4][0] + r).abs() < 1e-12 && xz[4][1].abs() < 1e-12);
        assert!(points.iter().all(|v| v.u.is_none()));

        // Clients get the samples to draw, in project units.
        let info = project.node(half).unwrap();
        let Some(Shape::Polygon { points, .. }) = info.sampled else {
            panic!("sampled: {:?}", info.sampled);
        };
        assert_eq!(points.len(), 6);
        assert_eq!(
            points[0].x.as_ref().unwrap().value,
            ExpressionValue::Value { value: 2.0 }
        );

        // Features count entries: the arc's corner and its end, the sides
        // between entries, none inside the arc.
        let anchors = project.anchor_points(half).unwrap();
        let names: Vec<&str> = anchors.iter().filter_map(|a| a.at.as_deref()).collect();
        for name in ["corner 0", "corner 0 end", "side 0", "corner 1", "side 1"] {
            assert!(names.contains(&name), "{name} in {names:?}");
        }
        assert!(!names.contains(&"corner 2"), "{names:?}");
        let end = anchors
            .iter()
            .find(|a| a.at.as_deref() == Some("corner 0 end"))
            .unwrap();
        assert!((end.point.x.unwrap() + 2.0).abs() < 1e-9, "{end:?}");
        assert!(end.point.z.unwrap().abs() < 1e-9, "{end:?}");

        // $u only in a stretch, which takes no bevel and 1 to 4096 steps.
        for points in [
            serde_json::json!([{ "x": "$u", "z": "0" }, { "x": "1", "z": "0" },
                { "x": "1", "z": "1" }]),
            serde_json::json!([{ "x": "$u", "z": "$u", "u": { "segments": 0 } },
                { "x": "1", "z": "0" }, { "x": "1", "z": "1" }]),
            serde_json::json!([{ "x": "$u", "z": "$u", "fillet": "0.1", "u": {} },
                { "x": "1", "z": "0" }, { "x": "1", "z": "1" }]),
        ] {
            assert!(add(&mut project, "bad", points).is_err());
        }
    }

    #[test]
    fn a_straight_wires_stretch_is_sampled_and_its_ends_anchor() {
        use crate::data::node::NodeKind;

        let mut project = Project::new(
            "helix".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();

        // Tests set the padding they rely on.

        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),

                ..Default::default()
            })
            .unwrap();
        let wire = |straight: bool, points: serde_json::Value| -> NodeInput {
            NodeInput::new(
                "helix",
                NodeKind::Wire {
                    material: PEC,
                    path: serde_json::from_value(points).unwrap(),
                    radius: "0.1".into(),
                    straight,
                },
            )
        };
        // A feed up to a helix of two turns, 8 steps a turn.
        let helix = serde_json::json!([
            { "x": "0", "y": "0", "z": "-2" },
            { "x": "3 * cos(4 * PI * $u)", "y": "3 * sin(4 * PI * $u)", "z": "10 * $u",
              "u": { "segments": 16 } } ]);
        let id = project.create_node(wire(true, helix.clone())).unwrap();
        let model = project.update_model().clone();
        assert_eq!(model.wires.len(), 1);
        assert_eq!(model.wires[0].points.len(), 18);
        let top = model.wires[0].points[17];
        assert!(
            (top[0] - 3e-3).abs() < 1e-12 && top[1].abs() < 1e-12,
            "{top:?}"
        );
        assert!((top[2] - 1e-2).abs() < 1e-12, "{top:?}");

        let info = project.node(id).unwrap();
        assert_eq!(info.sampled_path.map(|path| path.len()), Some(18));

        let anchors = project.anchor_points(id).unwrap();
        let at = |name: &str| {
            anchors
                .iter()
                .find(|a| a.at.as_deref() == Some(name))
                .map(|a| (a.point.x.unwrap(), a.point.z.unwrap()))
        };
        assert_eq!(at("points[1]"), Some((3.0, 0.0)));
        let end = at("points[1] end").unwrap();
        assert!((end.0 - 3.0).abs() < 1e-9 && (end.1 - 10.0).abs() < 1e-9);
        assert_eq!(at("end").map(|e| e.1.round()), Some(10.0));
        assert_eq!(at("points[2]"), None);

        // Only a straight wire takes a stretch, and a wire's points no
        // arcs or bevels.
        assert!(project.create_node(wire(false, helix)).is_err());
        let beveled = serde_json::json!([
            { "x": "0", "y": "0", "z": "0" },
            { "x": "1", "y": "0", "z": "0", "fillet": "0.1" },
            { "x": "1", "y": "1", "z": "0" } ]);
        assert!(project.create_node(wire(true, beveled)).is_err());
    }

    #[test]
    fn a_tables_spline_draws_a_wire_and_the_table_follows_renames() {
        use crate::data::{
            node::NodeKind,
            table::{TableInput, TablePatch},
        };

        let mut project = Project::new(
            "horn".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();

        // Tests set the padding they rely on.

        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),

                ..Default::default()
            })
            .unwrap();
        project
            .create_parameter("top".into(), String::new(), "4".into())
            .unwrap();
        let table: TableInput = serde_json::from_value(serde_json::json!({
            "name": "flare", "columns": ["z", "r"],
            "rows": [[0, 1], [5, 2], [10, "top"]] }))
        .unwrap();
        let id = project.create_table(table).unwrap();
        assert_eq!(project.table(id).unwrap().keys, vec![true, true]);

        // A wire whose radius out from the axis follows the table's spline.
        let path = serde_json::json!([
            { "x": "spline(10 * $u, flare.z, flare.r)", "y": "0", "z": "10 * $u",
              "u": { "segments": 4 } } ]);
        let wire = project
            .create_node(NodeInput::new(
                "profile",
                NodeKind::Wire {
                    material: PEC,
                    path: serde_json::from_value(path).unwrap(),
                    radius: "0.1".into(),
                    straight: true,
                },
            ))
            .unwrap();
        let x_at = |project: &mut Project, k: usize| project.update_model().wires[0].points[k][0];
        assert!((x_at(&mut project, 2) - 2e-3).abs() < 1e-12);
        assert!((x_at(&mut project, 4) - 4e-3).abs() < 1e-12);

        // A cell's parameter reaches the geometry.
        let top = project.definition.expressions.parameter_id("top").unwrap();
        project
            .update_parameter(
                top,
                ParameterUpdate {
                    expression: Some("6".into()),
                    ..ParameterUpdate::default()
                },
            )
            .unwrap();
        assert!((x_at(&mut project, 4) - 6e-3).abs() < 1e-12);

        // Renames follow into the path; a read table is not deleted.
        project
            .update_table(
                id,
                TablePatch {
                    name: Some("horn".into()),
                    columns: Some(vec!["z".into(), "radius".into()]),
                    ..TablePatch::default()
                },
            )
            .unwrap();
        let NodeKind::Wire { path, .. } = &project.node(wire).unwrap().kind else {
            panic!("a wire");
        };
        assert_eq!(
            path[0].x.as_ref().unwrap().expression,
            "spline(10 * $u, horn.z, horn.radius)"
        );
        assert!(matches!(
            project.delete_table(id),
            Err(ProjectError::TableUsed { ref users, .. }) if users == &["wire 'profile'"]
        ));

        // Names are shared with parameters and masks.
        let clash: TableInput = serde_json::from_value(serde_json::json!({
            "name": "top", "columns": ["a"], "rows": [[1], [2]] }))
        .unwrap();
        assert!(project.create_table(clash).is_err());
        let mask = crate::data::mask::Mask {
            name: "horn".into(),
            ..serde_json::from_value(serde_json::json!({ "name": "m", "size": [2] })).unwrap()
        };
        assert!(project.create_mask(mask).is_err());

        // A saved project keeps the table.
        let saved = serde_json::to_string(&project).unwrap();
        let mut loaded: Project = serde_json::from_str(&saved).unwrap();
        assert!((x_at(&mut loaded, 4) - 6e-3).abs() < 1e-12);
        assert_eq!(loaded.tables().len(), 1);
    }

    #[test]
    fn the_model_lists_objects_in_the_trees_order() {
        let mut project = project_2d();
        let square =
            |name: &str| ObjectInput::new(name, VACUUM, Shape::rectangle(("0", "0"), ("1", "1")));
        let base = project.create_object(square("base")).unwrap();
        let group = project.create_node(NodeInput::group("layer")).unwrap();
        let top = project.create_object(square("top")).unwrap();
        // Into the group, in front of nothing yet: the group's place counts.
        let inside = project
            .create_object(ObjectInput {
                parent: Some(group),
                ..square("inside")
            })
            .unwrap();
        let order = |project: &mut Project| -> Vec<NodeId> {
            let model = project.update_model();
            assert!(model.is_valid(), "{:?}", model.issues);
            model.geometry.iter().map(|object| object.id).collect()
        };
        assert_eq!(order(&mut project), [base, inside, top]);
        assert_eq!(project.node(top).unwrap().index, 2);
        assert_eq!(project.node(group).unwrap().index, 1);

        // To the back, then the group to the front.
        project
            .update_object(
                top,
                ObjectPatch {
                    index: Some(0),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(order(&mut project), [top, base, inside]);
        project
            .update_node(
                group,
                NodePatch {
                    index: Some(9),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(project.node(group).unwrap().index, 2);

        // Out of the group, it goes last at the top; the order survives saving.
        project
            .update_object(
                inside,
                ObjectPatch {
                    parent: Some(None),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(order(&mut project), [top, base, inside]);
        assert_eq!(project.node(inside).unwrap().index, 3);
        let saved = serde_json::to_string(&project).unwrap();
        let mut loaded: Project = serde_json::from_str(&saved).unwrap();
        assert_eq!(order(&mut loaded), [top, base, inside]);
    }

    #[test]
    fn groups_compose_their_transforms_and_disable_their_contents() {
        let mut project = project_2d();
        let turn = |angle: &str| Transform {
            rotate: Some(angle.into()),
            ..Default::default()
        };
        let outer = project
            .create_node(NodeInput::group("outer").with_transform(Transform {
                translate: Some(Point::xz("10".into(), "0".into())),
                ..Default::default()
            }))
            .unwrap();
        let inner = project
            .create_node(
                NodeInput::group("inner")
                    .with_transform(turn("90"))
                    .in_parent(outer),
            )
            .unwrap();
        // A 2 × 1 bar, stretched to 4 × 1, turned upright, then moved right.
        let bar = project
            .create_object(ObjectInput {
                transform: Transform {
                    scale: Some(Scale {
                        x: Some("2".into()),
                        y: None,
                        z: None,
                    }),
                    ..Default::default()
                },
                parent: Some(inner),
                ..ObjectInput::new("bar", VACUUM, Shape::rectangle(("0", "0"), ("2", "1")))
            })
            .unwrap();
        let model = project.update_model();
        assert!(model.is_valid(), "{:?}", model.issues);
        let outline = model.geometry[0].outline(Dimension::Two).unwrap();
        let bounds = outline.bounds();
        let mm = |value: Option<Real>| (value.unwrap() * 1e3 * 1e6).round() / 1e6;
        assert_eq!((mm(bounds.min.x), mm(bounds.max.x)), (9.0, 10.0));
        assert_eq!((mm(bounds.min.z), mm(bounds.max.z)), (0.0, 4.0));

        // Disabling a group takes what is in it out of the model.
        project
            .update_node(
                outer,
                NodePatch {
                    enabled: Some(false),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(project.update_model().geometry.is_empty());

        // No group goes inside itself; only empty groups are deleted, unless
        // with their contents.
        let into_inner = NodePatch {
            parent: Some(Some(NodeRef::Id(inner))),
            ..Default::default()
        };
        assert!(matches!(
            project.update_node(outer, into_inner),
            Err(ProjectError::InvalidNode(_))
        ));
        assert!(matches!(
            project.delete_node(inner, false),
            Err(ProjectError::InUse { .. })
        ));
        let to_top: NodePatch = serde_json::from_str(r#"{"parent": null}"#).unwrap();
        assert_eq!(to_top.parent, Some(None));
        project.update_node(bar, to_top).unwrap();
        project.delete_node(inner, false).unwrap();
        assert_eq!(project.node(bar).unwrap().parent, None);
        assert!(matches!(
            project.create_object(ObjectInput {
                parent: Some(inner),
                ..ObjectInput::new("lost", VACUUM, Shape::rectangle(("0", "0"), ("1", "1")))
            }),
            Err(ProjectError::UnknownNode(_))
        ));

        // Groups survive saving.
        let json = serde_json::to_string(&project).unwrap();
        let loaded: Project = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.geometry(), project.geometry());
    }

    #[test]
    fn transforms_refuse_variables_and_report_unknown_names() {
        let mut project = project_2d();
        let turned = |angle: &str| ObjectInput {
            transform: Transform {
                rotate: Some(angle.into()),
                ..Default::default()
            },
            ..ObjectInput::new(angle, VACUUM, Shape::rectangle(("0", "0"), ("1", "1")))
        };
        assert_eq!(
            project.create_object(turned("$t")).unwrap_err().to_string(),
            "rotate may not use $t"
        );
        let object = project.create_object(turned("tilt")).unwrap();
        assert_eq!(
            issue_codes(&mut project),
            [(IssueTarget::Node { id: object }, IssueCode::Unevaluable)]
        );
    }

    #[test]
    fn plane_waves_travel_in_the_xz_plane_in_2d() {
        let mut project = project_2d();
        project
            .create_object(ObjectInput::new(
                "slab",
                VACUUM,
                Shape::rectangle(("0", "0"), ("1", "1")),
            ))
            .unwrap();
        let wave = |theta: &str, phi: &str| {
            let mut kind = ExcitationKind::plane_wave_z(true, "0", "1");
            let ExcitationKind::PlaneWave { direction, .. } = &mut kind else {
                unreachable!()
            };
            direction.theta = theta.into();
            direction.phi = phi.into();
            kind
        };
        let oblique = project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: "oblique".into(),
                signal: None,
                kind: wave("30", "180"),
            })
            .unwrap();
        assert!(issue_codes(&mut project).is_empty());

        // Coming from +x and from below, it enters through x_max and z_min.
        project
            .update_domain(DomainPatch {
                boundaries: Some(Faces {
                    x_max: Some(Boundary::Electric),
                    ..Faces::all(Dimension::Two, Boundary::Open)
                }),
                ..Default::default()
            })
            .unwrap();
        let wave_target = IssueTarget::Excitation { id: oblique };
        assert_eq!(
            issue_codes(&mut project),
            [(wave_target, IssueCode::BoundaryMismatch)]
        );
        project
            .update_domain(DomainPatch {
                boundaries: Some(Faces {
                    x_min: Some(Boundary::Electric),
                    ..Faces::all(Dimension::Two, Boundary::Open)
                }),
                ..Default::default()
            })
            .unwrap();
        assert!(issue_codes(&mut project).is_empty());

        // A cell periodic along x is the usual setup for oblique incidence;
        // periodic along z as well, the wave enters through no face.
        let periodic_x = Faces {
            x_min: Some(Boundary::Periodic),
            x_max: Some(Boundary::Periodic),
            ..Faces::all(Dimension::Two, Boundary::Open)
        };
        project
            .update_domain(DomainPatch {
                boundaries: Some(periodic_x),
                ..Default::default()
            })
            .unwrap();
        assert!(issue_codes(&mut project).is_empty());
        project
            .update_domain(DomainPatch {
                boundaries: Some(Faces::all(Dimension::Two, Boundary::Periodic)),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            issue_codes(&mut project),
            [(wave_target, IssueCode::BoundaryMismatch)]
        );
        project
            .update_domain(DomainPatch {
                boundaries: Some(Faces::all(Dimension::Two, Boundary::Open)),
                ..Default::default()
            })
            .unwrap();

        project
            .update_excitation(
                oblique,
                ExcitationPatch {
                    kind: Some(wave("30", "90")),
                    ..Default::default()
                },
            )
            .unwrap();
        let model = project.update_model();
        assert_eq!(model.issues.len(), 1);
        assert_eq!(
            model.issues[0].message,
            "2D plane waves travel in the x–z plane: phi must be 0° or 180°, not 90°"
        );
    }

    #[test]
    fn a_plane_wave_along_a_wall_must_meet_its_condition() {
        let mut project = project_2d();
        project
            .create_object(ObjectInput::new(
                "slab",
                VACUUM,
                Shape::rectangle(("0", "0"), ("1", "1")),
            ))
            .unwrap();
        let wave = project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: "wave".into(),
                signal: None,
                kind: ExcitationKind::plane_wave_z(true, "0", "1"),
            })
            .unwrap();
        let check = |project: &mut Project, x: Boundary, psi: &str, ellipticity: Option<&str>| {
            let mut kind = ExcitationKind::plane_wave_z(true, psi, "1");
            if let ExcitationKind::PlaneWave {
                ellipticity: value, ..
            } = &mut kind
            {
                *value = ellipticity.map(Into::into);
            }
            project
                .update_excitation(
                    wave,
                    ExcitationPatch {
                        kind: Some(kind),
                        ..Default::default()
                    },
                )
                .unwrap();
            project
                .update_domain(DomainPatch {
                    boundaries: Some(Faces {
                        x_min: Some(x),
                        x_max: Some(x),
                        ..Faces::all(Dimension::Two, Boundary::Open)
                    }),
                    ..Default::default()
                })
                .unwrap();
            project.update_model().issues.clone()
        };

        // Along z between x walls: E along x crosses them, E along y does
        // not, and H is then along x.
        assert!(check(&mut project, Boundary::Electric, "0", None).is_empty());
        let issues = check(&mut project, Boundary::Electric, "90", None);
        assert_eq!(issues.len(), 2, "{issues:?}");
        assert_eq!(
            (issues[0].code, issues[0].field.as_deref()),
            (IssueCode::BoundaryMismatch, Some("polarization.angle"))
        );
        assert!(
            issues[0]
                .message
                .starts_with("plane wave 'wave' travels along the electric face x_min, with E"),
            "{}",
            issues[0].message
        );
        assert!(check(&mut project, Boundary::Magnetic, "90", None).is_empty());
        assert_eq!(check(&mut project, Boundary::Magnetic, "0", None).len(), 2);
        // An elliptical wave turns E through both, so no wall suits it.
        assert_eq!(
            check(&mut project, Boundary::Electric, "0", Some("0.5")).len(),
            2
        );
        assert!(check(&mut project, Boundary::Electric, "0", Some("0")).is_empty());
        assert!(check(&mut project, Boundary::Periodic, "90", None).is_empty());
    }

    #[test]
    fn two_dimensional_elements_span_edges_along_y_or_the_grid_lines() {
        let mut project = project_2d();
        project
            .create_object(ObjectInput::new(
                "slab",
                VACUUM,
                Shape::rectangle(("0", "0"), ("1", "1")),
            ))
            .unwrap();
        let mut element = |name: &str, end: Option<(&str, &str)>| {
            project
                .create_element(ElementInput {
                    state: None,
                    ports: Vec::new(),
                    model: None,
                    placing: Default::default(),
                    name: name.into(),
                    position: Point::xz("0.5".into(), "0.5".into()),
                    end: end.map(|(x, z)| Point::xz(x.into(), z.into())),
                    circuit: Circuit::resistor("50"),
                })
                .unwrap()
        };
        element("along y", None);
        element("along x", Some(("0.7", "0.5")));
        let slanted = element("slanted", Some(("0.7", "0.7")));
        let empty = element("empty", Some(("0.5", "0.5")));
        let side = project.create_excitation(port("side", Face::XMin)).unwrap();
        let codes = issue_codes(&mut project);
        assert_eq!(
            codes,
            [
                (
                    IssueTarget::Element { id: slanted },
                    IssueCode::InvalidShape
                ),
                (IssueTarget::Element { id: empty }, IssueCode::InvalidShape),
            ]
        );
        assert!(!codes.contains(&(
            IssueTarget::Excitation { id: side },
            IssueCode::DimensionMismatch
        )));
        assert!(
            project
                .create_element(ElementInput {
                    state: None,
                    ports: Vec::new(),
                    model: None,
                    placing: Default::default(),
                    name: "flat".into(),
                    position: Point::z("0.5".into()),
                    end: Some(Point::z("0.7".into())),
                    circuit: Circuit::resistor("50"),
                })
                .is_err()
        );
    }

    #[test]
    fn far_fields_need_two_dimensions_and_a_step_of_at_most_a_right_angle() {
        let far_field = |step: &str| OutputInput {
            placing: Default::default(),
            name: format!("far field {step}"),
            kind: OutputKind::FarField {
                frequency: "1".into(),
                region: None,
                step: Some(step.into()),
            },
        };
        let issues = |project: &mut Project, id: OutputId| -> Vec<_> {
            project
                .update_model()
                .issues
                .iter()
                .filter(|issue| issue.target == IssueTarget::Output { id })
                .map(|issue| (issue.field.clone(), issue.code))
                .collect()
        };
        let mut line = Project::new(
            "line".into(),
            Dimension::One,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        line.update_domain(crate::data::domain::DomainPatch {
            padding: Some(crate::data::domain::Faces::all(
                crate::data::domain::Dimension::One,
                "0".to_owned(),
            )),
            ..Default::default()
        })
        .unwrap();
        let id = line.create_output(far_field("5")).unwrap();
        assert_eq!(
            issues(&mut line, id),
            [(None, IssueCode::DimensionMismatch)]
        );
        let mut plane = Project::new(
            "plane".into(),
            Dimension::Two,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        plane
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Two,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        let fine = plane.create_output(far_field("90")).unwrap();
        let coarse = plane.create_output(far_field("120")).unwrap();
        assert_eq!(issues(&mut plane, fine), []);
        assert_eq!(
            issues(&mut plane, coarse),
            [(Some("step".into()), IssueCode::OutOfRange)]
        );
    }

    #[test]
    fn three_dimensional_elements_span_paths_that_may_run_along_faces() {
        let mut project = Project::new(
            "box".into(),
            Dimension::Three,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        let vacuum = project.materials()[0].id;
        let at = |x: &str, y: &str, z: &str| Point {
            anchor: None,
            x: Some(x.to_owned()),
            y: Some(y.to_owned()),
            z: Some(z.to_owned()),
        };
        project
            .create_object(ObjectInput::new(
                "space",
                vacuum,
                Shape::Box {
                    min: at("0", "0", "0"),
                    max: at("10", "10", "10"),
                    bevels: Vec::new(),
                },
            ))
            .unwrap();
        project
            .update_domain(DomainPatch {
                padding: Some(Faces::all(Dimension::Three, "0".to_owned())),
                ..Default::default()
            })
            .unwrap();
        let mut element = |name: &str, end: Option<(&str, &str, &str)>| {
            project
                .create_element(ElementInput {
                    state: None,
                    ports: Vec::new(),
                    model: None,
                    placing: Default::default(),
                    name: name.into(),
                    position: at("0", "5", "5"),
                    end: end.map(|(x, y, z)| at(x, y, z)),
                    circuit: Circuit::resistor("50"),
                })
                .unwrap()
        };
        element("bent", Some(("4", "7", "5")));
        let point = element("point", None);
        let empty = element("empty", Some(("0", "5", "5")));
        let outside = element("outside", Some(("0", "5", "12")));
        // On the face x = 0 all along.
        element("along a face", Some(("0", "5", "8")));
        assert_eq!(
            issue_codes(&mut project),
            [
                (IssueTarget::Element { id: point }, IssueCode::InvalidShape),
                (IssueTarget::Element { id: empty }, IssueCode::InvalidShape),
                // Without an end it is a point, which lies strictly inside.
                (IssueTarget::Element { id: point }, IssueCode::OutsideDomain),
                (
                    IssueTarget::Element { id: outside },
                    IssueCode::OutsideDomain
                ),
            ]
        );
    }

    fn leaving_out(name: &str, disabled: Disabled) -> SetupInput {
        let mut input = setup(name, &[], None);
        input.setup.disabled = disabled;
        input
    }

    fn s_parameters(name: &str, ports: Option<Vec<ExcitationId>>) -> OutputInput {
        OutputInput {
            placing: Default::default(),
            name: name.into(),
            kind: OutputKind::SParameters {
                ports,
                conversion: None,
            },
        }
    }

    fn setup_report(model: &Model, id: SetupId) -> &SetupIssues {
        model
            .setup_issues
            .iter()
            .find(|report| report.setup == id)
            .unwrap()
    }

    fn codes(issues: &[ModelIssue]) -> Vec<(Option<&str>, IssueCode)> {
        issues
            .iter()
            .map(|issue| (issue.field.as_deref(), issue.code))
            .collect()
    }

    #[test]
    fn tags_group_nodes_for_setups_and_switches() {
        let mut project = project();
        let first = add(&mut project, "0", "10");
        let group = project
            .create_node(NodeInput {
                tags: vec!["shell".into()],
                ..NodeInput::group("middle")
            })
            .unwrap();
        let inside = project
            .create_object(ObjectInput {
                parent: Some(group),
                ..ObjectInput::new("inside", VACUUM, Shape::interval("10", "20"))
            })
            .unwrap();
        let last = add(&mut project, "20", "30");
        let tag = |tags: &[&str]| NodePatch {
            tags: Some(tags.iter().map(|&tag| tag.to_owned()).collect()),
            ..Default::default()
        };
        project
            .update_node(last, tag(&["shell", "end", "shell"]))
            .unwrap();
        assert_eq!(project.node(last).unwrap().tags, ["shell", "end"]);
        let long = "x".repeat(crate::data::node::MAX_TAG + 1);
        for bad in ["", " shell", "a\nb", long.as_str()] {
            assert!(project.update_node(first, tag(&[bad])).is_err(), "{bad:?}");
        }

        let tags = project.geometry_tags();
        let names: Vec<&str> = tags.iter().map(|info| info.tag.as_str()).collect();
        assert_eq!(names, ["end", "shell"]);
        assert_eq!(tags[1].nodes, [group, last]);
        let ids = |nodes: Vec<NodeInfo>| -> Vec<NodeId> {
            nodes.into_iter().map(|node| node.id).collect()
        };
        // A group's tag covers what is in it.
        assert_eq!(ids(project.tagged_nodes("shell")), [group, inside, last]);
        assert!(project.tagged_nodes("nothing").is_empty());

        let variant = project
            .create_setup(leaving_out(
                "variant",
                Disabled {
                    tags: vec!["shell".into(), "unused".into()],
                    ..Disabled::default()
                },
            ))
            .unwrap();
        let refused = project.create_setup(leaving_out(
            "bad",
            Disabled {
                tags: vec![String::new()],
                ..Disabled::default()
            },
        ));
        assert!(matches!(refused, Err(ProjectError::InvalidSetup(_))));
        let model = project.update_model().clone();
        assert_eq!(
            model.setups[0].setup.disabled.geometry,
            [group, inside, last]
        );
        let left = Model::build_for(1, project.definition(), variant);
        let objects: Vec<NodeId> = left.geometry.iter().map(|object| object.id).collect();
        assert_eq!(objects, [first]);

        // The nodes that carry it switch; what is in them follows.
        assert_eq!(
            project.set_tag_enabled("shell", false).unwrap().nodes,
            [group, last]
        );
        assert!(!project.node(group).unwrap().enabled);
        assert!(project.node(inside).unwrap().enabled);
        assert!(
            project
                .set_tag_enabled("shell", false)
                .unwrap()
                .nodes
                .is_empty()
        );
        let model = project.update_model().clone();
        let objects: Vec<NodeId> = model.geometry.iter().map(|object| object.id).collect();
        assert_eq!(objects, [first]);
        assert!(project.set_tag_enabled("nothing", true).is_err());
        assert_eq!(
            project.set_tag_enabled("shell", true).unwrap().nodes,
            [group, last]
        );
    }

    #[test]
    fn mesh_rules_select_nodes_and_tags_and_forget_deleted_nodes() {
        use crate::data::setup::MeshRule;
        let mut project = project();
        let first = add(&mut project, "0", "10");
        let group = project
            .create_node(NodeInput {
                tags: vec!["fine".into()],
                ..NodeInput::group("middle")
            })
            .unwrap();
        let inside = project
            .create_object(ObjectInput {
                parent: Some(group),
                ..ObjectInput::new("inside", VACUUM, Shape::interval("10", "20"))
            })
            .unwrap();
        let mut input = setup("rules", &[], None);
        let mut by_node = MeshRule::over(vec![first]);
        by_node.step = Some("0.5".into());
        let mut by_tag = MeshRule::over(Vec::new());
        by_tag.tags = vec!["fine".into()];
        input.setup.mesh_rules = vec![by_node, by_tag];
        let id = project.create_setup(input.clone()).unwrap();
        let model = project.update_model().clone();
        let rules = &model.setups[0].setup.mesh_rules;
        assert_eq!(rules[0].nodes, [first]);
        // Units: a length in meters.
        assert_eq!(rules[0].step.as_ref().unwrap().constant(), Some(0.5e-3));
        assert_eq!(rules[1].nodes, [group, inside]);
        assert!(rules[1].tags.is_empty());

        input.setup.mesh_rules[0].nodes = vec![NodeId(999)];
        assert!(matches!(
            project.create_setup(input.clone()),
            Err(ProjectError::InvalidSetup(_))
        ));
        input.setup.mesh_rules[0].nodes.clear();
        input.setup.mesh_rules[0].tags = vec![" bad".into()];
        assert!(project.create_setup(input).is_err());

        project.delete_node(first, false).unwrap();
        let stored = &project.setup(id).unwrap().setup.mesh_rules;
        assert!(stored[0].nodes.is_empty());
    }

    #[test]
    fn a_setup_runs_on_a_model_without_what_it_leaves_out() {
        let mut project = project();
        let first = add(&mut project, "0", "10");
        let group = project.create_node(NodeInput::group("middle")).unwrap();
        let middle = project
            .create_object(ObjectInput {
                parent: Some(group),
                ..ObjectInput::new("inside", VACUUM, Shape::interval("10", "20"))
            })
            .unwrap();
        let last = add(&mut project, "20", "30");
        let screen = project
            .create_element(element("screen", "5", Circuit::resistor("376.73")))
            .unwrap();
        let p1 = project.create_excitation(port("p1", Face::ZMin)).unwrap();
        let p2 = project.create_excitation(port("p2", Face::ZMax)).unwrap();
        let all_ports = project.create_output(s_parameters("s", None)).unwrap();
        let probe = project
            .create_output(probe("probe", Component::X, "25"))
            .unwrap();

        let whole = project.create_setup(setup("whole", &[], None)).unwrap();
        let variant = project
            .create_setup(leaving_out(
                "variant",
                Disabled {
                    geometry: vec![group, last],
                    elements: vec![screen],
                    excitations: vec![p2],
                    outputs: vec![probe],
                    tags: Vec::new(),
                },
            ))
            .unwrap();
        let model = project.update_model().clone();
        assert!(model.can_run(whole), "{:?}", model.setup_issues);
        assert!(model.can_run(variant), "{:?}", model.setup_issues);
        assert_eq!(setup_report(&model, whole).model_issues, None);
        assert_eq!(setup_report(&model, variant).model_issues, Some(Vec::new()));
        // The editor's model is the whole project's.
        assert_eq!(model.geometry.len(), 3);

        // The model's setup lists what it leaves out, groups' contents too.
        let resolved = &model.setups[1].setup;
        assert_eq!(resolved.disabled.geometry, [group, middle, last]);
        assert_eq!(resolved.excitations.as_deref(), Some(&[p1][..]));

        let left = Model::build_for(1, project.definition(), variant);
        let ids = |model: &Model| -> Vec<NodeId> {
            model.geometry.iter().map(|object| object.id).collect()
        };
        assert_eq!(ids(&left), [first]);
        assert!(left.elements.is_empty());
        assert_eq!(
            left.excitations.iter().map(|e| e.id).collect::<Vec<_>>(),
            [p1]
        );
        assert_eq!(left.outputs.len(), 1);
        assert_eq!(left.outputs[0].id, all_ports);
        let OutputKind::SParameters { ports, .. } = &left.outputs[0].kind else {
            unreachable!()
        };
        assert_eq!(ports.as_deref(), Some(&[p1][..]));
        let top = |model: &Model| model.domain.extent.clone().unwrap().max.z.unwrap();
        assert!(
            top(&left) < top(&model) - 0.019,
            "{} {}",
            top(&left),
            top(&model)
        );
        assert_eq!(
            ids(&Model::build_for(1, project.definition(), whole)),
            ids(&model)
        );

        // A job's snapshot keeps everything; its model leaves the parts out.
        let spec = JobSpec::new(&project, variant, None).unwrap();
        // Three objects and their group.
        assert_eq!(spec.project.definition().geometry.iter().count(), 4);
        assert_eq!(ids(&spec.model().unwrap()), [first]);

        // Saved and loaded unchanged; a setup with nothing left out saves
        // no list.
        let json = serde_json::to_value(&project).unwrap();
        let loaded: Project = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(loaded.setups(), project.setups());
        assert!(
            json.to_string().matches("\"disabled\"").count() == 1,
            "{json}"
        );
    }

    #[test]
    fn what_names_a_left_out_entity_is_an_issue() {
        let mut project = project();
        add(&mut project, "0", "10");
        let far = add(&mut project, "10", "20");
        let p1 = project.create_excitation(port("p1", Face::ZMin)).unwrap();
        let p2 = project.create_excitation(port("p2", Face::ZMax)).unwrap();
        let both = project
            .create_output(s_parameters("s", Some(vec![p1, p2])))
            .unwrap();
        project
            .create_output(probe("probe", Component::X, "15"))
            .unwrap();
        let without = |excitations: Vec<ExcitationId>, geometry: Vec<NodeId>| Disabled {
            excitations,
            geometry,
            ..Disabled::default()
        };

        let mut listed = leaving_out("listed", without(vec![p2], Vec::new()));
        listed.setup.excitations = Some(vec![p1, p2]);
        let listed = project.create_setup(listed).unwrap();
        let mut driven = leaving_out("driven", without(vec![p2], Vec::new()));
        driven.setup = driven
            .setup
            .with_drives(&[(p1, 0, "1", "0"), (p2, 0, "1", "0")]);
        let driven = project.create_setup(driven).unwrap();
        let shorter = project
            .create_setup(leaving_out("shorter", without(Vec::new(), vec![far])))
            .unwrap();

        let model = project.update_model();
        let report = setup_report(model, listed);
        assert_eq!(
            codes(&report.issues),
            [(Some("excitations[1]"), IssueCode::Conflict)]
        );
        assert_eq!(
            report.issues[0].message,
            "excitation 'p2' is left out by the setup"
        );
        let general = report.model_issues.as_deref().unwrap();
        assert_eq!(
            codes(general),
            [(Some("ports[1]"), IssueCode::InvalidReference)]
        );
        assert_eq!(general[0].target, IssueTarget::Output { id: both });
        assert!(!model.can_run(listed));
        assert_eq!(
            codes(&setup_report(model, driven).issues),
            [(
                Some("simultaneous.drives[1].excitation"),
                IssueCode::Conflict
            )]
        );
        // The probe now lies outside the smaller domain.
        assert_eq!(
            codes(
                setup_report(model, shorter)
                    .model_issues
                    .as_deref()
                    .unwrap()
            ),
            [(Some("position"), IssueCode::OutsideDomain)]
        );
        assert!(matches!(
            JobSpec::new(&project, shorter, None),
            Err(SubmitError::NotRunnable { .. })
        ));
    }

    #[test]
    fn a_setup_leaving_out_a_broken_object_can_run() {
        let mut project = project();
        project
            .create_parameter("d".into(), String::new(), "-1".into())
            .unwrap();
        let good = add(&mut project, "0", "10");
        let broken = add(&mut project, "0", "d");
        project.create_excitation(port("p1", Face::ZMin)).unwrap();
        let whole = project.create_setup(setup("whole", &[], None)).unwrap();
        let fixed = project
            .create_setup(leaving_out(
                "fixed",
                Disabled {
                    geometry: vec![broken],
                    ..Disabled::default()
                },
            ))
            .unwrap();
        let empty = project
            .create_setup(leaving_out(
                "empty",
                Disabled {
                    geometry: vec![good, broken],
                    ..Disabled::default()
                },
            ))
            .unwrap();
        let model = project.update_model();
        assert_eq!(codes(&model.issues), [(None, IssueCode::InvalidInterval)]);
        assert!(!model.can_run(whole));
        assert!(model.can_run(fixed), "{:?}", model.setup_issues);
        let general = setup_report(model, empty).model_issues.clone().unwrap();
        assert_eq!(codes(&general), [(None, IssueCode::EmptyDomain)]);
        assert_eq!(
            general[0].message,
            "the domain is empty: every object is disabled or left out by the setup"
        );
        assert!(JobSpec::new(&project, fixed, None).is_ok());
    }

    #[test]
    fn disabled_lists_name_existing_entities_and_forget_deleted_ones() {
        let mut project = project();
        let slab = add(&mut project, "0", "10");
        let spare = add(&mut project, "10", "20");
        let group = project.create_node(NodeInput::group("empty")).unwrap();
        let p1 = project.create_excitation(port("p1", Face::ZMin)).unwrap();
        let p2 = project.create_excitation(port("p2", Face::ZMax)).unwrap();
        let screen = project
            .create_element(element("screen", "5", Circuit::resistor("1")))
            .unwrap();
        let out = project.create_output(s_parameters("s", None)).unwrap();

        let refused = |project: &mut Project, disabled: Disabled| {
            let error = project
                .create_setup(leaving_out("refused", disabled))
                .unwrap_err();
            assert!(matches!(error, ProjectError::InvalidSetup(_)));
            error.to_string()
        };
        assert_eq!(
            refused(
                &mut project,
                Disabled {
                    geometry: vec![NodeId(9)],
                    ..Disabled::default()
                }
            ),
            "disabled.geometry lists 9, which does not exist"
        );
        assert_eq!(
            refused(
                &mut project,
                Disabled {
                    outputs: vec![out, out],
                    ..Disabled::default()
                }
            ),
            "disabled.outputs lists 0 twice"
        );

        let all = Disabled {
            geometry: vec![slab, spare, group],
            elements: vec![screen],
            excitations: vec![p2],
            outputs: vec![out],
            tags: Vec::new(),
        };
        let id = project
            .create_setup(leaving_out("all", all.clone()))
            .unwrap();
        // Unlike a list of excitations to run, leaving one out does not
        // keep it from being deleted.
        project.delete_excitation(p2).unwrap();
        project.delete_object(spare).unwrap();
        project.delete_node(group, false).unwrap();
        project.delete_element(screen).unwrap();
        project.delete_output(out).unwrap();
        let disabled = |project: &Project| project.setup(id).unwrap().setup.disabled;
        assert_eq!(
            disabled(&project),
            Disabled {
                geometry: vec![slab],
                ..Disabled::default()
            }
        );
        // New geometry forgets what was left out.
        project
            .replace_geometry(vec![NodeInput::object(
                "new",
                VACUUM,
                Shape::interval("0", "1"),
            )])
            .unwrap();
        assert!(disabled(&project).is_empty());
        assert_eq!(project.setup(id).unwrap().setup.excitations, None);
        let _ = p1;

        // Files are checked on load.
        let text = serde_json::to_string(&project).unwrap();
        let broken = text.replacen(
            "\"solver\":\"fdtd_1d\"",
            "\"solver\":\"fdtd_1d\",\"disabled\":{\"excitations\":[7]}",
            1,
        );
        assert_ne!(broken, text);
        let error = serde_json::from_str::<Project>(&broken).unwrap_err();
        assert!(
            error.to_string().contains("disabled.excitations lists 7"),
            "{error}"
        );
    }

    fn anchor(node: &str, at: Option<&str>) -> Option<Anchor> {
        Some(Anchor {
            node: node.into(),
            at: at.map(Into::into),
        })
    }

    fn xz(x: &str, z: &str) -> Point<String> {
        Point::xz(x.into(), z.into())
    }

    fn at_anchor(node: &str, at: &str) -> Point<String> {
        Point {
            anchor: anchor(node, Some(at)),
            ..Point::new(None, None, None)
        }
    }

    fn load(name: &str, position: Point<String>, end: Option<Point<String>>) -> ElementInput {
        ElementInput {
            state: None,
            ports: Vec::new(),
            model: None,
            name: name.into(),
            position,
            end,
            circuit: Circuit::resistor("50"),
            placing: Default::default(),
        }
    }

    fn values(point: &Point<ExpressionValue>) -> [Option<Real>; 3] {
        [&point.x, &point.y, &point.z].map(|v| v.as_ref().and_then(ExpressionValue::constant))
    }

    fn near(a: [Option<Real>; 3], b: [Option<Real>; 3]) -> bool {
        a.iter().zip(&b).all(|(a, b)| match (a, b) {
            (Some(a), Some(b)) => (a - b).abs() < 1e-12,
            (None, None) => true,
            _ => false,
        })
    }

    /// A 2D project in meters with a vacuum space and a group `cell`
    /// turned by `turn` degrees and moved by (10, 0), holding a PEC `arm`
    /// from (0, 0) to (4, 2).
    fn anchored_project(turn: &str) -> Project {
        let mut project = Project::new(
            "anchored".into(),
            Dimension::Two,
            Units {
                length: LengthUnit::Meter,
                ..Units::default()
            },
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Two,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        project
            .create_object(ObjectInput::new(
                "space",
                VACUUM,
                Shape::rectangle(("-50", "-50"), ("50", "50")),
            ))
            .unwrap();
        project
            .create_node(
                NodeInput::group("cell")
                    .with_transform(Transform {
                        translate: Some(xz("10", "0")),
                        rotate: Some(turn.into()),
                        ..Transform::default()
                    })
                    .with_children(vec![NodeInput::object(
                        "arm",
                        PEC,
                        Shape::rectangle(("0", "0"), ("4", "2")),
                    )]),
            )
            .unwrap();
        project
    }

    #[test]
    fn anchored_and_parented_points_move_with_the_geometry() {
        let mut project = anchored_project("90");
        // 0.5 out of the middle of the arm's x_max side: z runs along its
        // normal, w.
        let anchored = project
            .create_element(load(
                "anchored",
                Point {
                    anchor: anchor("cell/arm", Some("x_max")),
                    ..Point::new(None, None, Some("0.5".into()))
                },
                None,
            ))
            .unwrap();
        // A load in the cell, its points in the cell's frame.
        let mut inside = load("inside", xz("1", "0"), Some(xz("1", "1")));
        inside.placing.parent = Some("cell".into());
        let inside = project.create_element(inside).unwrap();
        let mut monitor = OutputInput {
            name: "cell field".into(),
            kind: OutputKind::FieldMonitor {
                field: MonitorField::E,
                at: Sampling::Frequency {
                    frequency: "1.5".into(),
                },
                region: Some(Region {
                    min: xz("0", "0"),
                    max: xz("2", "1"),
                }),
                precision: Default::default(),
            },
            placing: Default::default(),
        };
        monitor.placing.parent = Some("cell".into());
        let monitor = project.create_output(monitor).unwrap();
        // Paths are stored as ids.
        let cell = project.resolve_node(&"cell".into()).unwrap();
        let arm = project.resolve_node(&"cell/arm".into()).unwrap();
        assert_eq!(
            project.element(inside).unwrap().placing.parent,
            Some(NodeRef::Id(cell))
        );
        assert_eq!(
            project.element(anchored).unwrap().position.anchor,
            anchor_id(arm, Some("x_max"))
        );

        // The arm's anchors, where they are: its x_max side's middle (4, 1)
        // turned to (−1, 4) and moved.
        let points = project.anchor_points(arm).unwrap();
        assert_eq!(points[0].at, None);
        let x_max = points
            .iter()
            .find(|point| point.at.as_deref() == Some("x_max"))
            .unwrap();
        assert!(x_max.flat);
        assert!((x_max.point.x.unwrap() - 9.0).abs() < 1e-12);
        assert!((x_max.point.z.unwrap() - 4.0).abs() < 1e-12);

        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        let element = |id| model.elements.iter().find(|e| e.id == id).unwrap();
        // (4, 1) + (0.5, 0) turned by 90° to (−1, 4.5), moved by (10, 0).
        assert!(near(
            values(&element(anchored).position),
            [Some(9.0), None, Some(4.5)]
        ));
        assert_eq!(element(anchored).position.anchor, None);
        assert!(near(
            values(&element(inside).position),
            [Some(10.0), None, Some(1.0)]
        ));
        assert!(near(
            values(element(inside).end.as_ref().unwrap()),
            [Some(9.0), None, Some(1.0)]
        ));
        let OutputKind::FieldMonitor {
            region: Some(region),
            ..
        } = &model.outputs.iter().find(|o| o.id == monitor).unwrap().kind
        else {
            unreachable!()
        };
        // The turn swaps the box's corners along x.
        assert!(near(values(&region.min), [Some(9.0), None, Some(0.0)]));
        assert!(near(values(&region.max), [Some(10.0), None, Some(2.0)]));

        // Turned off the axes, the box cannot be one; points still can.
        let mut project = anchored_project("30");
        let mut monitor_again = OutputInput {
            name: "cell field".into(),
            kind: OutputKind::FieldMonitor {
                field: MonitorField::E,
                at: Sampling::Frequency {
                    frequency: "1.5".into(),
                },
                region: Some(Region {
                    min: xz("0", "0"),
                    max: xz("2", "1"),
                }),
                precision: Default::default(),
            },
            placing: Default::default(),
        };
        monitor_again.placing.parent = Some("cell".into());
        let monitor = project.create_output(monitor_again).unwrap();
        project
            .create_element(load("anchored", at_anchor("cell/arm", "x_min·z_min"), None))
            .unwrap();
        let issues: Vec<_> = project
            .update_model()
            .issues
            .iter()
            .filter(|issue| issue.code == IssueCode::Unplaceable)
            .map(|issue| (issue.target, issue.field.clone()))
            .collect();
        assert_eq!(
            issues,
            [(IssueTarget::Output { id: monitor }, Some("region".into()))]
        );
    }

    fn anchor_id(id: NodeId, at: Option<&str>) -> Option<Anchor> {
        Some(Anchor {
            node: NodeRef::Id(id),
            at: at.map(Into::into),
        })
    }

    #[test]
    fn a_gap_spans_where_two_faces_overlap() {
        let mut project = anchored_project("0");
        for (name, (x0, z0), (x1, z1)) in [
            ("lower", ("0", "10"), ("6", "11")),
            ("upper", ("3", "14"), ("9", "15")),
        ] {
            project
                .create_object(ObjectInput::new(
                    name,
                    PEC,
                    Shape::rectangle((x0, z0), (x1, z1)),
                ))
                .unwrap();
        }
        let mut input = load(
            "across",
            at_anchor("lower", "z_max"),
            Some(at_anchor("upper", "z_min")),
        );
        input.placing.gap = true;
        let across = project.create_element(input.clone()).unwrap();
        let model = project.update_model().clone();
        assert!(model.is_valid(), "{:?}", model.issues);
        let element = model.elements.iter().find(|e| e.id == across).unwrap();
        assert!(near(
            values(&element.position),
            [Some(4.5), None, Some(11.0)]
        ));
        assert!(near(
            values(element.end.as_ref().unwrap()),
            [Some(4.5), None, Some(14.0)]
        ));

        // A gap's ends name flat faces and take no offsets.
        let refused =
            |input: ElementInput, project: &mut Project| match project.create_element(input) {
                Err(ProjectError::InvalidAnchor(message)) => message,
                other => panic!("{other:?}"),
            };
        let mut offset = input.clone();
        offset.name = "offset".into();
        offset.position.x = Some("1".into());
        assert!(refused(offset, &mut project).contains("no coordinates"));
        let mut corner = input.clone();
        corner.name = "corner".into();
        corner.position = at_anchor("lower", "x_max·z_max");
        assert!(refused(corner, &mut project).contains("not a flat face"));
        let mut lone = input;
        lone.name = "lone".into();
        lone.end = None;
        assert!(refused(lone, &mut project).contains("position and an end"));
    }

    #[test]
    fn anchors_name_nodes_and_features_that_exist() {
        let mut project = anchored_project("0");
        let refused = |point: Point<String>, project: &mut Project| match project
            .create_element(load("refused", point, None))
        {
            Err(ProjectError::InvalidAnchor(message)) => message,
            other => panic!("{other:?}"),
        };
        assert!(refused(at_anchor("cell/leg", "x_max"), &mut project).contains("no geometry node"));
        assert!(refused(at_anchor("cell/arm", "y_max"), &mut project).contains("no 'y_max'"));
        assert!(refused(at_anchor("cell", "top"), &mut project).contains("no 'top'"));
        // A group has its bounds' anchors.
        project
            .create_element(load("on cell", at_anchor("cell", "x_max"), None))
            .unwrap();
        // A group anchors at its origin.
        let at_cell = Point {
            anchor: anchor("cell", None),
            ..xz("1", "1")
        };
        project
            .create_element(load("at cell", at_cell, None))
            .unwrap();
        // Shapes and transforms take no anchors.
        let mut shape = Shape::rectangle(("0", "0"), ("1", "1"));
        let Shape::Box { min, .. } = &mut shape else {
            unreachable!()
        };
        min.anchor = anchor("cell", None);
        assert!(
            project
                .create_object(ObjectInput::new("anchored shape", PEC, shape))
                .unwrap_err()
                .to_string()
                .contains("takes no anchor")
        );
    }

    #[test]
    fn loads_go_with_their_nodes_and_anchors_hold_them() {
        let mut project = anchored_project("0");
        project.create_node(NodeInput::group("holder")).unwrap();
        let mut held = load("held", xz("1", "1"), None);
        held.placing.parent = Some("holder".into());
        let held = project.create_element(held).unwrap();
        let anchored = project
            .create_element(load("anchored", at_anchor("cell/arm", "center"), None))
            .unwrap();
        let holder = project.resolve_node(&"holder".into()).unwrap();
        let cell = project.resolve_node(&"cell".into()).unwrap();

        // Saved and read back, the places hold.
        let json = serde_json::to_value(&project.definition).unwrap();
        let read: ProjectDefinition = serde_json::from_value(json).unwrap();
        read.validate().unwrap();
        assert_eq!(
            read.elements.get(held).unwrap().placing().parent(),
            Some(holder)
        );

        // A disabled node, or one a setup leaves out, takes its loads along.
        project
            .update_node(
                holder,
                NodePatch {
                    enabled: Some(false),
                    ..Default::default()
                },
            )
            .unwrap();
        let ids: Vec<_> = project
            .update_model()
            .elements
            .iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(ids, [anchored]);
        project
            .update_node(
                holder,
                NodePatch {
                    enabled: Some(true),
                    ..Default::default()
                },
            )
            .unwrap();
        let resolved = crate::data::model::resolve_disabled(
            &project.definition,
            &Disabled {
                geometry: vec![holder],
                ..Disabled::default()
            },
        );
        assert_eq!(resolved.elements, [held]);

        // A disabled load is out of the model on its own, and back when
        // enabled; the flag is kept only while it is off.
        let switch = |project: &mut Project, enabled| {
            project
                .update_element(
                    anchored,
                    ElementPatch {
                        placing: crate::data::anchors::PlacingPatch {
                            enabled: Some(enabled),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                )
                .unwrap();
        };
        switch(&mut project, false);
        let ids: Vec<_> = project
            .update_model()
            .elements
            .iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(ids, [held]);
        let json =
            serde_json::to_value(project.definition.elements.get(anchored).unwrap()).unwrap();
        assert_eq!(json["enabled"], false);
        switch(&mut project, true);
        assert_eq!(project.update_model().elements.len(), 2);
        let json =
            serde_json::to_value(project.definition.elements.get(anchored).unwrap()).unwrap();
        assert!(json.get("enabled").is_none());

        // A load's own tags list it, switch it, and leave it out of a setup.
        let tag = |project: &mut Project, tags: Vec<String>| {
            project.update_element(
                anchored,
                ElementPatch {
                    placing: crate::data::anchors::PlacingPatch {
                        tags: Some(tags),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )
        };
        tag(&mut project, vec!["probe".into(), "probe".into()]).unwrap();
        assert_eq!(
            project
                .definition
                .elements
                .get(anchored)
                .unwrap()
                .placing()
                .tags,
            ["probe"]
        );
        let probe = project
            .geometry_tags()
            .into_iter()
            .find(|info| info.tag == "probe")
            .unwrap();
        assert_eq!((probe.nodes.len(), probe.elements), (0, vec![anchored]));
        let changed = project.set_tag_enabled("probe", false).unwrap();
        assert_eq!((changed.nodes.len(), changed.elements), (0, vec![anchored]));
        assert_eq!(project.update_model().elements.len(), 1);
        project.set_tag_enabled("probe", true).unwrap();
        let resolved = crate::data::model::resolve_disabled(
            &project.definition,
            &Disabled {
                tags: vec!["probe".into()],
                ..Disabled::default()
            },
        );
        assert_eq!(resolved.elements, [anchored]);
        assert!(tag(&mut project, vec![" padded".into()]).is_err());

        // Deleting a node: its loads only with its contents, and never one
        // anything else anchors to.
        let in_use = |result: Result<(), ProjectError>| match result {
            Err(ProjectError::InUse { users, .. }) => users,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            in_use(project.delete_node(holder, false)),
            ["element 'held'"]
        );
        assert_eq!(
            in_use(project.delete_node(cell, true)),
            ["element 'anchored'"]
        );
        assert_eq!(
            in_use(project.replace_geometry(Vec::new())),
            ["element 'held'", "element 'anchored'"]
        );
        project.delete_node(holder, true).unwrap();
        assert!(project.element(held).is_none());
        assert!(project.element(anchored).is_some());
    }

    #[test]
    fn anchors_have_frames_and_every_node_has_bounds_anchors() {
        let mut project = Project::new(
            "frames".into(),
            Dimension::Three,
            Units {
                length: LengthUnit::Meter,
                ..Units::default()
            },
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        let xyz =
            |x: &str, y: &str, z: &str| Point::new(Some(x.into()), Some(y.into()), Some(z.into()));
        let cuboid = |name: &str, min: Point<String>, max: Point<String>| {
            NodeInput::object(
                name,
                PEC,
                Shape::Box {
                    min,
                    max,
                    bevels: Vec::new(),
                },
            )
        };
        project
            .create_node(cuboid("block", xyz("0", "0", "0"), xyz("4", "2", "1")))
            .unwrap();
        // A pair of bars in a group moved up by 10 and turned about z.
        project
            .create_node(
                NodeInput::group("pair")
                    .with_transform(Transform {
                        translate: Some(xyz("0", "0", "10")),
                        rotate: Some("90".into()),
                        axis: Some(Axis::Z),
                        ..Transform::default()
                    })
                    .with_children(vec![
                        cuboid("a", xyz("0", "0", "0"), xyz("1", "1", "1")),
                        cuboid("b", xyz("3", "0", "0"), xyz("4", "1", "2")),
                    ]),
            )
            .unwrap();
        let block = project.resolve_node(&"block".into()).unwrap();
        let pair = project.resolve_node(&"pair".into()).unwrap();

        // x_max's frame: w along x, u along y.
        let anchors = project.anchor_points(block).unwrap();
        let x_max = anchors
            .iter()
            .find(|a| a.at.as_deref() == Some("x_max"))
            .unwrap();
        assert_eq!(
            (x_max.normal.x, x_max.normal.y, x_max.normal.z),
            (Some(1.0), Some(0.0), Some(0.0))
        );
        assert_eq!(
            (x_max.u.x, x_max.u.y, x_max.u.z),
            (Some(0.0), Some(1.0), Some(0.0))
        );
        let edge = anchors
            .iter()
            .find(|a| a.at.as_deref() == Some("x_max·z_max"))
            .unwrap();
        let h = 0.5f64.sqrt();
        assert!((edge.normal.x.unwrap() - h).abs() < 1e-12);
        assert!((edge.normal.z.unwrap() - h).abs() < 1e-12);

        // The group's bounds, from (0, 0, 0) to (4, 1, 2), turned and moved.
        let bounds = project.anchor_points(pair).unwrap();
        let top = bounds
            .iter()
            .find(|a| a.at.as_deref() == Some("z_max"))
            .unwrap();
        assert!(near(
            [top.point.x, top.point.y, top.point.z],
            [Some(-0.5), Some(2.0), Some(12.0)]
        ));
        // Its x_max now faces +y.
        let side = bounds
            .iter()
            .find(|a| a.at.as_deref() == Some("x_max"))
            .unwrap();
        assert!(near(
            [side.normal.x, side.normal.y, side.normal.z],
            [Some(0.0), Some(1.0), Some(0.0)]
        ));

        // Offsets run along the feature's u, v and w: z out of the face,
        // x along y there.
        let out = project
            .create_element(load(
                "out",
                Point {
                    anchor: anchor("block", Some("x_max")),
                    ..Point::new(Some("1".into()), None, Some("0.5".into()))
                },
                None,
            ))
            .unwrap();
        // A group's bounds anchor, in any order of its faces.
        let corner = project
            .create_element(load("corner", at_anchor("pair", "z_max·x_min"), None))
            .unwrap();
        // Placed, though the loads need ends and a domain to be valid.
        let model = project.update_model().clone();
        let element = |id| model.elements.iter().find(|e| e.id == id).unwrap();
        assert!(near(
            values(&element(out).position),
            [Some(4.5), Some(2.0), Some(0.5)]
        ));
        // (0, 0.5, 2) turned about z to (−0.5, 0, 2), moved up by 10.
        assert!(near(
            values(&element(corner).position),
            [Some(-0.5), Some(0.0), Some(12.0)]
        ));

        // Names that are no anchors are refused, listing what there is.
        let error = project
            .create_element(load("bad", at_anchor("pair", "top"), None))
            .unwrap_err();
        assert!(error.to_string().contains("bounds"), "{error}");
    }

    #[test]
    fn nodes_are_placed_on_anchors_and_may_leave_their_parents() {
        use crate::data::node::Place;
        let mut project = Project::new(
            "placing".into(),
            Dimension::Three,
            Units {
                length: LengthUnit::Meter,
                ..Units::default()
            },
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();
        // Tests set the padding they rely on.
        project
            .update_domain(crate::data::domain::DomainPatch {
                padding: Some(crate::data::domain::Faces::all(
                    crate::data::domain::Dimension::Three,
                    "0".to_owned(),
                )),
                ..Default::default()
            })
            .unwrap();
        let xyz =
            |x: &str, y: &str, z: &str| Point::new(Some(x.into()), Some(y.into()), Some(z.into()));
        let cuboid = |name: &str, min: Point<String>, max: Point<String>| {
            NodeInput::object(
                name,
                PEC,
                Shape::Box {
                    min,
                    max,
                    bevels: Vec::new(),
                },
            )
        };
        let on = |node: &str, at: &str, by: Option<&str>| {
            Some(Place {
                on: Anchor {
                    node: node.into(),
                    at: Some(at.into()),
                },
                by: by.map(Into::into),
            })
        };
        project
            .create_node(cuboid("substrate", xyz("0", "0", "0"), xyz("4", "2", "1")))
            .unwrap();
        // Mated: its bottom on the substrate's top.
        let patch = project
            .create_node(NodeInput {
                place: on("substrate", "z_max", Some("z_min")),
                ..cuboid("patch", xyz("-1", "-1", "0"), xyz("1", "1", "0.1"))
            })
            .unwrap();
        // Mated on a side: it stands out along x.
        let stand = project
            .create_node(NodeInput {
                place: on("substrate", "x_max", Some("z_min")),
                ..cuboid("stand", xyz("0", "0", "0"), xyz("1", "1", "2"))
            })
            .unwrap();
        // A work plane: its z along the face's normal, moved 0.5 out.
        let mark = project
            .create_node(NodeInput {
                place: on("substrate", "x_max", None),
                ..cuboid("mark", xyz("0", "0", "0"), xyz("0.1", "0.1", "0.1")).with_transform(
                    Transform {
                        translate: Some(xyz("0", "0", "0.5")),
                        ..Transform::default()
                    },
                )
            })
            .unwrap();
        // Placed from inside a moved group, it still lands on its anchor.
        project
            .create_node(
                NodeInput::group("far")
                    .with_transform(Transform {
                        translate: Some(xyz("100", "0", "0")),
                        ..Transform::default()
                    })
                    .with_children(vec![NodeInput {
                        place: on("substrate", "z_max", Some("z_min")),
                        ..cuboid("lid", xyz("0", "0", "0"), xyz("1", "1", "1"))
                    }]),
            )
            .unwrap();
        let lid = project.resolve_node(&"far/lid".into()).unwrap();
        // Top level: the group's transform doesn't move it.
        let probe = project
            .create_node(
                NodeInput::group("raised")
                    .with_transform(Transform {
                        translate: Some(xyz("0", "0", "50")),
                        ..Transform::default()
                    })
                    .with_children(vec![NodeInput {
                        top_level: true,
                        ..cuboid("probe", xyz("10", "0", "0"), xyz("11", "1", "1"))
                    }]),
            )
            .unwrap();
        let _ = probe;

        let center = |project: &Project, id| {
            let anchors = project.anchor_points(id).unwrap();
            let center = anchors
                .iter()
                .find(|a| a.at.as_deref() == Some("center"))
                .unwrap();
            [center.point.x, center.point.y, center.point.z]
        };
        assert!(near(
            center(&project, patch),
            [Some(2.0), Some(1.0), Some(1.05)]
        ));
        assert!(near(
            center(&project, stand),
            [Some(5.0), Some(1.0), Some(0.5)]
        ));
        assert!(near(
            center(&project, mark),
            [Some(4.55), Some(1.05), Some(0.55)]
        ));
        assert!(near(
            center(&project, lid),
            [Some(2.0), Some(1.0), Some(1.5)]
        ));

        let model = project.update_model().clone();
        assert!(
            !model
                .issues
                .iter()
                .any(|i| i.code == IssueCode::Unplaceable),
            "{:?}",
            model.issues
        );
        let holds = |name: &str, at: [Real; 3]| {
            let object = model.geometry.iter().find(|o| o.name == name).unwrap();
            let outline = object.outline(Dimension::Three).unwrap();
            outline.contains(&Point::new(Some(at[0]), Some(at[1]), Some(at[2])))
        };
        assert!(holds("patch", [2.9, 1.9, 1.05]));
        assert!(holds("stand", [5.9, 1.0, 0.5]));
        assert!(holds("far/lid", [2.0, 1.0, 1.5]));
        assert!(holds("raised/probe", [10.5, 0.5, 0.5]));
        assert!(!holds("raised/probe", [10.5, 0.5, 50.5]));

        // A following placement moves with its target.
        project
            .update_node(
                project.resolve_node(&"substrate".into()).unwrap(),
                NodePatch {
                    shape: Some(Shape::Box {
                        min: xyz("0", "0", "0"),
                        max: xyz("4", "2", "3"),
                        bevels: Vec::new(),
                    }),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(near(
            center(&project, patch),
            [Some(2.0), Some(1.0), Some(3.05)]
        ));

        // Cycles are refused: on itself, on what is in it, round a chain.
        let error = project
            .update_node(
                patch,
                NodePatch {
                    place: Some(on("patch", "z_max", None)),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(error.to_string().contains("cycle"), "{error}");
        let error = project
            .update_node(
                project.resolve_node(&"far".into()).unwrap(),
                NodePatch {
                    place: Some(on("far/lid", "z_max", None)),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(error.to_string().contains("cycle"), "{error}");
        let error = project
            .update_node(
                project.resolve_node(&"substrate".into()).unwrap(),
                NodePatch {
                    place: Some(on("stand", "z_max", None)),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(error.to_string().contains("cycle"), "{error}");
        // Own features that don't exist are refused.
        let error = project
            .update_node(
                patch,
                NodePatch {
                    place: Some(on("substrate", "z_max", Some("top"))),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(error.to_string().contains("place.by"), "{error}");

        // What is placed on keeps its target.
        let substrate = project.resolve_node(&"substrate".into()).unwrap();
        assert!(matches!(
            project.delete_node(substrate, false),
            Err(ProjectError::InUse { .. })
        ));

        // In a copy node, a top-level node is left once.
        project
            .create_node(
                NodeInput::new(
                    "row",
                    NodeKind::Array {
                        cells: None,
                        steps: vec![crate::data::copies::LatticeStep {
                            count: "3".into(),
                            step: xyz("5", "0", "0"),
                        }],
                    },
                )
                .with_children(vec![NodeInput {
                    top_level: true,
                    ..cuboid("solo", xyz("20", "0", "0"), xyz("21", "1", "1"))
                }]),
            )
            .unwrap();
        let model = project.update_model().clone();
        let solo: Vec<_> = model
            .geometry
            .iter()
            .filter(|o| o.name == "row/solo")
            .collect();
        assert_eq!(solo.len(), 1);
        assert!(!matches!(solo[0].body, Body::Boolean { .. }));

        // Saved and loaded, placements keep their targets by id.
        let json = serde_json::to_string(&project.definition().geometry).unwrap();
        assert!(json.contains("\"place\""), "{json}");
        assert!(json.contains("\"top_level\":true"), "{json}");
    }
}

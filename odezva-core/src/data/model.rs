//! The model computed from a project definition on request.
//!
//! Edits to a project only mark its model dirty; [`Model::build`] runs when the
//! user (or a script) asks for an update. Coloring and the mesh will join
//! here.
//!
//! All model values are SI: meters, hertz, seconds. Project expressions are
//! written in the project's units and converted here.

use crate::{
    Real,
    data::{
        capability::Capabilities,
        copies::{Binding, PointGroup},
        domain::{Boundary, Dimension, Face, Faces},
        element::{Circuit, ElementId, ElementPort, Elements},
        excitation::{
            ExcitationCopy, ExcitationId, ExcitationKind, Excitations, Mode, PortRegion, System,
            Terminal,
        },
        field::{
            ExprField, FieldSet, FieldSpec, Quantity, copy_variables, field_values, field_values_at,
        },
        geometry::{Axis, Bounds, Point},
        material::{
            DispersionTable, LossTangent, LossTangentFit, MaterialColor, MaterialId, MaterialKind,
            NormalMaterial, TableFit, loss_tangent, wraps,
        },
        node::{NodeId, NodeKind, Nodes, Operation},
        object::Shape,
        output::{Component, MAX_ORDER, Orders, OutputId, OutputKind, Outputs, Sampling},
        part_model::{Measured, PartData, PartModels},
        placing::{Placer, move_excitation, move_spots},
        project::{FREQUENCY_END, FREQUENCY_START, ProjectDefinition},
        setup::{
            DRIVE_AMPLITUDE, DRIVE_DELAY, DRIVE_PHASE, Disabled, Drive, SetupId, SolverSetup,
            Switchable,
        },
        shapes::{Outline, ShapeError, Solid, constant_shape},
        signal::{SignalId, SignalKind, Signals},
        touchstone_block::{BlockFit, RECIPROCITY, TouchstoneBlock},
        transform::{Affine, constant_transform},
        units::{FrequencyUnit, Interval, Units},
    },
    expressions::{
        CopyIndex,
        engine::{Engine, ExpressionErrorKind, ExpressionValue, VariableDependencies},
    },
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    f64::consts::{FRAC_PI_2, PI},
};

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    /// Increases with every build of a project's model.
    pub revision: u64,
    /// The project's units. Setup settings stay in them: only the solver
    /// knows each setting's quantity.
    pub units: Units,
    /// In Hz.
    pub frequencies_of_interest: Interval<ExpressionValue>,
    /// Hz: for a part solving a slice of a split job's band, the highest
    /// frequency of interest the mesh resolves, the whole job's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh_frequency: Option<f64>,
    pub domain: ModelDomain,
    /// Materials the domain and the objects use, in id order.
    pub materials: Vec<ModelMaterial>,
    /// Objects in id order.
    pub geometry: Vec<ModelObject>,
    /// Sheets, conductors of no thickness, in the tree's order, each copy
    /// its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sheets: Vec<ModelSheet>,
    /// Thin wires, in the tree's order, each copy its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wires: Vec<ModelWire>,
    /// The nodes that copy their contents, in the tree's order, for
    /// solvers that reduce a run by a symmetry or a lattice. Their copies
    /// are already in `geometry` and `elements`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copies: Vec<ModelCopies>,
    /// Lumped elements, in id order.
    pub elements: Vec<ModelElement>,
    /// Signals the excitations use, in id order.
    pub signals: Vec<ModelSignal>,
    /// Excitations in id order.
    pub excitations: Vec<ModelExcitation>,
    /// Outputs in id order. S-parameters always list their ports here.
    pub outputs: Vec<ModelOutput>,
    /// Setups in id order. Their excitation lists are always resolved here.
    pub setups: Vec<ModelSetup>,
    /// Problems that make the model unusable for any solver run.
    pub issues: Vec<ModelIssue>,
    /// What runs but may not give what you expect. Warnings never block a
    /// run.
    #[serde(default = "Vec::new")]
    pub warnings: Vec<ModelIssue>,
    /// Where masked arrays' objects and sheets would have faces with every
    /// cell there, in its top state: meshers put lines there too, so a
    /// cell turning on or off does not move the mesh.
    #[serde(default, skip_serializing_if = "MaskPlanes::is_empty")]
    pub mask_planes: MaskPlanes,
    /// Problems with each setup's own fields. What its solver does not
    /// support, the job service checks against the solver. One entry per
    /// setup, in id order.
    pub setup_issues: Vec<SetupIssues>,
}

/// Positions along x, y and z, in meters, sorted, each once.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MaskPlanes {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub x: Vec<Real>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub y: Vec<Real>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub z: Vec<Real>,
}

impl MaskPlanes {
    pub fn is_empty(&self) -> bool {
        self.x.is_empty() && self.y.is_empty() && self.z.is_empty()
    }

    /// Those along axis `axis`: 0 for x, 1 for y, 2 for z.
    pub fn along(&self, axis: usize) -> &[Real] {
        match axis {
            0 => &self.x,
            1 => &self.y,
            _ => &self.z,
        }
    }
}

/// A setup with its settings in project units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelSetup {
    pub id: SetupId,
    pub name: String,
    pub setup: SolverSetup<ExpressionValue>,
}

/// The problems of one setup.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetupIssues {
    pub setup: SetupId,
    pub issues: Vec<ModelIssue>,
    /// For a setup that leaves entities out: the general issues of its own
    /// model, which replace the model's `issues` for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_issues: Option<Vec<ModelIssue>>,
}

/// The computational domain, in meters.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelDomain {
    pub dimension: Dimension,
    pub background: MaterialId,
    pub padding: Faces<ExpressionValue>,
    /// The faces whose padding is automatic: at least the length it comes
    /// to here, and a solver may pad them further where it needs room.
    #[serde(default)]
    pub auto_padding: Vec<Face>,
    pub boundaries: Faces<Boundary>,
    /// The objects' bounding box plus padding. `None` when it
    /// cannot be computed (no objects, or an issue in their bounds or the
    /// padding).
    pub extent: Option<Bounds>,
}

/// A material with its properties in SI units. Varying properties carry a
/// preview value; a solver evaluates them where and when it needs them.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelMaterial {
    pub id: MaterialId,
    pub name: String,
    pub kind: MaterialKind<ExpressionValue>,
    /// The preview color views draw: channels from 0 to 1, constant or,
    /// when the color is parametrized, varying with preview values.
    pub preview_color: MaterialColor<ExpressionValue>,
    /// A loss tangent as the Debye terms time-domain solvers run, when its
    /// fields and `epsilon_r` have valid constant values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loss_tangent_fit: Option<LossTangentFit>,
    /// The same for a magnetic loss tangent and `mu_r`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub magnetic_loss_tangent_fit: Option<LossTangentFit>,
    /// A dispersion table's poles, when it could be fitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispersion_table_fit: Option<TableFit>,
    /// The same for a magnetic dispersion table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub magnetic_dispersion_table_fit: Option<TableFit>,
}

/// One side of a normal material's loss: ε with the loss tangent and the
/// electric dispersion terms, or μ with the magnetic ones.
struct LossSide<'a> {
    relative_name: &'static str,
    relative: &'a ExpressionValue,
    loss_name: &'static str,
    loss: Option<&'a LossTangent<ExpressionValue>>,
    dispersion_name: &'static str,
    dispersive: bool,
}

impl<'a> LossSide<'a> {
    fn both(normal: &'a NormalMaterial<ExpressionValue>) -> [Self; 2] {
        [
            LossSide {
                relative_name: "epsilon_r",
                relative: &normal.epsilon_r,
                loss_name: "loss_tangent",
                loss: normal.loss_tangent.as_ref(),
                dispersion_name: "electric",
                dispersive: !normal.electric_dispersion.is_empty(),
            },
            LossSide {
                relative_name: "mu_r",
                relative: &normal.mu_r,
                loss_name: "magnetic_loss_tangent",
                loss: normal.magnetic_loss_tangent.as_ref(),
                dispersion_name: "magnetic",
                dispersive: !normal.magnetic_dispersion.is_empty(),
            },
        ]
    }

    /// The relative value, tan δ and frequency when all three are constant
    /// and in range.
    fn values(&self) -> Option<(f64, f64, f64)> {
        let loss = self.loss?;
        Some((
            self.relative.constant().filter(|&value| value > 0.0)?,
            loss.tan_delta.constant().filter(|&value| value >= 0.0)?,
            loss.frequency.constant().filter(|&value| value > 0.0)?,
        ))
    }

    /// The Debye terms: `None` without a loss tangent, or when a value is
    /// missing, varying, out of range, or the loss too large.
    fn fit(&self) -> Option<LossTangentFit> {
        let (relative, tan_delta, frequency) = self.values()?;
        loss_tangent::fit(relative, tan_delta, frequency)
    }
}

/// The fits of a material's electric and magnetic loss tangents.
fn loss_tangent_fits(
    kind: &MaterialKind<ExpressionValue>,
) -> (Option<LossTangentFit>, Option<LossTangentFit>) {
    let MaterialKind::Normal(normal) = kind else {
        return (None, None);
    };
    let [electric, magnetic] = LossSide::both(normal);
    (electric.fit(), magnetic.fit())
}

/// The fits of a material's electric and magnetic dispersion tables, each
/// with why it failed.
fn table_fits(kind: &MaterialKind<ExpressionValue>) -> [(Option<TableFit>, Option<String>); 2] {
    let fit = |table: Option<&DispersionTable>| match table.map(DispersionTable::fit) {
        None => (None, None),
        Some(Ok(fit)) => (Some(fit), None),
        Some(Err(error)) => (None, Some(error)),
    };
    let MaterialKind::Normal(normal) = kind else {
        return [(None, None), (None, None)];
    };
    [
        fit(normal.dispersion_table.as_ref()),
        fit(normal.magnetic_dispersion_table.as_ref()),
    ]
}

/// Checks that a dispersion table is the only description of its side's
/// dispersion, and that it was fitted.
fn check_tables(
    material: &ModelMaterial,
    failures: &[Option<String>; 2],
    issues: &mut Vec<ModelIssue>,
) {
    let MaterialKind::Normal(normal) = &material.kind else {
        return;
    };
    let target = IssueTarget::Material { id: material.id };
    let name = &material.name;
    let sides = [
        (
            "dispersion_table",
            &normal.dispersion_table,
            !normal.electric_dispersion.is_empty(),
            normal.loss_tangent.is_some(),
            "electric",
            "loss tangent",
        ),
        (
            "magnetic_dispersion_table",
            &normal.magnetic_dispersion_table,
            !normal.magnetic_dispersion.is_empty(),
            normal.magnetic_loss_tangent.is_some(),
            "magnetic",
            "magnetic loss tangent",
        ),
    ];
    for ((field, table, terms, loss, kind, loss_name), failure) in sides.into_iter().zip(failures) {
        if table.is_none() {
            continue;
        }
        let what = field.replace('_', " ");
        if terms || loss {
            let other = if terms {
                format!("{kind} dispersion terms")
            } else {
                format!("a {loss_name}")
            };
            issues.push(ModelIssue {
                target,
                field: Some(field.into()),
                code: IssueCode::Conflict,
                message: format!("material '{name}' has both a {what} and {other}; use one"),
            });
        }
        if let Some(failure) = failure {
            issues.push(ModelIssue {
                target,
                field: Some(field.into()),
                code: IssueCode::OutOfRange,
                message: format!("material '{name}''s {what}: {failure}"),
            });
        }
    }
}

/// What fills one material in the model: an object, or a boolean of the
/// geometry tree with its operands. Where they overlap, the later in the
/// model wins.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelObject {
    /// The object's or boolean's node.
    pub id: NodeId,
    /// Its path in the tree.
    pub name: String,
    pub material: MaterialId,
    pub body: Body,
}

/// A sheet where it is: its profile laid flat at `at` across `axis`, then
/// moved by `transform`.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelSheet {
    pub id: NodeId,
    /// Its path in the tree.
    pub name: String,
    pub material: MaterialId,
    pub axis: Axis,
    pub at: ExpressionValue,
    pub profile: Box<Shape<ExpressionValue>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thickness: Option<ExpressionValue>,
    #[serde(default, skip_serializing_if = "Affine::is_identity")]
    pub transform: Affine,
}

impl ModelSheet {
    /// Its outline where it is: a solid of no thickness, whose surface is
    /// the sheet. `None` while a field is not constant.
    pub fn outline(&self, dimension: Dimension) -> Option<Outline> {
        let profile = constant_shape(&self.profile)?;
        Some(
            Outline::sheet(self.axis, self.at.constant()?, &profile, dimension)
                .ok()?
                .transformed(&self.transform),
        )
    }

    /// Its plane where it is: the axis across it and its place along that
    /// axis, m. `None` while `at` is not constant, or when its transform
    /// tilts it off the axes.
    pub fn plane(&self) -> Option<(Axis, Real)> {
        let at = self.at.constant()?;
        let a = self.axis.index();
        let normal: [Real; 3] = std::array::from_fn(|row| self.transform.matrix[row][a]);
        // The normal moves with the matrix's inverse transpose; for maps
        // that keep the axes, a column of the matrix points the same way.
        let axis = (0..3).max_by(|&i, &j| normal[i].abs().total_cmp(&normal[j].abs()))?;
        let size = normal[axis].abs();
        if (0..3).any(|i| i != axis && normal[i].abs() > 1e-9 * size) {
            return None;
        }
        let mut point = [0.0; 3];
        point[a] = at;
        Some((Axis::ALL[axis], self.transform.apply(point)[axis]))
    }
}

impl ModelSheet {
    /// Its conductance per square (S) when it lets fields through: a lossy
    /// metal of `metal` (σ in S/m, μ_r) whose thickness is within the skin
    /// depth at `max_frequency` (Hz), so σ·t. `None` for PEC and for metal
    /// thicker than that, which is opaque: a conductor whose two faces
    /// carry its surface impedance.
    pub fn conductance(&self, metal: Option<(Real, Real)>, max_frequency: Real) -> Option<Real> {
        let (sigma, mu_r) = metal?;
        let thickness = self.thickness.as_ref()?.constant()?;
        let mu = mu_r * 4e-7 * std::f64::consts::PI;
        let depth = 1.0 / (std::f64::consts::PI * max_frequency * mu * sigma).sqrt();
        (thickness <= depth).then_some(sigma * thickness)
    }
}

/// A thin wire where it is.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelWire {
    pub id: NodeId,
    /// Its path in the tree.
    pub name: String,
    pub material: MaterialId,
    /// Its path's points where they are, (x, y, z) in m; it runs along x,
    /// then y, then z from each to the next, or straight.
    pub points: Vec<[Real; 3]>,
    /// m.
    pub radius: Real,
    /// It runs straight from each point to the next, at any angle.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub straight: bool,
}

impl ModelWire {
    /// Its straight runs, each along one axis, in order: (axis, start,
    /// end), empty ones left out. A straight wire's pieces are not runs.
    pub fn runs(&self) -> Vec<(Axis, [Real; 3], [Real; 3])> {
        if self.straight {
            return Vec::new();
        }
        let mut runs = Vec::new();
        for pair in self.points.windows(2) {
            let mut at = pair[0];
            for axis in 0..3 {
                if at[axis] != pair[1][axis] {
                    let mut next = at;
                    next[axis] = pair[1][axis];
                    runs.push((Axis::ALL[axis], at, next));
                    at = next;
                }
            }
        }
        runs
    }
}

/// A node that copies its contents: an array, a mirror, a polar or a
/// symmetric node.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelCopies {
    pub id: NodeId,
    /// Its path in the tree.
    pub name: String,
    /// The node's kind: `array`, `mirror`, `polar` or `symmetric`.
    pub kind: String,
    /// A symmetric node's point group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<PointGroup>,
    /// Each copy as a map of space, the identity first. Inside other copy
    /// nodes, the maps of their copy 0.
    pub copies: Vec<ModelCopy>,
    /// Its copies differ, as their expressions use its copy indices: a
    /// pattern, not a symmetry or lattice a solver may reduce a run by.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pattern: bool,
    /// Its copies have their own excitations (`excitations: "copy"`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub excitations: bool,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelCopy {
    /// Its place: per direction in an array, one number otherwise.
    pub index: Vec<usize>,
    pub map: Affine,
    /// Its state in a masked array, `$m`; a copy left out is not listed.
    #[serde(default, skip_serializing_if = "is_zero_state")]
    pub state: u32,
}

fn is_zero_state(state: &u32) -> bool {
    *state == 0
}

/// A body's points: a shape where it is, or a combination of bodies.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Body {
    /// An object's shape in meters; `transform` composes its own transform
    /// with those of the nodes it is in.
    Shape {
        /// The object's node.
        id: NodeId,
        /// Boxed: a shape is far larger than a boolean's list of operands.
        shape: Box<Shape<ExpressionValue>>,
        /// Maps the shape's points to where they are; absent is the
        /// identity.
        #[serde(default, skip_serializing_if = "Affine::is_identity")]
        transform: Affine,
    },
    /// Its operands combined, in order; never empty.
    Boolean {
        operation: Operation,
        #[cfg_attr(feature = "openapi", schema(no_recursion))]
        operands: Vec<Body>,
    },
    /// A mesh node's closed triangle mesh in its file's numbers;
    /// `transform` takes them to where they are, in meters, the node's
    /// scale included.
    Mesh {
        id: NodeId,
        mesh: crate::data::mesh::MeshData,
        transform: Affine,
    },
    /// A boolean with edges beveled where its operands' faces meet.
    Beveled {
        /// The boolean's node.
        id: NodeId,
        #[cfg_attr(feature = "openapi", schema(no_recursion))]
        inner: Box<Body>,
        bevels: Vec<ModelBevel>,
    },
    /// An offset node's child grown by `distance`, m; shrunk when
    /// negative.
    Offset {
        id: NodeId,
        #[cfg_attr(feature = "openapi", schema(no_recursion))]
        inner: Box<Body>,
        distance: ExpressionValue,
    },
    /// A shell node's wall of `thickness`, m, on `side` of its child's
    /// surface, without one on its `open` faces.
    Shell {
        id: NodeId,
        #[cfg_attr(feature = "openapi", schema(no_recursion))]
        inner: Box<Body>,
        thickness: ExpressionValue,
        side: crate::data::node::ShellSide,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        open: Vec<String>,
    },
}

/// A bevel of a boolean's edge in meters.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelBevel {
    /// The faces that meet at the edge: each an operand object's node and
    /// one of its shape's faces. Every copy of a copied operand counts.
    pub faces: [ModelFace; 2],
    pub fillet: bool,
    /// The fillet's radius or the chamfer's setback, m.
    pub size: ExpressionValue,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelFace {
    pub node: NodeId,
    pub face: String,
}

impl Body {
    /// Its shapes with their nodes and transforms, in order.
    pub fn leaves(&self) -> Vec<(NodeId, &Shape<ExpressionValue>, &Affine)> {
        match self {
            Body::Shape {
                id,
                shape,
                transform,
            } => vec![(*id, shape, transform)],
            Body::Boolean { operands, .. } => operands.iter().flat_map(Body::leaves).collect(),
            Body::Beveled { inner, .. }
            | Body::Offset { inner, .. }
            | Body::Shell { inner, .. } => inner.leaves(),
            Body::Mesh { .. } => Vec::new(),
        }
    }

    /// Its meshes' nodes, in order.
    pub fn meshes(&self) -> Vec<NodeId> {
        match self {
            Body::Mesh { id, .. } => vec![*id],
            Body::Boolean { operands, .. } => operands.iter().flat_map(Body::meshes).collect(),
            Body::Beveled { inner, .. }
            | Body::Offset { inner, .. }
            | Body::Shell { inner, .. } => inner.meshes(),
            Body::Shape { .. } => Vec::new(),
        }
    }

    pub fn is_boolean(&self) -> bool {
        matches!(self, Body::Boolean { .. } | Body::Beveled { .. })
    }

    /// Its shapes, when it is one or a union of them, as copy nodes make:
    /// together they fill what it fills, each alone. `None` when it
    /// subtracts or intersects.
    pub fn union_parts(&self) -> Option<Vec<&Body>> {
        match self {
            Body::Shape { .. } | Body::Mesh { .. } => Some(vec![self]),
            Body::Boolean {
                operation: Operation::Union,
                operands,
            } => operands
                .iter()
                .map(Body::union_parts)
                .collect::<Option<Vec<_>>>()
                .map(|parts| parts.concat()),
            Body::Boolean { .. }
            | Body::Beveled { .. }
            | Body::Offset { .. }
            | Body::Shell { .. } => None,
        }
    }
}

/// A lumped element with its fields in SI units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelElement {
    pub id: ElementId,
    pub name: String,
    pub position: Point<ExpressionValue>,
    /// In 2D, the other end of the edge it spans in the plane.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<Point<ExpressionValue>>,
    /// A multiport block's ports past the first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<ElementPort<ExpressionValue>>,
    pub circuit: Circuit<ExpressionValue>,
    /// Which copy it is, when it sits in copy nodes: their indices, the
    /// outermost node's first. Its name ends in them, as `load[2][1,0]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub index: Vec<usize>,
    /// The values of `$i`, `$j`, `$k` and `$n` for it, with which a solver
    /// evaluates its values that vary in time.
    #[serde(default, skip_serializing_if = "CopyIndex::is_zero")]
    pub indices: CopyIndex,
    /// A Touchstone block's admittance, when it could be fitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_fit: Option<BlockFit>,
}

/// A signal with its fields in SI units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelSignal {
    pub id: SignalId,
    pub name: String,
    pub kind: SignalKind<ExpressionValue>,
    /// The frequency band the signal covers, in Hz, for solvers that work
    /// per frequency. `None` for waveform expressions, whose spectrum is not
    /// analyzed, or when the band cannot be computed.
    pub band: Option<Interval<Real>>,
}

/// An excitation with its fields in SI units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelExcitation {
    pub id: ExcitationId,
    /// Its name; in copy nodes that copy excitations, with its copy's
    /// indices, as `feed[2][1,0]`.
    pub name: String,
    pub signal: SignalId,
    pub kind: ExcitationKind<ExpressionValue>,
    /// Its copy's number, as its terminals give it; 0 when not copied.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub copy: u32,
    /// Its index in each copy node that copies it, the outermost first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub index: Vec<usize>,
    /// The values of `$i`, `$j`, `$k` and `$n` for it, with which drives
    /// of it were evaluated.
    #[serde(default, skip_serializing_if = "CopyIndex::is_zero")]
    pub indices: CopyIndex,
}

impl ModelExcitation {
    /// Its terminal of `mode`.
    pub fn terminal(&self, mode: usize) -> Terminal {
        Terminal::of(self.id, self.copy, mode)
    }

    pub fn source(&self) -> ExcitationCopy {
        ExcitationCopy {
            excitation: self.id,
            copy: self.copy,
        }
    }

    /// Whether it is the excitation copy of `terminal`.
    pub fn has(&self, terminal: Terminal) -> bool {
        self.id == terminal.excitation && self.copy == terminal.copy
    }
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// An output with its fields in SI units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelOutput {
    pub id: OutputId,
    /// Its name; in copy nodes, with its copy's indices, as `probe[2]`.
    pub name: String,
    pub kind: OutputKind<ExpressionValue>,
    /// Its copy's number, as its results give it; 0 when not copied.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub copy: u32,
    /// Its index in each copy node it is in, the outermost first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub index: Vec<usize>,
}

/// A problem that makes the model unusable for a solver run.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelIssue {
    /// The entity the issue concerns.
    pub target: IssueTarget,
    /// The entity's field the issue concerns, if one: `start`,
    /// `electric_dispersion[0].delta`, …
    pub field: Option<String>,
    pub code: IssueCode,
    pub message: String,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IssueTarget {
    FrequenciesOfInterest,
    Domain,
    Material {
        id: MaterialId,
    },
    /// A node of the geometry tree.
    Node {
        id: NodeId,
    },
    Element {
        id: ElementId,
    },
    Signal {
        id: SignalId,
    },
    Excitation {
        id: ExcitationId,
    },
    Output {
        id: OutputId,
    },
    Setup {
        id: SetupId,
    },
}

/// Machine-readable kind of a [`ModelIssue`].
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueCode {
    /// A field depends on an application variable it may not use.
    VariableNotAllowed,
    /// A field has no value: a syntax error, unknown parameter, cycle,
    /// numerical error or similar.
    Unevaluable,
    /// An interval's start is not below its end.
    InvalidInterval,
    /// A value outside its allowed range, such as a negative frequency.
    OutOfRange,
    /// Two elements in the same place.
    Overlap,
    /// A drawn board's copper of two nets that touches, or comes closer
    /// than the board's clearance.
    Clearance,
    /// A drawn board's copper that reaches past its outline, which a made
    /// board cuts off.
    PastOutline,
    /// A shape that is not a simple figure: a polygon whose edges cross or
    /// that has no area, or a ring whose inner radius is not below its
    /// outer.
    InvalidShape,
    /// The domain has no extent: there are no objects to size it by.
    EmptyDomain,
    /// Boundaries that do not fit together, such as a periodic face whose
    /// opposite face is not periodic, or a port on a face that is not open.
    BoundaryMismatch,
    /// Two ports on the same face.
    PortConflict,
    /// Something the project's dimension does not have, such as the z
    /// component of a field in 1D.
    DimensionMismatch,
    /// A position outside the computational domain.
    OutsideDomain,
    /// A reference to the wrong kind of entity, such as S-parameters of an
    /// excitation that is not a port, or to none at all.
    InvalidReference,
    /// Something the setup's solver does not support.
    Unsupported,
    /// A setting the solver does not have, or a value of the wrong kind.
    InvalidSetting,
    /// Two settings that cannot be used together, such as a loss tangent
    /// and electric dispersion terms.
    Conflict,
    /// An object or boolean that fills nothing: it has no material and is
    /// not inside a boolean that gives one.
    MissingMaterial,
    /// A warning: an operand of a boolean has a material, which the
    /// boolean's replaces.
    UnusedMaterial,
    /// A warning: a boolean with nothing to combine, or nothing left to
    /// subtract from, which fills nothing.
    EmptyBoolean,
    /// A warning: a shell whose wall is as thick as its child, which it
    /// fills whole.
    ThickWall,
    /// A warning: a tube whose line comes back within twice its radius of
    /// itself, so that its parts overlap.
    TubeCrossing,
    /// A warning: a board's parts that run on their ideal values, with no
    /// measured model, or an element that names a part model the project
    /// doesn't have.
    IdealParts,
    /// A warning: a part model whose frequencies don't cover the
    /// frequencies of interest.
    ModelBand,
    /// A warning: a part model of two ports that look like neither a part
    /// in series nor one in shunt, which is not used.
    PartModelUnusable,
    /// A warning: a part model measured in shunt, used as a series element.
    ShuntModel,
    /// A warning: a diode that runs as a measured network, linear.
    DiodeLinearized,
    /// A warning: a multiport block whose S is not reciprocal, fitted as it
    /// is.
    NonreciprocalBlock,
    /// A warning: a Touchstone block whose data don't cover the
    /// frequencies of interest, so the fit is extrapolated past them.
    BlockBand,
    /// A warning: an element that names no state of its part model, or one
    /// it lacks, and runs as its first.
    PartModelState,
    /// A warning: a sweep or optimization varies a value of an element
    /// that runs as a part model, which the model doesn't use.
    ModelIgnoresValue,
    /// A point that cannot be placed: its anchor names a feature the shape
    /// does not have, a transform turns a box or a port's face off the
    /// axes, or a gap's faces do not face each other.
    Unplaceable,
    /// A warning: a constant color channel outside 0 to 1, drawn clamped.
    ColorOutOfRange,
    /// A warning: a signal whose band does not cover the frequencies of
    /// interest,
    /// so results divided by its spectrum are noisy where it is weak.
    BandNotCovered,
    /// A warning: a signal whose band is as wide as a conversion's
    /// modulation frequency or wider, so the orders overlap.
    SidebandsOverlap,
}

/// Checks what a ferrite needs beyond its fields' ranges: a bias with a
/// direction, three dimensions, a constant μ_r, and nothing else on the
/// magnetic side.
fn check_ferrite(material: &ModelMaterial, dimension: Dimension, issues: &mut Vec<ModelIssue>) {
    let MaterialKind::Normal(normal) = &material.kind else {
        return;
    };
    let Some(ferrite) = &normal.ferrite else {
        return;
    };
    let target = IssueTarget::Material { id: material.id };
    let name = &material.name;
    let mut issue = |field: &str, code, message: String| {
        issues.push(ModelIssue {
            target,
            field: Some(field.into()),
            code,
            message,
        })
    };
    let bias = [&ferrite.bias.x, &ferrite.bias.y, &ferrite.bias.z].map(|v| v.constant());
    if bias.iter().all(|v| v.is_some()) && bias.iter().all(|v| v == &Some(0.0)) {
        issue(
            "ferrite.bias",
            IssueCode::OutOfRange,
            format!("material '{name}' has a ferrite bias without a direction"),
        );
    }
    if dimension != Dimension::Three {
        issue(
            "ferrite",
            IssueCode::DimensionMismatch,
            format!("material '{name}' is a ferrite, which needs a 3D project"),
        );
    }
    if matches!(normal.mu_r, ExpressionValue::Varying { .. }) {
        issue(
            "mu_r",
            IssueCode::VariableNotAllowed,
            format!("material '{name}' is a ferrite, so mu_r must be constant"),
        );
    }
    let anisotropic = normal.anisotropy.as_ref().is_some_and(|a| {
        [&a.x, &a.y, &a.z]
            .iter()
            .any(|axis| axis.mu_r.is_some() || axis.sigma_m.is_some())
    });
    for (conflict, field, what) in [
        (
            !normal.magnetic_dispersion.is_empty(),
            "magnetic_dispersion",
            "magnetic dispersion terms",
        ),
        (
            normal.magnetic_loss_tangent.is_some(),
            "magnetic_loss_tangent",
            "a magnetic loss tangent",
        ),
        (
            normal.magnetic_dispersion_table.is_some(),
            "magnetic_dispersion_table",
            "a magnetic dispersion table",
        ),
        (anisotropic, "anisotropy", "an anisotropic mu_r or sigma_m"),
    ] {
        if conflict {
            issue(
                field,
                IssueCode::Conflict,
                format!("material '{name}' is a ferrite and has {what}; its damping is the loss"),
            );
        }
    }
}

/// Checks what each loss tangent needs beyond its fields' ranges: a
/// constant relative value, no dispersion terms on its side, and a loss the
/// band can hold. Field ranges are checked with the other fields.
fn check_loss_tangent(material: &ModelMaterial, issues: &mut Vec<ModelIssue>) {
    let MaterialKind::Normal(normal) = &material.kind else {
        return;
    };
    let target = IssueTarget::Material { id: material.id };
    let name = &material.name;
    let fits = [
        &material.loss_tangent_fit,
        &material.magnetic_loss_tangent_fit,
    ];
    for (side, fit) in LossSide::both(normal).into_iter().zip(fits) {
        let Some(loss) = side.loss else {
            continue;
        };
        let (relative, field, kind) = (side.relative_name, side.loss_name, side.dispersion_name);
        let what = field.replace('_', " ");
        if matches!(side.relative, ExpressionValue::Varying { .. }) {
            issues.push(ModelIssue {
                target,
                field: Some(relative.into()),
                code: IssueCode::VariableNotAllowed,
                message: format!(
                    "material '{name}' has a {what}, so {relative} must be constant: it is the \
                     value at the {what}'s frequency"
                ),
            });
        }
        if side.dispersive {
            issues.push(ModelIssue {
                target,
                field: Some(field.into()),
                code: IssueCode::Conflict,
                message: format!(
                    "material '{name}' has both a {what} and {kind} dispersion terms; use one"
                ),
            });
        }
        if side.values().is_some() && fit.is_none() {
            let tan_delta = loss.tan_delta.constant().unwrap_or_default();
            issues.push(ModelIssue {
                target,
                field: Some(format!("{field}.tan_delta")),
                code: IssueCode::OutOfRange,
                message: format!(
                    "material '{name}' has tan δ {tan_delta}, too large to hold over the six \
                     decades of the wideband model (about 0.22 at most)"
                ),
            });
        }
    }
}

impl Model {
    /// Each simultaneous drive of `setup`'s delay, s, its phase included
    /// ([`Simultaneous::delays`]); none when it solves one at a time.
    ///
    /// [`Simultaneous::delays`]: crate::data::setup::Simultaneous::delays
    pub fn drive_delays(
        &self,
        setup: &crate::data::setup::SolverSetup<ExpressionValue>,
    ) -> Result<Vec<f64>, String> {
        let Some(simultaneous) = setup.simultaneous() else {
            return Ok(Vec::new());
        };
        let interest = &self.frequencies_of_interest;
        simultaneous.delays((
            interest.start.constant().unwrap_or(0.0),
            interest.end.constant().unwrap_or(0.0),
        ))
    }

    /// The highest frequency the outputs need, Hz: a band's end, or the end
    /// of the frequencies of interest plus a conversion's furthest order.
    /// `None` when no output needs more than the frequencies of interest.
    pub fn output_reach(&self) -> Option<f64> {
        let end = self.frequencies_of_interest.end.constant();
        self.outputs
            .iter()
            .flat_map(|output| {
                let (band, conversion) = output.kind.spectral();
                let band = band.and_then(|band| band.end.constant());
                let conversion = conversion.and_then(|conversion| {
                    let modulation = conversion.modulation_frequency.constant()?;
                    Some(end? + f64::from(conversion.orders.reach()) * modulation)
                });
                band.into_iter().chain(conversion)
            })
            .reduce(f64::max)
    }

    /// The terminals of `excitations`, in order: each port mode, each plane
    /// wave, of every copy. Each is one run.
    pub fn terminals(&self, excitations: &[ExcitationId]) -> Vec<Terminal> {
        excitations
            .iter()
            .flat_map(|&id| {
                self.excitations
                    .iter()
                    .filter(move |excitation| excitation.id == id)
            })
            .flat_map(|excitation| {
                (0..excitation.kind.terminal_count()).map(|mode| excitation.terminal(mode))
            })
            .collect()
    }

    /// The excitation copy of `terminal`.
    pub fn excitation(&self, terminal: Terminal) -> Option<&ModelExcitation> {
        self.excitations
            .iter()
            .find(|excitation| excitation.has(terminal))
    }

    /// Whether the project has no general issues. Setups have their own.
    pub fn is_valid(&self) -> bool {
        self.issues.is_empty()
    }

    /// Whether `setup` can run: no general issues and none of its own. A
    /// setup that leaves entities out has its own general issues.
    pub fn can_run(&self, setup: SetupId) -> bool {
        self.setup_issues.iter().any(|report| {
            report.setup == setup
                && report.issues.is_empty()
                && self.general_issues(report).is_empty()
        })
    }

    /// The general issues that apply to `report`'s setup.
    pub fn general_issues<'a>(&'a self, report: &'a SetupIssues) -> &'a [ModelIssue] {
        report.model_issues.as_deref().unwrap_or(&self.issues)
    }

    /// What `setup` uses that a solver with `capabilities` does not support;
    /// `None` when there is no such setup. `solver` names it in the messages.
    /// Why runs of this model cannot be combined linearly: time-varying
    /// materials break time-shift invariance, and diodes and nonlinear
    /// materials break linearity.
    pub fn nonlinear(&self) -> Vec<ModelIssue> {
        let mut issues = Vec::new();
        for material in &self.materials {
            if let MaterialKind::Normal(normal) = &material.kind
                && normal.nonlinear.is_some()
            {
                issues.push(ModelIssue {
                    target: IssueTarget::Material { id: material.id },
                    field: Some("nonlinear".into()),
                    code: IssueCode::Unsupported,
                    message: format!(
                        "'{}' is nonlinear, so runs cannot be combined linearly",
                        material.name
                    ),
                });
            }
            let varying = material.kind.fields().into_iter().find(|(_, _, value)| {
                matches!(value, ExpressionValue::Varying { variables, .. } if variables.time)
            });
            if let Some((path, ..)) = varying {
                issues.push(ModelIssue {
                    target: IssueTarget::Material { id: material.id },
                    field: Some(path),
                    code: IssueCode::Unsupported,
                    message: format!(
                        "'{}' varies in time, so runs cannot be combined linearly",
                        material.name
                    ),
                });
            }
        }
        for element in &self.elements {
            if element.circuit.is_nonlinear() {
                issues.push(ModelIssue {
                    target: IssueTarget::Element { id: element.id },
                    field: None,
                    code: IssueCode::Unsupported,
                    message: format!(
                        "'{}' is a diode or a circuit with a diode or a source, so runs \
                         cannot be combined linearly",
                        element.name
                    ),
                });
            }
        }
        issues
    }

    pub fn unsupported(
        &self,
        setup: SetupId,
        solver: &str,
        capabilities: &Capabilities,
    ) -> Option<Vec<ModelIssue>> {
        let setup = self.setups.iter().find(|entry| entry.id == setup)?;
        let selected = setup.setup.excitations().unwrap_or_default();
        let mut issues = Vec::new();
        if setup.setup.simultaneous().is_some() && !capabilities.simultaneous {
            issues.push(ModelIssue {
                target: IssueTarget::Setup { id: setup.id },
                field: Some("simultaneous".into()),
                code: IssueCode::Unsupported,
                message: format!("{solver} does not solve excitations together"),
            });
        }
        if !setup.setup.mesh_rules.is_empty() && !capabilities.mesh_rules {
            issues.push(ModelIssue {
                target: IssueTarget::Setup { id: setup.id },
                field: Some("mesh_rules".into()),
                code: IssueCode::Unsupported,
                message: format!("{solver} does not take mesh rules"),
            });
        }
        check_capabilities(
            solver,
            capabilities,
            &Selection {
                dimension: self.domain.dimension,
                boundaries: self.domain.boundaries,
                objects: &self.geometry,
                sheets: &self.sheets,
                wires: &self.wires,
                materials: &self.materials,
                elements: &self.elements,
                excitations: self
                    .excitations
                    .iter()
                    .filter(|excitation| selected.contains(&excitation.id))
                    .collect(),
                signals: &self.signals,
                outputs: &self.outputs,
            },
            &mut issues,
        );
        Some(issues)
    }

    /// The project's model with nothing left out. Each setup that leaves
    /// entities out is checked on its own model: its entry in
    /// `setup_issues` carries that model's general issues.
    pub(crate) fn build(revision: u64, definition: &ProjectDefinition) -> Self {
        let mut model = Self::build_without(revision, definition, &Disabled::default());
        let mut variants: Vec<(Disabled, Model)> = Vec::new();
        for (id, setup) in definition.setups.iter() {
            let left_out = resolve_disabled(definition, &setup.setup().disabled);
            if left_out.is_empty() {
                continue;
            }
            let variant = match variants.iter().position(|(known, _)| *known == left_out) {
                Some(index) => &variants[index].1,
                None => {
                    let variant = Self::build_without(revision, definition, &left_out);
                    variants.push((left_out, variant));
                    &variants.last().expect("pushed").1
                }
            };
            let index = |setups: &[SetupIssues]| {
                setups
                    .iter()
                    .position(|report| report.setup == id)
                    .expect("every setup has an entry")
            };
            let (here, there) = (index(&model.setup_issues), index(&variant.setup_issues));
            model.setups[here] = variant.setups[there].clone();
            model.setup_issues[here] = SetupIssues {
                model_issues: Some(variant.issues.clone()),
                ..variant.setup_issues[there].clone()
            };
        }
        model
    }

    /// The model `setup` runs on: without the entities it leaves out. The
    /// model of the whole project when there is no such setup.
    pub fn build_for(revision: u64, definition: &ProjectDefinition, setup: SetupId) -> Self {
        let left_out = definition
            .setups
            .get(setup)
            .map(|found| resolve_disabled(definition, &found.setup().disabled))
            .unwrap_or_default();
        Self::build_without(revision, definition, &left_out)
    }

    /// The model as if the entities `left_out` lists (resolved, so groups'
    /// contents are listed too) were not in the project.
    fn build_without(revision: u64, definition: &ProjectDefinition, left_out: &Disabled) -> Self {
        let mut model = Self::build_unmasked(revision, definition, left_out);
        model.mask_planes = mask_planes(definition, left_out);
        model
    }

    /// The model, without its mask planes.
    fn build_unmasked(revision: u64, definition: &ProjectDefinition, left_out: &Disabled) -> Self {
        let ProjectDefinition {
            units,
            frequencies_of_interest,
            expressions: engine,
            materials,
            domain,
            geometry: nodes,
            signals,
            excitations,
            outputs,
            setups,
            elements,
            ..
        } = definition;
        let si = |quantity| units.si_factor(quantity);
        let mut issues = Vec::new();

        let frequency = si(Quantity::Frequency);
        let frequencies_of_interest = Interval::new(
            frequencies_of_interest
                .start
                .value(&FREQUENCY_START, engine)
                .scaled(frequency),
            frequencies_of_interest
                .end
                .value(&FREQUENCY_END, engine)
                .scaled(frequency),
        );
        let band = check_frequencies_of_interest(&frequencies_of_interest, &mut issues);

        let dimension = domain.dimension();
        // A disabled load is out of the model, and what sits in a node out
        // of the model goes with it.
        let placer = Placer::new(definition, &si);
        let gone = Placer::gone(definition, &left_out.geometry);
        let mut excluded = left_out.clone();
        for load in definition.loads() {
            if load.enabled && load.parent.is_none_or(|parent| !gone.contains(&parent)) {
                continue;
            }
            match load.entity {
                Switchable::Element(id) => excluded.elements.push(id),
                Switchable::Excitation(id) => excluded.excitations.push(id),
                Switchable::Output(id) => excluded.outputs.push(id),
                Switchable::Node(_) => {}
            }
        }
        let mut geometry_warnings = Vec::new();
        let issues_before = issues.len();
        let mut flattener = Flattener {
            definition,
            left_out,
            si: &si,
            issues: &mut issues,
            warnings: &mut geometry_warnings,
            unplaced: BTreeSet::new(),
            copies: Vec::new(),
            binding: Binding::default(),
            patterned: BTreeSet::new(),
            sheets: Vec::new(),
            wires: Vec::new(),
            placed: &placer.locals,
            first_copy: true,
            copy_depth: 0,
        };
        for (&id, message) in &placer.failures {
            flattener.issues.push(ModelIssue {
                target: IssueTarget::Node { id },
                field: Some("place".into()),
                code: IssueCode::Unplaceable,
                message: format!(
                    "'{}' cannot be placed: {message}",
                    definition.geometry.path(id)
                ),
            });
        }
        let model_objects = flattener.top(None, Some(Affine::IDENTITY));
        let model_sheets = std::mem::take(&mut flattener.sheets);
        let model_wires = std::mem::take(&mut flattener.wires);
        let unplaced = std::mem::take(&mut flattener.unplaced);
        let mut model_copies = std::mem::take(&mut flattener.copies);
        let mut patterned = std::mem::take(&mut flattener.patterned);
        // Every copy reports the same problems of what it copies: once is
        // enough.
        dedup_from(&mut issues, issues_before);
        dedup_from(&mut geometry_warnings, 0);

        let mut used: BTreeSet<_> = model_objects
            .iter()
            .map(|object| object.material)
            .chain(model_sheets.iter().map(|sheet| sheet.material))
            .chain(model_wires.iter().map(|wire| wire.material))
            .collect();
        used.insert(domain.background());
        let colors = materials.color_engine(engine);
        let mut table_failures = Vec::new();
        let model_materials: Vec<_> = used
            .into_iter()
            .filter_map(|id| {
                let material = materials.get(id)?;
                let kind = field_values(material.kind(), engine, si);
                let (loss_tangent_fit, magnetic_loss_tangent_fit) = loss_tangent_fits(&kind);
                let [
                    (dispersion_table_fit, electric),
                    (magnetic_dispersion_table_fit, magnetic),
                ] = table_fits(&kind);
                table_failures.push([electric, magnetic]);
                Some(ModelMaterial {
                    id,
                    name: material.name().to_owned(),
                    loss_tangent_fit,
                    magnetic_loss_tangent_fit,
                    dispersion_table_fit,
                    magnetic_dispersion_table_fit,
                    kind,
                    preview_color: field_values(material.preview_color(), &colors, si).resolved(),
                })
            })
            .collect();

        // A color is for clients only: its problems are warnings.
        let mut color_warnings = Vec::new();
        for (material, failures) in model_materials.iter().zip(&table_failures) {
            let target = IssueTarget::Material { id: material.id };
            check_fields(target, "", &material.kind, &mut issues);
            check_tables(material, failures, &mut issues);
            check_axes(
                target,
                "",
                &material.name,
                &material.kind,
                dimension,
                &mut issues,
            );
            check_loss_tangent(material, &mut issues);
            check_ferrite(material, dimension, &mut issues);

            let values = check_fields(
                target,
                "preview_color.",
                &material.preview_color,
                &mut color_warnings,
            );
            for ((path, spec, _), value) in material.preview_color.fields().into_iter().zip(values)
            {
                if wraps(spec) {
                    continue;
                }
                if let Some(value) = value.filter(|value| !(0.0..=1.0).contains(value)) {
                    color_warnings.push(ModelIssue {
                        target,
                        field: Some(format!("preview_color.{path}")),
                        code: IssueCode::ColorOutOfRange,
                        message: format!(
                            "preview color channel {path} is {value}, outside 0 to 1, and is drawn \
                             clamped"
                        ),
                    });
                }
            }
            check_axes(
                target,
                "preview_color.",
                &material.name,
                &material.preview_color,
                dimension,
                &mut color_warnings,
            );
        }

        let padding = field_values(domain.padding(), engine, si);
        let mut padding_values =
            check_fields(IssueTarget::Domain, "padding.", &padding, &mut issues);
        // Values come in the faces' order; an automatic face's needs the band,
        // whose issue is the frequencies' own.
        for (index, (face, _)) in padding.iter().enumerate() {
            if domain.auto_padding().contains(&face) {
                padding_values[index] = band.map(crate::data::domain::auto_padding);
            }
        }
        let boundaries = domain.boundaries();
        for (min, max) in [(Face::XMin, Face::XMax), (Face::ZMin, Face::ZMax)] {
            let periodic = |face| boundaries.get(face) == Some(&Boundary::Periodic);
            if periodic(min) != periodic(max) {
                issues.push(ModelIssue {
                    target: IssueTarget::Domain,
                    field: Some("boundaries".into()),
                    code: IssueCode::BoundaryMismatch,
                    message: format!(
                        "a periodic boundary needs the opposite face to be periodic too ({} and \
                         {})",
                        min.name(),
                        max.name()
                    ),
                });
            }
        }

        // Overlaps are no issue: the later object in the model wins.
        let mut all_bounded = true;
        let mut boxes: Vec<Bounds> = Vec::new();
        for object in &model_objects {
            let mut placed = !object.body.meshes().iter().any(|id| unplaced.contains(id));
            for (id, shape, _) in object.body.leaves() {
                let target = IssueTarget::Node { id };
                let name = nodes.path(id);
                check_fields(target, "", shape, &mut issues);
                let Some(shape) = constant_shape(shape) else {
                    placed = false;
                    continue;
                };
                if unplaced.contains(&id) {
                    placed = false;
                    continue;
                }
                match Outline::new(&shape, dimension) {
                    Ok(Outline::Solid {
                        solid: Solid::Tube(tube),
                        ..
                    }) if tube.line.crosses_itself(tube.radius) => {
                        geometry_warnings.push(ModelIssue {
                            target,
                            field: Some("radius".into()),
                            code: IssueCode::TubeCrossing,
                            message: format!(
                                "tube '{name}' comes within its girth of itself, where it is the \
                                 union of the parts that overlap"
                            ),
                        });
                    }
                    Ok(_) => {}
                    Err(ShapeError::Empty { axis, start, end }) => {
                        issues.push(ModelIssue {
                            target,
                            field: None,
                            code: IssueCode::InvalidInterval,
                            message: format!(
                                "object '{name}' starts at {} along {}, not below its end {}",
                                crate::data::units::length_text(start),
                                axis.name(),
                                crate::data::units::length_text(end),
                            ),
                        });
                        placed = false;
                    }
                    Err(ShapeError::Invalid(reason)) => {
                        issues.push(ModelIssue {
                            target,
                            field: None,
                            code: IssueCode::InvalidShape,
                            message: format!("object '{name}': {reason}"),
                        });
                        placed = false;
                    }
                }
            }
            match object.outline(dimension) {
                Some(outline) if placed => boxes.push(outline.bounds()),
                _ => all_bounded = false,
            }
        }
        let conductor = |id: MaterialId| {
            materials.get(id).is_none_or(|material| {
                matches!(
                    material.kind(),
                    MaterialKind::Pec | MaterialKind::LossyMetal(_)
                )
            })
        };
        let not_conductor = |id: NodeId, kind: &str, material: MaterialId| ModelIssue {
            target: IssueTarget::Node { id },
            field: Some("material".into()),
            code: IssueCode::InvalidReference,
            message: format!(
                "{kind} '{}' is a conductor: its material '{}' is neither PEC nor a lossy metal",
                nodes.path(id),
                materials
                    .get(material)
                    .map_or_else(|| material.to_string(), |found| found.name().to_owned())
            ),
        };
        for sheet in &model_sheets {
            let (id, name) = (sheet.id, &sheet.name);
            let target = IssueTarget::Node { id };
            check_fields(target, "profile.", &*sheet.profile, &mut issues);
            if !conductor(sheet.material) {
                issues.push(not_conductor(id, "sheet", sheet.material));
            }
            let (Some(profile), Some(at)) = (constant_shape(&sheet.profile), sheet.at.constant())
            else {
                all_bounded = false;
                continue;
            };
            match Outline::sheet(sheet.axis, at, &profile, dimension) {
                Ok(outline) => {
                    boxes.push(outline.transformed(&sheet.transform).bounds());
                    if sheet.plane().is_none() {
                        issues.push(ModelIssue {
                            target,
                            field: None,
                            code: IssueCode::Unplaceable,
                            message: format!(
                                "sheet '{name}' is turned off the axes: a sheet lies across x, y \
                                 or z"
                            ),
                        });
                    }
                }
                Err(ShapeError::Empty { axis, start, end }) => issues.push(ModelIssue {
                    target,
                    field: Some("profile".into()),
                    code: IssueCode::InvalidInterval,
                    message: format!(
                        "sheet '{name}' starts at {} along {}, not below its end {}",
                        crate::data::units::length_text(start),
                        axis.name(),
                        crate::data::units::length_text(end),
                    ),
                }),
                Err(ShapeError::Invalid(reason)) => issues.push(ModelIssue {
                    target,
                    field: Some("profile".into()),
                    code: IssueCode::InvalidShape,
                    message: format!("sheet '{name}': {reason}"),
                }),
            }
        }
        for wire in &model_wires {
            if !conductor(wire.material) {
                issues.push(not_conductor(wire.id, "wire", wire.material));
            }
            // A thin wire is its path, with no caps: each run, along x, then
            // y, then z from point to point, reaches the radius across it
            // only, so a wire standing on a domain face with no padding
            // keeps its foot on the face.
            let r = wire.radius;
            let mut low = wire.points[0];
            let mut high = wire.points[0];
            let mut reach = |from: [Real; 3], to: [Real; 3], along: usize| {
                for axis in 0..3 {
                    let r = if axis == along { 0.0 } else { r };
                    low[axis] = low[axis].min(from[axis].min(to[axis]) - r);
                    high[axis] = high[axis].max(from[axis].max(to[axis]) + r);
                }
            };
            for pair in wire.points.windows(2) {
                let mut at = pair[0];
                for axis in 0..3 {
                    let mut to = at;
                    to[axis] = pair[1][axis];
                    if to[axis] != at[axis] {
                        reach(at, to, axis);
                    }
                    at = to;
                }
            }
            if wire.points.len() < 2 {
                reach(wire.points[0], wire.points[0], 3);
            }
            let corner = |at: [Real; 3]| Point {
                anchor: None,
                x: Some(at[0]),
                y: Some(at[1]),
                z: Some(at[2]),
            };
            boxes.push(Bounds {
                min: corner(low),
                max: corner(high),
            });
        }

        if model_objects.is_empty() && model_sheets.is_empty() && model_wires.is_empty() {
            let message = if nodes.is_empty() {
                "the domain is empty: add an object to give it a size"
            } else if left_out.geometry.is_empty() {
                "the domain is empty: every object is disabled"
            } else {
                "the domain is empty: every object is disabled or left out by the setup"
            };
            issues.push(ModelIssue {
                target: IssueTarget::Domain,
                field: None,
                code: IssueCode::EmptyDomain,
                message: message.into(),
            });
        }
        // Padding values come in the faces' order: x, y, z, min before max.
        let pads: Option<Vec<Real>> = padding_values.iter().copied().collect();
        let extent = match pads {
            Some(pads) if all_bounded && !boxes.is_empty() => {
                let faces: Vec<Face> = padding.iter().map(|(face, _)| face).collect();
                let pad = |face: Face| {
                    faces
                        .iter()
                        .position(|known| *known == face)
                        .map_or(0.0, |index| pads[index])
                };
                let padding = |axis: Axis| match axis {
                    Axis::X => (pad(Face::XMin), pad(Face::XMax)),
                    Axis::Y => (pad(Face::YMin), pad(Face::YMax)),
                    Axis::Z => (pad(Face::ZMin), pad(Face::ZMax)),
                };
                let mut min = Point::<Real> {
                    anchor: None,
                    x: None,
                    y: None,
                    z: None,
                };
                let mut max = min.clone();
                for &axis in dimension.axes() {
                    let (low, high) = boxes
                        .iter()
                        .map(|bounds| bounds.along(axis).expect("every active axis"))
                        .fold(
                            (Real::INFINITY, Real::NEG_INFINITY),
                            |(low, high), range| (low.min(range.start), high.max(range.end)),
                        );
                    let (before, after) = padding(axis);
                    set(&mut min, axis, low - before);
                    set(&mut max, axis, high + after);
                }
                Some(Bounds { min, max })
            }
            _ => None,
        };

        let boundaries = domain.boundaries();
        let model_excitations = build_excitations(
            (excitations, &placer),
            (&definition.geometry, &model_copies),
            &excluded.excitations,
            (dimension, boundaries),
            (engine, si),
            &mut issues,
        );
        let varied: Vec<(String, String)> = definition
            .sweeps
            .iter()
            .flat_map(|(_, sweep)| {
                sweep
                    .parameters
                    .iter()
                    .map(|swept| (format!("sweep '{}'", sweep.name), swept.parameter.clone()))
            })
            .chain(definition.optimizations.iter().flat_map(|(_, study)| {
                study.parameters.iter().map(|optimized| {
                    (
                        format!("optimization '{}'", study.name),
                        optimized.parameter.clone(),
                    )
                })
            }))
            .collect();
        let model_elements = build_elements(
            (elements, &placer),
            (&definition.geometry, &model_copies),
            &excluded.elements,
            engine,
            si,
            (&mut issues, &mut geometry_warnings),
            &mut patterned,
            PartModelUse {
                models: &definition.part_models,
                band,
                unit: units.frequency,
                varied: &varied,
            },
        );
        for copies in &mut model_copies {
            copies.pattern = patterned.contains(&copies.id);
        }
        if dimension != Dimension::One {
            check_edges(dimension, &model_elements, &model_excitations, &mut issues);
        }
        check_sheets(
            dimension,
            &model_elements,
            &model_excitations,
            extent.clone(),
            &mut issues,
        );
        check_current_densities(&model_excitations, extent.clone(), &mut issues);
        if dimension != Dimension::One {
            check_port_regions(&model_excitations, extent.clone(), &mut issues);
        }
        let model_outputs = build_outputs(
            (outputs, &placer),
            (&definition.geometry, &model_copies),
            &excluded,
            (excitations, &model_excitations),
            (dimension, extent.clone()),
            (engine, si),
            &mut issues,
        );
        let model_signals =
            build_signals(signals, &model_excitations, band, engine, si, &mut issues);
        let mut warnings = check_coverage(&model_signals, band, units.frequency);
        warnings.extend(check_sidebands(
            &model_outputs,
            &model_signals,
            &model_excitations,
            units.frequency,
        ));
        warnings.extend(color_warnings);
        warnings.extend(geometry_warnings);
        let mut model_setups = Vec::new();
        let mut setup_issues = Vec::new();
        for (id, setup) in setups.iter() {
            let target = IssueTarget::Setup { id };
            let mut issues = Vec::new();
            let mut values = field_values(setup.setup(), engine, si);
            check_fields(target, "", &values, &mut issues);
            let mut conflict = |field: String, excitation: ExcitationId| {
                let name = excitations.get(excitation).map_or("", |found| found.name());
                issues.push(ModelIssue {
                    target,
                    field: Some(field),
                    code: IssueCode::Conflict,
                    message: format!("excitation '{name}' is left out by the setup"),
                });
            };
            for (index, &id) in values.excitations().unwrap_or_default().iter().enumerate() {
                if excluded.excitations.contains(&id) {
                    conflict(format!("excitations[{index}]"), id);
                }
            }
            for (index, drive) in values.drives().iter().enumerate() {
                if excluded.excitations.contains(&drive.excitation) {
                    conflict(
                        format!("simultaneous.drives[{index}].excitation"),
                        drive.excitation,
                    );
                }
            }
            let selected: Vec<_> = match (values.simultaneous(), values.excitations()) {
                (Some(simultaneous), excitations) => {
                    if excitations.is_some() {
                        issues.push(ModelIssue {
                            target,
                            field: Some("excitations".into()),
                            code: IssueCode::Conflict,
                            message: "a simultaneous run excites its drives; leave the \
                                      excitations out"
                                .into(),
                        });
                    }
                    check_drives(
                        target,
                        &simultaneous.drives,
                        &model_excitations,
                        &mut issues,
                    );
                    let mut ids = Vec::new();
                    for drive in &simultaneous.drives {
                        if !ids.contains(&drive.excitation)
                            && !excluded.excitations.contains(&drive.excitation)
                        {
                            ids.push(drive.excitation);
                        }
                    }
                    ids
                }
                (None, Some(list)) => list
                    .iter()
                    .copied()
                    .filter(|id| !excluded.excitations.contains(id))
                    .collect(),
                (None, None) => {
                    let mut ids = Vec::new();
                    for excitation in &model_excitations {
                        if !ids.contains(&excitation.id) {
                            ids.push(excitation.id);
                        }
                    }
                    ids
                }
            };
            if values.simultaneous().is_some() {
                let drives = drives_per_copy(
                    (target, setup.setup()),
                    values.drives(),
                    &model_excitations,
                    (engine, si),
                    (&mut issues, &mut warnings),
                );
                *values.drives_mut().expect("simultaneous") = drives;
            }
            if selected.is_empty() {
                issues.push(ModelIssue {
                    target,
                    field: Some("excitations".into()),
                    code: IssueCode::InvalidReference,
                    message: "a run needs at least one excitation".into(),
                });
            }
            // Column j of an S-matrix comes from exciting port j alone; a
            // simultaneous run gives none.
            for output in model_outputs
                .iter()
                .filter(|_| values.simultaneous().is_none())
            {
                let OutputKind::SParameters {
                    ports: Some(ports), ..
                } = &output.kind
                else {
                    continue;
                };
                for port in ports.iter().filter(|port| !selected.contains(port)) {
                    let name = model_excitations
                        .iter()
                        .find(|excitation| excitation.id == *port)
                        .map_or_else(|| port.to_string(), |excitation| excitation.name.clone());
                    issues.push(ModelIssue {
                        target,
                        field: Some("excitations".into()),
                        code: IssueCode::InvalidReference,
                        message: format!(
                            "S-parameters '{}' need port '{name}', which the setup does not excite",
                            output.name
                        ),
                    });
                }
            }
            *values.excitations_mut() = Some(selected);
            let resolved = resolve_disabled(definition, &values.disabled);
            if resolved == *left_out {
                values.disabled = resolved;
            }
            for rule in &mut values.mesh_rules {
                rule.nodes =
                    selected_nodes(definition, &rule.nodes, &std::mem::take(&mut rule.tags));
            }
            model_setups.push(ModelSetup {
                id,
                name: setup.name().to_owned(),
                setup: values,
            });
            setup_issues.push(SetupIssues {
                setup: id,
                issues,
                model_issues: None,
            });
        }

        Self {
            revision,
            units: *units,
            frequencies_of_interest,
            mesh_frequency: None,
            domain: ModelDomain {
                dimension: domain.dimension(),
                background: domain.background(),
                padding,
                auto_padding: domain.auto_padding().to_vec(),
                boundaries,
                extent,
            },
            materials: model_materials,
            geometry: model_objects,
            sheets: model_sheets,
            wires: model_wires,
            copies: model_copies,
            elements: model_elements,
            signals: model_signals,
            excitations: model_excitations,
            outputs: model_outputs,
            setups: model_setups,
            setup_issues,
            issues,
            warnings,
            mask_planes: MaskPlanes::default(),
        }
    }
}

/// Reads the geometry tree into the model's objects, in the tree's order.
struct Flattener<'a, S> {
    definition: &'a ProjectDefinition,
    left_out: &'a Disabled,
    si: &'a S,
    issues: &'a mut Vec<ModelIssue>,
    warnings: &'a mut Vec<ModelIssue>,
    /// Objects whose transform, or a parent's, has no constant value.
    unplaced: BTreeSet<NodeId>,
    /// The copy nodes met, each once.
    copies: Vec<ModelCopies>,
    /// The copy indices where the walk is.
    binding: Binding,
    /// Copy nodes whose copies differ by their indices.
    patterned: BTreeSet<NodeId>,
    sheets: Vec<ModelSheet>,
    wires: Vec<ModelWire>,
    /// The maps of placed and top-level nodes, which their transforms
    /// alone do not give: to the parent's frame, or the world's.
    placed: &'a BTreeMap<NodeId, Option<Affine>>,
    /// Whether the walk is in the first copy of every copy node it is in,
    /// where top-level nodes go.
    first_copy: bool,
    /// How many copy nodes the walk is in.
    copy_depth: usize,
}

/// Drops the entries of `list` from `start` on that an earlier one repeats.
fn dedup_from<T: PartialEq>(list: &mut Vec<T>, start: usize) {
    let mut kept: Vec<T> = Vec::new();
    for item in list.drain(start..).collect::<Vec<_>>() {
        if !kept.contains(&item) {
            kept.push(item);
        }
    }
    list.extend(kept);
}

/// Notes the copy nodes whose indices fields of `target` read, and warns of
/// indices read where no copy node sets them.
/// The faces of the objects and sheets in arrays with cells, as the model
/// would have them with every cell there in its top state.
fn mask_planes(definition: &ProjectDefinition, left_out: &Disabled) -> MaskPlanes {
    let nodes = &definition.geometry;
    let masked: Vec<NodeId> = nodes
        .iter()
        .filter(|(_, node)| {
            node.enabled() && matches!(node.kind(), NodeKind::Array { cells: Some(_), .. })
        })
        .map(|(id, _)| id)
        .collect();
    if masked.is_empty() {
        return MaskPlanes::default();
    }
    let mut full = definition.clone();
    for &id in &masked {
        let node = full.geometry.items.get_mut(id).expect("listed");
        if let Some(cells) = node.cells_mut() {
            cells.absent = false;
            if let Some(name) = &cells.mask
                && let Some((mask_id, mask)) = full.masks.by_name(name)
            {
                let top = crate::data::mask::Mask::full(
                    &mask.name,
                    mask.size.clone(),
                    mask.levels,
                    mask.symmetry,
                );
                *full.masks.items.get_mut(mask_id).expect("found") = top;
            }
        }
    }
    let model = Model::build_unmasked(0, &full, left_out);
    let dimension = definition.domain.dimension();
    let length = definition.units.si_factor(Quantity::Length);
    fn leaves(outline: &Outline) -> Vec<&Outline> {
        match outline {
            Outline::Boolean { operands, .. } => operands.iter().flat_map(leaves).collect(),
            Outline::Beveled { inner, .. } => leaves(inner),
            _ => vec![outline],
        }
    }
    let mut planes = MaskPlanes::default();
    for &array in &masked {
        let inside = |id: NodeId| nodes.ancestors(Some(id)).contains(&array);
        let mut own = MaskPlanes::default();
        let mut add = |bounds: crate::data::geometry::Bounds| {
            for (axis, list) in [
                (Axis::X, &mut own.x),
                (Axis::Y, &mut own.y),
                (Axis::Z, &mut own.z),
            ] {
                if let Some(span) = bounds.along(axis) {
                    list.extend([span.start, span.end]);
                }
            }
        };
        for object in model.geometry.iter().filter(|object| inside(object.id)) {
            if let Some(outline) = object.outline(dimension) {
                for leaf in leaves(&outline) {
                    add(leaf.bounds());
                }
            }
        }
        for sheet in model.sheets.iter().filter(|sheet| inside(sheet.id)) {
            if let Some(outline) = sheet.outline(dimension) {
                add(outline.bounds());
            }
        }
        // Copies meeting only at a corner are joined or separated by a box
        // `width` across, centered on a face inside the lattice: any inner
        // face may hold one, so its box's faces are planes too.
        let width = match nodes.get(array).map(|node| node.kind()) {
            Some(NodeKind::Array {
                cells: Some(cells), ..
            }) => cells.corners.as_ref().and_then(|corners| {
                corners
                    .width
                    .value(&crate::data::copies::CORNER_WIDTH, &definition.expressions)
                    .scaled(length)
                    .constant()
                    .filter(|width| *width > 0.0)
            }),
            _ => None,
        };
        for (list, out) in [
            (&own.x, &mut planes.x),
            (&own.y, &mut planes.y),
            (&own.z, &mut planes.z),
        ] {
            out.extend(list.iter().copied());
            let Some(width) = width else { continue };
            let finite = list.iter().copied().filter(|value| value.is_finite());
            let (low, high) = finite.fold((Real::INFINITY, Real::NEG_INFINITY), |(lo, hi), v| {
                (lo.min(v), hi.max(v))
            });
            let margin = 1e-9 * (high - low).abs().max(1e-12);
            for &face in list {
                if face > low + margin && face < high - margin {
                    out.extend([face - width / 2.0, face + width / 2.0]);
                }
            }
        }
    }
    for list in [&mut planes.x, &mut planes.y, &mut planes.z] {
        list.retain(|value| value.is_finite());
        list.sort_by(Real::total_cmp);
        list.dedup_by(|a, b| (*a - *b).abs() <= 1e-12 * b.abs().max(1e-9));
    }
    planes
}

/// Where present copies of a lattice meet only at a corner, their side
/// neighbors absent: each such contact of `placed` (copies by their index
/// in the array, and where they are) as a box `width` across in the
/// contact's directions, spanning the contact along the others.
fn corner_boxes(
    placed: &[(Vec<usize>, Body)],
    dimension: crate::data::domain::Dimension,
    width: Real,
) -> Vec<Shape<ExpressionValue>> {
    let spans: std::collections::HashMap<Vec<usize>, [Option<(Real, Real)>; 3]> = placed
        .iter()
        .filter_map(|(index, body)| {
            let bounds = body.outline(dimension)?.bounds();
            let span = |axis| bounds.along(axis).map(|span| (span.start, span.end));
            Some((index.clone(), [span(Axis::X), span(Axis::Y), span(Axis::Z)]))
        })
        .collect();
    corner_contacts(&spans, width)
        .into_iter()
        .map(|[low, high]| {
            let point = |p: [Option<Real>; 3]| Point {
                anchor: None,
                x: p[0].map(|value| ExpressionValue::Value { value }),
                y: p[1].map(|value| ExpressionValue::Value { value }),
                z: p[2].map(|value| ExpressionValue::Value { value }),
            };
            Shape::Box {
                min: point(low),
                max: point(high),
                bevels: Vec::new(),
            }
        })
        .collect()
}

/// The boxes, low and high corners, of the contacts between copies whose
/// spans along x, y and z `spans` gives by index.
fn corner_contacts(
    spans: &std::collections::HashMap<Vec<usize>, [Option<(Real, Real)>; 3]>,
    width: Real,
) -> Vec<[[Option<Real>; 3]; 2]> {
    let mut boxes = Vec::new();
    let mut keys: Vec<&Vec<usize>> = spans.keys().collect();
    keys.sort();
    for index in keys {
        if index.len() < 2 {
            continue;
        }
        for down in [false, true] {
            let (i, j) = (index[0], index[1]);
            if down && j == 0 {
                continue;
            }
            let other_j = if down { j - 1 } else { j + 1 };
            let with = |i: usize, j: usize| {
                let mut at = index.clone();
                at[0] = i;
                at[1] = j;
                at
            };
            let diagonal = with(i + 1, other_j);
            if !spans.contains_key(&diagonal)
                || spans.contains_key(&with(i + 1, j))
                || spans.contains_key(&with(i, other_j))
            {
                continue;
            }
            let (a, b) = (&spans[index], &spans[&diagonal]);
            let mut low = [None; 3];
            let mut high = [None; 3];
            let mut touching = 0;
            let mut axes = 0;
            let mut apart = false;
            for axis in 0..3 {
                let (Some((a0, a1)), Some((b0, b1))) = (a[axis], b[axis]) else {
                    continue;
                };
                axes += 1;
                let tolerance = 1e-9 * (a1 - a0).abs().max((b1 - b0).abs()).max(1e-12);
                let (lo, hi) = (a0.max(b0), a1.min(b1));
                if hi < lo - tolerance {
                    apart = true;
                    break;
                }
                if hi - lo <= tolerance {
                    touching += 1;
                    let center = (lo + hi) / 2.0;
                    low[axis] = Some(center - width / 2.0);
                    high[axis] = Some(center + width / 2.0);
                } else {
                    low[axis] = Some(lo);
                    high[axis] = Some(hi);
                }
            }
            // A point in 2D; an edge or a point in 3D.
            if !apart && touching >= 2 && touching + 1 >= axes {
                boxes.push([low, high]);
            }
        }
    }
    boxes
}

/// Square sheets `width` across where copies' sheets meet only at a corner:
/// `sheets` holds every copy's, `copies` each copy's index and range in it
/// (from `offset`).
fn sheet_corners(
    sheets: &[ModelSheet],
    copies: &[(Vec<usize>, std::ops::Range<usize>)],
    offset: usize,
    dimension: crate::data::domain::Dimension,
    width: Real,
) -> Vec<ModelSheet> {
    let mut squares = Vec::new();
    let Some((_, first)) = copies.first() else {
        return squares;
    };
    for k in 0..first.len() {
        let pick = |range: &std::ops::Range<usize>| sheets.get(range.start - offset + k);
        let Some(model) = pick(first) else {
            continue;
        };
        let Some((normal, _)) = model.plane() else {
            continue;
        };
        let spans: std::collections::HashMap<Vec<usize>, [Option<(Real, Real)>; 3]> = copies
            .iter()
            .filter_map(|(index, range)| {
                let sheet = pick(range)?;
                let bounds = sheet.outline(dimension)?.bounds();
                let span = |axis| bounds.along(axis).map(|span| (span.start, span.end));
                Some((index.clone(), [span(Axis::X), span(Axis::Y), span(Axis::Z)]))
            })
            .collect();
        for [low, high] in corner_contacts(&spans, width) {
            let n = normal.index();
            let Some(at) = low[n] else {
                continue;
            };
            let value = |p: Option<Real>| p.map(|value| ExpressionValue::Value { value });
            let mut min: [Option<ExpressionValue>; 3] = [None, None, None];
            let mut max: [Option<ExpressionValue>; 3] = [None, None, None];
            for axis in 0..3 {
                if axis != n {
                    min[axis] = value(low[axis]);
                    max[axis] = value(high[axis]);
                }
            }
            let [x0, y0, z0] = min;
            let [x1, y1, z1] = max;
            squares.push(ModelSheet {
                axis: normal,
                at: ExpressionValue::Value { value: at },
                profile: Box::new(Shape::Box {
                    min: Point {
                        anchor: None,
                        x: x0,
                        y: y0,
                        z: z0,
                    },
                    max: Point {
                        anchor: None,
                        x: x1,
                        y: y1,
                        z: z1,
                    },
                    bevels: Vec::new(),
                }),
                transform: Affine::IDENTITY,
                ..model.clone()
            });
        }
    }
    squares
}

fn note_copy_indices(
    binding: Binding,
    used: VariableDependencies,
    (target, what): (IssueTarget, &str),
    patterned: &mut BTreeSet<NodeId>,
    warnings: &mut Vec<ModelIssue>,
) {
    let (owners, unset) = binding.owners(used);
    patterned.extend(owners);
    if !unset.is_empty() {
        warnings.push(ModelIssue {
            target,
            field: None,
            code: IssueCode::InvalidReference,
            message: format!(
                "{what} uses {} where no copy node sets it: 0 is used ($i, $j and $k are an \
                 array's, $n a mirror's, polar or symmetric node's)",
                unset.join(", ")
            ),
        });
    }
}

impl<S: Fn(Quantity) -> Real> Flattener<'_, S> {
    /// `stored`'s values for the copy the walk is in, noting the indices
    /// they use.
    fn values<T: FieldSet<ExprField> + Clone>(
        &mut self,
        id: NodeId,
        stored: &T,
    ) -> T::With<ExpressionValue> {
        let engine = &self.definition.expressions;
        let used = copy_variables(stored, engine);
        if used.copies() {
            let what = format!("node '{}'", self.definition.geometry.path(id));
            note_copy_indices(
                self.binding,
                used,
                (IssueTarget::Node { id }, &what),
                &mut self.patterned,
                self.warnings,
            );
        }
        field_values_at(stored, engine, self.si, self.binding.copy)
    }

    /// [`Self::values`] of a shape, its stretches sampled.
    fn shape_values(&mut self, id: NodeId, stored: &Shape<ExprField>) -> Shape<ExpressionValue> {
        let values = self.values(id, stored);
        let length = (self.si)(Quantity::Length);
        let engine = &self.definition.expressions;
        crate::data::stretches::sampled(stored, values, engine, length, self.binding.copy)
    }

    /// [`Self::values`] of a node kind, the stretches of its shape or
    /// profile sampled.
    fn kind_values(
        &mut self,
        id: NodeId,
        stored: &NodeKind<ExprField>,
    ) -> NodeKind<ExpressionValue> {
        let values = self.values(id, stored);
        let length = (self.si)(Quantity::Length);
        let engine = &self.definition.expressions;
        crate::data::stretches::sampled_kind(stored, values, engine, length, self.binding.copy)
    }

    /// Walks each copy of copy node `id`, as `walk` does with the copy's
    /// map, inside it.
    fn each_copy<T>(
        &mut self,
        id: NodeId,
        map: Option<Affine>,
        walk: impl FnMut(&mut Self, Option<Affine>) -> T,
    ) -> Vec<T> {
        self.each_indexed_copy(id, map, walk)
            .into_iter()
            .map(|(_, result)| result)
            .collect()
    }

    /// As [`Self::each_copy`], with each copy's index.
    fn each_indexed_copy<T>(
        &mut self,
        id: NodeId,
        map: Option<Affine>,
        mut walk: impl FnMut(&mut Self, Option<Affine>) -> T,
    ) -> Vec<(Vec<usize>, T)> {
        let array = matches!(
            self.definition.geometry.get(id).map(|node| node.kind()),
            Some(NodeKind::Array { .. })
        );
        let outer = self.binding;
        let first = self.first_copy;
        let copies = self.copy_maps(id, map);
        self.copy_depth += 1;
        let result = copies
            .into_iter()
            .enumerate()
            .map(|(n, (index, map, state))| {
                self.binding = outer.inside(id, array, &index, state);
                self.first_copy = first && n == 0;
                let result = walk(self, map);
                (index, result)
            })
            .collect();
        self.copy_depth -= 1;
        self.binding = outer;
        self.first_copy = first;
        result
    }

    /// What array `id`'s cells do where copies meet only at a corner: the
    /// kind and the width in meters.
    fn corners(&mut self, id: NodeId) -> Option<(crate::data::copies::CornerKind, Real)> {
        let definition = self.definition;
        let node = definition.geometry.get(id)?;
        let NodeKind::Array {
            cells: Some(cells), ..
        } = node.kind()
        else {
            return None;
        };
        let corners = cells.corners.as_ref()?;
        let width = corners
            .width
            .value(&crate::data::copies::CORNER_WIDTH, &definition.expressions)
            .scaled((self.si)(Quantity::Length))
            .constant()
            .filter(|width| *width > 0.0);
        if width.is_none() {
            self.issues.push(ModelIssue {
                target: IssueTarget::Node { id },
                field: Some("cells.corners.width".into()),
                code: IssueCode::Unevaluable,
                message: format!(
                    "array '{}': the corners' width must be a constant above 0",
                    definition.geometry.path(id)
                ),
            });
        }
        width.map(|width| (corners.kind, width))
    }

    /// The enabled children of `parent`, in order, each with its map from
    /// its own transform and `outer`'s; `None` while a field has no
    /// constant value.
    fn children(
        &mut self,
        parent: Option<NodeId>,
        outer: Option<Affine>,
    ) -> Vec<(NodeId, Option<Affine>)> {
        let definition = self.definition;
        let nodes = &definition.geometry;
        let mut result = Vec::new();
        for id in definition.order.children(parent, |id| nodes.parent(id)) {
            let Some(node) = nodes.get(id) else {
                continue;
            };
            if !node.enabled() || self.left_out.geometry.contains(&id) {
                continue;
            }
            if node.top_level() && self.copy_depth > 0 {
                // Copy nodes leave a top-level node one, as outside them.
                if !self.first_copy {
                    continue;
                }
                let engine = &definition.expressions;
                let mut used = crate::data::field::copy_variables(node.kind(), engine);
                used.merge_copies(crate::data::field::copy_variables(node.transform(), engine));
                if used.copies() {
                    self.issues.push(ModelIssue {
                        target: IssueTarget::Node { id },
                        field: None,
                        code: IssueCode::InvalidReference,
                        message: format!(
                            "{} '{}' is top level, so no copy node copies it: it has no copy \
                             index to use",
                            node.kind().name(),
                            nodes.path(id)
                        ),
                    });
                    continue;
                }
            }
            if let Some(place) = node.place()
                && self.copy_depth > 0
            {
                let engine = &definition.expressions;
                let mut used = crate::data::field::copy_variables(node.transform(), engine);
                if let crate::data::node::NodeRef::Id(target) = place.on.node
                    && let Some(target) = nodes.get(target)
                {
                    used.merge_copies(crate::data::field::copy_variables(target.kind(), engine));
                    used.merge_copies(crate::data::field::copy_variables(
                        target.transform(),
                        engine,
                    ));
                }
                if used.copies() {
                    self.warnings.push(ModelIssue {
                        target: IssueTarget::Node { id },
                        field: Some("place".into()),
                        code: IssueCode::Unsupported,
                        message: format!(
                            "{} '{}' is placed with copy 0's values in every copy: its \
                             transform or its target uses a copy index",
                            node.kind().name(),
                            nodes.path(id)
                        ),
                    });
                }
            }
            let values = self.values(id, node.transform());
            check_fields(IssueTarget::Node { id }, "transform.", &values, self.issues);
            let own = match self.placed.get(&id) {
                Some(local) => *local,
                None => constant_transform(&values).map(|t| Affine::of(&t)),
            };
            let map = if node.top_level() {
                own
            } else {
                match (outer, own) {
                    (Some(outer), Some(own)) => Some(outer.then_after(&own)),
                    _ => None,
                }
            };
            result.push((id, map));
        }
        result
    }

    /// The maps of copy node `id`, each after `map`, the node's own, with
    /// each copy's state; one unplaced copy while they have no value.
    /// Copies an array's cells leave out are not listed. Records the node
    /// the first time it is met.
    fn copy_maps(
        &mut self,
        id: NodeId,
        map: Option<Affine>,
    ) -> Vec<(Vec<usize>, Option<Affine>, u32)> {
        let definition = self.definition;
        let node = definition.geometry.get(id).expect("listed");
        let values = field_values(node.kind(), &definition.expressions, self.si);
        let target = IssueTarget::Node { id };
        check_fields(target, "", &values, self.issues);
        let path = definition.geometry.path(id);
        let maps = match values.copying() {
            Some(Some(copying)) => match copying.maps() {
                Ok(maps) => maps,
                Err(message) => {
                    self.issues.push(ModelIssue {
                        target,
                        field: None,
                        code: IssueCode::OutOfRange,
                        message: format!("{} '{path}': {message}", node.kind().name()),
                    });
                    return vec![(Vec::new(), None, 0)];
                }
            },
            _ => return vec![(Vec::new(), None, 0)],
        };
        let cells = match node.kind() {
            NodeKind::Array { cells, .. } => cells.as_ref(),
            _ => None,
        };
        let indices: Vec<&[usize]> = maps.iter().map(|(index, _)| index.as_slice()).collect();
        let states = match crate::data::copies::cell_states(
            cells,
            &indices,
            &definition.expressions,
            &definition.masks,
        ) {
            Ok(states) => states,
            Err(message) => {
                self.issues.push(ModelIssue {
                    target,
                    field: Some("cells".into()),
                    code: IssueCode::InvalidReference,
                    message: format!("array '{path}': {message}"),
                });
                return vec![(Vec::new(), None, 0)];
            }
        };
        let absent = cells.is_some_and(|cells| cells.absent);
        let varied = states
            .as_ref()
            .is_some_and(|states| states.iter().any(|&state| state != states[0]));
        let maps: Vec<(Vec<usize>, Affine, u32)> = maps
            .into_iter()
            .enumerate()
            .map(|(n, (index, copy))| {
                let state = states.as_ref().map_or(0, |states| states[n]);
                (index, copy, state)
            })
            .filter(|&(_, _, state)| !(absent && state == 0))
            .collect();
        if varied {
            self.patterned.insert(id);
        }
        if let Some(map) = map
            && let Some(back) = map.inverse()
            && !self.copies.iter().any(|copies| copies.id == id)
        {
            self.copies.push(ModelCopies {
                id,
                name: path,
                kind: node.kind().name().to_owned(),
                group: match node.kind() {
                    NodeKind::Symmetric { group, .. } => Some(*group),
                    _ => None,
                },
                copies: maps
                    .iter()
                    .map(|(index, copy, state)| ModelCopy {
                        index: index.clone(),
                        map: map.then_after(copy).then_after(&back),
                        state: *state,
                    })
                    .collect(),
                pattern: false,
                excitations: !node.excitations().is_first(),
            });
        }
        maps.into_iter()
            .map(|(index, copy, state)| (index, map.map(|map| map.then_after(&copy)), state))
            .collect()
    }

    /// Adds sheet or wire `id` where `map` puts it.
    fn conductor(&mut self, id: NodeId, map: Option<Affine>) {
        let definition = self.definition;
        let nodes = &definition.geometry;
        let node = nodes.get(id).expect("listed");
        let Some(map) = map else {
            self.unplaced.insert(id);
            return;
        };
        let name = nodes.path(id);
        match self.kind_values(id, node.kind()) {
            NodeKind::Sheet {
                axis,
                at,
                material,
                profile,
                thickness,
            } => match material {
                Some(material) => self.sheets.push(ModelSheet {
                    id,
                    name,
                    material,
                    axis,
                    at,
                    profile: Box::new(profile),
                    thickness,
                    transform: map,
                }),
                None => self.issues.push(ModelIssue {
                    target: IssueTarget::Node { id },
                    field: Some("material".into()),
                    code: IssueCode::MissingMaterial,
                    message: format!(
                        "sheet '{name}' has no material: give it one, or put it in an extrude \
                         or a revolve as its profile"
                    ),
                }),
            },
            NodeKind::Wire {
                material,
                path,
                radius,
                straight,
            } => {
                let points: Option<Vec<[Real; 3]>> = path
                    .into_iter()
                    .map(|vertex| {
                        let point = constant_point(&Point {
                            anchor: None,
                            x: vertex.x,
                            y: vertex.y,
                            z: vertex.z,
                        })?;
                        let get = |axis: Axis| point.get(axis).copied().unwrap_or(0.0);
                        Some(map.apply([get(Axis::X), get(Axis::Y), get(Axis::Z)]))
                    })
                    .collect();
                match points.zip(radius.constant()) {
                    Some((points, radius)) => self.wires.push(ModelWire {
                        id,
                        name,
                        material,
                        points,
                        radius,
                        straight,
                    }),
                    None => self.issues.push(ModelIssue {
                        target: IssueTarget::Node { id },
                        field: None,
                        code: IssueCode::Unevaluable,
                        message: format!("wire '{name}' needs constant points and radius"),
                    }),
                }
            }
            _ => unreachable!("a sheet or a wire"),
        }
    }

    /// Board `id` where `map` puts it: its dielectrics and plated holes
    /// as objects, returned, and its copper as sheets.
    fn board(&mut self, id: NodeId, map: Option<Affine>) -> Vec<ModelObject> {
        let definition = self.definition;
        let nodes = &definition.geometry;
        let Some(map) = map else {
            self.unplaced.insert(id);
            return Vec::new();
        };
        let path = nodes.path(id);
        if let Some(node) = nodes.get(id)
            && crate::data::drawn_board::is_drawn(node.kind())
        {
            return self.drawn_board(id, map);
        }
        let board = match definition.board_of(id) {
            Ok(board) => board,
            Err(message) => {
                self.issues.push(ModelIssue {
                    target: IssueTarget::Node { id },
                    field: None,
                    code: IssueCode::InvalidReference,
                    message,
                });
                return Vec::new();
            }
        };
        // What its disabled or left-out children leave out, and each
        // layer's material.
        let mut leave_out = crate::data::board::LeaveOut::default();
        let mut materials = BTreeMap::new();
        for child in definition.children(Some(id)) {
            let node = nodes.get(child).expect("listed");
            let layer = node.name().to_owned();
            if !self.enabled_here(child) {
                leave_out.layers.insert(layer.clone());
            }
            if let Some(material) = node.kind().material() {
                materials.insert(layer.clone(), material);
            }
            for net in definition.children(Some(child)) {
                let node = nodes.get(net).expect("listed");
                if let NodeKind::BoardNet { net: name } = node.kind()
                    && !self.enabled_here(net)
                {
                    leave_out.nets.insert((layer.clone(), name.clone()));
                }
            }
        }
        let pieces = crate::data::board::pieces(&board, &leave_out);
        let value = |value: Real| ExpressionValue::Value { value };
        let shape = |shape: Shape<Real>| Box::new(shape.map(&mut |_, v| value(v)));
        let mut objects = Vec::new();
        let material_of = |me: &mut Self, layer: &str| {
            let material = materials.get(layer).copied();
            if material.is_none() {
                me.issues.push(ModelIssue {
                    target: IssueTarget::Node { id },
                    field: None,
                    code: IssueCode::MissingMaterial,
                    message: format!(
                        "board '{path}' has no layer node '{layer}': re-import the board"
                    ),
                });
            }
            material
        };
        for (layer, extrusion) in pieces.dielectrics {
            let Some(material) = material_of(self, &layer) else {
                continue;
            };
            objects.push(ModelObject {
                id,
                name: format!("{path}/{layer}"),
                material,
                body: Body::Shape {
                    id,
                    shape: shape(extrusion),
                    transform: map,
                },
            });
        }
        for (name, layer, rod) in pieces.barrels {
            let Some(material) = material_of(self, &layer) else {
                continue;
            };
            objects.push(ModelObject {
                id,
                name: format!("{path}/{name}"),
                material,
                body: Body::Shape {
                    id,
                    shape: shape(rod),
                    transform: map,
                },
            });
        }
        for sheet in pieces.sheets {
            let Some(material) = material_of(self, &sheet.layer) else {
                continue;
            };
            self.sheets.push(ModelSheet {
                id,
                name: format!("{path}/{}", sheet.name),
                material,
                axis: Axis::Z,
                at: value(sheet.at),
                profile: shape(sheet.profile),
                thickness: sheet.thickness.map(value),
                transform: map,
            });
        }
        objects
    }

    /// Drawn board `id` where `map` puts it: its dielectrics and vias as
    /// objects, returned, and its copper and pads as sheets. What its
    /// disabled or left-out nodes hold is left out.
    fn drawn_board(&mut self, id: NodeId, map: Affine) -> Vec<ModelObject> {
        let definition = self.definition;
        let nodes = &definition.geometry;
        let path = nodes.path(id);
        let si = self.si;
        let drawn = match crate::data::drawn_board::evaluate(definition, id, &|q| si(q)) {
            Ok(drawn) => drawn,
            Err(message) => {
                self.issues.push(ModelIssue {
                    target: IssueTarget::Node { id },
                    field: None,
                    code: IssueCode::Unevaluable,
                    message,
                });
                return Vec::new();
            }
        };
        for (node, message) in &drawn.issues {
            self.issues.push(ModelIssue {
                target: IssueTarget::Node { id: *node },
                field: None,
                code: IssueCode::InvalidShape,
                message: message.clone(),
            });
        }
        for warning in &drawn.warnings {
            self.warnings.push(ModelIssue {
                target: IssueTarget::Node { id: warning.node },
                field: None,
                code: if warning.past_outline {
                    IssueCode::PastOutline
                } else {
                    IssueCode::Clearance
                },
                message: warning.message.clone(),
            });
        }
        let kept = |me: &Self, owners: &[NodeId]| owners.iter().all(|&o| me.enabled_here(o));
        let value = |value: Real| ExpressionValue::Value { value };
        let shape = |shape: Shape<Real>| Box::new(shape.map(&mut |_, v| value(v)));
        let layer_of = |name: &str| drawn.layers.iter().find(|layer| layer.name == name);
        let mut objects = Vec::new();
        let outline = drawn
            .outline
            .clone()
            .expect("a drawn board has its outline");
        for layer in &drawn.layers {
            if layer.copper || !self.enabled_here(layer.id) || layer.top <= layer.bottom {
                continue;
            }
            objects.push(ModelObject {
                id: layer.id,
                name: format!("{path}/{}", layer.name),
                material: layer.material,
                body: Body::Shape {
                    id: layer.id,
                    shape: shape(Shape::Extrusion {
                        axis: Axis::Z,
                        from: layer.bottom,
                        to: layer.top,
                        profile: Box::new(outline.clone()),
                        taper: None,
                    }),
                    transform: map,
                },
            });
        }
        let sheet = |me: &mut Self, id: NodeId, name: String, layer: &str, profile| {
            let Some(layer) = layer_of(layer) else {
                return;
            };
            if !me.enabled_here(layer.id) {
                return;
            }
            me.sheets.push(ModelSheet {
                id,
                name,
                material: layer.material,
                axis: Axis::Z,
                at: value(layer.top),
                profile: shape(profile),
                thickness: layer.thickness.map(value),
                transform: map,
            });
        };
        for piece in &drawn.copper {
            if !kept(self, &piece.owners) {
                continue;
            }
            sheet(
                self,
                piece.id,
                format!("{path}/{}", piece.name),
                &piece.layer,
                piece.shape.clone(),
            );
        }
        for hole in &drawn.holes {
            if !kept(self, &hole.owners) {
                continue;
            }
            let (Some(from), Some(to)) = (drawn.copper_z(&hole.from), drawn.copper_z(&hole.to))
            else {
                continue;
            };
            let Some(material) = layer_of(&hole.from).map(|layer| layer.material) else {
                continue;
            };
            let point = |z: Real| Point {
                anchor: None,
                x: Some(hole.at[0]),
                y: Some(hole.at[1]),
                z: Some(z),
            };
            objects.push(ModelObject {
                id: hole.id,
                name: format!("{path}/vias/{}/{}", hole.net, hole.name),
                material,
                body: Body::Shape {
                    id: hole.id,
                    shape: shape(Shape::Cylinder {
                        start: point(from.min(to)),
                        end: point(from.max(to)),
                        radius: hole.drill / 2.0,
                    }),
                    transform: map,
                },
            });
            for layer in [&hole.from, &hole.to] {
                let pad = Shape::Circle {
                    center: Point {
                        anchor: None,
                        x: Some(hole.at[0]),
                        y: Some(hole.at[1]),
                        z: None,
                    },
                    radius: hole.size / 2.0,
                };
                sheet(
                    self,
                    hole.id,
                    format!("{path}/vias/{}/{} {layer}", hole.net, hole.name),
                    layer,
                    pad,
                );
            }
        }
        objects
    }

    /// Mesh node `id` where `map` puts it; none, with an issue, when its
    /// triangles bound no solid.
    fn mesh(&mut self, id: NodeId, map: Option<Affine>) -> Option<Body> {
        let definition = self.definition;
        let node = definition.geometry.get(id)?;
        if map.is_none() {
            self.unplaced.insert(id);
        }
        let path = definition.geometry.path(id);
        let issue = |code, message| ModelIssue {
            target: IssueTarget::Node { id },
            field: None,
            code,
            message,
        };
        let file = match definition.mesh_of(id) {
            Ok(file) => file,
            Err(message) => {
                self.issues
                    .push(issue(IssueCode::InvalidReference, message));
                return None;
            }
        };
        let defects = file.mesh.0.defects();
        if !defects.closed() {
            self.issues.push(issue(
                IssueCode::InvalidShape,
                format!(
                    "mesh '{path}' bounds no solid: {}; mend the file and re-import it",
                    defects.notes().join("; ")
                ),
            ));
            return None;
        }
        let NodeKind::Mesh { scale, .. } = self.values(id, node.kind()) else {
            unreachable!("a mesh");
        };
        let scale = match scale {
            None => 1.0,
            Some(scale) => match scale.constant() {
                Some(scale) if scale > 0.0 => scale,
                _ => {
                    self.issues.push(ModelIssue {
                        field: Some("scale".into()),
                        ..issue(
                            IssueCode::Unevaluable,
                            format!("mesh '{path}' needs a constant scale above 0"),
                        )
                    });
                    return None;
                }
            },
        };
        let size = scale
            * definition
                .units
                .si_factor(crate::data::field::Quantity::Length);
        let scaling = Affine {
            matrix: std::array::from_fn(|row| {
                std::array::from_fn(|col| if row == col { size } else { 0.0 })
            }),
            offset: [0.0; 3],
        };
        Some(Body::Mesh {
            id,
            mesh: file.mesh.clone(),
            transform: map.unwrap_or(Affine::IDENTITY).then_after(&scaling),
        })
    }

    fn leaf(&mut self, id: NodeId, map: Option<Affine>) -> Option<Body> {
        let definition = self.definition;
        let shape = definition.geometry.get(id)?.shape()?;
        if map.is_none() {
            self.unplaced.insert(id);
        }
        Some(Body::Shape {
            id,
            shape: Box::new(self.shape_values(id, shape)),
            transform: map.unwrap_or(Affine::IDENTITY),
        })
    }

    /// Extrude or revolve `id` where `map` puts it: the solid its sheet
    /// makes. None, with an issue, without one flat sheet in it.
    fn swept(&mut self, id: NodeId, map: Option<Affine>) -> Option<Body> {
        let definition = self.definition;
        let nodes = &definition.geometry;
        let node = nodes.get(id).expect("listed");
        let kind = node.kind().name();
        let path = nodes.path(id);
        let children = self.children(Some(id), map);
        let invalid = |message: String| ModelIssue {
            target: IssueTarget::Node { id },
            field: None,
            code: IssueCode::InvalidShape,
            message,
        };
        let [(sheet, _)] = children[..] else {
            self.issues.push(invalid(format!(
                "{kind} '{path}' needs one sheet in it, its profile; it has {}",
                match children.len() {
                    0 => "none".to_owned(),
                    count => format!("{count} nodes"),
                }
            )));
            return None;
        };
        let inner = nodes.get(sheet).expect("listed");
        let NodeKind::Sheet {
            material,
            thickness,
            ..
        } = inner.kind()
        else {
            self.issues.push(invalid(format!(
                "{kind} '{path}' needs a sheet in it, its profile; '{}' is a {}",
                nodes.path(sheet),
                inner.kind().name()
            )));
            return None;
        };
        if !inner.transform().is_identity() {
            self.issues.push(ModelIssue {
                target: IssueTarget::Node { id: sheet },
                field: Some("transform".into()),
                code: IssueCode::InvalidShape,
                message: format!(
                    "sheet '{}' is the profile of {kind} '{path}' and takes no transform: \
                     give it to the {kind}",
                    nodes.path(sheet)
                ),
            });
            return None;
        }
        for (given, field) in [
            (material.is_some(), "material"),
            (thickness.is_some(), "thickness"),
        ] {
            if given {
                self.warnings.push(ModelIssue {
                    target: IssueTarget::Node { id: sheet },
                    field: Some(field.into()),
                    code: IssueCode::UnusedMaterial,
                    message: format!(
                        "sheet '{}' is the profile of {kind} '{path}'; its {field} is not used",
                        nodes.path(sheet)
                    ),
                });
            }
        }
        let NodeKind::Sheet {
            axis, at, profile, ..
        } = self.kind_values(sheet, inner.kind())
        else {
            unreachable!("a sheet");
        };
        let profile = crate::data::swept::Profile { axis, at, profile };
        let (shape, frame) = match self.values(id, node.kind()) {
            NodeKind::Extrude { height, taper, .. } => (
                crate::data::swept::extrusion(profile, height, taper),
                Affine::IDENTITY,
            ),
            NodeKind::Revolve {
                axis,
                origin,
                start_angle,
                end_angle,
                ..
            } => {
                match crate::data::swept::revolution(profile, axis, origin, start_angle, end_angle)
                {
                    Ok(solid) => solid,
                    Err(reason) => {
                        self.issues
                            .push(invalid(format!("{kind} '{path}': {reason}")));
                        return None;
                    }
                }
            }
            _ => unreachable!("an extrude or a revolve"),
        };
        if map.is_none() {
            self.unplaced.insert(id);
        }
        Some(Body::Shape {
            id,
            shape: Box::new(shape),
            transform: map.unwrap_or(Affine::IDENTITY).then_after(&frame),
        })
    }

    /// The sheets in `parent`, a loft or a copy node in one, in order,
    /// each copy of a copy node with its values: each sheet's id, its map
    /// in the loft's frame (`None` while a field has no value) and its
    /// values. Anything else in it is an issue.
    fn loft_sheets(
        &mut self,
        loft: NodeId,
        parent: NodeId,
        map: Option<Affine>,
    ) -> Vec<(NodeId, Option<Affine>, NodeKind<ExpressionValue>)> {
        let definition = self.definition;
        let nodes = &definition.geometry;
        let mut sheets = Vec::new();
        for (id, map) in self.children(Some(parent), map) {
            let node = nodes.get(id).expect("listed");
            match node.kind() {
                NodeKind::Sheet { .. } => {
                    let values = self.kind_values(id, node.kind());
                    sheets.push((id, map, values));
                }
                kind if kind.copies() => {
                    let copies = self.each_copy(id, map, |me, map| me.loft_sheets(loft, id, map));
                    sheets.extend(copies.into_iter().flatten());
                }
                kind => self.issues.push(ModelIssue {
                    target: IssueTarget::Node { id: loft },
                    field: None,
                    code: IssueCode::InvalidShape,
                    message: format!(
                        "loft '{}' holds sheets, and copy nodes of them; '{}' is neither \
                         ({})",
                        nodes.path(loft),
                        nodes.path(id),
                        kind.name()
                    ),
                }),
            }
        }
        sheets
    }

    /// Loft `id` where `map` puts it: the solid ruled between its sheets.
    /// None, with an issue, where they don't make one.
    fn lofted(&mut self, id: NodeId, map: Option<Affine>) -> Option<Body> {
        let definition = self.definition;
        let nodes = &definition.geometry;
        let node = nodes.get(id).expect("listed");
        let path = nodes.path(id);
        let issues_before = self.issues.len();
        let sheets = self.loft_sheets(id, id, Some(Affine::IDENTITY));
        if self.issues.len() > issues_before {
            return None;
        }
        let invalid = |target: NodeId, message: String| ModelIssue {
            target: IssueTarget::Node { id: target },
            field: None,
            code: IssueCode::InvalidShape,
            message,
        };
        if sheets.len() < 2 {
            self.issues.push(invalid(
                id,
                format!(
                    "loft '{path}' needs two sheets at least, its profiles; it has {}",
                    sheets.len()
                ),
            ));
            return None;
        }
        let mut sections = Vec::new();
        let mut axis = None;
        let mut warned = std::collections::BTreeSet::new();
        for (sheet, place, values) in sheets {
            let inner = nodes.get(sheet).expect("listed");
            let sheet_path = nodes.path(sheet);
            if !inner.transform().is_identity() {
                self.issues.push(ModelIssue {
                    target: IssueTarget::Node { id: sheet },
                    field: Some("transform".into()),
                    code: IssueCode::InvalidShape,
                    message: format!(
                        "sheet '{sheet_path}' is a profile of loft '{path}' and takes no \
                         transform: give it to the loft"
                    ),
                });
                return None;
            }
            let NodeKind::Sheet {
                axis: own,
                at,
                profile,
                material,
                thickness,
            } = values
            else {
                unreachable!("a sheet");
            };
            if warned.insert(sheet) {
                for (given, field) in [
                    (material.is_some(), "material"),
                    (thickness.is_some(), "thickness"),
                ] {
                    if given {
                        self.warnings.push(ModelIssue {
                            target: IssueTarget::Node { id: sheet },
                            field: Some(field.into()),
                            code: IssueCode::UnusedMaterial,
                            message: format!(
                                "sheet '{sheet_path}' is a profile of loft '{path}'; its {field} \
                                 is not used"
                            ),
                        });
                    }
                }
            }
            let axis = *axis.get_or_insert(own);
            if own != axis {
                self.issues.push(invalid(
                    id,
                    format!(
                        "loft '{path}': its sheets must lie across one axis; '{sheet_path}' lies \
                         across {}, the first across {}",
                        own.name(),
                        axis.name()
                    ),
                ));
                return None;
            }
            // A copy may move its sheet along the axis, nothing more.
            let mut at = at;
            if let Some(place) = place {
                let turned = (0..3).any(|i| {
                    (0..3).any(|j| {
                        (place.matrix[i][j] - if i == j { 1.0 } else { 0.0 }).abs() > 1e-12
                    })
                });
                let aside = Axis::ALL
                    .into_iter()
                    .filter(|&other| other != axis)
                    .any(|other| place.offset[other.index()] != 0.0);
                if turned || aside {
                    self.issues.push(invalid(
                        id,
                        format!(
                            "loft '{path}': a copy of sheet '{sheet_path}' turns or moves off \
                             its plane; copies of a loft's sheets may only move along its axis"
                        ),
                    ));
                    return None;
                }
                let shift = place.offset[axis.index()];
                at = crate::data::swept::combine(
                    &at,
                    &ExpressionValue::Value { value: shift },
                    |a, b| a + b,
                );
            } else {
                at = ExpressionValue::Unevaluated;
            }
            sections.push(crate::data::object::LoftSection { at, profile });
        }
        let NodeKind::Loft { twist, origin, .. } = self.values(id, node.kind()) else {
            unreachable!("a loft");
        };
        if map.is_none() {
            self.unplaced.insert(id);
        }
        Some(Body::Shape {
            id,
            shape: Box::new(Shape::Loft {
                axis: axis.expect("two sheets at least"),
                sections,
                twist,
                origin,
            }),
            transform: map.unwrap_or(Affine::IDENTITY),
        })
    }

    /// The model's objects among the children of `parent` and inside its
    /// groups.
    fn top(&mut self, parent: Option<NodeId>, outer: Option<Affine>) -> Vec<ModelObject> {
        let definition = self.definition;
        let nodes = &definition.geometry;
        let mut objects = Vec::new();
        for (id, map) in self.children(parent, outer) {
            let node = nodes.get(id).expect("listed");
            let body = match node.kind() {
                NodeKind::Group => {
                    objects.extend(self.top(Some(id), map));
                    continue;
                }
                NodeKind::Object { .. } => self.leaf(id, map),
                NodeKind::Mesh { .. } => self.mesh(id, map),
                NodeKind::Boolean { operation, .. } => self.boolean(id, *operation, map),
                NodeKind::Extrude { .. } | NodeKind::Revolve { .. } => self.swept(id, map),
                NodeKind::Loft { .. } => self.lofted(id, map),
                NodeKind::Offset { .. } | NodeKind::Shell { .. } => self.wrapped(id, map),
                NodeKind::Sheet { .. } | NodeKind::Wire { .. } => {
                    self.conductor(id, map);
                    continue;
                }
                NodeKind::Board { .. } => {
                    objects.extend(self.board(id, map));
                    continue;
                }
                _ => {
                    // Each object or boolean inside, as one union of its
                    // copies, so copies that touch join without a seam.
                    let corners = self.corners(id);
                    let sheets_before = self.sheets.len();
                    let mut sheet_copies = Vec::new();
                    let copies: Vec<(Vec<usize>, Vec<ModelObject>)> = self
                        .each_indexed_copy(id, map, |me, map| {
                            let start = me.sheets.len();
                            let objects = me.top(Some(id), map);
                            (objects, start..me.sheets.len())
                        })
                        .into_iter()
                        .map(|(index, (objects, sheets))| {
                            sheet_copies.push((index.clone(), sheets));
                            (index, objects)
                        })
                        .collect();
                    let dimension = self.definition.domain.dimension();
                    if let Some((kind, width)) = corners {
                        let squares = sheet_corners(
                            &self.sheets[sheets_before..],
                            &sheet_copies,
                            sheets_before,
                            dimension,
                            width,
                        );
                        if kind == crate::data::copies::CornerKind::Join {
                            self.sheets.extend(squares);
                        } else if !squares.is_empty() {
                            self.warnings.push(ModelIssue {
                                target: IssueTarget::Node { id },
                                field: Some("cells.corners".into()),
                                code: IssueCode::Unsupported,
                                message: format!(
                                    "array '{}': sheets that meet at a corner are not \
                                     separated; only objects are",
                                    nodes.path(id)
                                ),
                            });
                        }
                    }
                    let mut copies = copies.into_iter();
                    let (first_index, first) = copies.next().unwrap_or_default();
                    let mut rest: Vec<_> = copies.collect();
                    for mut object in first {
                        let mut placed = vec![(first_index.clone(), object.body)];
                        // The same node's object in each copy: a top-level
                        // node is in the first alone.
                        for (index, copy) in &mut rest {
                            if let Some(at) = copy.iter().position(|other| other.id == object.id) {
                                placed.push((index.clone(), copy.remove(at).body));
                            }
                        }
                        let squares = corners.map_or_else(Vec::new, |(_, width)| {
                            corner_boxes(&placed, dimension, width)
                                .into_iter()
                                .map(|shape| Body::Shape {
                                    id: object.id,
                                    shape: Box::new(shape),
                                    transform: Affine::IDENTITY,
                                })
                                .collect()
                        });
                        let mut operands: Vec<Body> =
                            placed.into_iter().map(|(_, body)| body).collect();
                        let separate = corners.is_some_and(|(kind, _)| {
                            kind == crate::data::copies::CornerKind::Separate
                        });
                        if !separate {
                            operands.extend(squares.iter().cloned());
                        }
                        let union = if operands.len() == 1 {
                            operands.pop().expect("one")
                        } else {
                            Body::Boolean {
                                operation: Operation::Union,
                                operands,
                            }
                        };
                        object.body = if separate && !squares.is_empty() {
                            Body::Boolean {
                                operation: Operation::Subtract,
                                operands: std::iter::once(union).chain(squares).collect(),
                            }
                        } else {
                            union
                        };
                        objects.push(object);
                    }
                    continue;
                }
            };
            let Some(body) = body else {
                continue;
            };
            let path = nodes.path(id);
            let Some(material) = node.material() else {
                self.issues.push(ModelIssue {
                    target: IssueTarget::Node { id },
                    field: Some("material".into()),
                    code: IssueCode::MissingMaterial,
                    message: format!(
                        "{} '{path}' has no material: give it one, or put it in a boolean",
                        node.kind().name()
                    ),
                });
                continue;
            };
            objects.push(ModelObject {
                id,
                name: path,
                material,
                body,
            });
        }
        objects
    }

    /// The boolean `id` of its operands; none, with a warning, when it has
    /// nothing to combine.
    fn boolean(&mut self, id: NodeId, operation: Operation, map: Option<Affine>) -> Option<Body> {
        let body = self.plain_boolean(id, operation, map)?;
        let NodeKind::Boolean { bevels, .. } = self.definition.geometry.get(id)?.kind() else {
            return Some(body);
        };
        if bevels.is_empty() {
            return Some(body);
        }
        let bevels = bevels.clone();
        let path = self.definition.geometry.path(id);
        let mut found = Vec::new();
        for (k, bevel) in bevels.iter().enumerate() {
            let issue = |message: String| ModelIssue {
                target: IssueTarget::Node { id },
                field: Some(format!("bevels[{k}]")),
                code: IssueCode::InvalidShape,
                message: format!("boolean '{path}', bevels[{k}]: {message}"),
            };
            let values = self.values(id, bevel);
            let faces = bevel
                .between
                .clone()
                .map(|name| self.bevel_face(id, &body, &name));
            let [Ok(a), Ok(b)] = faces else {
                let [a, b] = faces;
                let reason = a.err().or(b.err()).unwrap_or_default();
                self.issues.push(issue(reason));
                continue;
            };
            let (fillet, size) = match (values.fillet, values.chamfer) {
                (Some(size), _) => (true, size),
                (None, Some(size)) => (false, size),
                (None, None) => continue,
            };
            found.push(ModelBevel {
                faces: [a, b],
                fillet,
                size,
            });
        }
        if found.is_empty() {
            return Some(body);
        }
        let beveled = Body::Beveled {
            id,
            inner: Box::new(body),
            bevels: found,
        };
        // Where the outline is known now, the faces must meet in an edge
        // of it.
        if let Err(reason) = beveled.bevel_check() {
            self.issues.push(ModelIssue {
                target: IssueTarget::Node { id },
                field: Some("bevels".into()),
                code: IssueCode::InvalidShape,
                message: format!("boolean '{path}': {reason}"),
            });
        }
        Some(beveled)
    }

    /// An offset's or a shell's body around its one child; none, with an
    /// issue, when it has not one child or the child's distance is not
    /// exact where it moves.
    fn wrapped(&mut self, id: NodeId, map: Option<Affine>) -> Option<Body> {
        let nodes = &self.definition.geometry;
        let node = nodes.get(id)?;
        let kind = node.kind().name();
        let path = nodes.path(id);
        let children = self
            .definition
            .order
            .children(Some(id), |node| self.definition.geometry.parent(node));
        if children.len() != 1 {
            self.issues.push(ModelIssue {
                target: IssueTarget::Node { id },
                field: None,
                code: IssueCode::InvalidShape,
                message: format!(
                    "{kind} '{path}' takes one child, which it {}; it has {}: put them in a \
                     group or a boolean",
                    if kind == "offset" { "grows" } else { "walls" },
                    children.len()
                ),
            });
            return None;
        }
        let mut operands = self.operands(id, map);
        let Some(inner) = operands.pop() else {
            self.warnings.push(ModelIssue {
                target: IssueTarget::Node { id },
                field: None,
                code: IssueCode::EmptyBoolean,
                message: format!("{kind} '{path}' has no enabled child and fills nothing"),
            });
            return None;
        };
        let inner = Box::new(inner);
        let body = match self.values(id, node.kind()) {
            NodeKind::Offset { distance, .. } => Body::Offset {
                id,
                inner,
                distance,
            },
            NodeKind::Shell {
                thickness,
                side,
                open,
                ..
            } => Body::Shell {
                id,
                inner,
                thickness,
                side,
                open,
            },
            _ => unreachable!("an offset or a shell"),
        };
        let dimension = self.definition.domain.dimension();
        // Where its fields are constant, what it needs is checked now.
        let (Body::Offset { inner, .. } | Body::Shell { inner, .. }) = &body else {
            unreachable!("made above")
        };
        if let Some(child) = inner.outline(dimension) {
            if let Body::Shell { open, .. } = &body
                && let Err(reason) = crate::data::shapes::open_faces(&child, open)
            {
                self.issues.push(ModelIssue {
                    target: IssueTarget::Node { id },
                    field: Some("open".into()),
                    code: IssueCode::InvalidShape,
                    message: format!("shell '{path}': {reason}"),
                });
                return None;
            }
            if let Some(outline) = body.outline(dimension) {
                if let Some(reason) = outline.offset_refusal() {
                    self.issues.push(ModelIssue {
                        target: IssueTarget::Node { id },
                        field: None,
                        code: IssueCode::Unsupported,
                        message: format!("{kind} '{path}': {reason}"),
                    });
                    return None;
                }
                if outline.is_empty_offset() {
                    self.warnings.push(ModelIssue {
                        target: IssueTarget::Node { id },
                        field: Some("distance".into()),
                        code: IssueCode::EmptyBoolean,
                        message: format!(
                            "offset '{path}' shrinks its child to nothing and fills nothing"
                        ),
                    });
                    return None;
                }
                if outline.is_solid_shell() {
                    self.warnings.push(ModelIssue {
                        target: IssueTarget::Node { id },
                        field: Some("thickness".into()),
                        code: IssueCode::ThickWall,
                        message: format!(
                            "shell '{path}' has a wall as thick as its child and fills it whole"
                        ),
                    });
                }
            }
        }
        Some(body)
    }

    /// The face `name` names among boolean `id`'s operands in `body`: an
    /// object below it by path, and a face of its shape.
    fn bevel_face(&self, id: NodeId, body: &Body, name: &str) -> Result<ModelFace, String> {
        let nodes = &self.definition.geometry;
        let (path, face) = crate::data::edge_bevels::split_face(name)
            .ok_or_else(|| format!("'{name}' names no face"))?;
        let mut node = id;
        for part in path.split(crate::data::node::PATH_SEPARATOR).map(str::trim) {
            node = nodes
                .iter()
                .find(|(_, child)| child.parent() == Some(node) && child.name() == part)
                .map(|(child, _)| child)
                .ok_or_else(|| format!("it has no operand '{path}'"))?;
        }
        let leaves = body.leaves();
        let Some((_, shape, _)) = leaves.iter().find(|(leaf, ..)| *leaf == node) else {
            return Err(format!(
                "'{path}' is no object among its operands, or is disabled"
            ));
        };
        if let Some(shape) = crate::data::shapes::constant_shape(shape) {
            crate::data::edge_bevels::face_surface(&shape, face, &Affine::IDENTITY)
                .map_err(|reason| format!("'{path}': {reason}"))?;
        }
        Ok(ModelFace {
            node,
            face: face.to_owned(),
        })
    }

    fn plain_boolean(
        &mut self,
        id: NodeId,
        operation: Operation,
        map: Option<Affine>,
    ) -> Option<Body> {
        let operands = self.operands(id, map);
        let path = self.definition.geometry.path(id);
        let empty = |message: String| ModelIssue {
            target: IssueTarget::Node { id },
            field: None,
            code: IssueCode::EmptyBoolean,
            message,
        };
        if operands.is_empty() {
            self.warnings.push(empty(format!(
                "boolean '{path}' has no enabled operands and fills nothing"
            )));
            return None;
        }
        // What is subtracted from is the first child; without it, nothing.
        let first = self
            .definition
            .order
            .children(Some(id), |node| self.definition.geometry.parent(node))
            .first()
            .copied();
        if operation == Operation::Subtract
            && let Some(first) = first
            && !self.enabled_here(first)
        {
            self.warnings.push(empty(format!(
                "boolean '{path}' subtracts from its first operand, which is disabled or left \
                 out, and fills nothing"
            )));
            return None;
        }
        Some(Body::Boolean {
            operation,
            operands,
        })
    }

    fn enabled_here(&self, id: NodeId) -> bool {
        self.definition
            .geometry
            .get(id)
            .is_some_and(|node| node.enabled())
            && !self.left_out.geometry.contains(&id)
    }

    /// The bodies of the children of boolean `parent`: a group counts as
    /// the union of its contents, empty ones dropped.
    fn operands(&mut self, parent: NodeId, outer: Option<Affine>) -> Vec<Body> {
        let definition = self.definition;
        let nodes = &definition.geometry;
        let mut bodies = Vec::new();
        for (id, map) in self.children(Some(parent), outer) {
            let node = nodes.get(id).expect("listed");
            if node.kind().conductor() {
                self.issues.push(ModelIssue {
                    target: IssueTarget::Node { id },
                    field: None,
                    code: IssueCode::Unsupported,
                    message: format!(
                        "{} '{}' is in boolean '{}': a boolean combines solids; put it beside",
                        node.kind().name(),
                        nodes.path(id),
                        nodes.path(parent)
                    ),
                });
                continue;
            }
            if node.material().is_some() {
                self.warnings.push(ModelIssue {
                    target: IssueTarget::Node { id },
                    field: Some("material".into()),
                    code: IssueCode::UnusedMaterial,
                    message: format!(
                        "'{}' is in {} '{}', whose material fills it; its own is not used",
                        nodes.path(id),
                        nodes.get(parent).map_or("boolean", |p| p.kind().name()),
                        nodes.path(parent)
                    ),
                });
            }
            let body = match node.kind() {
                NodeKind::Group => {
                    let operands = self.operands(id, map);
                    (!operands.is_empty()).then_some(Body::Boolean {
                        operation: Operation::Union,
                        operands,
                    })
                }
                NodeKind::Object { .. } => self.leaf(id, map),
                NodeKind::Mesh { .. } => self.mesh(id, map),
                NodeKind::Boolean { operation, .. } => self.boolean(id, *operation, map),
                NodeKind::Extrude { .. } | NodeKind::Revolve { .. } => self.swept(id, map),
                NodeKind::Loft { .. } => self.lofted(id, map),
                NodeKind::Offset { .. } | NodeKind::Shell { .. } => self.wrapped(id, map),
                _ => {
                    let operands: Vec<Body> = self
                        .each_copy(id, map, |me, map| me.operands(id, map))
                        .into_iter()
                        .flatten()
                        .collect();
                    (!operands.is_empty()).then_some(Body::Boolean {
                        operation: Operation::Union,
                        operands,
                    })
                }
            };
            bodies.extend(body);
        }
        bodies
    }
}

/// The geometry nodes of `nodes` and `tags`, with every node inside them,
/// in id order.
fn selected_nodes(
    definition: &ProjectDefinition,
    nodes: &[NodeId],
    tags: &[String],
) -> Vec<NodeId> {
    let tree = &definition.geometry;
    let tagged: Vec<NodeId> = tags.iter().flat_map(|tag| tree.tagged(tag)).collect();
    tree.ids()
        .into_iter()
        .filter(|&id| {
            tagged.contains(&id) || tree.ancestors(Some(id)).iter().any(|id| nodes.contains(id))
        })
        .collect()
}

/// `disabled` with every geometry node inside a listed one listed too,
/// each list in id order, and ids that do not exist dropped.
pub(crate) fn resolve_disabled(definition: &ProjectDefinition, disabled: &Disabled) -> Disabled {
    let nodes = &definition.geometry;
    fn sorted<T: Ord>(mut ids: Vec<T>) -> Vec<T> {
        ids.sort();
        ids.dedup();
        ids
    }
    let tagged: Vec<NodeId> = disabled
        .tags
        .iter()
        .flat_map(|tag| nodes.tagged(tag))
        .collect();
    let geometry: Vec<NodeId> = sorted(
        nodes
            .ids()
            .into_iter()
            .filter(|&id| {
                tagged.contains(&id)
                    || nodes
                        .ancestors(Some(id))
                        .iter()
                        .any(|id| disabled.geometry.contains(id))
            })
            .collect(),
    );
    // What sits in a left-out node goes with it, and a load goes with a
    // tag of its own.
    let inside: Vec<Switchable> = definition
        .loads()
        .into_iter()
        .filter(|load| {
            load.parent.is_some_and(|parent| geometry.contains(&parent))
                || load.tags.iter().any(|tag| disabled.tags.contains(tag))
        })
        .map(|load| load.entity)
        .collect();
    fn with<T: Copy>(
        listed: &[T],
        inside: &[Switchable],
        pick: fn(&Switchable) -> Option<T>,
    ) -> Vec<T> {
        listed
            .iter()
            .copied()
            .chain(inside.iter().filter_map(pick))
            .collect()
    }
    Disabled {
        geometry,
        elements: sorted(
            with(&disabled.elements, &inside, |load| match load {
                Switchable::Element(id) => Some(*id),
                _ => None,
            })
            .into_iter()
            .filter(|&id| definition.elements.get(id).is_some())
            .collect(),
        ),
        excitations: sorted(
            with(&disabled.excitations, &inside, |load| match load {
                Switchable::Excitation(id) => Some(*id),
                _ => None,
            })
            .into_iter()
            .filter(|&id| definition.excitations.get(id).is_some())
            .collect(),
        ),
        outputs: sorted(
            with(&disabled.outputs, &inside, |load| match load {
                Switchable::Output(id) => Some(*id),
                _ => None,
            })
            .into_iter()
            .filter(|&id| definition.outputs.get(id).is_some())
            .collect(),
        ),
        // Kept for boards, whose content carries tags of its own.
        tags: sorted(disabled.tags.clone()),
    }
}

/// Checks a simultaneous run's drives: at least one, each an existing
/// terminal, none twice.
fn check_drives(
    target: IssueTarget,
    drives: &[Drive<ExpressionValue>],
    excitations: &[ModelExcitation],
    issues: &mut Vec<ModelIssue>,
) {
    let mut issue = |field: String, code, message: String| {
        issues.push(ModelIssue {
            target,
            field: Some(field),
            code,
            message,
        });
    };
    if drives.is_empty() {
        issue(
            "simultaneous.drives".into(),
            IssueCode::InvalidReference,
            "a simultaneous run needs at least one drive".into(),
        );
    }
    for (index, drive) in drives.iter().enumerate() {
        let Some(excitation) = excitations.iter().find(|e| e.id == drive.excitation) else {
            continue;
        };
        let count = excitation.kind.terminal_count();
        if drive.mode >= count {
            issue(
                format!("simultaneous.drives[{index}].mode"),
                IssueCode::OutOfRange,
                format!(
                    "'{}' has {count} terminal{}, so mode {} does not exist; modes count \
                     from 0",
                    excitation.name,
                    if count == 1 { "" } else { "s" },
                    drive.mode
                ),
            );
        }
    }
}

/// The drives of a simultaneous run, one per copy of its excitation that
/// it drives, each naming its copy, its values evaluated there.
fn drives_per_copy(
    (target, stored): (IssueTarget, &SolverSetup<ExprField>),
    drives: &[Drive<ExpressionValue>],
    excitations: &[ModelExcitation],
    (engine, si): (&Engine, impl Fn(Quantity) -> Real + Copy),
    (issues, warnings): (&mut Vec<ModelIssue>, &mut Vec<ModelIssue>),
) -> Vec<Drive<ExpressionValue>> {
    let mut expanded: Vec<Drive<ExpressionValue>> = Vec::new();
    for (index, drive) in drives.iter().enumerate() {
        let path = format!("simultaneous.drives[{index}]");
        let all: Vec<&ModelExcitation> = excitations
            .iter()
            .filter(|excitation| excitation.id == drive.excitation)
            .collect();
        let Some(first) = all.first() else {
            // Left out, or not there: its own issue says so.
            expanded.push(drive.clone());
            continue;
        };
        let name = first.name.split('[').next().unwrap_or_default().to_owned();
        let driven: Vec<&&ModelExcitation> = all
            .iter()
            .filter(|excitation| drive.copy.is_none_or(|copy| copy == excitation.copy))
            .collect();
        if let Some(copy) = drive.copy
            && driven.is_empty()
        {
            issues.push(ModelIssue {
                target,
                field: Some(format!("{path}.copy")),
                code: IssueCode::OutOfRange,
                message: format!(
                    "'{name}' has {} cop{}, numbered from 0, so copy {copy} does not exist",
                    all.len(),
                    if all.len() == 1 { "y" } else { "ies" }
                ),
            });
        }
        let used = stored
            .drives()
            .get(index)
            .map(|drive| {
                let fields: Vec<_> = [&drive.amplitude, &drive.delay, &drive.phase]
                    .into_iter()
                    .flatten()
                    .collect();
                fields
                    .into_iter()
                    .map(|field| field.copy_variables(engine))
                    .fold(VariableDependencies::NONE, |a, b| VariableDependencies {
                        i: a.i || b.i,
                        j: a.j || b.j,
                        k: a.k || b.k,
                        n: a.n || b.n,
                        m: a.m || b.m,
                        ..a
                    })
            })
            .unwrap_or(VariableDependencies::NONE);
        if used.copies() && all.len() == 1 && first.index.is_empty() {
            warnings.push(ModelIssue {
                target,
                field: Some(path.clone()),
                code: IssueCode::InvalidReference,
                message: format!(
                    "drive {index} uses copy indices, but '{name}' is in no copy node that \
                     copies excitations, so they are 0"
                ),
            });
        }
        for excitation in driven {
            let mut each = if used.copies() {
                let values =
                    field_values_at(stored, engine, si, excitation.indices.restricted(used));
                values.drives()[index].clone()
            } else {
                drive.clone()
            };
            each.copy = Some(excitation.copy);
            for (field, spec, value) in [
                ("amplitude", &DRIVE_AMPLITUDE, &each.amplitude),
                ("delay", &DRIVE_DELAY, &each.delay),
                ("phase", &DRIVE_PHASE, &each.phase),
            ] {
                if let Some(value) = value
                    && used.copies()
                {
                    check_value(target, &format!("{path}.{field}"), spec, value, issues);
                }
            }
            if expanded
                .iter()
                .any(|other| other.terminal() == each.terminal())
            {
                issues.push(ModelIssue {
                    target,
                    field: Some(path.clone()),
                    code: IssueCode::Conflict,
                    message: format!(
                        "'{}' mode {} is driven twice; give one drive the sum",
                        excitation.name, each.mode
                    ),
                });
            }
            expanded.push(each);
        }
    }
    expanded
}

/// Checks every field of a group and returns their constant values, `None`
/// where a field has none (varying, or with an issue). `prefix` goes before
/// each field path in issues, such as `padding.`.
fn check_fields<T: FieldSet<ExpressionValue>>(
    target: IssueTarget,
    prefix: &str,
    group: &T,
    issues: &mut Vec<ModelIssue>,
) -> Vec<Option<Real>> {
    group
        .fields()
        .into_iter()
        .map(|(path, spec, value)| {
            check_value(target, &format!("{prefix}{path}"), spec, value, issues)
        })
        .collect()
}

/// Reports each field of a group that uses the variable of an axis the
/// project does not have: fields do not vary along it.
fn check_axes<T: FieldSet<ExpressionValue>>(
    target: IssueTarget,
    prefix: &str,
    name: &str,
    group: &T,
    dimension: Dimension,
    issues: &mut Vec<ModelIssue>,
) {
    for (path, _, value) in group.fields() {
        let ExpressionValue::Varying { variables, .. } = value else {
            continue;
        };
        let used = [
            (Axis::X, variables.x),
            (Axis::Y, variables.y),
            (Axis::Z, variables.z),
        ];
        for (axis, _) in used
            .into_iter()
            .filter(|&(axis, uses)| uses && !dimension.has(axis))
        {
            issues.push(ModelIssue {
                target,
                field: Some(format!("{prefix}{path}")),
                code: IssueCode::DimensionMismatch,
                message: format!(
                    "{} projects do not vary along {}, so '{name}' {prefix}{path} cannot use {}",
                    dimension.label(),
                    axis.name(),
                    axis.variable()
                ),
            });
        }
    }
}

/// Checks the frequencies of interest and returns them when usable.
fn check_frequencies_of_interest(
    range: &Interval<ExpressionValue>,
    issues: &mut Vec<ModelIssue>,
) -> Option<Interval<Real>> {
    let target = IssueTarget::FrequenciesOfInterest;
    let (Some(start), Some(end)) = (
        check_value(target, "start", &FREQUENCY_START, &range.start, issues),
        check_value(target, "end", &FREQUENCY_END, &range.end, issues),
    ) else {
        return None;
    };
    if start >= end {
        issues.push(ModelIssue {
            target,
            field: None,
            code: IssueCode::InvalidInterval,
            message: format!(
                "the frequencies of interest start at {start} Hz, not below their end {end} Hz"
            ),
        });
        return None;
    }
    Some(Interval::new(start, end))
}

fn build_excitations(
    (excitations, placer): (&Excitations, &Placer),
    (nodes, copies): (&Nodes, &[ModelCopies]),
    left_out: &[ExcitationId],
    (dimension, boundaries): (Dimension, Faces<Boundary>),
    (engine, si): (&Engine, impl Fn(Quantity) -> Real + Copy),
    issues: &mut Vec<ModelIssue>,
) -> Vec<ModelExcitation> {
    // Every port mode so far, by where it is (a face, or a discrete port
    // itself): its angle, port and mode index.
    let mut modes: Vec<(Place, Real, String, usize)> = Vec::new();
    let mut model = Vec::new();
    for (id, excitation) in excitations.iter() {
        if left_out.contains(&id) {
            continue;
        }
        let target = IssueTarget::Excitation { id };
        let mut placed = field_values(excitation.kind(), engine, si);
        placer.place_all(
            target,
            &format!("excitation '{}'", excitation.name()),
            excitation.placing(),
            &mut placed,
            issues,
        );
        check_fields(target, "", &placed, issues);
        let mut places = copy_places(excitation.placing().parent(), nodes, copies, true);
        // What is nowhere in particular, a plane wave, is not copied.
        let somewhere = !placed.clone().spots(dimension).is_empty()
            || matches!(placed, ExcitationKind::WaveguidePort { .. });
        if !somewhere {
            places.truncate(1);
        }
        for (number, copy) in places.iter().enumerate() {
            let name = format!("{}{}", excitation.name(), copy.suffix);
            let mut kind = placed.clone();
            if places.len() > 1
                && let Err((field, message)) = move_excitation(&mut kind, &copy.map, dimension)
            {
                issues.push(ModelIssue {
                    target,
                    field: Some(field.clone()),
                    code: IssueCode::Unplaceable,
                    message: format!("excitation '{name}': {field}: {message}"),
                });
                break;
            }
            let mut issue = |field: &str, code, message: String| {
                issues.push(ModelIssue {
                    target,
                    field: Some(field.into()),
                    code,
                    message,
                });
            };

            if let ExcitationKind::FieldSource { direction, .. } = &kind
                && dimension == Dimension::One
                && let Some(theta) = direction.theta.constant()
                && theta.abs() >= ANGLE_TOLERANCE
                && (theta - PI).abs() >= ANGLE_TOLERANCE
            {
                issue(
                    "direction.theta",
                    IssueCode::DimensionMismatch,
                    format!(
                        "1D field sources launch along z: theta must be 0° or 180°, not {}°",
                        degrees(theta)
                    ),
                );
            }
            if let ExcitationKind::PlaneWave { direction, .. } = &kind
                && let Some(theta) = direction.theta.constant()
                && let Some(phi) = direction.phi.constant()
            {
                let (kx, ky, kz) = (
                    theta.sin() * phi.cos(),
                    theta.sin() * phi.sin(),
                    theta.cos(),
                );
                let along_z = kx.abs() < ANGLE_TOLERANCE;
                let in_plane = (theta.sin() * phi.sin()).abs() < ANGLE_TOLERANCE;
                let allowed = match dimension {
                    Dimension::One => {
                        if !along_z {
                            issue(
                                "direction.theta",
                                IssueCode::DimensionMismatch,
                                format!(
                                    "1D plane waves travel along z: theta must be 0° or 180°, not {}°",
                                    degrees(theta)
                                ),
                            );
                        }
                        along_z
                    }
                    Dimension::Two => {
                        if !in_plane {
                            issue(
                                "direction.phi",
                                IssueCode::DimensionMismatch,
                                format!(
                                    "2D plane waves travel in the x–z plane: phi must be 0° or 180°, \
                                 not {}°",
                                    degrees(phi)
                                ),
                            );
                        }
                        in_plane
                    }
                    Dimension::Three => true,
                };
                // A plane wave comes from outside the domain, through the faces
                // it travels away from. Along a periodic axis it does not enter:
                // the domain repeats there, with the phase of its angle.
                let entered: Vec<(Face, Boundary)> = [
                    (kz > ANGLE_TOLERANCE, Face::ZMin),
                    (kz < -ANGLE_TOLERANCE, Face::ZMax),
                    (kx > ANGLE_TOLERANCE, Face::XMin),
                    (kx < -ANGLE_TOLERANCE, Face::XMax),
                    (ky > ANGLE_TOLERANCE, Face::YMin),
                    (ky < -ANGLE_TOLERANCE, Face::YMax),
                ]
                .into_iter()
                .filter(|(enters, _)| allowed && *enters)
                .filter_map(|(_, face)| Some((face, *boundaries.get(face)?)))
                .filter(|(_, boundary)| *boundary != Boundary::Periodic)
                .collect();
                if allowed && entered.is_empty() {
                    issue(
                        "direction.theta",
                        IssueCode::BoundaryMismatch,
                        format!(
                            "plane wave '{}' travels along periodic faces only, so it enters \
                         through none",
                            name
                        ),
                    );
                }
                for (face, boundary) in entered {
                    if boundary != Boundary::Open {
                        issue(
                            "direction.theta",
                            IssueCode::BoundaryMismatch,
                            format!(
                                "plane wave '{}' enters through {}, which must be open, not {}",
                                name,
                                face.name(),
                                boundary.name()
                            ),
                        );
                    }
                }
                // Along a wall it travels beside, a plane wave must already meet
                // the wall's condition: E across an electric wall, H across a
                // magnetic one. Otherwise only the total field obeys the wall,
                // the injected and scattered fields do not, and both are wrong.
                if let ExcitationKind::PlaneWave {
                    polarization,
                    ellipticity,
                    ..
                } = &kind
                    && allowed
                    && let Some(psi) = polarization.angle.constant()
                {
                    let (k, e) = super::excitation::plane_wave_vectors(theta, phi, psi);
                    let h = cross(k, e);
                    // An elliptical wave also turns E towards H.
                    let elliptical = ellipticity
                        .as_ref()
                        .and_then(|value| value.constant())
                        .is_none_or(|value| value.abs() > ANGLE_TOLERANCE)
                        && ellipticity.is_some();
                    for face in [
                        Face::XMin,
                        Face::XMax,
                        Face::YMin,
                        Face::YMax,
                        Face::ZMin,
                        Face::ZMax,
                    ] {
                        let axis = face.axis() as usize;
                        if k[axis].abs() > ANGLE_TOLERANCE {
                            continue;
                        }
                        let Some(&boundary) = boundaries.get(face) else {
                            continue;
                        };
                        let across = |v: [f64; 3]| (1.0_f64 - v[axis] * v[axis]).max(0.0).sqrt();
                        let (field, along) = match boundary {
                            Boundary::Electric => {
                                ("E", across(e).max(if elliptical { across(h) } else { 0.0 }))
                            }
                            Boundary::Magnetic => {
                                ("H", across(h).max(if elliptical { across(e) } else { 0.0 }))
                            }
                            Boundary::Open | Boundary::Periodic => continue,
                        };
                        if along > ANGLE_TOLERANCE {
                            issue(
                                "polarization.angle",
                                IssueCode::BoundaryMismatch,
                                format!(
                                    "plane wave '{}' travels along the {} face {}, with {field} \
                                 along it, which that face holds at 0: turn the polarization \
                                 so {field} crosses the face, or make the face open or periodic",
                                    name,
                                    boundary.name(),
                                    face.name()
                                ),
                            );
                        }
                    }
                }
            }
            if let ExcitationKind::DiscretePort {
                load: Some(load), ..
            } = &kind
            {
                match &load.circuit {
                    Circuit::Diode(_) | Circuit::Netlist(_) => issue(
                        "load.circuit",
                        IssueCode::Unsupported,
                        format!(
                            "port '{name}': a load is an RLC circuit or a Touchstone block, \
                             whose impedance results can be referred to"
                        ),
                    ),
                    Circuit::Touchstone(block) => {
                        if let Err(error) = block.fit() {
                            issue(
                                "load.circuit",
                                IssueCode::OutOfRange,
                                format!("port '{name}': its load: {error}"),
                            );
                        }
                    }
                    Circuit::Rlc {
                        resistance,
                        inductance,
                        capacitance,
                        ..
                    } => {
                        for (field, value) in [
                            ("resistance", resistance),
                            ("inductance", inductance),
                            ("capacitance", capacitance),
                        ] {
                            if value
                                .as_ref()
                                .is_some_and(|value| value.constant().is_none())
                            {
                                issue(
                                    &format!("load.circuit.{field}"),
                                    IssueCode::VariableNotAllowed,
                                    format!(
                                        "port '{name}': its load's {field} must be constant, so \
                                         that results can be referred to it"
                                    ),
                                );
                            }
                        }
                    }
                }
            }
            let place = match &kind {
                ExcitationKind::WaveguidePort { face, .. } => {
                    let boundary = boundaries.get(*face).copied().unwrap_or(Boundary::Open);
                    if boundary != Boundary::Open {
                        issue(
                            "face",
                            IssueCode::BoundaryMismatch,
                            format!(
                                "port '{}' needs an open boundary at {}, not {}",
                                name,
                                face.name(),
                                boundary.name()
                            ),
                        );
                    }
                    Some(Place::Face(*face))
                }
                ExcitationKind::DiscretePort { .. } => Some(Place::Port(id, number)),
                ExcitationKind::PlaneWave { .. }
                | ExcitationKind::VoltageSource { .. }
                | ExcitationKind::CurrentSource { .. }
                | ExcitationKind::CurrentDensity { .. }
                | ExcitationKind::FieldSource { .. } => None,
            };
            if dimension == Dimension::Two {
                // 2D ports are checked with the extent, in `check_ports_2d`.
                for (index, mode) in kind.modes().iter().enumerate() {
                    if let (
                        ExcitationKind::WaveguidePort { face, .. },
                        Mode::Tem { polarization, .. },
                    ) = (&kind, mode)
                        && let Some(angle) = polarization.angle.constant()
                        && tem_system(*face, angle).is_none()
                    {
                        issue(
                            &format!("modes[{index}].polarization.angle"),
                            IssueCode::DimensionMismatch,
                            format!(
                                "mode {} of port '{}' ({}°) mixes E along y and E in the plane: \
                             in 2D a TEM mode is at 0° or 90°; list a mode of each instead",
                                index + 1,
                                name,
                                degrees(angle)
                            ),
                        );
                    }
                }
            } else if let Some(place) = place {
                // Modes in one place must be perpendicular, so each receives
                // only its own wave.
                for (index, mode) in kind.modes().iter().enumerate() {
                    let Mode::Tem { polarization, .. } = mode else {
                        continue;
                    };
                    let Some(angle) = polarization.angle.constant() else {
                        continue;
                    };
                    let clash = modes.iter().find(|(other_place, other, _, _)| {
                        let apart = (angle - other).rem_euclid(PI);
                        *other_place == place && (apart - FRAC_PI_2).abs() > ANGLE_TOLERANCE
                    });
                    if let Some((_, other, port, mode)) = clash {
                        let (other, mode) = (*other, *mode);
                        issue(
                            &format!("modes[{index}].polarization.angle"),
                            IssueCode::PortConflict,
                            format!(
                                "mode {} of port '{}' ({}°) is not perpendicular to mode {} of \
                             port '{port}' ({}°){}",
                                index + 1,
                                name,
                                degrees(angle),
                                mode + 1,
                                degrees(other),
                                match place {
                                    Place::Face(face) => format!(" on {}", face.name()),
                                    Place::Port(..) => String::new(),
                                }
                            ),
                        );
                    }
                    modes.push((place, angle, name.clone(), index));
                }
            }

            model.push(ModelExcitation {
                id,
                name,
                signal: excitation.signal(),
                kind,
                copy: number as u32,
                index: copy.index.clone(),
                indices: copy.binding.copy,
            });
        }
    }
    model
}

/// The 2D system and number a TEM mode at `angle` (rad) on `face` is:
/// eigenmode 1 of the system its E picks, as angles on faces turn from
/// the face's first tangent axis towards its second (x → y → z → x).
pub fn tem_system(face: Face, angle: f64) -> Option<System> {
    let apart = angle.rem_euclid(PI);
    let along_first = apart.min(PI - apart) < ANGLE_TOLERANCE;
    let along_second = (apart - FRAC_PI_2).abs() < ANGLE_TOLERANCE;
    // On z faces the first tangent is x (in the plane), on x faces y.
    let first = match face.axis() {
        Axis::Z => System::TmY,
        _ => System::TeY,
    };
    let second = match first {
        System::TmY => System::TeY,
        System::TeY => System::TmY,
    };
    match (along_first, along_second) {
        (true, _) => Some(first),
        (_, true) => Some(second),
        _ => None,
    }
}

/// The system and number of a 2D port's mode.
pub fn mode_key(face: Face, mode: &Mode<ExpressionValue>) -> Option<(System, u32)> {
    match mode {
        Mode::Tem { polarization, .. } => polarization
            .angle
            .constant()
            .and_then(|angle| tem_system(face, angle))
            .map(|system| (system, 1)),
        Mode::Eigenmode { system, number, .. } => Some(((*system)?, *number)),
    }
}

/// The axis a 2D face runs along: x for z faces, z for x faces.
pub fn face_tangent(face: Face) -> Axis {
    match face.axis() {
        Axis::Z => Axis::X,
        _ => Axis::Z,
    }
}

/// The part of a face a port takes: per tangent axis, (start, end); `None`
/// for all of it.
type Stretch = Option<Vec<(Real, Real)>>;

/// In 2D and 3D: a port's region runs forward and lies inside the domain
/// along its face; regions on one face do not overlap; and no mode is
/// listed twice where ports share part of a face.
fn check_port_regions(
    excitations: &[ModelExcitation],
    extent: Option<Bounds>,
    issues: &mut Vec<ModelIssue>,
) {
    // Each port's face, part of it (absent: all of it) and name.
    let mut seen: Vec<(Face, Stretch, &str)> = Vec::new();
    for excitation in excitations {
        let ExcitationKind::WaveguidePort {
            face,
            region,
            modes,
            direction,
            ..
        } = &excitation.kind
        else {
            continue;
        };
        let mut issue = |field: &str, code, message: String| {
            issues.push(ModelIssue {
                target: IssueTarget::Excitation { id: excitation.id },
                field: Some(field.to_owned()),
                code,
                message,
            });
        };
        if let Some(direction) = direction
            && let (Some(x), Some(y), Some(z)) = (
                direction.x.constant(),
                direction.y.constant(),
                direction.z.constant(),
            )
        {
            let length = (x * x + y * y + z * z).sqrt();
            let along = [x, y, z][face.axis() as usize].abs();
            let tilt = if length > 0.0 {
                (along / length).clamp(-1.0, 1.0).acos().to_degrees()
            } else {
                90.0
            };
            if length == 0.0 || tilt > crate::data::excitation::MAX_TILT + 1e-9 {
                issue(
                    "direction",
                    IssueCode::OutOfRange,
                    format!(
                        "port '{}': its line leans {tilt:.1}° off the normal of {}, past the {}° \
                         a port takes: its cross-section would be too coarse to solve",
                        excitation.name,
                        face.name(),
                        crate::data::excitation::MAX_TILT
                    ),
                );
            }
        }
        // Per tangent axis: the axis, the start and end, and the fields
        // that give them.
        type Side = (Axis, Option<Real>, Option<Real>, String, String);
        let sides: Vec<Side> = match region {
            None => Vec::new(),
            Some(PortRegion::Span(span)) => vec![(
                face_tangent(*face),
                span.start.constant(),
                span.end.constant(),
                "region.start".to_owned(),
                "region.end".to_owned(),
            )],
            Some(PortRegion::Rectangle(rectangle)) => face
                .tangents()
                .into_iter()
                .map(|axis| {
                    let at = |point: &Point<ExpressionValue>| {
                        point.get(axis).and_then(ExpressionValue::constant)
                    };
                    (
                        axis,
                        at(&rectangle.min),
                        at(&rectangle.max),
                        format!("region.min.{}", axis.name()),
                        format!("region.max.{}", axis.name()),
                    )
                })
                .collect(),
        };
        let mut stretch = Vec::with_capacity(sides.len());
        let mut valid = true;
        for (tangent, start, end, _, end_field) in &sides {
            let (Some(start), Some(end)) = (*start, *end) else {
                valid = false;
                continue;
            };
            if end <= start {
                issue(
                    end_field,
                    IssueCode::InvalidInterval,
                    format!(
                        "port '{}' ends at {} along {}, not after its start {}",
                        excitation.name,
                        crate::data::units::length_text(end),
                        tangent.name(),
                        crate::data::units::length_text(start)
                    ),
                );
                valid = false;
                continue;
            }
            if let Some(range) = extent.as_ref().and_then(|extent| extent.along(*tangent))
                && (start < range.start - 1e-12 || end > range.end + 1e-12)
            {
                issue(
                    "region",
                    IssueCode::OutsideDomain,
                    format!(
                        "port '{}' takes {} to {} along {}, outside the domain, {} to {}",
                        excitation.name,
                        crate::data::units::length_text(start),
                        crate::data::units::length_text(end),
                        tangent.name(),
                        crate::data::units::length_text(range.start),
                        crate::data::units::length_text(range.end)
                    ),
                );
            }
            stretch.push((start, end));
        }
        if !valid {
            continue;
        }
        let stretch = region.is_some().then_some(stretch);
        let keys: Vec<_> = modes
            .iter()
            .map(|mode| port_mode_key(*face, mode))
            .collect();
        for (index, key) in keys.iter().enumerate() {
            let Some(key) = key else {
                continue;
            };
            if keys[..index].contains(&Some(*key)) {
                issue(
                    &format!("modes[{index}]"),
                    IssueCode::PortConflict,
                    format!(
                        "port '{}' lists mode {}{} twice",
                        excitation.name,
                        key.1,
                        key.0
                            .map(|system| format!(" of {}", system.name()))
                            .unwrap_or_default()
                    ),
                );
            }
        }
        let overlaps = |other: &Stretch| match (&stretch, other) {
            (Some(mine), Some(theirs)) => mine
                .iter()
                .zip(theirs)
                .all(|(&(a, b), &(c, d))| a < d && c < b),
            _ => true,
        };
        if let Some((_, _, other)) = seen
            .iter()
            .find(|(other_face, other, _)| other_face == face && overlaps(other))
        {
            issue(
                "region",
                IssueCode::PortConflict,
                format!(
                    "port '{}' overlaps port '{other}' on {}: ports on one face take parts of \
                     it apart",
                    excitation.name,
                    face.name()
                ),
            );
        }
        seen.push((*face, stretch, &excitation.name));
    }
}

/// A port mode's system (in 2D) and number, where it has them: a 2D TEM
/// mode is its system's mode 1; a 3D one has no number.
fn port_mode_key(face: Face, mode: &Mode<ExpressionValue>) -> Option<(Option<System>, u32)> {
    match mode {
        Mode::Eigenmode { system, number, .. } => Some((*system, *number)),
        Mode::Tem { .. } => mode_key(face, mode).map(|(system, number)| (Some(system), number)),
    }
}

/// Where port modes are: on a face, or at a discrete port.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    Face(Face),
    Port(ExcitationId, usize),
}

/// The signals the excitations use, with their bands.
fn build_signals(
    signals: &Signals,
    excitations: &[ModelExcitation],
    frequencies_of_interest: Option<Interval<Real>>,
    engine: &Engine,
    si: impl Fn(Quantity) -> Real + Copy,
    issues: &mut Vec<ModelIssue>,
) -> Vec<ModelSignal> {
    let used: BTreeSet<_> = excitations
        .iter()
        .map(|excitation| excitation.signal)
        .collect();
    let mut model = Vec::new();
    for id in used {
        let Some(signal) = signals.get(id) else {
            continue;
        };
        let target = IssueTarget::Signal { id };
        let kind = field_values(signal.kind(), engine, si);
        check_fields(target, "", &kind, issues);
        let mut invalid = |field: &str, message: String| {
            issues.push(ModelIssue {
                target,
                field: Some(field.into()),
                code: IssueCode::OutOfRange,
                message,
            });
        };
        let constant = |value: &ExpressionValue| value.constant();
        let valid = match &kind {
            SignalKind::ModulatedGaussian { center, bandwidth } => {
                match (constant(center), constant(bandwidth)) {
                    (Some(center), Some(bandwidth)) if bandwidth / 2.0 > center => {
                        invalid(
                            "bandwidth",
                            format!(
                                "bandwidth {bandwidth} Hz reaches below 0 Hz: it must be at most \
                                 twice the center frequency {center} Hz"
                            ),
                        );
                        false
                    }
                    _ => true,
                }
            }
            SignalKind::Sine { ramp, duration, .. } => match (constant(ramp), constant(duration)) {
                (Some(ramp), Some(duration)) if 2.0 * ramp > duration => {
                    invalid(
                        "ramp",
                        format!(
                            "the ramps, {ramp} s each, are longer than half the duration {duration} s"
                        ),
                    );
                    false
                }
                _ => true,
            },
            _ => true,
        };
        let range = frequencies_of_interest.map(|range| (range.start, range.end));
        let band = valid
            .then(|| crate::waveform::band(&kind, range))
            .flatten()
            .map(|(start, end)| Interval::new(start, end));

        model.push(ModelSignal {
            id,
            name: signal.name().to_owned(),
            kind,
            band,
        });
    }
    model
}

/// A `band_not_covered` warning for each signal whose band does not cover
/// the frequencies of interest, within a part per million so that the
/// built-in Gaussian, whose band is exactly them, never warns.
fn check_coverage(
    signals: &[ModelSignal],
    range: Option<Interval<Real>>,
    unit: FrequencyUnit,
) -> Vec<ModelIssue> {
    let Some(range) = range else {
        return Vec::new();
    };
    let tolerance = 1e-6 * range.end;
    signals
        .iter()
        .filter_map(|signal| {
            let band = signal.band?;
            (band.start > range.start + tolerance || band.end < range.end - tolerance).then(|| {
                ModelIssue {
                    target: IssueTarget::Signal { id: signal.id },
                    field: None,
                    code: IssueCode::BandNotCovered,
                    message: format!(
                        "its band, {}, does not cover the frequencies of interest, {}: outside its band, \
                         spectral results are divided by a spectrum more than 20 dB below its \
                         peak and may be noisy",
                        span(band, unit),
                        span(range, unit)
                    ),
                }
            })
        })
        .collect()
}

/// A `sidebands_overlap` warning for each conversion whose modulation
/// frequency is not above the band of a signal an excitation uses.
fn check_sidebands(
    outputs: &[ModelOutput],
    signals: &[ModelSignal],
    excitations: &[ModelExcitation],
    unit: FrequencyUnit,
) -> Vec<ModelIssue> {
    let mut warnings = Vec::new();
    for output in outputs {
        let Some(modulation) = output
            .kind
            .spectral()
            .1
            .and_then(|conversion| conversion.modulation_frequency.constant())
        else {
            continue;
        };
        let widest = signals
            .iter()
            .filter(|signal| excitations.iter().any(|e| e.signal == signal.id))
            .filter_map(|signal| Some((signal, signal.band?)))
            .max_by(|a, b| (a.1.end - a.1.start).total_cmp(&(b.1.end - b.1.start)));
        if let Some((signal, band)) = widest
            && band.end - band.start >= modulation
        {
            warnings.push(ModelIssue {
                target: IssueTarget::Output { id: output.id },
                field: Some("conversion.modulation_frequency".into()),
                code: IssueCode::SidebandsOverlap,
                message: format!(
                    "signal '{}' spans {}, as wide as the modulation frequency or wider: its \
                     orders overlap, so the conversion mixes them, unless a setup sweeps tones",
                    signal.name,
                    span(band, unit)
                ),
            });
        }
    }
    warnings
}

/// `start–end unit`, to four significant figures, from Hz.
fn span(interval: Interval<Real>, unit: FrequencyUnit) -> String {
    let show = |hz: Real| {
        let value = hz / unit.si_factor();
        let digits = (3 - value.abs().max(1e-300).log10().floor() as i32).max(0) as usize;
        let text = format!("{value:.digits$}");
        match text.contains('.') {
            true => text.trim_end_matches('0').trim_end_matches('.').to_owned(),
            false => text,
        }
    };
    format!(
        "{}–{} {}",
        show(interval.start),
        show(interval.end),
        unit.symbol()
    )
}

/// The constant SI value of a field, or `None` when it has none. Pushes an
/// issue when the field has an error or its value is out of range; a varying
/// value is fine, since fields only vary where their spec allows it.
fn check_value(
    target: IssueTarget,
    path: &str,
    spec: &FieldSpec,
    value: &ExpressionValue,
    issues: &mut Vec<ModelIssue>,
) -> Option<Real> {
    let (code, message) = match value {
        ExpressionValue::Value { value } if spec.range.contains(*value) => return Some(*value),
        ExpressionValue::Value { value } => (
            IssueCode::OutOfRange,
            format!("{path} {}, but is {value}", spec.range.requirement()),
        ),
        ExpressionValue::Varying { .. } => return None,
        ExpressionValue::Error {
            error: ExpressionErrorKind::VariableNotAllowed,
            message,
        } => (IssueCode::VariableNotAllowed, message.clone()),
        ExpressionValue::Error { message, .. } => {
            (IssueCode::Unevaluable, format!("{path}: {message}"))
        }
        ExpressionValue::Unevaluated => (
            IssueCode::Unevaluable,
            format!("{path} could not be evaluated"),
        ),
    };
    issues.push(ModelIssue {
        target,
        field: Some(path.to_owned()),
        code,
        message,
    });
    None
}

fn build_outputs(
    (outputs, placer): (&Outputs, &Placer),
    (nodes, copies): (&Nodes, &[ModelCopies]),
    left_out: &Disabled,
    (defined, excitations): (&Excitations, &[ModelExcitation]),
    (dimension, extent): (Dimension, Option<Bounds>),
    (engine, si): (&Engine, impl Fn(Quantity) -> Real + Copy),
    issues: &mut Vec<ModelIssue>,
) -> Vec<ModelOutput> {
    let is_port = |excitation: &ModelExcitation| excitation.kind.is_port();
    let mut model = Vec::new();
    for (id, output) in outputs.iter() {
        if left_out.outputs.contains(&id) {
            continue;
        }
        let start = model.len();
        let target = IssueTarget::Output { id };
        let mut kind = field_values(output.kind(), engine, si);
        placer.place_all(
            target,
            &format!("output '{}'", output.name()),
            output.placing(),
            &mut kind,
            issues,
        );
        check_fields(target, "", &kind, issues);
        let mut issue = |field: Option<&str>, code, message: String| {
            issues.push(ModelIssue {
                target,
                field: field.map(str::to_owned),
                code,
                message,
            });
        };

        if let OutputKind::FieldMonitor {
            region: Some(region),
            ..
        } = &kind
            && let Some(bounds) = constant_bounds(&region.min, &region.max)
        {
            check_region(&bounds, extent.clone(), &mut issue);
        }

        let (band, conversion) = kind.spectral();
        if let Some(band) = band
            && let (Some(start), Some(end)) = (band.start.constant(), band.end.constant())
            && start >= end
        {
            issue(
                Some("band"),
                IssueCode::InvalidInterval,
                format!("the band starts at {start} Hz, not below its end {end} Hz"),
            );
        }
        if let Some(conversion) = conversion
            && !conversion.orders.is_valid()
        {
            let Orders { min, max } = conversion.orders;
            issue(
                Some("conversion.orders"),
                IssueCode::OutOfRange,
                format!(
                    "orders {min} to {max}: the first may not be above the last, and each is \
                     within ±{MAX_ORDER}"
                ),
            );
        }

        let what = match kind {
            OutputKind::PortSignals { .. } => "port signals",
            _ => "S-parameters",
        };
        match &mut kind {
            OutputKind::FieldProbe {
                component,
                position,
                ..
            } => {
                if dimension == Dimension::One && *component == Component::Z {
                    issue(
                        Some("component"),
                        IssueCode::DimensionMismatch,
                        "1D fields are transverse: their z component is always zero".into(),
                    );
                }
                if let (Some(point), Some(extent)) = (constant_point(position), extent.clone())
                    && !extent.contains(&point)
                {
                    issue(
                        Some("position"),
                        IssueCode::OutsideDomain,
                        format!(
                            "position {} is outside the domain, {} to {}",
                            describe_point(&point),
                            describe_point(&extent.min),
                            describe_point(&extent.max)
                        ),
                    );
                }
            }
            OutputKind::FieldMonitor {
                at:
                    Sampling::Times {
                        start,
                        end: Some(end),
                        ..
                    },
                ..
            } => {
                if let (Some(start), Some(end)) = (start.constant(), end.constant())
                    && end < start
                {
                    issue(
                        None,
                        IssueCode::InvalidInterval,
                        format!("monitor ends at {end} s, before its start {start} s"),
                    );
                }
            }
            OutputKind::Voltage { .. } | OutputKind::Current { .. }
                if dimension == Dimension::One =>
            {
                issue(
                    None,
                    IssueCode::DimensionMismatch,
                    "1D has no paths or loops: a probe of E or H gives the voltage or current \
                     per width there"
                        .into(),
                );
            }
            OutputKind::Voltage { position, end, .. } => {
                let ends = [("position", &*position), ("end", &*end)];
                for (name, point) in ends {
                    if let (Some(point), Some(extent)) = (constant_point(point), extent.clone())
                        && !extent.contains(&point)
                    {
                        issue(
                            Some(name),
                            IssueCode::OutsideDomain,
                            format!(
                                "{name} {} is outside the domain, {} to {}",
                                describe_point(&point),
                                describe_point(&extent.min),
                                describe_point(&extent.max)
                            ),
                        );
                    }
                }
                if let (Some(a), Some(b)) = (constant_point(position), constant_point(end))
                    && a == b
                {
                    issue(
                        Some("end"),
                        IssueCode::InvalidShape,
                        format!("the path starts and ends at {}", describe_point(&a)),
                    );
                }
            }
            OutputKind::Current { region, .. } => {
                if let Some(bounds) = constant_bounds(&region.min, &region.max) {
                    check_region(&bounds, extent.clone(), &mut issue);
                    let flat: Vec<Axis> = Axis::ALL
                        .into_iter()
                        .filter(|&axis| bounds.along(axis).is_some_and(|r| r.end == r.start))
                        .collect();
                    let wanted = usize::from(dimension == Dimension::Three);
                    if flat.len() != wanted {
                        issue(
                            Some("region"),
                            IssueCode::InvalidShape,
                            if wanted == 1 {
                                "a current loop is a rectangle: its region is flat along \
                                 exactly one axis, the current's"
                                    .into()
                            } else {
                                "a current loop is a rectangle in the x–z plane, with a \
                                 width along both"
                                    .into()
                            },
                        );
                    }
                }
            }
            OutputKind::FieldMonitor { .. } | OutputKind::EnergyBalance {} => {}
            OutputKind::FarField { step, .. } => {
                if dimension == Dimension::One {
                    issue(
                        None,
                        IssueCode::DimensionMismatch,
                        "a 1D field fills the whole x–y plane and has no far field".into(),
                    );
                }
                if let Some(step) = step.as_ref().and_then(ExpressionValue::constant)
                    && step > std::f64::consts::FRAC_PI_2 + 1e-12
                {
                    issue(
                        Some("step"),
                        IssueCode::OutOfRange,
                        format!(
                            "the pattern's step is {:.4}°, at most 90°",
                            step.to_degrees()
                        ),
                    );
                }
            }
            OutputKind::SParameters { ports, .. } | OutputKind::PortSignals { ports, .. } => {
                for (index, &excitation) in ports.iter().flatten().enumerate() {
                    if left_out.excitations.contains(&excitation) {
                        let name = defined.get(excitation).map_or("", |found| found.name());
                        issue(
                            Some(&format!("ports[{index}]")),
                            IssueCode::InvalidReference,
                            format!(
                                "port '{name}' is left out by the setup: leave out the output \
                                 too, or list fewer ports"
                            ),
                        );
                    }
                    let found = excitations.iter().find(|e| e.id == excitation);
                    if let Some(found) = found
                        && !is_port(found)
                    {
                        issue(
                            Some("ports"),
                            IssueCode::InvalidReference,
                            format!("excitation '{}' is not a port", found.name),
                        );
                    }
                }
                let resolved: Vec<_> = match ports {
                    Some(ports) => ports
                        .iter()
                        .copied()
                        .filter(|port| !left_out.excitations.contains(port))
                        .collect(),
                    None => {
                        // Copies share an id.
                        let mut ids: Vec<ExcitationId> = Vec::new();
                        for excitation in excitations.iter().filter(|e| is_port(e)) {
                            if !ids.contains(&excitation.id) {
                                ids.push(excitation.id);
                            }
                        }
                        ids
                    }
                };
                if resolved.is_empty() {
                    issue(
                        Some("ports"),
                        IssueCode::InvalidReference,
                        format!("{what} need at least one port"),
                    );
                }
                *ports = Some(resolved);
            }
        }

        // Copies of what is somewhere: probes, voltages, currents and
        // regions.
        let mut places = copy_places(output.placing().parent(), nodes, copies, false);
        if kind.clone().spots(dimension).is_empty() {
            places.truncate(1);
        }
        for (number, place) in places.iter().enumerate() {
            let name = format!("{}{}", output.name(), place.suffix);
            let mut kind = kind.clone();
            if places.len() > 1
                && let Err((field, message)) =
                    move_spots(kind.spots(dimension), &place.map, dimension)
            {
                issues.push(ModelIssue {
                    target,
                    field: Some(field.clone()),
                    code: IssueCode::Unplaceable,
                    message: format!("output '{name}': {field}: {message}"),
                });
                model.truncate(start);
                break;
            }
            model.push(ModelOutput {
                id,
                name,
                kind,
                copy: number as u32,
                index: place.index.clone(),
            });
        }
    }
    model
}

/// Checks that each current density's region has a length along every
/// axis and lies in the domain.
fn check_current_densities(
    excitations: &[ModelExcitation],
    extent: Option<Bounds>,
    issues: &mut Vec<ModelIssue>,
) {
    for excitation in excitations {
        let ExcitationKind::CurrentDensity { region, .. } = &excitation.kind else {
            continue;
        };
        let Some(bounds) = constant_bounds(&region.min, &region.max) else {
            continue;
        };
        let mut issue = |field: Option<&str>, code, message: String| {
            issues.push(ModelIssue {
                target: IssueTarget::Excitation { id: excitation.id },
                field: field.map(str::to_owned),
                code,
                message,
            });
        };
        let flat = Axis::ALL.into_iter().find(|&axis| {
            bounds
                .along(axis)
                .is_some_and(|range| range.end == range.start)
        });
        if let Some(axis) = flat {
            issue(
                Some(&format!("region.max.{}", axis.name())),
                IssueCode::InvalidInterval,
                format!(
                    "current density '{}' has no length along {}: a current on a plane is a \
                     current source",
                    excitation.name,
                    axis.name()
                ),
            );
            continue;
        }
        check_region(&bounds, extent.clone(), &mut issue);
    }
}

/// Checks a monitor's region: no axis may end before it starts (a flat
/// axis is fine), and it must lie in the domain.
fn check_region(
    region: &Bounds,
    extent: Option<Bounds>,
    issue: &mut impl FnMut(Option<&str>, IssueCode, String),
) {
    for axis in Axis::ALL {
        if let Some(range) = region.along(axis)
            && range.end < range.start
        {
            issue(
                Some(&format!("region.max.{}", axis.name())),
                IssueCode::InvalidInterval,
                format!(
                    "the region ends at {} along {}, before its start {}",
                    crate::data::units::length_text(range.end),
                    axis.name(),
                    crate::data::units::length_text(range.start)
                ),
            );
            return;
        }
    }
    if let Some(extent) = extent
        && !(extent.contains(&region.min) && extent.contains(&region.max))
    {
        issue(
            Some("region"),
            IssueCode::OutsideDomain,
            format!(
                "the region, {} to {}, is not inside the domain, {} to {}",
                describe_point(&region.min),
                describe_point(&region.max),
                describe_point(&extent.min),
                describe_point(&extent.max)
            ),
        );
    }
}

/// How the API spells a unit enum value, such as `s_parameters`.
fn api_name(value: &impl Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The parts of the model a setup's run uses.
struct Selection<'a> {
    dimension: Dimension,
    boundaries: Faces<Boundary>,
    objects: &'a [ModelObject],
    sheets: &'a [ModelSheet],
    wires: &'a [ModelWire],
    materials: &'a [ModelMaterial],
    elements: &'a [ModelElement],
    excitations: Vec<&'a ModelExcitation>,
    signals: &'a [ModelSignal],
    outputs: &'a [ModelOutput],
}

/// Reports everything in `selection` that a solver with `capabilities` does
/// not support.
fn check_capabilities(
    solver: &str,
    capabilities: &Capabilities,
    selection: &Selection,
    issues: &mut Vec<ModelIssue>,
) {
    let mut unsupported = |target, field: Option<&str>, what: String| {
        issues.push(ModelIssue {
            target,
            field: field.map(str::to_owned),
            code: IssueCode::Unsupported,
            message: format!("{solver} does not support {what}"),
        });
    };

    if !capabilities.dimensions.contains(&selection.dimension) {
        unsupported(
            IssueTarget::Domain,
            None,
            format!("dimension '{}'", api_name(&selection.dimension)),
        );
    }
    for (face, boundary) in selection.boundaries.iter() {
        if !capabilities.boundaries.contains(boundary) {
            unsupported(
                IssueTarget::Domain,
                Some(&format!("boundaries.{}", face.name())),
                format!("{} boundaries", boundary.name()),
            );
        }
    }

    for object in selection.objects {
        if object.body.union_parts().is_none() && !capabilities.booleans {
            unsupported(
                IssueTarget::Node { id: object.id },
                None,
                "booleans".to_owned(),
            );
        }
        if !capabilities.meshes {
            for id in object.body.meshes() {
                unsupported(IssueTarget::Node { id }, None, "meshes".to_owned());
            }
        }
        for (id, shape, _) in object.body.leaves() {
            let kind = shape.kind();
            if !capabilities.shapes.contains(&kind) {
                unsupported(
                    IssueTarget::Node { id },
                    Some("shape"),
                    format!("{} shapes", kind.name()),
                );
            }
        }
    }

    let mut reported = std::collections::HashSet::new();
    for (id, kind, supported) in selection
        .sheets
        .iter()
        .map(|sheet| (sheet.id, "sheets", capabilities.sheets))
        .chain(
            selection
                .wires
                .iter()
                .map(|wire| (wire.id, "wires", capabilities.wires)),
        )
    {
        // Copies share their node: one issue for them all.
        if !supported && reported.insert(id) {
            unsupported(IssueTarget::Node { id }, None, kind.to_owned());
        }
    }

    for material in selection.materials {
        let target = IssueTarget::Material { id: material.id };
        for (path, _, value) in material.kind.fields() {
            let ExpressionValue::Varying { variables, .. } = value else {
                continue;
            };
            if variables.time && !capabilities.time_varying_materials {
                unsupported(
                    target,
                    Some(&path),
                    format!("time-varying materials ('{}' {path})", material.name),
                );
            }
            if (variables.x || variables.y || variables.z) && !capabilities.space_varying_materials
            {
                unsupported(
                    target,
                    Some(&path),
                    format!("space-varying materials ('{}' {path})", material.name),
                );
            }
        }
        if matches!(material.kind, MaterialKind::LossyMetal(_)) && !capabilities.lossy_metal {
            unsupported(target, None, format!("lossy metal ('{}')", material.name));
        }
        if let MaterialKind::Normal(normal) = &material.kind {
            if !(normal.electric_dispersion.is_empty() && normal.magnetic_dispersion.is_empty())
                && !capabilities.dispersion
            {
                unsupported(
                    target,
                    None,
                    format!("dispersive materials ('{}')", material.name),
                );
            }
            if normal.nonlinear.is_some() && !capabilities.nonlinear_materials {
                unsupported(
                    target,
                    Some("nonlinear"),
                    format!("nonlinear materials ('{}')", material.name),
                );
            }
            if normal.ferrite.is_some() && !capabilities.ferrites {
                unsupported(
                    target,
                    Some("ferrite"),
                    format!("ferrites ('{}')", material.name),
                );
            }
            if normal.is_anisotropic() && !capabilities.anisotropic_materials {
                unsupported(
                    target,
                    Some("anisotropy"),
                    format!("anisotropic materials ('{}')", material.name),
                );
            }
            for (field, loss) in [
                ("loss_tangent", &normal.loss_tangent),
                ("magnetic_loss_tangent", &normal.magnetic_loss_tangent),
            ] {
                if loss.is_some() && !capabilities.loss_tangent {
                    unsupported(
                        target,
                        Some(field),
                        format!("loss tangents ('{}')", material.name),
                    );
                }
            }
            for (field, table) in [
                ("dispersion_table", &normal.dispersion_table),
                (
                    "magnetic_dispersion_table",
                    &normal.magnetic_dispersion_table,
                ),
            ] {
                if table.is_some() && !capabilities.dispersion_tables {
                    unsupported(
                        target,
                        Some(field),
                        format!("dispersion tables ('{}')", material.name),
                    );
                }
            }
        }
    }

    for element in selection.elements {
        let target = IssueTarget::Element { id: element.id };
        if !capabilities.lumped_elements {
            unsupported(
                target,
                None,
                format!("lumped elements ('{}')", element.name),
            );
        } else if element.circuit.is_diode() && !capabilities.diodes {
            unsupported(target, None, format!("diodes ('{}')", element.name));
        } else if element.circuit.is_netlist() && !capabilities.circuits {
            unsupported(target, None, format!("circuits ('{}')", element.name));
        } else if element.circuit.is_touchstone() && !capabilities.touchstone_blocks {
            unsupported(
                target,
                None,
                format!("Touchstone blocks ('{}')", element.name),
            );
        } else if element.circuit.ports() > 1 && !capabilities.multiport_blocks {
            unsupported(
                target,
                None,
                format!("multiport blocks ('{}')", element.name),
            );
        }
    }

    for excitation in &selection.excitations {
        let target = IssueTarget::Excitation { id: excitation.id };
        let kind = excitation.kind.kind_type();
        if !capabilities.excitations.contains(&kind) {
            unsupported(
                target,
                None,
                format!("{} excitations ('{}')", api_name(&kind), excitation.name),
            );
        }
        if let Some(signal) = selection
            .signals
            .iter()
            .find(|signal| signal.id == excitation.signal)
        {
            let kind = signal.kind.kind_type();
            if !capabilities.signals.contains(&kind) {
                unsupported(
                    IssueTarget::Signal { id: signal.id },
                    None,
                    format!(
                        "{} signals ('{}', used by '{}')",
                        api_name(&kind),
                        signal.name,
                        excitation.name
                    ),
                );
            }
        }
    }

    for output in selection.outputs {
        let kind = output.kind.kind_type();
        let target = IssueTarget::Output { id: output.id };
        if !capabilities.outputs.contains(&kind) {
            unsupported(
                target,
                None,
                format!("{} outputs ('{}')", api_name(&kind), output.name),
            );
        }
        let (band, conversion) = output.kind.spectral();
        if band.is_some() && !capabilities.output_bands {
            unsupported(
                target,
                Some("band"),
                format!("absolute spectra over a band ('{}')", output.name),
            );
        }
        if conversion.is_some() && !capabilities.conversion {
            unsupported(
                target,
                Some("conversion"),
                format!("conversions ('{}')", output.name),
            );
        }
    }
}

/// What elements that name part models need: the models, the band they
/// should cover, and the parameters sweeps and optimizations vary, each
/// with who varies it.
struct PartModelUse<'a> {
    models: &'a PartModels,
    band: Option<Interval<Real>>,
    unit: FrequencyUnit,
    varied: &'a [(String, String)],
}

/// What a part model makes of an element.
#[derive(Clone)]
enum Resolved {
    /// A network's impedance, with its fit.
    Block(TouchstoneBlock, Option<BlockFit>),
    /// A SPICE diode's parameters by the element's field names, in SI.
    Diode(BTreeMap<String, f64>),
}

/// Part number `number`'s block for an element and its fit, when the
/// project has a model of it that can be used; warns, on the first element
/// that names it, how it was used or why not.
fn part_model_block(
    (number, state, paths): (&str, Option<&str>, usize),
    known: &PartModelUse,
    (target, what): (IssueTarget, &str),
    (issues, warnings): (&mut Vec<ModelIssue>, &mut Vec<ModelIssue>),
) -> Option<Resolved> {
    let model = known.models.get(number)?;
    let (file_name, data, _) = model.pick(state);
    let network = match data {
        PartData::Network(network) => network,
        PartData::Diode(diode) => return Some(Resolved::Diode(diode.parameters.clone())),
    };
    let warn = |code, message: String| ModelIssue {
        target,
        field: Some("model".into()),
        code,
        message,
    };
    let named = format!("part model '{number}' ('{file_name}')");
    // An element of one path takes a one-port or a part in a two-port; one
    // of a path per port, the whole network.
    let found = if paths == 1 {
        network
            .element_block()
            .map(|(block, measured)| (block, Some(measured)))
    } else if paths == network.ports {
        Ok((network.block(), None))
    } else {
        Err(format!(
            "it has {} ports, and the element spans {paths} paths",
            network.ports
        ))
    };
    let (mut block, measured) = match found {
        Ok(found) => found,
        Err(problem) => {
            warnings.push(warn(
                IssueCode::PartModelUnusable,
                format!("{named}: {problem}: its elements run as their circuits"),
            ));
            return None;
        }
    };
    block.source = Some(file_name.to_owned());
    if measured == Some(Measured::Shunt) {
        warnings.push(warn(
            IssueCode::ShuntModel,
            format!(
                "{named} was measured in shunt: it runs as a series element, with the \
                 ground path of its test fixture in it"
            ),
        ));
    }
    let frequencies = &block.frequencies;
    let covered = Interval::new(frequencies[0], *frequencies.last().expect("two at least"));
    if let Some(band) = known.band {
        let tolerance = 1e-6 * band.end;
        if covered.start > band.start + tolerance || covered.end < band.end - tolerance {
            warnings.push(warn(
                IssueCode::ModelBand,
                format!(
                    "{named} covers {}, not all the frequencies of interest, {}: past its data \
                     the fit is extrapolated",
                    span(covered, known.unit),
                    span(band, known.unit)
                ),
            ));
        }
    }
    let fit = match block.fit() {
        Ok(fit) => Some(fit),
        Err(error) => {
            issues.push(ModelIssue {
                target,
                field: Some("model".into()),
                code: IssueCode::OutOfRange,
                message: format!("{what}: {named}: {error}"),
            });
            None
        }
    };
    Some(Resolved::Block(block, fit))
}

/// The board whose part node `part` is.
fn board_of_part(nodes: &Nodes, part: NodeId) -> Option<NodeId> {
    let is = |id: NodeId, kind: fn(&NodeKind<ExprField>) -> bool| {
        nodes.get(id).is_some_and(|node| kind(node.kind()))
    };
    if !is(part, |kind| matches!(kind, NodeKind::BoardPart { .. })) {
        return None;
    }
    let parts = nodes.parent(part)?;
    let board = nodes.parent(parts)?;
    is(board, |kind| matches!(kind, NodeKind::Board { .. })).then_some(board)
}

/// The model's elements, each checked: its fields, a position strictly
/// inside the extent, and no other element at the same place. An element
/// in copy nodes is one per copy, its values for that copy's indices. An
/// element that names a part model the project has runs as the model's
/// block; a board's part that doesn't is listed in a warning on its board.
#[allow(clippy::too_many_arguments)]
fn build_elements(
    (elements, placer): (&Elements, &Placer),
    (nodes, copies): (&Nodes, &[ModelCopies]),
    left_out: &[ElementId],
    engine: &Engine,
    si: impl Fn(Quantity) -> Real + Copy,
    (issues, warnings): (&mut Vec<ModelIssue>, &mut Vec<ModelIssue>),
    patterned: &mut BTreeSet<NodeId>,
    part_models: PartModelUse,
) -> Vec<ModelElement> {
    let mut model = Vec::new();
    // By part number, state and paths.
    let mut blocks: HashMap<(String, Option<String>, usize), Option<Resolved>> = HashMap::new();
    // Each board's parts that run ideal, and whether any is a diode.
    let mut ideal: BTreeMap<NodeId, (Vec<String>, bool)> = BTreeMap::new();
    for (id, element) in elements.iter() {
        if left_out.contains(&id) {
            continue;
        }
        let target = IssueTarget::Element { id };
        let what = format!("element '{}'", element.name());
        let measured = element.model().and_then(|number| {
            let model = part_models.models.get(number)?;
            let (_, _, fell_back) = model.pick(element.state());
            if fell_back {
                let first = model.state.clone().unwrap_or_default();
                warnings.push(ModelIssue {
                    target,
                    field: Some("state".into()),
                    code: IssueCode::PartModelState,
                    message: match element.state() {
                        Some(state) => format!(
                            "part model '{number}' has no state '{state}': it runs as its \
                             first, '{first}'"
                        ),
                        None => format!(
                            "it names no state of part model '{number}': it runs as its first, \
                             '{first}'"
                        ),
                    },
                });
            }
            let state = (!fell_back)
                .then(|| element.state().map(str::to_owned))
                .flatten();
            let key = (number.to_owned(), state, element.ports().len() + 1);
            if !blocks.contains_key(&key) {
                let block = part_model_block(
                    (number, key.1.as_deref(), key.2),
                    &part_models,
                    (target, &what),
                    (issues, warnings),
                );
                blocks.insert(key.clone(), block);
            }
            blocks[&key].clone()
        });
        let is_diode = matches!(element.circuit(), Circuit::Diode(_));
        let measured = match measured {
            Some(Resolved::Diode(_)) if !is_diode => {
                warnings.push(ModelIssue {
                    target,
                    field: Some("model".into()),
                    code: IssueCode::PartModelUnusable,
                    message: format!(
                        "part model '{}' is a SPICE diode model, and it is no diode: it runs as \
                         its circuit",
                        element.model().unwrap_or_default()
                    ),
                });
                None
            }
            Some(Resolved::Block(..)) if is_diode => {
                warnings.push(ModelIssue {
                    target,
                    field: Some("model".into()),
                    code: IssueCode::DiodeLinearized,
                    message: format!(
                        "it runs as part model '{}', a measured network: linear, at the bias it \
                         was measured at, its nonlinearity and its own bias lost",
                        element.model().unwrap_or_default()
                    ),
                });
                measured
            }
            measured => measured,
        };
        // A diode with none of SPICE's parameters is SPICE's default one.
        let bare = match element.circuit() {
            Circuit::Diode(diode) => diode.parameters()[..10]
                .iter()
                .all(|(_, value)| value.is_none()),
            _ => true,
        };
        let board = element
            .placing()
            .parent()
            .and_then(|part| board_of_part(nodes, part));
        match (&measured, element.model(), board) {
            (None, _, Some(board)) if bare => {
                let entry = ideal.entry(board).or_default();
                entry.0.push(element.name().to_owned());
                entry.1 |= is_diode;
            }
            (None, Some(number), None) if !part_models.models.contains_key(number) => warnings
                .push(ModelIssue {
                    target,
                    field: Some("model".into()),
                    code: IssueCode::IdealParts,
                    message: format!(
                        "the project has no model of part number '{number}': it runs as its circuit"
                    ),
                }),
            (Some(Resolved::Block(..)), Some(number), _) => {
                let feeding: HashSet<String> = element
                    .circuit()
                    .fields()
                    .into_iter()
                    .flat_map(|(_, _, field)| field.parameters(engine))
                    .filter_map(|parameter| {
                        engine.parameter(parameter).map(|p| p.name().to_owned())
                    })
                    .collect();
                for (who, parameter) in part_models.varied {
                    if feeding.contains(parameter) {
                        warnings.push(ModelIssue {
                            target,
                            field: Some("model".into()),
                            code: IssueCode::ModelIgnoresValue,
                            message: format!(
                                "it runs as part model '{number}', so {who} varying \
                                 '{parameter}' changes nothing in it"
                            ),
                        });
                    }
                }
            }
            _ => {}
        }
        let start = issues.len();
        let places = copy_places(element.placing().parent(), nodes, copies, false);
        let mut used = copy_variables(element.circuit(), engine);
        let further: Vec<&Point<ExprField>> = element
            .ports()
            .iter()
            .flat_map(|port| [&port.position, &port.end])
            .collect();
        for point in std::iter::once(element.position())
            .chain(element.end())
            .chain(further)
        {
            let more = copy_variables(point, engine);
            used = VariableDependencies {
                i: used.i || more.i,
                j: used.j || more.j,
                k: used.k || more.k,
                n: used.n || more.n,
                m: used.m || more.m,
                ..used
            };
        }
        if used.copies() {
            note_copy_indices(
                places[0].binding,
                used,
                (target, &what),
                patterned,
                warnings,
            );
        }
        for place in &places {
            let at = place.binding.copy.restricted(used);
            let circuit = match &measured {
                Some(Resolved::Block(block, _)) => Circuit::Touchstone(Box::new(block.clone())),
                Some(Resolved::Diode(parameters)) => {
                    let mut circuit = field_values_at(element.circuit(), engine, si, at);
                    if let Circuit::Diode(diode) = &mut circuit {
                        diode.set_parameters(parameters);
                    }
                    circuit
                }
                None => field_values_at(element.circuit(), engine, si, at),
            };
            let block_fit = match (&circuit, &measured) {
                (Circuit::Touchstone(_), Some(Resolved::Block(_, fit))) => fit.clone(),
                (circuit, _) => match circuit {
                    Circuit::Touchstone(block) => match block.fit() {
                        Ok(fit) => {
                            let data = &block.frequencies;
                            let covered = Interval::new(data[0], data[data.len() - 1]);
                            if let Some(band) = part_models.band {
                                let tolerance = 1e-6 * band.end;
                                if covered.start > band.start + tolerance
                                    || covered.end < band.end - tolerance
                                {
                                    warnings.push(ModelIssue {
                                        target,
                                        field: Some("circuit".into()),
                                        code: IssueCode::BlockBand,
                                        message: format!(
                                            "{what}: its data cover {}, not all the frequencies \
                                             of interest, {}: past them the fit is extrapolated",
                                            span(covered, part_models.unit),
                                            span(band, part_models.unit)
                                        ),
                                    });
                                }
                            }
                            let off = block.nonreciprocity();
                            if block.ports > 1 && off > RECIPROCITY {
                                warnings.push(ModelIssue {
                                    target,
                                    field: Some("circuit".into()),
                                    code: IssueCode::NonreciprocalBlock,
                                    message: format!(
                                        "{what}: its S is not reciprocal, Sᵢⱼ and Sⱼᵢ differing \
                                         by up to {off:.3}: it is fitted as it is, as an active \
                                         part's or a measurement's error"
                                    ),
                                });
                            }
                            Some(fit)
                        }
                        Err(error) => {
                            issues.push(ModelIssue {
                                target,
                                field: Some("circuit".into()),
                                code: IssueCode::OutOfRange,
                                message: format!("{what}: {error}"),
                            });
                            None
                        }
                    },
                    _ => None,
                },
            };
            let mut built = ModelElement {
                id,
                name: element.name().to_owned(),
                position: field_values_at(element.position(), engine, si, at),
                end: element
                    .end()
                    .map(|end| field_values_at(end, engine, si, at)),
                ports: field_values_at(&element.ports().to_vec(), engine, si, at),
                circuit,
                index: Vec::new(),
                indices: at,
                block_fit,
            };
            placer.place_all(target, &what, element.placing(), &mut built, issues);
            check_fields(target, "position.", &built.position, issues);
            if let Some(end) = &built.end {
                check_fields(target, "end.", end, issues);
            }
            check_fields(target, "ports.", &built.ports, issues);
            check_fields(target, "circuit.", &built.circuit, issues);
            if places.len() == 1 {
                model.push(built);
                continue;
            }
            match moved(&built, &place.map) {
                Some((position, end, ports)) => model.push(ModelElement {
                    name: format!("{}{}", built.name, place.suffix),
                    position,
                    end,
                    ports,
                    index: place.index.clone(),
                    ..built
                }),
                // Unplaced: once, as its issues say why.
                None => {
                    model.push(built);
                    break;
                }
            }
        }
        dedup_from(issues, start);
    }
    for (board, (parts, diodes)) in ideal {
        warnings.push(ModelIssue {
            target: IssueTarget::Node { id: board },
            field: None,
            code: IssueCode::IdealParts,
            message: format!(
                "{}: no model, so {} on {} ideal value{}{}",
                parts.join(", "),
                if parts.len() == 1 {
                    "it runs"
                } else {
                    "they run"
                },
                if parts.len() == 1 { "its" } else { "their" },
                if parts.len() == 1 { "" } else { "s" },
                if diodes {
                    ", a diode on SPICE's default parameters"
                } else {
                    ""
                },
            ),
        });
    }
    model
}

/// One copy of what sits in copy nodes: its index in each, outermost
/// first, its name's suffix, its map and its copy indices.
struct CopyPlace {
    index: Vec<usize>,
    suffix: String,
    map: Affine,
    binding: Binding,
}

/// The copies of what has `parent`, by the copy nodes it is in, only
/// those that copy excitations for an `excitation`; one, in place, when it
/// is in none.
fn copy_places(
    parent: Option<NodeId>,
    nodes: &Nodes,
    copies: &[ModelCopies],
    excitation: bool,
) -> Vec<CopyPlace> {
    let mut around: Vec<&ModelCopies> = nodes
        .ancestors(parent)
        .into_iter()
        .filter_map(|id| copies.iter().find(|copies| copies.id == id))
        .filter(|copies| !excitation || copies.excitations)
        .collect();
    around.reverse();
    let mut places = vec![CopyPlace {
        index: Vec::new(),
        suffix: String::new(),
        map: Affine::IDENTITY,
        binding: Binding::default(),
    }];
    for node in around {
        let array = node.kind == "array";
        places = places
            .into_iter()
            .flat_map(|place| {
                node.copies.iter().map(move |copy| {
                    let mut index = place.index.clone();
                    index.extend(&copy.index);
                    CopyPlace {
                        index,
                        suffix: crate::data::copies::copy_name(&place.suffix, &copy.index),
                        map: place.map.then_after(&copy.map),
                        binding: place
                            .binding
                            .inside(node.id, array, &copy.index, copy.state),
                    }
                })
            })
            .collect();
    }
    places
}

/// An element's points moved by `map`: its position, end and further
/// ports; `None` while they have no value.
type Points = (
    Point<ExpressionValue>,
    Option<Point<ExpressionValue>>,
    Vec<ElementPort<ExpressionValue>>,
);

fn moved(element: &ModelElement, map: &Affine) -> Option<Points> {
    let point = |p: &Point<ExpressionValue>| crate::data::copies::constant_point(p);
    let position = point(&element.position)?;
    let end = match &element.end {
        Some(end) => Some(point(end)?),
        None => None,
    };
    let moved = |p: &Point<Real>, like: &Point<ExpressionValue>| {
        let [x, y, z] = map.apply([p.x.unwrap_or(0.0), p.y.unwrap_or(0.0), p.z.unwrap_or(0.0)]);
        let value = |v: Real| ExpressionValue::Value { value: v };
        Point::new(
            like.x.as_ref().map(|_| value(x)),
            like.y.as_ref().map(|_| value(y)),
            like.z.as_ref().map(|_| value(z)),
        )
    };
    let mut ports = Vec::new();
    for port in &element.ports {
        ports.push(ElementPort {
            position: moved(&point(&port.position)?, &port.position),
            end: moved(&point(&port.end)?, &port.end),
        });
    }
    Some((
        moved(&position, &element.position),
        end.as_ref()
            .zip(element.end.as_ref())
            .map(|(p, like)| moved(p, like)),
        ports,
    ))
}

/// Checks the places of lumped elements and discrete ports: strictly
/// inside the extent (in 3D, inside or on its faces), and no two at one
/// place.
fn check_sheets(
    dimension: Dimension,
    elements: &[ModelElement],
    excitations: &[ModelExcitation],
    extent: Option<Bounds>,
    issues: &mut Vec<ModelIssue>,
) {
    let elements = elements.iter().flat_map(|element| {
        let target = IssueTarget::Element { id: element.id };
        let further = element.ports.iter().enumerate().map(move |(k, port)| {
            (
                target,
                format!("element '{}', port {}", element.name, k + 2),
                &port.position,
                Some(&port.end),
            )
        });
        std::iter::once((
            target,
            format!("element '{}'", element.name),
            &element.position,
            element.end.as_ref(),
        ))
        .chain(further)
    });
    let ports = excitations.iter().filter_map(|excitation| {
        let what = match &excitation.kind {
            ExcitationKind::DiscretePort { .. } => "discrete port",
            ExcitationKind::VoltageSource { .. } => "voltage source",
            ExcitationKind::CurrentSource { .. } => "current source",
            ExcitationKind::FieldSource { .. } => "field source",
            _ => return None,
        };
        Some((
            IssueTarget::Excitation { id: excitation.id },
            format!("{what} '{}'", excitation.name),
            excitation.kind.position()?,
            excitation.kind.end(),
        ))
    });
    let mut placed: Vec<(String, Point<Real>, Option<Point<Real>>)> = Vec::new();
    for (target, what, position, end) in elements.chain(ports) {
        let Some(point) = constant_point(position) else {
            continue;
        };
        let end = match end {
            Some(end) => match constant_point(end) {
                Some(end) => Some(end),
                None => continue,
            },
            None => None,
        };
        // An edge in the plane may end on the extent's faces, but not run
        // along one; a 3D path may also run along a face, where the solver
        // refuses a device the face holds.
        let inside = |extent: &Bounds| match &end {
            None => extent.contains_strictly(&point),
            Some(end) if dimension == Dimension::Three => {
                extent.contains(&point) && extent.contains(end)
            }
            Some(end) => {
                let middle = Point {
                    anchor: None,
                    x: point.x.zip(end.x).map(|(a, b)| (a + b) / 2.0),
                    y: point.y.zip(end.y).map(|(a, b)| (a + b) / 2.0),
                    z: point.z.zip(end.z).map(|(a, b)| (a + b) / 2.0),
                };
                extent.contains(&point) && extent.contains(end) && extent.contains_strictly(&middle)
            }
        };
        if let Some(extent) = &extent
            && !inside(extent)
        {
            issues.push(ModelIssue {
                target,
                field: Some("position".into()),
                code: IssueCode::OutsideDomain,
                message: format!(
                    "{what} at {} must lie inside the domain, {} to {}{}",
                    describe_point(&point),
                    describe_point(&extent.min),
                    describe_point(&extent.max),
                    if dimension == Dimension::Three {
                        ""
                    } else {
                        ", not on its faces"
                    }
                ),
            });
        }
        if let Some((other, ..)) = placed
            .iter()
            .find(|(_, earlier, other_end)| *earlier == point && *other_end == end)
        {
            issues.push(ModelIssue {
                target,
                field: Some("position".into()),
                code: IssueCode::Overlap,
                message: format!("{what} is at the same place as {other}"),
            });
        }
        placed.push((what, point, end));
    }
}

/// A box's constant corners in meters, or `None` when a coordinate has no
/// constant value (its field has an issue).
fn constant_bounds(min: &Point<ExpressionValue>, max: &Point<ExpressionValue>) -> Option<Bounds> {
    Some(Bounds {
        min: constant_point(min)?,
        max: constant_point(max)?,
    })
}

/// Checks 2D and 3D elements, discrete ports and sources. A 2D edge in the
/// plane runs along x or z and has a length; a 3D element spans a path of
/// edges to its end, which it needs. A diode's, a circuit's, a source's or
/// a discrete port mode's direction is 0°, from `position` to `end` (or
/// along +y without one in 2D), or 180°, the other way. A discrete port has
/// one mode. Current densities and field sources are not in 2D yet.
fn check_edges(
    dimension: Dimension,
    elements: &[ModelElement],
    excitations: &[ModelExcitation],
    issues: &mut Vec<ModelIssue>,
) {
    fn issue(
        issues: &mut Vec<ModelIssue>,
        target: IssueTarget,
        field: &str,
        code: IssueCode,
        message: String,
    ) {
        issues.push(ModelIssue {
            target,
            field: Some(field.to_owned()),
            code,
            message,
        });
    }
    let check = |issues: &mut Vec<ModelIssue>,
                 target,
                 what: &str,
                 position,
                 end: Option<&Point<ExpressionValue>>| {
        if dimension == Dimension::Three && end.is_none() {
            issue(
                issues,
                target,
                "end",
                IssueCode::InvalidShape,
                format!("{what} has no end: a 3D one spans a path of edges between two points"),
            );
            return;
        }
        let (Some(position), Some(end)) = (constant_point(position), end.and_then(constant_point))
        else {
            return;
        };
        if dimension == Dimension::Three {
            if position == end {
                issue(
                    issues,
                    target,
                    "end",
                    IssueCode::InvalidShape,
                    format!("{what} ends where it starts"),
                );
            }
            return;
        }
        let along = |axis| match (position.get(axis), end.get(axis)) {
            (Some(a), Some(b)) => (b - a).abs() > 0.0,
            _ => false,
        };
        match (along(Axis::X), along(Axis::Z)) {
            (true, true) => issue(
                issues,
                target,
                "end",
                IssueCode::InvalidShape,
                format!(
                    "{what} runs from {} to {}; a 2D edge runs along x or z, as the grid's \
                     lines do",
                    describe_point(&position),
                    describe_point(&end)
                ),
            ),
            (false, false) => issue(
                issues,
                target,
                "end",
                IssueCode::InvalidShape,
                format!("{what} ends where it starts; leave out its end for an edge along y"),
            ),
            _ => {}
        }
    };
    let direction =
        |issues: &mut Vec<ModelIssue>, target, field: &str, what: &str, angle: &ExpressionValue| {
            let Some(angle) = angle.constant() else {
                return;
            };
            if angle.sin().abs() > ANGLE_TOLERANCE {
                issues.push(ModelIssue {
                    target,
                    field: Some(field.to_owned()),
                    code: IssueCode::DimensionMismatch,
                    message: format!(
                        "{what} points at {}°; it runs along its {}, at 0° or 180°",
                        degrees(angle),
                        if dimension == Dimension::Three {
                            "path"
                        } else {
                            "edge"
                        }
                    ),
                });
            }
        };
    let mut angles = Vec::new();
    for element in elements {
        let target = IssueTarget::Element { id: element.id };
        let what = format!("element '{}'", element.name);
        check(
            issues,
            target,
            &what,
            &element.position,
            element.end.as_ref(),
        );
        match &element.circuit {
            Circuit::Diode(diode) => angles.push((target, "circuit.angle", what, &diode.angle)),
            Circuit::Netlist(netlist) => {
                angles.push((target, "circuit.angle", what, &netlist.angle))
            }
            _ => {}
        }
    }
    for excitation in excitations {
        let target = IssueTarget::Excitation { id: excitation.id };
        let (noun, field) = match &excitation.kind {
            ExcitationKind::DiscretePort { modes, .. } => {
                if modes.len() != 1 {
                    issue(
                        issues,
                        target,
                        "modes",
                        IssueCode::DimensionMismatch,
                        format!(
                            "discrete port '{}' has {} modes; in {} it has one, along its edge",
                            excitation.name,
                            modes.len(),
                            dimension.label()
                        ),
                    );
                }
                ("discrete port", "modes[0].polarization.angle")
            }
            ExcitationKind::VoltageSource { .. } => ("voltage source", "polarization.angle"),
            ExcitationKind::CurrentSource { .. } => ("current source", "polarization.angle"),
            ExcitationKind::CurrentDensity { .. } | ExcitationKind::FieldSource { .. }
                if dimension == Dimension::Three =>
            {
                continue;
            }
            ExcitationKind::CurrentDensity { .. } | ExcitationKind::FieldSource { .. } => {
                let what = if matches!(excitation.kind, ExcitationKind::FieldSource { .. }) {
                    "field sources"
                } else {
                    "current densities"
                };
                issue(
                    issues,
                    target,
                    "type",
                    IssueCode::DimensionMismatch,
                    format!(
                        "excitation '{}': 2D projects have no {what} yet",
                        excitation.name
                    ),
                );
                continue;
            }
            ExcitationKind::PlaneWave { .. } | ExcitationKind::WaveguidePort { .. } => continue,
        };
        let what = format!("{noun} '{}'", excitation.name);
        if let Some(position) = excitation.kind.position() {
            check(issues, target, &what, position, excitation.kind.end());
        }
        let angle = match &excitation.kind {
            ExcitationKind::DiscretePort { modes, .. } => match modes.first() {
                Some(Mode::Tem { polarization, .. }) => Some(&polarization.angle),
                _ => None,
            },
            ExcitationKind::VoltageSource { polarization, .. }
            | ExcitationKind::CurrentSource { polarization, .. } => Some(&polarization.angle),
            _ => None,
        };
        if let Some(angle) = angle {
            angles.push((target, field, what, angle));
        }
    }
    for (target, field, what, angle) in angles {
        direction(issues, target, field, &what, angle);
    }
}

/// Angles closer than this, in radians, are equal.
const ANGLE_TOLERANCE: Real = 1e-9;

/// An angle for messages, in degrees.
fn degrees(radians: Real) -> String {
    let value = radians.to_degrees();
    let rounded = (value * 1e6).round() / 1e6;
    format!("{}", if rounded == 0.0 { 0.0 } else { rounded })
}

fn constant_point(point: &Point<ExpressionValue>) -> Option<Point<Real>> {
    let value = |coordinate: &Option<ExpressionValue>| match coordinate {
        Some(value) => value.constant().map(Some),
        None => Some(None),
    };
    Some(Point {
        anchor: None,
        x: value(&point.x)?,
        y: value(&point.y)?,
        z: value(&point.z)?,
    })
}

/// A point for messages: `z = 0.02 m`, or `(x, z) = (0.01, 0.02) m`.
fn describe_point(point: &Point<Real>) -> String {
    use crate::data::units::length_text;
    let given: Vec<_> = Axis::ALL
        .into_iter()
        .filter_map(|axis| Some((axis.name(), *point.get(axis)?)))
        .collect();
    match &given[..] {
        [] => "a point not placed yet".into(),
        [(name, value)] => format!("{name} = {}", length_text(*value)),
        _ => {
            let names: Vec<_> = given.iter().map(|(name, _)| *name).collect();
            let values: Vec<_> = given.iter().map(|(_, value)| length_text(*value)).collect();
            format!("({}) = ({})", names.join(", "), values.join(", "))
        }
    }
}

fn set(point: &mut Point<Real>, axis: Axis, value: Real) {
    match axis {
        Axis::X => point.x = Some(value),
        Axis::Y => point.y = Some(value),
        Axis::Z => point.z = Some(value),
    }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_read_in_the_project_unit_to_four_figures() {
        let span = |start, end, unit| span(Interval::new(start, end), unit);
        assert_eq!(span(1e9, 2e9, FrequencyUnit::Gigahertz), "1–2 GHz");
        assert_eq!(
            span(2.0104e9, 3.98963e9, FrequencyUnit::Gigahertz),
            "2.01–3.99 GHz"
        );
        assert_eq!(span(0.0, 450e6, FrequencyUnit::Gigahertz), "0–0.45 GHz");
        assert_eq!(
            span(12.5e3, 1234.6e3, FrequencyUnit::Kilohertz),
            "12.5–1235 kHz"
        );
    }
}

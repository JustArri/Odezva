//! The geometry tree's nodes: groups, objects and booleans, under one kind
//! of id (`book/src/design/geometry-tree.md`).
//!
//! Nodes name their `parent`, so the tree is stored flat and every id stays
//! stable; the order among siblings is the project's (see
//! [`super::order`]). Names are unique among siblings, so a path of names
//! (`board/top/feed`) names a node as well as its id does.
//!
//! - A **group** holds nodes; its transform applies to them, after their
//!   own, and disabling it disables them.
//! - An **object** is a shape filled with a material.
//! - A **boolean** combines its children, in their order, into one body
//!   filled with its material: their union, the first less the others, or
//!   their intersection. Nodes inside a boolean are its operands and take
//!   no material of their own; a group among them counts as the union of
//!   its contents.
//! - An **array**, **mirror**, **polar** or **symmetric** node holds nodes
//!   as a group does, and copies them ([`super::copies`]): its contents
//!   are copy 0, the others its maps of them.

use crate::{
    data::{
        collection::{Collection, Entity, entity_id},
        copies::{
            Binding, Cells, Copying, LatticeStep, PointGroup, check_copy_axis, check_partial_point,
            constant_point,
        },
        domain::Dimension,
        edge_bevels::BooleanBevel,
        field::{
            ExprField, ExprInfo, FieldSet, FieldSpec, Quantity, check_fields, copy_variables,
            create_fields, delete_fields, field_ids, field_infos, field_infos_at, field_specs,
            field_values, replace_fields,
        },
        geometry::{Anchor, Axis, Point},
        material::MaterialId,
        object::{Shape, Vertex},
        project::ProjectError,
        transform::Transform,
    },
    expressions::{
        ExpressionId,
        engine::{ChangeSet, Engine, ExpressionValue},
    },
};
use serde::{Deserialize, Deserializer, Serialize};

entity_id!(NodeId);

/// Separates the names of a node's path.
pub const PATH_SEPARATOR: char = '/';

/// The most characters a tag takes.
pub const MAX_TAG: usize = 64;

/// Tags as given, checked, without repeats: each is 1 to [`MAX_TAG`]
/// characters, with no space at either end and no control characters.
pub fn check_tags(tags: Vec<String>) -> Result<Vec<String>, ProjectError> {
    let mut kept: Vec<String> = Vec::new();
    for tag in tags {
        check_tag(&tag)?;
        if !kept.contains(&tag) {
            kept.push(tag);
        }
    }
    Ok(kept)
}

pub fn check_tag(tag: &str) -> Result<(), ProjectError> {
    let length = tag.chars().count();
    if length == 0 || length > MAX_TAG {
        return Err(ProjectError::InvalidNode(format!(
            "a tag takes 1 to {MAX_TAG} characters; '{tag}' has {length}"
        )));
    }
    if tag.trim() != tag || tag.chars().any(char::is_control) {
        return Err(ProjectError::InvalidNode(format!(
            "the tag '{}' has a space at an end or a control character",
            tag.escape_debug()
        )));
    }
    Ok(())
}

fn enabled() -> bool {
    true
}

/// What a copy node does with the excitations inside it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExcitationCopies {
    /// They stay in copy 0: a feed usually breaks the symmetry on purpose.
    #[default]
    First,
    /// Each copy has its own, a terminal per copy.
    Copy,
}

impl ExcitationCopies {
    pub fn is_first(&self) -> bool {
        *self == ExcitationCopies::First
    }
}

/// `None`, without the `Default` bound `#[serde(default)]` puts on `F`.
fn none<T>() -> Option<T> {
    None
}

fn origin_fields<F>(origin: &Option<Point<F>>) -> Vec<(String, &'static FieldSpec, &F)> {
    origin
        .as_ref()
        .map(|origin| origin.prefixed_fields("origin."))
        .unwrap_or_default()
}

/// For patches: absent keeps the value, `null` clears it.
pub(crate) fn some_or_null<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// How a boolean combines its operands.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    /// Every point in any operand.
    Union,
    /// The first operand less the others.
    Subtract,
    /// Every point in all operands.
    Intersect,
}

impl Operation {
    pub fn name(self) -> &'static str {
        match self {
            Operation::Union => "union",
            Operation::Subtract => "subtract",
            Operation::Intersect => "intersect",
        }
    }
}

/// Where a shell's wall lies along its child's surface.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShellSide {
    /// Inside: the child's outer sizes stay.
    In,
    /// Outside: the child's inner sizes stay.
    Out,
    /// Half of it each way.
    Centered,
}

impl ShellSide {
    /// How far the wall reaches out of the child's surface, and into it,
    /// for `thickness`.
    pub fn reach(self, thickness: crate::Real) -> (crate::Real, crate::Real) {
        match self {
            ShellSide::In => (0.0, thickness),
            ShellSide::Out => (thickness, 0.0),
            ShellSide::Centered => (thickness / 2.0, thickness / 2.0),
        }
    }
}

/// What a node is, with its own fields. `F` is the field type: sources in
/// requests, fields in saved projects, values for clients.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NodeKind<F> {
    /// Holds nodes.
    Group,
    /// A shape filled with `material`; inside a boolean, an operand without
    /// one.
    Object {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material: Option<MaterialId>,
        shape: Shape<F>,
    },
    /// Its children combined by `operation`, filled with `material`;
    /// `bevels` round or cut edges where its operands' faces meet.
    Boolean {
        operation: Operation,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material: Option<MaterialId>,
        #[serde(default = "Vec::new", skip_serializing_if = "Vec::is_empty")]
        bevels: Vec<BooleanBevel<F>>,
    },
    /// 3D: its one sheet pushed `height` along the sheet's axis, its sides
    /// leaning in by `taper` degrees on the way, filled with `material`;
    /// inside a boolean, an operand without one. The sheet takes no
    /// material, thickness or transform of its own.
    Extrude {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material: Option<MaterialId>,
        height: F,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        taper: Option<F>,
    },
    /// 3D: its one sheet turned about the line along `axis` through
    /// `origin` (0 when absent) where that crosses the sheet's plane, from
    /// `start_angle` to `end_angle` degrees counted from the sheet, a
    /// positive angle turning it towards its own axis; a whole turn when
    /// both are absent. Filled with `material`; inside a boolean, an
    /// operand without one. The sheet takes no material, thickness or
    /// transform of its own.
    Revolve {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material: Option<MaterialId>,
        axis: Axis,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        origin: Option<Point<F>>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        start_angle: Option<F>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        end_angle: Option<F>,
    },
    /// 3D: the solid ruled between its sheets, which lie across one axis
    /// at rising `at` in the tree's order (a copy node among them counts
    /// as its copies); points match one to one as written. `twist`, in
    /// degrees, turns the profiles about the line along that axis through
    /// `origin` (0 when absent), evenly from none at the first sheet to
    /// all of it at the last. Filled with `material`; inside a boolean, an
    /// operand without one. The sheets take no material, thickness or
    /// transform of their own.
    Loft {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material: Option<MaterialId>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        twist: Option<F>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        origin: Option<Point<F>>,
    },
    /// Its one child grown by `distance`, or shrunk when negative: the
    /// points within `distance` of it, or at least −`distance` inside it.
    /// Growing rounds its convex edges. Filled with `material`; inside a
    /// boolean, an operand without one.
    Offset {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material: Option<MaterialId>,
        distance: F,
    },
    /// A wall of `thickness` along its one child's surface, on `side` of
    /// it; `open` names the child's flat faces or caps left without one,
    /// the wall flush with them. Filled with `material`; inside a boolean,
    /// an operand without one.
    Shell {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material: Option<MaterialId>,
        thickness: F,
        side: ShellSide,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        open: Vec<String>,
    },
    /// Its contents on a lattice: one to three directions, each a count
    /// and a step; copy (i, j, k) moves by i, j and k steps.
    Array {
        steps: Vec<LatticeStep<F>>,
        /// Each copy's state, from a mask or an expression; every copy
        /// there, in state 0, when absent.
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        cells: Option<Cells<F>>,
    },
    /// Its contents and their image across the plane through `origin`
    /// normal to `axis`.
    Mirror {
        axis: Axis,
        /// Absent axes, or all, are 0.
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        origin: Option<Point<F>>,
    },
    /// `count` copies turned by 360°/count about `axis` (y when absent)
    /// through `origin`.
    Polar {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        axis: Option<Axis>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        origin: Option<Point<F>>,
        count: F,
    },
    /// The copies of a point group about `axis` (y when absent) through
    /// `origin`: its contents are one part, the group makes the whole.
    Symmetric {
        group: PointGroup,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        axis: Option<Axis>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        origin: Option<Point<F>>,
    },
    /// A conductor of no thickness: `profile` laid flat at `at` across
    /// `axis`, its points in the plane's two axes. Its `material` is PEC
    /// or a lossy metal, whose `thickness` gives the sheet its
    /// conductance; in an extrude or a revolve, the profile of a solid
    /// without either. In 2D its axis is x or z and its profile a box
    /// along the other: a segment in the plane.
    Sheet {
        axis: Axis,
        at: F,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material: Option<MaterialId>,
        profile: Shape<F>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        thickness: Option<F>,
    },
    /// 3D: a conductor of `radius`, below a cell, along `path`, which runs
    /// along x, then y, then z from each point to the next, as an element's
    /// edge path does, or `straight` from each point to the next, at any
    /// angle and off the mesh lines. Its `material` is PEC or a lossy
    /// metal. A straight wire's points may be stretches.
    Wire {
        material: MaterialId,
        path: Vec<Vertex<F>>,
        radius: F,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        straight: bool,
    },
    /// 3D: a board. A KiCad board has its file kept in the project's
    /// `boards` under `source`, its hash ([`crate::data::board`]), and its
    /// import makes its children: its layers, its vias and its parts. A
    /// drawn board has no file but an `outline`, a plane shape in x and y,
    /// and its children are drawn ([`crate::data::drawn_board`]).
    Board {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<String>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        outline: Option<Shape<F>>,
        /// A drawn board's least gap between copper of two nets, 0.2 mm
        /// when absent; closer copper is a warning, touching copper a
        /// short.
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        clearance: Option<F>,
    },
    /// A board's layer, named as KiCad names it: a copper layer's copper,
    /// as sheets of `material`, holding its nets; or a dielectric layer,
    /// the outline extruded through it, filled with `material`.
    /// `thickness` takes the place of the file's; a drawn board's layers
    /// need it, and say whether they are `copper`.
    BoardLayer {
        material: MaterialId,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        thickness: Option<F>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        copper: bool,
    },
    /// The copper of net `net`, as KiCad names it, on the copper layer it
    /// is in; or its plated holes, in a board's vias.
    BoardNet { net: String },
    /// A board's plated holes, rods of copper between their layers, by
    /// net.
    BoardVias,
    /// A board's footprints.
    BoardParts,
    /// A footprint of a board, named by its reference; a two-pad
    /// resistor, inductor or capacitor has its lumped element on it. A
    /// drawn board's part gives its `footprint`.
    BoardPart {
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        footprint: Option<Footprint<F>>,
    },
    /// Drawn copper of the net it is in: a plane shape in x and y, as a
    /// sheet on its layer. A path's first point may sit on anchor `start`
    /// and its last on `end`, each moved by its own x and y: a pad, or
    /// another copper's end.
    Copper {
        shape: Shape<F>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Anchor>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end: Option<Anchor>,
    },
    /// A drawn plated hole of the net it is in, at `position` (x and y),
    /// from copper layer `from` to `to`: a rod of copper `drill` across,
    /// with a pad `size` across on both layers.
    Via {
        position: Point<F>,
        drill: F,
        size: F,
        from: String,
        to: String,
    },
    /// A drawn copper fill of the net it is in: its `outline` (the board's
    /// when absent) less the copper of other nets on its layer grown by
    /// `clearance`, rounded as a board maker rounds it. `connect` says how
    /// it joins its own net's copper; `thermal_gap` (the clearance when
    /// absent) and `spoke_width` shape a thermal joint, and parts narrower
    /// than `min_width` are dropped.
    Zone {
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        outline: Option<Shape<F>>,
        clearance: F,
        #[serde(default, skip_serializing_if = "ZoneConnect::is_solid")]
        connect: ZoneConnect,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        spoke_width: Option<F>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        thermal_gap: Option<F>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        min_width: Option<F>,
    },
    /// Drawn vias of the net it is in along copper path `along`: rows at
    /// `offset` from its line on both sides or one (`rows`), every
    /// `pitch` or a little less, from end to end, each as a via of
    /// `drill`, `size`, `from` and `to` would be. A via whose pad comes
    /// within `clearance` of another net's copper is left out.
    ViaFence {
        along: NodeRef,
        pitch: F,
        offset: F,
        #[serde(default, skip_serializing_if = "FenceRows::is_both")]
        rows: FenceRows,
        drill: F,
        size: F,
        from: String,
        to: String,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        clearance: Option<F>,
    },
    /// 3D: a closed triangle mesh of `material`, its triangles kept in the
    /// project's `meshes` under `source`, their hash
    /// ([`crate::data::mesh`]). `scale` is the project's length units per
    /// unit of the file; 1 when absent.
    Mesh {
        source: String,
        material: MaterialId,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        scale: Option<F>,
    },
}

/// A drawn board's part: a footprint `package` placed with its pad 1 to
/// the left, at `position` (x and y), turned `angle` degrees counterclockwise,
/// on copper layer `layer`; `pads` names each pad's net by its number,
/// and a pad not named is of no net.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Footprint<F> {
    pub package: String,
    pub position: Point<F>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub angle: Option<F>,
    pub layer: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub pads: std::collections::BTreeMap<String, String>,
}

/// How a zone joins its own net's copper: `solid`, by `thermal` spokes
/// to pads and vias (traces solid), or not at all, keeping its clearance.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoneConnect {
    #[default]
    Solid,
    Thermal,
    None,
}

impl ZoneConnect {
    fn is_solid(&self) -> bool {
        *self == ZoneConnect::Solid
    }
}

/// Which sides of its line a via fence's rows run on, looking from its
/// first point to its last.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FenceRows {
    #[default]
    Both,
    Left,
    Right,
}

impl FenceRows {
    fn is_both(&self) -> bool {
        *self == FenceRows::Both
    }
}

/// A zone's or a via fence's clearance from other nets' copper.
pub static CLEARANCE: FieldSpec = FieldSpec::constant("clearance", Quantity::Length)
    .non_negative()
    .per_copy();
/// A thermal spoke's width.
pub static SPOKE_WIDTH: FieldSpec = FieldSpec::constant("spoke_width", Quantity::Length)
    .positive()
    .per_copy();
/// A thermal joint's gap around a pad.
pub static THERMAL_GAP: FieldSpec = FieldSpec::constant("thermal_gap", Quantity::Length)
    .positive()
    .per_copy();
/// The narrowest part of a zone kept.
pub static MIN_WIDTH: FieldSpec = FieldSpec::constant("min_width", Quantity::Length)
    .positive()
    .per_copy();
/// A via fence's spacing along its line.
pub static PITCH: FieldSpec = FieldSpec::constant("pitch", Quantity::Length)
    .positive()
    .per_copy();
/// A via fence's rows' distance from its line.
pub static FENCE_OFFSET: FieldSpec = FieldSpec::constant("offset", Quantity::Length)
    .positive()
    .per_copy();

/// A via's drill.
pub static DRILL: FieldSpec = FieldSpec::constant("drill", Quantity::Length)
    .positive()
    .per_copy();
/// A via's pad.
pub static VIA_SIZE: FieldSpec = FieldSpec::constant("size", Quantity::Length)
    .positive()
    .per_copy();
/// A footprint's turn, degrees.
pub static FOOTPRINT_ANGLE: FieldSpec =
    FieldSpec::constant("angle", Quantity::Dimensionless).per_copy();

/// A board layer's thickness in place of its file's.
pub static LAYER_THICKNESS: FieldSpec =
    FieldSpec::constant("thickness", Quantity::Length).positive();
/// A mesh's length units per unit of its file.
pub static SCALE: FieldSpec = FieldSpec::constant("scale", Quantity::Dimensionless)
    .positive()
    .per_copy();
/// Where a sheet lies along its axis.
pub static AT: FieldSpec = FieldSpec::constant("at", Quantity::Length).per_copy();
/// How far an extrude pushes its sheet.
pub static HEIGHT: FieldSpec = FieldSpec::constant("height", Quantity::Length)
    .positive()
    .per_copy();
/// How far an offset grows its child; shrinks when negative.
pub static DISTANCE: FieldSpec = FieldSpec::constant("distance", Quantity::Length).per_copy();
/// A shell's wall thickness.
pub static WALL: FieldSpec = FieldSpec::constant("thickness", Quantity::Length)
    .positive()
    .per_copy();
/// A sheet's metal thickness, for its conductance.
pub static THICKNESS: FieldSpec = FieldSpec::constant("thickness", Quantity::Length)
    .positive()
    .per_copy();

impl<F> FieldSet<F> for NodeKind<F> {
    type With<G> = NodeKind<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        let origin = origin_fields;
        match self {
            NodeKind::Group
            | NodeKind::Board { outline: None, .. }
            | NodeKind::BoardLayer {
                thickness: None, ..
            }
            | NodeKind::BoardNet { .. }
            | NodeKind::BoardVias
            | NodeKind::BoardParts
            | NodeKind::BoardPart { footprint: None } => Vec::new(),
            NodeKind::Board {
                outline, clearance, ..
            } => {
                let mut fields: Vec<_> = outline
                    .iter()
                    .flat_map(|outline| outline.fields())
                    .map(|(path, spec, value)| (format!("outline.{path}"), spec, value))
                    .collect();
                if let Some(clearance) = clearance {
                    fields.push(("clearance".to_owned(), &CLEARANCE, clearance));
                }
                fields
            }
            NodeKind::BoardPart {
                footprint: Some(footprint),
            } => {
                let mut fields = footprint.position.prefixed_fields("footprint.position.");
                if let Some(angle) = &footprint.angle {
                    fields.push(("footprint.angle".to_owned(), &FOOTPRINT_ANGLE, angle));
                }
                fields
            }
            NodeKind::Copper { shape, .. } => shape
                .fields()
                .into_iter()
                .map(|(path, spec, value)| (format!("shape.{path}"), spec, value))
                .collect(),
            NodeKind::Via {
                position,
                drill,
                size,
                ..
            } => {
                let mut fields = position.prefixed_fields("position.");
                fields.push(("drill".to_owned(), &DRILL, drill));
                fields.push(("size".to_owned(), &VIA_SIZE, size));
                fields
            }
            NodeKind::Zone {
                outline,
                clearance,
                spoke_width,
                thermal_gap,
                min_width,
                ..
            } => {
                let mut fields: Vec<(String, &'static FieldSpec, &F)> = outline
                    .iter()
                    .flat_map(|outline| outline.fields())
                    .map(|(path, spec, value)| (format!("outline.{path}"), spec, value))
                    .collect();
                fields.push(("clearance".to_owned(), &CLEARANCE, clearance));
                for (name, spec, value) in [
                    ("spoke_width", &SPOKE_WIDTH, spoke_width),
                    ("thermal_gap", &THERMAL_GAP, thermal_gap),
                    ("min_width", &MIN_WIDTH, min_width),
                ] {
                    if let Some(value) = value {
                        fields.push((name.to_owned(), spec, value));
                    }
                }
                fields
            }
            NodeKind::ViaFence {
                pitch,
                offset,
                drill,
                size,
                clearance,
                ..
            } => {
                let mut fields: Vec<(String, &'static FieldSpec, &F)> = vec![
                    ("pitch".to_owned(), &PITCH, pitch),
                    ("offset".to_owned(), &FENCE_OFFSET, offset),
                    ("drill".to_owned(), &DRILL, drill),
                    ("size".to_owned(), &VIA_SIZE, size),
                ];
                if let Some(clearance) = clearance {
                    fields.push(("clearance".to_owned(), &CLEARANCE, clearance));
                }
                fields
            }
            NodeKind::BoardLayer {
                thickness: Some(thickness),
                ..
            } => vec![("thickness".to_owned(), &LAYER_THICKNESS, thickness)],
            NodeKind::Boolean { bevels, .. } => bevels
                .iter()
                .enumerate()
                .flat_map(|(k, bevel)| {
                    bevel.fields().into_iter().map(move |(path, spec, value)| {
                        (format!("bevels[{k}].{path}"), spec, value)
                    })
                })
                .collect(),
            NodeKind::Object { shape, .. } => shape.fields(),
            NodeKind::Offset { distance, .. } => vec![("distance".to_owned(), &DISTANCE, distance)],
            NodeKind::Shell { thickness, .. } => vec![("thickness".to_owned(), &WALL, thickness)],
            NodeKind::Extrude { height, taper, .. } => {
                let mut fields = vec![("height".to_owned(), &HEIGHT, height)];
                if let Some(taper) = taper {
                    fields.push(("taper".to_owned(), &crate::data::object::TAPER, taper));
                }
                fields
            }
            NodeKind::Loft {
                twist, origin: o, ..
            } => {
                let mut fields = origin(o);
                if let Some(twist) = twist {
                    fields.push(("twist".to_owned(), &crate::data::object::TWIST, twist));
                }
                fields
            }
            NodeKind::Revolve {
                origin: o,
                start_angle,
                end_angle,
                ..
            } => {
                let mut fields = origin(o);
                if let Some(angle) = start_angle {
                    fields.push((
                        "start_angle".to_owned(),
                        &crate::data::object::START_ANGLE,
                        angle,
                    ));
                }
                if let Some(angle) = end_angle {
                    fields.push((
                        "end_angle".to_owned(),
                        &crate::data::object::END_ANGLE,
                        angle,
                    ));
                }
                fields
            }
            NodeKind::Array { steps, cells } => steps
                .iter()
                .enumerate()
                .flat_map(|(k, step)| {
                    step.fields()
                        .into_iter()
                        .map(move |(path, spec, value)| (format!("steps[{k}].{path}"), spec, value))
                })
                .chain(cells.iter().flat_map(|cells| cells.fields()))
                .collect(),
            NodeKind::Mirror { origin: o, .. } | NodeKind::Symmetric { origin: o, .. } => origin(o),
            NodeKind::Polar {
                origin: o, count, ..
            } => {
                let mut fields = origin(o);
                fields.push(("count".to_owned(), &crate::data::copies::COUNT, count));
                fields
            }
            NodeKind::Sheet {
                at,
                profile,
                thickness,
                ..
            } => {
                let mut fields = vec![("at".to_owned(), &AT, at)];
                if let Some(thickness) = thickness {
                    fields.push(("thickness".to_owned(), &THICKNESS, thickness));
                }
                fields.extend(
                    profile
                        .fields()
                        .into_iter()
                        .map(|(path, spec, value)| (format!("profile.{path}"), spec, value)),
                );
                fields
            }
            NodeKind::Wire { path, radius, .. } => {
                let mut fields: Vec<_> = path
                    .iter()
                    .enumerate()
                    .flat_map(|(k, point)| point.prefixed_fields(&format!("path[{k}].")))
                    .collect();
                fields.push(("radius".to_owned(), &crate::data::object::RADIUS, radius));
                fields
            }
            NodeKind::Mesh { scale, .. } => scale
                .iter()
                .map(|scale| ("scale".to_owned(), &SCALE, scale))
                .collect(),
        }
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> NodeKind<G> {
        match self {
            NodeKind::Group => NodeKind::Group,
            NodeKind::Object { material, shape } => NodeKind::Object {
                material,
                shape: shape.map(f),
            },
            NodeKind::Boolean {
                operation,
                material,
                bevels,
            } => NodeKind::Boolean {
                operation,
                material,
                bevels: bevels.into_iter().map(|bevel| bevel.map(f)).collect(),
            },
            NodeKind::Offset { material, distance } => NodeKind::Offset {
                material,
                distance: f(&DISTANCE, distance),
            },
            NodeKind::Shell {
                material,
                thickness,
                side,
                open,
            } => NodeKind::Shell {
                material,
                thickness: f(&WALL, thickness),
                side,
                open,
            },
            NodeKind::Extrude {
                material,
                height,
                taper,
            } => {
                let height = f(&HEIGHT, height);
                NodeKind::Extrude {
                    material,
                    height,
                    taper: taper.map(|value| f(&crate::data::object::TAPER, value)),
                }
            }
            NodeKind::Revolve {
                material,
                axis,
                origin,
                start_angle,
                end_angle,
            } => {
                let origin = origin.map(|origin| origin.map(f));
                let start_angle =
                    start_angle.map(|value| f(&crate::data::object::START_ANGLE, value));
                NodeKind::Revolve {
                    material,
                    axis,
                    origin,
                    start_angle,
                    end_angle: end_angle.map(|value| f(&crate::data::object::END_ANGLE, value)),
                }
            }
            NodeKind::Loft {
                material,
                twist,
                origin,
            } => {
                let origin = origin.map(|origin| origin.map(f));
                NodeKind::Loft {
                    material,
                    twist: twist.map(|value| f(&crate::data::object::TWIST, value)),
                    origin,
                }
            }
            NodeKind::Array { steps, cells } => NodeKind::Array {
                steps: steps.into_iter().map(|step| step.map(f)).collect(),
                cells: cells.map(|cells| cells.map(f)),
            },
            NodeKind::Mirror { axis, origin } => NodeKind::Mirror {
                axis,
                origin: origin.map(|origin| origin.map(f)),
            },
            NodeKind::Polar {
                axis,
                origin,
                count,
            } => {
                let origin = origin.map(|origin| origin.map(f));
                NodeKind::Polar {
                    axis,
                    origin,
                    count: f(&crate::data::copies::COUNT, count),
                }
            }
            NodeKind::Symmetric {
                group,
                axis,
                origin,
            } => NodeKind::Symmetric {
                group,
                axis,
                origin: origin.map(|origin| origin.map(f)),
            },
            NodeKind::Sheet {
                axis,
                at,
                material,
                profile,
                thickness,
            } => {
                let at = f(&AT, at);
                let thickness = thickness.map(|value| f(&THICKNESS, value));
                NodeKind::Sheet {
                    axis,
                    at,
                    material,
                    profile: profile.map(f),
                    thickness,
                }
            }
            NodeKind::Wire {
                material,
                path,
                radius,
                straight,
            } => {
                let path = path.into_iter().map(|point| point.map(f)).collect();
                NodeKind::Wire {
                    material,
                    path,
                    radius: f(&crate::data::object::RADIUS, radius),
                    straight,
                }
            }
            NodeKind::Board {
                source,
                outline,
                clearance,
            } => NodeKind::Board {
                source,
                outline: outline.map(|outline| outline.map(f)),
                clearance: clearance.map(|v| f(&CLEARANCE, v)),
            },
            NodeKind::BoardLayer {
                material,
                thickness,
                copper,
            } => NodeKind::BoardLayer {
                material,
                thickness: thickness.map(|value| f(&LAYER_THICKNESS, value)),
                copper,
            },
            NodeKind::BoardNet { net } => NodeKind::BoardNet { net },
            NodeKind::BoardVias => NodeKind::BoardVias,
            NodeKind::BoardParts => NodeKind::BoardParts,
            NodeKind::BoardPart { footprint } => NodeKind::BoardPart {
                footprint: footprint.map(|footprint| Footprint {
                    package: footprint.package,
                    position: footprint.position.map(f),
                    angle: footprint.angle.map(|angle| f(&FOOTPRINT_ANGLE, angle)),
                    layer: footprint.layer,
                    pads: footprint.pads,
                }),
            },
            NodeKind::Copper { shape, start, end } => NodeKind::Copper {
                shape: shape.map(f),
                start,
                end,
            },
            NodeKind::Via {
                position,
                drill,
                size,
                from,
                to,
            } => NodeKind::Via {
                position: position.map(f),
                drill: f(&DRILL, drill),
                size: f(&VIA_SIZE, size),
                from,
                to,
            },
            NodeKind::Zone {
                outline,
                clearance,
                connect,
                spoke_width,
                thermal_gap,
                min_width,
            } => NodeKind::Zone {
                outline: outline.map(|outline| outline.map(f)),
                clearance: f(&CLEARANCE, clearance),
                connect,
                spoke_width: spoke_width.map(|v| f(&SPOKE_WIDTH, v)),
                thermal_gap: thermal_gap.map(|v| f(&THERMAL_GAP, v)),
                min_width: min_width.map(|v| f(&MIN_WIDTH, v)),
            },
            NodeKind::ViaFence {
                along,
                pitch,
                offset,
                rows,
                drill,
                size,
                from,
                to,
                clearance,
            } => NodeKind::ViaFence {
                along,
                pitch: f(&PITCH, pitch),
                offset: f(&FENCE_OFFSET, offset),
                rows,
                drill: f(&DRILL, drill),
                size: f(&VIA_SIZE, size),
                from,
                to,
                clearance: clearance.map(|v| f(&CLEARANCE, v)),
            },
            NodeKind::Mesh {
                source,
                material,
                scale,
            } => NodeKind::Mesh {
                source,
                material,
                scale: scale.map(|value| f(&SCALE, value)),
            },
        }
    }
}

impl NodeKind<ExpressionValue> {
    /// What a copy node does, in SI units; `None` for other kinds, and
    /// `Some(None)` while a field has no constant value.
    pub fn copying(&self) -> Option<Option<Copying>> {
        let point = |origin: &Option<Point<ExpressionValue>>| match origin {
            None => Some(None),
            Some(origin) => constant_point(origin).map(Some),
        };
        Some(match self {
            NodeKind::Group
            | NodeKind::Object { .. }
            | NodeKind::Boolean { .. }
            | NodeKind::Extrude { .. }
            | NodeKind::Revolve { .. }
            | NodeKind::Loft { .. }
            | NodeKind::Offset { .. }
            | NodeKind::Shell { .. }
            | NodeKind::Sheet { .. }
            | NodeKind::Wire { .. }
            | NodeKind::Board { .. }
            | NodeKind::BoardLayer { .. }
            | NodeKind::BoardNet { .. }
            | NodeKind::BoardVias
            | NodeKind::BoardParts
            | NodeKind::BoardPart { .. }
            | NodeKind::Copper { .. }
            | NodeKind::Via { .. }
            | NodeKind::Zone { .. }
            | NodeKind::ViaFence { .. }
            | NodeKind::Mesh { .. } => return None,
            NodeKind::Array { steps, .. } => steps
                .iter()
                .map(|step| {
                    Some(LatticeStep {
                        count: step.count.constant()?,
                        step: constant_point(&step.step)?,
                    })
                })
                .collect::<Option<Vec<_>>>()
                .map(Copying::Array),
            NodeKind::Mirror { axis, origin } => point(origin).map(|origin| Copying::Mirror {
                axis: *axis,
                origin,
            }),
            NodeKind::Polar {
                axis,
                origin,
                count,
            } => point(origin)
                .zip(count.constant())
                .map(|(origin, count)| Copying::Polar {
                    axis: axis.unwrap_or(Axis::Y),
                    origin,
                    count,
                }),
            NodeKind::Symmetric {
                group,
                axis,
                origin,
            } => point(origin).map(|origin| Copying::Symmetric {
                group: *group,
                axis: axis.unwrap_or(Axis::Y),
                origin,
            }),
        })
    }
}

impl<F> NodeKind<F> {
    /// Whether it copies its contents: an array, mirror, polar or symmetric
    /// node.
    pub fn copying_kind(&self) -> bool {
        matches!(
            self,
            NodeKind::Array { .. }
                | NodeKind::Mirror { .. }
                | NodeKind::Polar { .. }
                | NodeKind::Symmetric { .. }
        )
    }

    /// The mask an array's cells read.
    pub fn mask(&self) -> Option<&str> {
        match self {
            NodeKind::Array {
                cells: Some(cells), ..
            } => cells.mask.as_deref(),
            _ => None,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            NodeKind::Group => "group",
            NodeKind::Object { .. } => "object",
            NodeKind::Boolean { .. } => "boolean",
            NodeKind::Extrude { .. } => "extrude",
            NodeKind::Revolve { .. } => "revolve",
            NodeKind::Loft { .. } => "loft",
            NodeKind::Offset { .. } => "offset",
            NodeKind::Shell { .. } => "shell",
            NodeKind::Array { .. } => "array",
            NodeKind::Mirror { .. } => "mirror",
            NodeKind::Polar { .. } => "polar",
            NodeKind::Symmetric { .. } => "symmetric",
            NodeKind::Sheet { .. } => "sheet",
            NodeKind::Wire { .. } => "wire",
            NodeKind::Board { .. } => "board",
            NodeKind::BoardLayer { .. } => "board_layer",
            NodeKind::BoardNet { .. } => "board_net",
            NodeKind::BoardVias => "board_vias",
            NodeKind::BoardParts => "board_parts",
            NodeKind::BoardPart { .. } => "board_part",
            NodeKind::Copper { .. } => "copper",
            NodeKind::Via { .. } => "via",
            NodeKind::Zone { .. } => "zone",
            NodeKind::ViaFence { .. } => "via_fence",
            NodeKind::Mesh { .. } => "mesh",
        }
    }

    /// Whether it copies its contents.
    pub fn copies(&self) -> bool {
        matches!(
            self,
            NodeKind::Array { .. }
                | NodeKind::Mirror { .. }
                | NodeKind::Polar { .. }
                | NodeKind::Symmetric { .. }
        )
    }

    pub fn material(&self) -> Option<MaterialId> {
        match self {
            NodeKind::Object { material, .. }
            | NodeKind::Boolean { material, .. }
            | NodeKind::Extrude { material, .. }
            | NodeKind::Revolve { material, .. }
            | NodeKind::Loft { material, .. }
            | NodeKind::Offset { material, .. }
            | NodeKind::Shell { material, .. }
            | NodeKind::Sheet { material, .. } => *material,
            NodeKind::Wire { material, .. }
            | NodeKind::Mesh { material, .. }
            | NodeKind::BoardLayer { material, .. } => Some(*material),
            _ => None,
        }
    }

    /// Every material it uses.
    pub fn materials(&self) -> Vec<MaterialId> {
        self.material().into_iter().collect()
    }

    /// Whether its material must be a conductor: a sheet's, a wire's.
    pub fn conductor(&self) -> bool {
        matches!(self, NodeKind::Sheet { .. } | NodeKind::Wire { .. })
    }

    /// Whether it is part of a board: a layer, a net, its vias, its parts
    /// or a part, which an import makes or a drawn board holds; or drawn
    /// copper or a via.
    pub fn of_board(&self) -> bool {
        matches!(
            self,
            NodeKind::BoardLayer { .. }
                | NodeKind::BoardNet { .. }
                | NodeKind::BoardVias
                | NodeKind::BoardParts
                | NodeKind::BoardPart { .. }
                | NodeKind::Copper { .. }
                | NodeKind::Via { .. }
                | NodeKind::Zone { .. }
                | NodeKind::ViaFence { .. }
        )
    }

    /// Whether it sweeps its one sheet into a solid: an extrude or a
    /// revolve.
    pub fn sweeps(&self) -> bool {
        matches!(self, NodeKind::Extrude { .. } | NodeKind::Revolve { .. })
    }

    /// Whether it wraps one child, offset or shelled.
    pub fn wraps(&self) -> bool {
        matches!(self, NodeKind::Offset { .. } | NodeKind::Shell { .. })
    }

    /// Whether other nodes may be put in it.
    pub fn holds_nodes(&self) -> bool {
        !matches!(
            self,
            NodeKind::Object { .. }
                | NodeKind::Sheet { .. }
                | NodeKind::Wire { .. }
                | NodeKind::Mesh { .. }
                | NodeKind::BoardPart { .. }
                | NodeKind::Copper { .. }
                | NodeKind::Via { .. }
                | NodeKind::Zone { .. }
                | NodeKind::ViaFence { .. }
        )
    }
}

/// A reference to a node: its id, or its path of names from the top
/// (`"board/top/feed"`).
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum NodeRef {
    Id(NodeId),
    Path(String),
}

impl From<NodeId> for NodeRef {
    fn from(id: NodeId) -> Self {
        NodeRef::Id(id)
    }
}

impl From<&str> for NodeRef {
    fn from(path: &str) -> Self {
        NodeRef::Path(path.to_owned())
    }
}

impl std::fmt::Display for NodeRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NodeRef::Id(id) => write!(f, "{id}"),
            NodeRef::Path(path) => write!(f, "'{path}'"),
        }
    }
}

/// Where a node is placed: on anchor `on`, by its own feature `by`.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    /// The anchor it goes on: a node, by id or path (stored by id), and
    /// its feature, or the node's origin without `at`.
    pub on: crate::data::geometry::Anchor,
    /// Its own feature, of its shape or bounds, that faces the anchor:
    /// same point, opposite normal, same u. Absent, the anchor is a work
    /// plane: the node's x, y and z go along its u, v and w.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

/// A new node, and the nodes to create in it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeInput {
    /// Puts the node on an anchor: its own `by` feature facing the
    /// anchor, or without one, its axes on the anchor's frame; its
    /// transform then works in that frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
    /// Its own transform, or its placement, is in the project's frame: no
    /// transform of the nodes it is in applies, and copy nodes leave it
    /// one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub top_level: bool,
    /// Unique among its siblings; no `/`.
    pub name: String,
    #[serde(flatten)]
    pub kind: NodeKind<String>,
    /// Absent means enabled.
    #[serde(default = "enabled")]
    pub enabled: bool,
    /// Names that group nodes across the tree, such as `radome`; a tag on
    /// a group covers what is in it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// A copy node's: `copy` gives every copy its own excitations; absent,
    /// they stay in copy 0.
    #[serde(default, skip_serializing_if = "ExcitationCopies::is_first")]
    pub excitations: ExcitationCopies,
    /// Applied to the node, before its parents' transforms. Absent is the
    /// identity.
    #[serde(default, skip_serializing_if = "Transform::is_identity")]
    pub transform: Transform<String>,
    /// The group or boolean it is in, by id or path; absent at the top.
    /// Children given in `children` need none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<NodeRef>,
    /// Where it goes among its siblings, from 0; absent or past the end
    /// puts it last, in front.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
    /// Nodes to create in it, in order: a group's contents or a boolean's
    /// operands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "openapi", schema(no_recursion))]
    pub children: Vec<NodeInput>,
}

impl NodeInput {
    pub fn new(name: impl Into<String>, kind: NodeKind<String>) -> Self {
        Self {
            name: name.into(),
            kind,
            enabled: true,
            tags: Vec::new(),
            excitations: ExcitationCopies::First,
            transform: Transform::default(),
            place: None,
            top_level: false,
            parent: None,
            index: None,
            children: Vec::new(),
        }
    }

    pub fn group(name: impl Into<String>) -> Self {
        Self::new(name, NodeKind::Group)
    }

    pub fn object(name: impl Into<String>, material: MaterialId, shape: Shape<String>) -> Self {
        Self::new(
            name,
            NodeKind::Object {
                material: Some(material),
                shape,
            },
        )
    }

    /// An object inside a boolean, which gives the material.
    pub fn operand(name: impl Into<String>, shape: Shape<String>) -> Self {
        Self::new(
            name,
            NodeKind::Object {
                material: None,
                shape,
            },
        )
    }

    pub fn boolean(
        name: impl Into<String>,
        operation: Operation,
        material: MaterialId,
        children: Vec<NodeInput>,
    ) -> Self {
        Self {
            children,
            ..Self::new(
                name,
                NodeKind::Boolean {
                    operation,
                    material: Some(material),
                    bevels: Vec::new(),
                },
            )
        }
    }

    pub fn in_parent(self, parent: impl Into<NodeRef>) -> Self {
        Self {
            parent: Some(parent.into()),
            ..self
        }
    }

    pub fn with_transform(self, transform: Transform<String>) -> Self {
        Self { transform, ..self }
    }

    pub fn with_children(self, children: Vec<NodeInput>) -> Self {
        Self { children, ..self }
    }
}

/// Changes to a node; absent fields are kept, and a node keeps its kind.
/// `parent: null` moves it to the top; `material: null` clears it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NodePatch {
    pub name: Option<String>,
    /// `null` clears it: a boolean's operand, or an extrude's or a
    /// revolve's sheet, takes none.
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<MaterialId>))]
    pub material: Option<Option<MaterialId>>,
    /// An object's.
    pub shape: Option<Shape<String>>,
    /// A boolean's.
    pub operation: Option<Operation>,
    /// A boolean's; replaces them all.
    pub bevels: Option<Vec<BooleanBevel<String>>>,
    /// An array's; replaces them all.
    pub steps: Option<Vec<LatticeStep<String>>>,
    /// An array's; replaces them whole, `null` clears them.
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<Cells<String>>))]
    pub cells: Option<Option<Cells<String>>>,
    /// A mirror's, polar's, symmetric node's, revolve's or sheet's.
    pub axis: Option<Axis>,
    /// A mirror's, polar's, symmetric node's, revolve's or loft's; `null`
    /// is the origin.
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<Point<String>>))]
    pub origin: Option<Option<Point<String>>>,
    /// A polar node's.
    pub count: Option<String>,
    /// An extrude's.
    pub height: Option<String>,
    /// An extrude's; `null` clears it.
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
    pub taper: Option<Option<String>>,
    /// A revolve's; `null` clears it.
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
    pub start_angle: Option<Option<String>>,
    /// A loft's, in degrees; `null` clears it.
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
    pub twist: Option<Option<String>>,
    /// A revolve's; `null` clears it.
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
    pub end_angle: Option<Option<String>>,
    /// A symmetric node's.
    pub group: Option<PointGroup>,
    /// A copy node's.
    pub excitations: Option<ExcitationCopies>,
    /// A sheet's.
    pub at: Option<String>,
    /// A sheet's.
    pub profile: Option<Shape<String>>,
    /// An offset's.
    pub distance: Option<String>,
    /// A shell's.
    pub side: Option<ShellSide>,
    /// A shell's; replaces them all.
    pub open: Option<Vec<String>>,
    /// A sheet's, a shell's, or a board layer's in place of its file's;
    /// `null` clears a sheet's or a board layer's.
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
    pub thickness: Option<Option<String>>,
    /// A wire's; replaces it whole.
    pub path: Option<Vec<Vertex<String>>>,
    /// A wire's.
    pub radius: Option<String>,
    /// A wire's: straight from each point to the next rather than along
    /// x, then y, then z.
    pub straight: Option<bool>,
    /// A drawn board's, or a zone's; `null` gives a zone the board's.
    #[serde(default, deserialize_with = "some_or_null")]
    pub outline: Option<Option<Shape<String>>>,
    /// A drawn board's layer's: whether it is copper.
    pub copper: Option<bool>,
    /// A drawn board's part's; replaces it whole.
    pub footprint: Option<Footprint<String>>,
    /// A drawn board's net's.
    pub net: Option<String>,
    /// Drawn copper's anchor for a path's first point; `null` clears it.
    #[serde(default, deserialize_with = "some_or_null")]
    pub start: Option<Option<Anchor>>,
    /// Drawn copper's anchor for a path's last point; `null` clears it.
    #[serde(default, deserialize_with = "some_or_null")]
    pub end: Option<Option<Anchor>>,
    /// A via's.
    pub position: Option<Point<String>>,
    /// A via's.
    pub drill: Option<String>,
    /// A via's pad.
    pub size: Option<String>,
    /// A via's first copper layer.
    pub from: Option<String>,
    /// A via's last copper layer.
    pub to: Option<String>,
    /// A zone's or a via fence's; `null` clears a via fence's.
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
    pub clearance: Option<Option<String>>,
    /// A zone's.
    pub connect: Option<ZoneConnect>,
    /// A zone's; `null` clears it.
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
    pub spoke_width: Option<Option<String>>,
    /// A zone's; `null` clears it.
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
    pub thermal_gap: Option<Option<String>>,
    /// A zone's; `null` clears it.
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
    pub min_width: Option<Option<String>>,
    /// A via fence's copper path.
    pub along: Option<NodeRef>,
    /// A via fence's.
    pub pitch: Option<String>,
    /// A via fence's.
    pub offset: Option<String>,
    /// A via fence's.
    pub rows: Option<FenceRows>,
    /// A mesh's; `null` clears it.
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
    pub scale: Option<Option<String>>,
    pub enabled: Option<bool>,
    /// Replaces them all.
    pub tags: Option<Vec<String>>,
    /// Replaces the whole transform; `{}` is the identity.
    pub transform: Option<Transform<String>>,
    /// Replaces where it is placed; `null` clears it.
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<Place>))]
    pub place: Option<Option<Place>>,
    pub top_level: Option<bool>,
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<NodeRef>))]
    pub parent: Option<Option<NodeRef>>,
    /// Moves it among its siblings; a new parent without one puts it last.
    pub index: Option<usize>,
}

/// A node as clients see it, its fields in project units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeInfo {
    pub id: NodeId,
    /// Its names from the top, joined by `/`.
    pub path: String,
    pub name: String,
    #[serde(flatten)]
    pub kind: NodeKind<ExprInfo>,
    /// A disabled node, and all in it, is not in the model.
    pub enabled: bool,
    /// Its own tags, not those of the groups it is in.
    pub tags: Vec<String>,
    /// A copy node's: whether its copies have their own excitations.
    #[serde(default, skip_serializing_if = "ExcitationCopies::is_first")]
    pub excitations: ExcitationCopies,
    pub transform: Transform<ExprInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub top_level: bool,
    /// A placed or top-level node's map to its parent's frame (to the
    /// project's, top level), in project units, as placed; absent while it
    /// cannot be placed, and for other nodes, whose transform gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placed_map: Option<crate::data::transform::Affine>,
    /// The box around it and all it holds, in its own frame and project
    /// units, that its bounds anchors name; absent while a size has no
    /// constant value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds: Option<NodeBounds>,
    pub parent: Option<NodeId>,
    /// Its place among its siblings, from 0; where objects overlap, the
    /// later in the tree wins.
    pub index: usize,
    /// Its shape or profile with each stretch as its points, values only,
    /// to draw; only when it has stretches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sampled: Option<Shape<ExprInfo>>,
    /// A wire's path with each stretch as its points, values only, to
    /// draw; only when it has stretches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sampled_path: Option<Vec<Vertex<ExprInfo>>>,
}

/// A box around a node, in its own frame.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NodeBounds {
    pub min: [crate::Real; 3],
    pub max: [crate::Real; 3],
}

/// A tag of the geometry, and what has it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TagInfo {
    pub tag: String,
    /// The nodes that carry it themselves; what is in them has it too.
    pub nodes: Vec<NodeId>,
    /// The elements, excitations and outputs that carry it themselves.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<crate::data::element::ElementId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excitations: Vec<crate::data::excitation::ExcitationId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<crate::data::output::OutputId>,
}

impl TagInfo {
    pub(crate) fn new(tag: &str) -> Self {
        Self {
            tag: tag.to_owned(),
            nodes: Vec::new(),
            elements: Vec::new(),
            excitations: Vec::new(),
            outputs: Vec::new(),
        }
    }
}

/// A node whose fields use copy indices, with its fields for each copy of
/// the copy nodes it is in.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeCopies {
    pub id: NodeId,
    pub copies: Vec<NodeCopy>,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeCopy {
    /// Its index in each copy node around it, the outermost first.
    pub index: Vec<Vec<usize>>,
    #[serde(flatten)]
    pub kind: NodeKind<ExprInfo>,
    pub transform: Transform<ExprInfo>,
    /// As [`NodeInfo::sampled`], for this copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sampled: Option<Shape<ExprInfo>>,
    /// As [`NodeInfo::sampled_path`], for this copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sampled_path: Option<Vec<Vertex<ExprInfo>>>,
}

/// An array whose cells have states: each copy's state.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArrayCells {
    pub id: NodeId,
    /// Copies in state 0 are left out.
    pub absent: bool,
    pub copies: Vec<CopyState>,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CopyState {
    /// Its index along each step.
    pub index: Vec<usize>,
    pub state: u32,
}

/// A node with its children, as the tree's nested view gives it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeTree {
    #[serde(flatten)]
    pub node: NodeInfo,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "openapi", schema(no_recursion))]
    pub children: Vec<NodeTree>,
}

/// One edit of a batch: the batch applies them in order, all or none.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum GeometryEdit {
    /// Creates a node and its children.
    Create { node: Box<NodeInput> },
    /// Changes a node: renames, moves, or sets its fields.
    Update {
        node: NodeRef,
        patch: Box<NodePatch>,
    },
    /// Deletes a node; one holding others only `with_contents`, which
    /// deletes them too.
    Delete {
        node: NodeRef,
        #[serde(default)]
        with_contents: bool,
    },
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Node {
    name: String,
    #[serde(flatten)]
    kind: NodeKind<ExprField>,
    #[serde(default = "enabled")]
    enabled: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    #[serde(default, skip_serializing_if = "ExcitationCopies::is_first")]
    excitations: ExcitationCopies,
    #[serde(default, skip_serializing_if = "Transform::is_identity")]
    transform: Transform<ExprField>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<Place>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    top_level: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<NodeId>,
}

impl Entity for Node {
    const KIND: &'static str = "node";

    fn name(&self) -> &str {
        &self.name
    }
}

impl Node {
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Its kind, to change: only fields without expressions, as a
    /// board's.
    pub(crate) fn kind_mut(&mut self) -> &mut NodeKind<ExprField> {
        &mut self.kind
    }

    pub fn kind(&self) -> &NodeKind<ExprField> {
        &self.kind
    }

    pub fn material(&self) -> Option<MaterialId> {
        self.kind.material()
    }

    /// An object's shape.
    pub fn shape(&self) -> Option<&Shape<ExprField>> {
        match &self.kind {
            NodeKind::Object { shape, .. } => Some(shape),
            _ => None,
        }
    }

    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn excitations(&self) -> ExcitationCopies {
        self.excitations
    }

    pub fn transform(&self) -> &Transform<ExprField> {
        &self.transform
    }

    pub fn place(&self) -> Option<&Place> {
        self.place.as_ref()
    }

    pub fn top_level(&self) -> bool {
        self.top_level
    }

    pub fn parent(&self) -> Option<NodeId> {
        self.parent
    }

    /// An array's cells, to change in place.
    pub(crate) fn cells_mut(&mut self) -> Option<&mut Cells<ExprField>> {
        match &mut self.kind {
            NodeKind::Array { cells, .. } => cells.as_mut(),
            _ => None,
        }
    }

    fn kind_info(&self, engine: &Engine) -> NodeKind<ExprInfo> {
        field_infos(&self.kind, engine)
    }

    fn delete_fields(&self, engine: &mut Engine) -> ChangeSet {
        let mut changes = delete_fields(&self.transform, engine);
        changes.merge(delete_fields(&self.kind, engine));
        changes
    }
}

/// Checks a node's transform from a request: its axes and its fields.
pub(crate) fn check_input_transform(
    transform: &Transform<String>,
    dimension: Dimension,
) -> Result<(), ProjectError> {
    transform
        .check_axes(dimension, "transform")
        .map_err(ProjectError::DimensionMismatch)?;
    check_fields(transform)?;
    Ok(())
}

/// Checks a request's node kind: its shape's or copies' axes and fields.
fn check_input_kind(kind: &NodeKind<String>, dimension: Dimension) -> Result<(), ProjectError> {
    let invalid = ProjectError::InvalidNode;
    let mismatch = ProjectError::DimensionMismatch;
    let check_origin = |origin: &Option<Point<String>>| match origin {
        Some(origin) => check_partial_point(origin, dimension, "origin").map_err(mismatch),
        None => Ok(()),
    };
    if kind.copying_kind() {
        for (path, _, source) in kind.fields() {
            if path == "cells.states" {
                continue;
            }
            let uses = crate::expressions::engine::VariableDependencies::of_source(source)
                .is_some_and(|used| used.copies());
            if uses {
                return Err(invalid(format!(
                    "a {}'s {path} may not use $i, $j, $k or $n: they number its copies, and \
                     its copies are made from it",
                    kind.name()
                )));
            }
        }
    }
    match kind {
        NodeKind::Object { shape, .. } => {
            if matches!(shape, Shape::Extrusion { .. } | Shape::Revolve { .. }) {
                return Err(invalid(format!(
                    "an object's shape is no {}: put the profile, as a sheet, in an extrude or \
                     a revolve node",
                    shape.kind().name()
                )));
            }
            shape.check_axes(dimension)?
        }
        NodeKind::Loft { .. } if dimension != Dimension::Three => {
            return Err(ProjectError::DimensionMismatch(format!(
                "a loft rules sheets into a solid, in 3D; {} has none",
                dimension.label()
            )));
        }
        NodeKind::Loft { origin, .. } => check_origin(origin)?,
        NodeKind::Extrude { .. } | NodeKind::Revolve { .. } if dimension != Dimension::Three => {
            return Err(ProjectError::DimensionMismatch(format!(
                "a{} {} sweeps a sheet into a solid, in 3D; {} has none",
                if matches!(kind, NodeKind::Extrude { .. }) {
                    "n"
                } else {
                    ""
                },
                kind.name(),
                dimension.label()
            )));
        }
        NodeKind::Extrude { .. } => {}
        NodeKind::Revolve { origin, .. } => check_origin(origin)?,
        NodeKind::Offset { .. } => {}
        NodeKind::Shell { open, .. } => {
            for (k, name) in open.iter().enumerate() {
                if name.trim().is_empty() || open[..k].iter().any(|n| n.trim() == name.trim()) {
                    return Err(invalid(format!(
                        "open[{k}]: '{name}' is empty or named twice; open names faces of the                          shell's child, as z_max or end"
                    )));
                }
            }
        }
        NodeKind::Array { steps, cells } => {
            if let Some(cells) = cells
                && cells.mask.is_some() == cells.states.is_some()
            {
                return Err(invalid(
                    "an array's cells take a mask or states, one of the two".to_owned(),
                ));
            }
            if steps.is_empty() || steps.len() > dimension.axes().len() {
                return Err(invalid(format!(
                    "an array takes one to {} steps in a {} project",
                    dimension.axes().len(),
                    dimension.label()
                )));
            }
            for (k, step) in steps.iter().enumerate() {
                check_partial_point(&step.step, dimension, &format!("steps[{k}].step"))
                    .map_err(mismatch)?;
            }
        }
        NodeKind::Mirror { axis, origin } => {
            check_copy_axis("mirror", *axis, false, dimension).map_err(mismatch)?;
            check_origin(origin)?;
        }
        NodeKind::Polar { axis, origin, .. } | NodeKind::Symmetric { axis, origin, .. } => {
            check_copy_axis(kind.name(), axis.unwrap_or(Axis::Y), true, dimension)
                .map_err(mismatch)?;
            check_origin(origin)?;
        }
        NodeKind::Sheet { axis, profile, .. } => check_sheet(*axis, profile, dimension)?,
        NodeKind::Copper { shape, .. } if dimension == Dimension::Three => {
            check_sheet(Axis::Z, shape, dimension)?
        }
        NodeKind::Board {
            outline: Some(outline),
            ..
        } if dimension == Dimension::Three => check_sheet(Axis::Z, outline, dimension)?,
        NodeKind::Wire { path, straight, .. } => check_wire(path, *straight, dimension)?,
        NodeKind::Board { .. }
        | NodeKind::Mesh { .. }
        | NodeKind::BoardLayer { .. }
        | NodeKind::Copper { .. }
        | NodeKind::Via { .. }
        | NodeKind::Zone { .. }
        | NodeKind::ViaFence { .. }
            if dimension != Dimension::Three =>
        {
            return Err(ProjectError::DimensionMismatch(format!(
                "{}s need a 3D project; {} has none",
                kind.name(),
                dimension.label()
            )));
        }
        NodeKind::Boolean { bevels, .. } if !bevels.is_empty() => {
            if dimension != Dimension::Three {
                return Err(ProjectError::DimensionMismatch(format!(
                    "a boolean's bevels round edges of solids, in 3D; {} has none",
                    dimension.label()
                )));
            }
            for (k, bevel) in bevels.iter().enumerate() {
                bevel
                    .check()
                    .map_err(|reason| invalid(format!("bevels[{k}]: {reason}")))?;
            }
        }
        NodeKind::Group
        | NodeKind::Boolean { .. }
        | NodeKind::Board { .. }
        | NodeKind::BoardLayer { .. }
        | NodeKind::BoardNet { .. }
        | NodeKind::BoardVias
        | NodeKind::BoardParts
        | NodeKind::BoardPart { .. }
        | NodeKind::Copper { .. }
        | NodeKind::Via { .. }
        | NodeKind::Mesh { .. } => {}
        NodeKind::Zone {
            outline,
            connect,
            spoke_width,
            ..
        } => {
            if let Some(outline) = outline {
                check_sheet(Axis::Z, outline, dimension)?;
            }
            if *connect == ZoneConnect::Thermal && spoke_width.is_none() {
                return Err(invalid(
                    "a zone that joins by thermal spokes needs their spoke_width".to_owned(),
                ));
            }
        }
        NodeKind::ViaFence { from, to, .. } => {
            if from == to {
                return Err(invalid(
                    "a via fence's vias go from one copper layer to another".to_owned(),
                ));
            }
        }
    }
    check_fields(kind)?;
    Ok(())
}

/// Checks a sheet's axis and profile: a plane shape in the plane across
/// the axis in 3D, a box along the plane's other axis in 2D.
fn check_sheet(
    axis: Axis,
    profile: &Shape<String>,
    dimension: Dimension,
) -> Result<(), ProjectError> {
    let mismatch = ProjectError::DimensionMismatch;
    match dimension {
        Dimension::Three => {
            if profile.kind().is_solid() {
                return Err(ProjectError::InvalidShape(format!(
                    "a sheet's profile is a plane shape, not a {}",
                    profile.kind().name()
                )));
            }
            profile.check_profile_axes(
                crate::data::object::profile_axes(axis),
                "a sheet across",
                axis,
            )
        }
        Dimension::Two => {
            let along = match axis {
                Axis::X => Axis::Z,
                Axis::Z => Axis::X,
                Axis::Y => {
                    return Err(mismatch(
                        "a 2D sheet lies across x or z: one across y would fill the plane".into(),
                    ));
                }
            };
            let Shape::Box { min, max, bevels } = profile else {
                return Err(ProjectError::InvalidShape(format!(
                    "a 2D sheet's profile is a box along {}, its segment",
                    along.name()
                )));
            };
            if !bevels.is_empty() {
                return Err(ProjectError::InvalidShape(
                    "a 2D sheet's profile takes no bevels".into(),
                ));
            }
            for (point, what) in [(min, "min"), (max, "max")] {
                let only = Axis::ALL
                    .iter()
                    .all(|&each| point.get(each).is_some() == (each == along));
                if !only || point.anchor.is_some() {
                    return Err(mismatch(format!(
                        "a 2D sheet's profile.{what} gives {} alone",
                        along.name()
                    )));
                }
            }
            Ok(())
        }
        Dimension::One => Err(mismatch("1D projects have no sheets".into())),
    }
}

/// Checks a wire's path: 3D only, two points or more, each with x, y and z.
fn check_wire(
    path: &[Vertex<String>],
    straight: bool,
    dimension: Dimension,
) -> Result<(), ProjectError> {
    if dimension != Dimension::Three {
        return Err(ProjectError::DimensionMismatch(format!(
            "wires need a 3D project; {} has none",
            dimension.label()
        )));
    }
    let count: usize = path.iter().map(Vertex::samples).sum();
    if count < 2 {
        return Err(ProjectError::InvalidNode(
            "a wire's path takes two points or more".into(),
        ));
    }
    for (k, point) in path.iter().enumerate() {
        let what = format!("path[{k}]");
        if point.through.is_some() || point.fillet.is_some() || point.chamfer.is_some() {
            return Err(ProjectError::InvalidNode(format!(
                "{what}: a wire's points take no through, fillet or chamfer"
            )));
        }
        if point.u.is_some() && !straight {
            return Err(ProjectError::InvalidNode(format!(
                "{what} is a stretch, which only a straight wire takes: a wire along the \
                 axes would turn it into a staircase"
            )));
        }
        point.check(&what, crate::data::object::Points::Wire, &|point, what| {
            point.check_axes(dimension, what)
        })?;
    }
    Ok(())
}

/// The project's geometry nodes. Material references are checked by the
/// project, which owns both collections.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Nodes {
    pub(crate) items: Collection<NodeId, Node>,
}

#[cfg(feature = "openapi")]
crate::data::collection::collection_schema!(Nodes, Node);

impl Nodes {
    pub(crate) fn get_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.items.get_mut(id)
    }

    pub fn get(&self, id: NodeId) -> Option<&Node> {
        self.items.get(id)
    }

    pub fn contains(&self, id: NodeId) -> bool {
        self.items.contains(id)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Every node, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (NodeId, &Node)> {
        self.items.iter()
    }

    pub fn ids(&self) -> Vec<NodeId> {
        self.items.ids()
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.get(id).and_then(Node::parent)
    }

    /// `id` and the nodes it is in, innermost first. Stops at a missing
    /// node or a cycle, which loading and edits rule out.
    /// The nodes of `tag`: those that carry it, and all in them.
    pub fn tagged(&self, tag: &str) -> Vec<NodeId> {
        self.ids()
            .into_iter()
            .filter(|&id| {
                self.ancestors(Some(id)).iter().any(|&id| {
                    self.get(id)
                        .is_some_and(|node| node.tags.iter().any(|own| own == tag))
                })
            })
            .collect()
    }

    /// Sets whether the nodes that carry `tag` themselves are enabled;
    /// those it changed.
    pub(crate) fn set_enabled(&mut self, tag: &str, enabled: bool) -> Vec<NodeId> {
        let mut changed = Vec::new();
        for id in self.ids() {
            let node = self.items.get_mut(id).expect("listed");
            if node.enabled != enabled && node.tags.iter().any(|own| own == tag) {
                node.enabled = enabled;
                changed.push(id);
            }
        }
        changed
    }

    pub fn ancestors(&self, id: Option<NodeId>) -> Vec<NodeId> {
        let mut chain = Vec::new();
        let mut next = id;
        while let Some(id) = next {
            if chain.contains(&id) || !self.contains(id) {
                break;
            }
            chain.push(id);
            next = self.parent(id);
        }
        chain
    }

    /// Whether `id` (none: the top) and every node it is in are enabled.
    pub fn enabled(&self, id: Option<NodeId>) -> bool {
        self.ancestors(id)
            .into_iter()
            .all(|id| self.get(id).is_some_and(Node::enabled))
    }

    /// The innermost boolean `id` is inside, itself excluded.
    pub fn boolean_around(&self, id: NodeId) -> Option<NodeId> {
        self.ancestors(self.parent(id)).into_iter().find(|&outer| {
            self.get(outer)
                .is_some_and(|node| matches!(node.kind, NodeKind::Boolean { .. }))
        })
    }

    /// The node's names from the top, joined by `/`.
    pub fn path(&self, id: NodeId) -> String {
        let mut names: Vec<&str> = self
            .ancestors(Some(id))
            .into_iter()
            .filter_map(|id| self.get(id).map(Node::name))
            .collect();
        names.reverse();
        names.join(&PATH_SEPARATOR.to_string())
    }

    /// The node `reference` names.
    pub fn resolve(&self, reference: &NodeRef) -> Result<NodeId, ProjectError> {
        match reference {
            NodeRef::Id(id) if self.contains(*id) => Ok(*id),
            NodeRef::Id(id) => Err(ProjectError::UnknownNode(NodeRef::Id(*id))),
            NodeRef::Path(path) => {
                let mut parent = None;
                for name in path.split(PATH_SEPARATOR).map(str::trim) {
                    parent = Some(
                        self.iter()
                            .find(|(_, node)| node.parent == parent && node.name == name)
                            .map(|(id, _)| id)
                            .ok_or_else(|| ProjectError::UnknownNode(reference.clone()))?,
                    );
                }
                parent.ok_or_else(|| ProjectError::UnknownNode(reference.clone()))
            }
        }
    }

    /// The parent a reference names, checked to hold nodes and, for node
    /// `id`, not to be inside it.
    pub(crate) fn check_parent(
        &self,
        id: Option<NodeId>,
        parent: Option<&NodeRef>,
    ) -> Result<Option<NodeId>, ProjectError> {
        let Some(parent) = parent else {
            return Ok(None);
        };
        let parent = self.resolve(parent)?;
        let node = self.get(parent).expect("resolved");
        if !node.kind.holds_nodes() {
            return Err(ProjectError::InvalidNode(format!(
                "'{}' is an object and holds no nodes; put them in a group or a boolean",
                self.path(parent)
            )));
        }
        if let Some(id) = id
            && self.ancestors(Some(parent)).contains(&id)
        {
            return Err(ProjectError::InvalidNode(format!(
                "'{}' cannot be put in itself or in a node inside it",
                self.path(id)
            )));
        }
        Ok(Some(parent))
    }

    /// Checks a name among the children of `parent`, `except` itself when
    /// renaming or moving, and returns it trimmed.
    pub(crate) fn check_name(
        &self,
        name: &str,
        parent: Option<NodeId>,
        except: Option<NodeId>,
    ) -> Result<String, ProjectError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(ProjectError::EmptyEntityName("node"));
        }
        if name.contains(PATH_SEPARATOR) {
            return Err(ProjectError::InvalidNode(format!(
                "node name '{name}' contains '{PATH_SEPARATOR}', which separates the names of a \
                 path"
            )));
        }
        let taken = self
            .iter()
            .any(|(id, node)| Some(id) != except && node.parent == parent && node.name == name);
        if taken {
            return Err(ProjectError::InvalidNode(match parent {
                Some(parent) => format!(
                    "'{}' already holds a node named '{name}'",
                    self.path(parent)
                ),
                None => format!("a node at the top is already named '{name}'"),
            }));
        }
        Ok(name.to_owned())
    }

    pub fn info(&self, id: NodeId, engine: &Engine, index: usize) -> Option<NodeInfo> {
        let node = self.get(id)?;
        Some(NodeInfo {
            id,
            path: self.path(id),
            name: node.name.clone(),
            kind: node.kind_info(engine),
            enabled: node.enabled,
            tags: node.tags.clone(),
            excitations: node.excitations,
            transform: field_infos(&node.transform, engine),
            place: node.place.clone(),
            top_level: node.top_level,
            placed_map: None,
            bounds: None,
            parent: node.parent,
            index,
            sampled: crate::data::stretches::sampled_info(
                &node.kind,
                engine,
                crate::expressions::CopyIndex::ZERO,
            ),
            sampled_path: crate::data::stretches::sampled_path_info(
                &node.kind,
                engine,
                crate::expressions::CopyIndex::ZERO,
            ),
        })
    }

    /// The nodes whose own fields use copy indices, each with its fields
    /// for every copy it is in; none while a copy node around has no copies.
    /// The arrays whose cells have states, each copy's, in their own
    /// frame; arrays whose copies or states have no value are left out.
    pub fn cell_states(
        &self,
        engine: &Engine,
        masks: &crate::data::mask::Masks,
    ) -> Vec<ArrayCells> {
        self.iter()
            .filter_map(|(id, node)| {
                let NodeKind::Array {
                    cells: Some(cells), ..
                } = &node.kind
                else {
                    return None;
                };
                let values = field_values(&node.kind, engine, |_| 1.0);
                let maps = values.copying()??.maps().ok()?;
                let indices: Vec<&[usize]> =
                    maps.iter().map(|(index, _)| index.as_slice()).collect();
                let states = crate::data::copies::cell_states(Some(cells), &indices, engine, masks)
                    .ok()??;
                Some(ArrayCells {
                    id,
                    absent: cells.absent,
                    copies: indices
                        .iter()
                        .zip(states)
                        .map(|(index, state)| CopyState {
                            index: index.to_vec(),
                            state,
                        })
                        .collect(),
                })
            })
            .collect()
    }

    pub fn graded_copies(
        &self,
        engine: &Engine,
        masks: &crate::data::mask::Masks,
    ) -> Vec<NodeCopies> {
        let mut graded = Vec::new();
        for (id, node) in self.iter() {
            // An array's states use its own indices, for its own copies.
            let mut used = match &node.kind {
                NodeKind::Array { steps, .. } => {
                    steps.iter().map(|step| copy_variables(step, engine)).fold(
                        crate::expressions::engine::VariableDependencies::NONE,
                        |mut a, b| {
                            a.merge_copies(b);
                            a
                        },
                    )
                }
                kind => copy_variables(kind, engine),
            };
            let own = copy_variables(&node.transform, engine);
            used.i |= own.i;
            used.j |= own.j;
            used.k |= own.k;
            used.n |= own.n;
            used.m |= own.m;
            if !used.copies() {
                continue;
            }
            let mut around: Vec<NodeId> = self
                .ancestors(node.parent)
                .into_iter()
                .filter(|&outer| self.get(outer).is_some_and(|n| n.kind.copying_kind()))
                .collect();
            around.reverse();
            let mut places = vec![(Vec::<Vec<usize>>::new(), Binding::default())];
            for outer in around {
                let kind = &self.get(outer).expect("an ancestor").kind;
                let values = field_values(kind, engine, |_| 1.0);
                let Some(Some(maps)) = values.copying().map(|copying| copying.map(|c| c.maps()))
                else {
                    places.clear();
                    break;
                };
                let Ok(maps) = maps else {
                    places.clear();
                    break;
                };
                let array = matches!(kind, NodeKind::Array { .. });
                let cells = match kind {
                    NodeKind::Array { cells, .. } => cells.as_ref(),
                    _ => None,
                };
                let indices: Vec<&[usize]> =
                    maps.iter().map(|(index, _)| index.as_slice()).collect();
                let Ok(states) = crate::data::copies::cell_states(cells, &indices, engine, masks)
                else {
                    places.clear();
                    break;
                };
                let absent = cells.is_some_and(|cells| cells.absent);
                let copies: Vec<(Vec<usize>, u32)> = maps
                    .iter()
                    .enumerate()
                    .map(|(n, (copy, _))| (copy.clone(), states.as_ref().map_or(0, |s| s[n])))
                    .filter(|&(_, state)| !(absent && state == 0))
                    .collect();
                places = places
                    .into_iter()
                    .flat_map(|(index, binding)| {
                        copies.iter().map(move |(copy, state)| {
                            let mut index = index.clone();
                            index.push(copy.clone());
                            (index, binding.inside(outer, array, copy, *state))
                        })
                    })
                    .collect();
            }
            if places.is_empty() {
                continue;
            }
            graded.push(NodeCopies {
                id,
                copies: places
                    .into_iter()
                    .map(|(index, binding)| NodeCopy {
                        index,
                        kind: field_infos_at(&node.kind, engine, binding.copy),
                        transform: field_infos_at(&node.transform, engine, binding.copy),
                        sampled: crate::data::stretches::sampled_info(
                            &node.kind,
                            engine,
                            binding.copy,
                        ),
                        sampled_path: crate::data::stretches::sampled_path_info(
                            &node.kind,
                            engine,
                            binding.copy,
                        ),
                    })
                    .collect(),
            });
        }
        graded
    }

    /// The nodes inside `id`, by path.
    pub fn children(&self, id: NodeId) -> Vec<String> {
        self.iter()
            .filter(|(_, node)| node.parent == Some(id))
            .map(|(child, _)| format!("'{}'", self.path(child)))
            .collect()
    }

    /// The arrays whose cells read mask `name`, as `array 'path'`.
    pub fn using_mask(&self, name: &str) -> Vec<String> {
        self.iter()
            .filter(|(_, node)| node.kind.mask() == Some(name))
            .map(|(id, _)| format!("array '{}'", self.path(id)))
            .collect()
    }

    /// Arrays reading mask `old` read `new` instead.
    pub(crate) fn rename_mask(&mut self, old: &str, new: &str) {
        for id in self.items.ids() {
            let node = self.items.get_mut(id).expect("listed node");
            if let NodeKind::Array {
                cells: Some(Cells {
                    mask: Some(mask), ..
                }),
                ..
            } = &mut node.kind
                && mask == old
            {
                *mask = new.to_owned();
            }
        }
    }

    /// The nodes filled with `material`, as `object 'path'`, in id order.
    pub fn using_material(&self, material: MaterialId) -> Vec<String> {
        self.iter()
            .filter(|(_, node)| node.kind.materials().contains(&material))
            .map(|(id, node)| format!("{} '{}'", node.kind.name(), self.path(id)))
            .collect()
    }

    /// Creates one node in `parent`, already resolved and checked.
    pub(crate) fn create(
        &mut self,
        input: NodeInput,
        parent: Option<NodeId>,
        dimension: Dimension,
        engine: &mut Engine,
    ) -> Result<(NodeId, ChangeSet), ProjectError> {
        let name = self.check_name(&input.name, parent, None)?;
        check_input_kind(&input.kind, dimension)?;
        check_input_transform(&input.transform, dimension)?;
        if !input.excitations.is_first() && !input.kind.copying_kind() {
            return Err(ProjectError::InvalidNode(format!(
                "a {} has no excitations to copy; only array, mirror, polar and symmetric \
                 nodes do",
                input.kind.name()
            )));
        }
        let tags = check_tags(input.tags)?;
        let (kind, mut changes) = create_fields(input.kind, engine)?;
        let (transform, transform_changes) = create_fields(input.transform, engine)?;
        changes.merge(transform_changes);
        let id = self.items.push(Node {
            name,
            kind,
            enabled: input.enabled,
            tags,
            excitations: input.excitations,
            transform,
            place: input.place,
            top_level: input.top_level,
            parent,
        });
        Ok((id, changes))
    }

    /// Applies a patch whose parent is resolved and checked, all of it or
    /// nothing.
    pub(crate) fn update(
        &mut self,
        id: NodeId,
        patch: NodePatch,
        parent: Option<Option<NodeId>>,
        dimension: Dimension,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        let node = self.get(id).ok_or(ProjectError::NodeNotFound(id))?;
        let kind = node.kind.name();
        let new_parent = parent.unwrap_or(node.parent);
        let name = match (&patch.name, parent) {
            (Some(name), _) => Some(self.check_name(name, new_parent, Some(id))?),
            (None, Some(_)) => Some(self.check_name(&node.name.clone(), new_parent, Some(id))?),
            (None, None) => None,
        };
        let tags = patch.tags.clone().map(check_tags).transpose()?;
        let refuse = |field: &str| {
            Err(ProjectError::InvalidNode(format!(
                "a {kind} has no {field}"
            )))
        };
        let is = |kinds: &[&str]| kinds.contains(&kind);
        for (given, field, kinds) in [
            (
                patch.material.is_some(),
                "material",
                &[
                    "object",
                    "boolean",
                    "extrude",
                    "revolve",
                    "loft",
                    "offset",
                    "shell",
                    "sheet",
                    "wire",
                    "mesh",
                    "board_layer",
                ][..],
            ),
            (patch.shape.is_some(), "shape", &["object", "copper"]),
            (patch.outline.is_some(), "outline", &["board", "zone"]),
            (patch.copper.is_some(), "copper", &["board_layer"]),
            (patch.net.is_some(), "net", &["board_net"]),
            (patch.footprint.is_some(), "footprint", &["board_part"]),
            (patch.start.is_some(), "start", &["copper"]),
            (patch.end.is_some(), "end", &["copper"]),
            (patch.position.is_some(), "position", &["via"]),
            (patch.drill.is_some(), "drill", &["via", "via_fence"]),
            (patch.size.is_some(), "size", &["via", "via_fence"]),
            (patch.from.is_some(), "from", &["via", "via_fence"]),
            (patch.to.is_some(), "to", &["via", "via_fence"]),
            (
                patch.clearance.is_some(),
                "clearance",
                &["board", "zone", "via_fence"],
            ),
            (patch.connect.is_some(), "connect", &["zone"]),
            (patch.spoke_width.is_some(), "spoke_width", &["zone"]),
            (patch.thermal_gap.is_some(), "thermal_gap", &["zone"]),
            (patch.min_width.is_some(), "min_width", &["zone"]),
            (patch.along.is_some(), "along", &["via_fence"]),
            (patch.pitch.is_some(), "pitch", &["via_fence"]),
            (patch.offset.is_some(), "offset", &["via_fence"]),
            (patch.rows.is_some(), "rows", &["via_fence"]),
            (patch.operation.is_some(), "operation", &["boolean"]),
            (patch.bevels.is_some(), "bevels", &["boolean"]),
            (patch.steps.is_some(), "steps", &["array"]),
            (
                patch.axis.is_some(),
                "axis",
                &["mirror", "polar", "symmetric", "revolve", "sheet"],
            ),
            (patch.height.is_some(), "height", &["extrude"]),
            (patch.distance.is_some(), "distance", &["offset"]),
            (patch.side.is_some(), "side", &["shell"]),
            (patch.open.is_some(), "open", &["shell"]),
            (patch.taper.is_some(), "taper", &["extrude"]),
            (patch.start_angle.is_some(), "start_angle", &["revolve"]),
            (patch.twist.is_some(), "twist", &["loft"]),
            (patch.end_angle.is_some(), "end_angle", &["revolve"]),
            (patch.at.is_some(), "at", &["sheet"]),
            (patch.profile.is_some(), "profile", &["sheet"]),
            (
                patch.thickness.is_some(),
                "thickness",
                &["sheet", "shell", "board_layer"],
            ),
            (patch.path.is_some(), "path", &["wire"]),
            (patch.radius.is_some(), "radius", &["wire"]),
            (patch.scale.is_some(), "scale", &["mesh"]),
            (
                patch.origin.is_some(),
                "origin",
                &["mirror", "polar", "symmetric", "revolve", "loft"],
            ),
            (patch.count.is_some(), "count", &["polar"]),
            (patch.group.is_some(), "group", &["symmetric"]),
            (
                patch.excitations.is_some(),
                "excitations",
                &["array", "mirror", "polar", "symmetric"],
            ),
        ] {
            if given && !is(kinds) {
                return refuse(field);
            }
        }
        // Copper's plane shape is checked with its kind's fields below.
        if let Some(shape) = &patch.shape
            && matches!(node.kind, NodeKind::Object { .. })
        {
            shape.check_axes(dimension)?;
            check_fields(shape)?;
        }
        // A copy node's fields, as sources with the patch applied.
        let conductor = node.kind.conductor();
        let sheet = matches!(node.kind, NodeKind::Sheet { .. });
        if conductor && !sheet && patch.material == Some(None) {
            return refuse("empty material: it is a conductor");
        }
        if matches!(
            node.kind,
            NodeKind::Mesh { .. } | NodeKind::BoardLayer { .. }
        ) && patch.material == Some(None)
        {
            return refuse("empty material: it fills one");
        }
        if matches!(node.kind, NodeKind::Board { .. }) && patch.outline == Some(None) {
            return refuse("empty outline: a drawn board has one");
        }
        if matches!(node.kind, NodeKind::Zone { .. }) && patch.clearance == Some(None) {
            return refuse("empty clearance: a zone keeps one");
        }
        if node.kind.wraps() && patch.thickness == Some(None) {
            return refuse("empty thickness: a shell's wall has one");
        }
        let copying = (node.kind.copies()
            || conductor
            || matches!(
                node.kind,
                NodeKind::Mesh { .. }
                    | NodeKind::Board { .. }
                    | NodeKind::BoardLayer { .. }
                    | NodeKind::BoardNet { .. }
                    | NodeKind::BoardPart { .. }
                    | NodeKind::Copper { .. }
                    | NodeKind::Via { .. }
                    | NodeKind::Zone { .. }
                    | NodeKind::ViaFence { .. }
            )
            || node.kind.sweeps()
            || matches!(node.kind, NodeKind::Loft { .. })
            || node.kind.wraps()
            || matches!(node.kind, NodeKind::Boolean { .. }) && patch.bevels.is_some())
        .then(|| {
            let mut source: NodeKind<String> =
                field_infos(&node.kind, engine).map(&mut |_, info| info.expression);
            match &mut source {
                NodeKind::Array { steps, cells } => {
                    if let Some(new) = patch.steps.clone() {
                        *steps = new;
                    }
                    if let Some(new) = patch.cells.clone() {
                        *cells = new;
                    }
                }
                NodeKind::Mirror { axis, origin } => {
                    if let Some(new) = patch.axis {
                        *axis = new;
                    }
                    if let Some(new) = patch.origin.clone() {
                        *origin = new;
                    }
                }
                NodeKind::Polar {
                    axis,
                    origin,
                    count,
                } => {
                    if let Some(new) = patch.axis {
                        *axis = Some(new);
                    }
                    if let Some(new) = patch.origin.clone() {
                        *origin = new;
                    }
                    if let Some(new) = patch.count.clone() {
                        *count = new;
                    }
                }
                NodeKind::Symmetric {
                    group,
                    axis,
                    origin,
                } => {
                    if let Some(new) = patch.axis {
                        *axis = Some(new);
                    }
                    if let Some(new) = patch.origin.clone() {
                        *origin = new;
                    }
                    if let Some(new) = patch.group {
                        *group = new;
                    }
                }
                NodeKind::Sheet {
                    axis,
                    at,
                    material,
                    profile,
                    thickness,
                } => {
                    if let Some(new) = patch.axis {
                        *axis = new;
                    }
                    if let Some(new) = patch.at.clone() {
                        *at = new;
                    }
                    if let Some(new) = patch.material {
                        *material = new;
                    }
                    if let Some(new) = patch.profile.clone() {
                        *profile = new;
                    }
                    if let Some(new) = patch.thickness.clone() {
                        *thickness = new;
                    }
                }
                NodeKind::Wire {
                    material,
                    path,
                    radius,
                    straight,
                } => {
                    if let Some(new) = patch.straight {
                        *straight = new;
                    }
                    if let Some(Some(new)) = patch.material {
                        *material = new;
                    }
                    if let Some(new) = patch.path.clone() {
                        *path = new;
                    }
                    if let Some(new) = patch.radius.clone() {
                        *radius = new;
                    }
                }
                NodeKind::Boolean { bevels, .. } => {
                    if let Some(new) = patch.bevels.clone() {
                        *bevels = new;
                    }
                }
                NodeKind::Extrude {
                    material,
                    height,
                    taper,
                } => {
                    if let Some(new) = patch.material {
                        *material = new;
                    }
                    if let Some(new) = patch.height.clone() {
                        *height = new;
                    }
                    if let Some(new) = patch.taper.clone() {
                        *taper = new;
                    }
                }
                NodeKind::Revolve {
                    material,
                    axis,
                    origin,
                    start_angle,
                    end_angle,
                } => {
                    if let Some(new) = patch.material {
                        *material = new;
                    }
                    if let Some(new) = patch.axis {
                        *axis = new;
                    }
                    if let Some(new) = patch.origin.clone() {
                        *origin = new;
                    }
                    if let Some(new) = patch.start_angle.clone() {
                        *start_angle = new;
                    }
                    if let Some(new) = patch.end_angle.clone() {
                        *end_angle = new;
                    }
                }
                NodeKind::Loft {
                    material,
                    twist,
                    origin,
                } => {
                    if let Some(new) = patch.material {
                        *material = new;
                    }
                    if let Some(new) = patch.twist.clone() {
                        *twist = new;
                    }
                    if let Some(new) = patch.origin.clone() {
                        *origin = new;
                    }
                }
                NodeKind::Offset { material, distance } => {
                    if let Some(new) = patch.material {
                        *material = new;
                    }
                    if let Some(new) = patch.distance.clone() {
                        *distance = new;
                    }
                }
                NodeKind::Shell {
                    material,
                    thickness,
                    side,
                    open,
                } => {
                    if let Some(new) = patch.material {
                        *material = new;
                    }
                    if let Some(Some(new)) = patch.thickness.clone() {
                        *thickness = new;
                    }
                    if let Some(new) = patch.side {
                        *side = new;
                    }
                    if let Some(new) = patch.open.clone() {
                        *open = new;
                    }
                }
                NodeKind::Mesh {
                    material, scale, ..
                } => {
                    if let Some(Some(new)) = patch.material {
                        *material = new;
                    }
                    if let Some(new) = patch.scale.clone() {
                        *scale = new;
                    }
                }
                NodeKind::BoardLayer {
                    material,
                    thickness,
                    copper,
                } => {
                    if let Some(Some(new)) = patch.material {
                        *material = new;
                    }
                    if let Some(new) = patch.thickness.clone() {
                        *thickness = new;
                    }
                    if let Some(new) = patch.copper {
                        *copper = new;
                    }
                }
                NodeKind::Board {
                    outline, clearance, ..
                } => {
                    if let Some(new) = patch.clearance.clone() {
                        *clearance = new;
                    }
                    if let Some(Some(new)) = patch.outline.clone() {
                        *outline = Some(new);
                    }
                }
                NodeKind::Zone {
                    outline,
                    clearance,
                    connect,
                    spoke_width,
                    thermal_gap,
                    min_width,
                } => {
                    if let Some(new) = patch.outline.clone() {
                        *outline = new;
                    }
                    if let Some(Some(new)) = patch.clearance.clone() {
                        *clearance = new;
                    }
                    if let Some(new) = patch.connect {
                        *connect = new;
                    }
                    if let Some(new) = patch.spoke_width.clone() {
                        *spoke_width = new;
                    }
                    if let Some(new) = patch.thermal_gap.clone() {
                        *thermal_gap = new;
                    }
                    if let Some(new) = patch.min_width.clone() {
                        *min_width = new;
                    }
                }
                NodeKind::ViaFence {
                    along,
                    pitch,
                    offset,
                    rows,
                    drill,
                    size,
                    from,
                    to,
                    clearance,
                } => {
                    if let Some(new) = patch.along.clone() {
                        *along = new;
                    }
                    if let Some(new) = patch.pitch.clone() {
                        *pitch = new;
                    }
                    if let Some(new) = patch.offset.clone() {
                        *offset = new;
                    }
                    if let Some(new) = patch.rows {
                        *rows = new;
                    }
                    if let Some(new) = patch.drill.clone() {
                        *drill = new;
                    }
                    if let Some(new) = patch.size.clone() {
                        *size = new;
                    }
                    if let Some(new) = patch.from.clone() {
                        *from = new;
                    }
                    if let Some(new) = patch.to.clone() {
                        *to = new;
                    }
                    if let Some(new) = patch.clearance.clone() {
                        *clearance = new;
                    }
                }
                NodeKind::BoardNet { net } => {
                    if let Some(new) = patch.net.clone() {
                        *net = new;
                    }
                }
                NodeKind::BoardPart { footprint } => {
                    if let Some(new) = patch.footprint.clone() {
                        *footprint = Some(new);
                    }
                }
                NodeKind::Copper { shape, start, end } => {
                    if let Some(new) = patch.shape.clone() {
                        *shape = new;
                    }
                    if let Some(new) = patch.start.clone() {
                        *start = new;
                    }
                    if let Some(new) = patch.end.clone() {
                        *end = new;
                    }
                }
                NodeKind::Via {
                    position,
                    drill,
                    size,
                    from,
                    to,
                } => {
                    if let Some(new) = patch.position.clone() {
                        *position = new;
                    }
                    if let Some(new) = patch.drill.clone() {
                        *drill = new;
                    }
                    if let Some(new) = patch.size.clone() {
                        *size = new;
                    }
                    if let Some(new) = patch.from.clone() {
                        *from = new;
                    }
                    if let Some(new) = patch.to.clone() {
                        *to = new;
                    }
                }
                _ => {}
            }
            source
        });
        if let Some(source) = &copying {
            check_input_kind(source, dimension)?;
        }
        if let Some(transform) = &patch.transform {
            check_input_transform(transform, dimension)?;
        }

        let node = self.items.get_mut(id).expect("checked");
        if let Some(name) = name {
            node.name = name;
        }
        if let Some(enabled) = patch.enabled {
            node.enabled = enabled;
        }
        if let Some(tags) = tags {
            node.tags = tags;
        }
        if let Some(excitations) = patch.excitations {
            node.excitations = excitations;
        }
        if let Some(place) = patch.place {
            node.place = place;
        }
        if let Some(top_level) = patch.top_level {
            node.top_level = top_level;
        }
        if let Some(parent) = parent {
            node.parent = parent;
        }
        let mut changes = ChangeSet::default();
        if let Some(source) = copying {
            changes.merge(replace_fields(&mut node.kind, source, engine)?);
        }
        match &mut node.kind {
            NodeKind::Object { material, shape } => {
                if let Some(new) = patch.material {
                    *material = new;
                }
                if let Some(new) = patch.shape {
                    changes.merge(replace_fields(shape, new, engine)?);
                }
            }
            NodeKind::Boolean {
                operation,
                material,
                ..
            } => {
                if let Some(new) = patch.material {
                    *material = new;
                }
                if let Some(new) = patch.operation {
                    *operation = new;
                }
            }
            _ => {}
        }
        if let Some(transform) = patch.transform {
            changes.merge(replace_fields(&mut node.transform, transform, engine)?);
        }
        Ok(changes)
    }

    /// Replaces a wire by an object of a tube of the same points, radius
    /// and material, keeping its id, name, place, transform and tags. A
    /// wire along the axes gets its staircase corners as points, written
    /// from its points' coordinates.
    pub(crate) fn wire_to_tube(
        &mut self,
        id: NodeId,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        let path_name = self.path(id);
        let node = self.get(id).ok_or(ProjectError::NodeNotFound(id))?;
        let NodeKind::Wire {
            material,
            path,
            radius,
            straight,
        } = field_infos(&node.kind, engine)
        else {
            return Err(ProjectError::InvalidNode(format!(
                "'{path_name}' is a {}, not a wire",
                node.kind.name()
            )));
        };
        let text = |info: &ExprInfo| info.expression.clone();
        let source = |vertex: &Vertex<ExprInfo>| Vertex {
            x: vertex.x.as_ref().map(text),
            y: vertex.y.as_ref().map(text),
            z: vertex.z.as_ref().map(text),
            through: None,
            fillet: None,
            chamfer: None,
            u: vertex.u.as_ref().map(|u| crate::data::object::Stretch {
                from: u.from.as_ref().map(text),
                to: u.to.as_ref().map(text),
                segments: u.segments,
            }),
        };
        let mut points: Vec<Vertex<String>> = Vec::new();
        if straight {
            points.extend(path.iter().map(source));
        } else {
            let value = |info: &Option<ExprInfo>, axis: &str, k: usize| match info
                .as_ref()
                .map(|info| &info.value)
            {
                Some(
                    ExpressionValue::Value { value }
                    | ExpressionValue::Varying { preview: value, .. },
                ) => Ok(*value),
                _ => Err(ProjectError::InvalidNode(format!(
                    "'{path_name}': path[{k}].{axis} has no value, which the staircase \
                     corners need"
                ))),
            };
            let mut last: Option<([crate::Real; 3], Vertex<String>)> = None;
            for (k, vertex) in path.iter().enumerate() {
                let at = [
                    value(&vertex.x, "x", k)?,
                    value(&vertex.y, "y", k)?,
                    value(&vertex.z, "z", k)?,
                ];
                let here = source(vertex);
                if let Some((from, before)) = &last {
                    // Along x, then y, then z: each corner only where the
                    // wire turns there.
                    let corner =
                        |x: &Vertex<String>, y: &Vertex<String>, z: &Vertex<String>| Vertex {
                            x: x.x.clone(),
                            y: y.y.clone(),
                            z: z.z.clone(),
                            ..Vertex::from(Point::new(None, None, None))
                        };
                    let moves = [0, 1, 2].map(|i| at[i] != from[i]);
                    if moves[0] && (moves[1] || moves[2]) {
                        points.push(corner(&here, before, before));
                    }
                    if moves[1] && moves[2] {
                        points.push(corner(&here, &here, before));
                    }
                    if !moves.iter().any(|&m| m) {
                        last = Some((at, here));
                        continue;
                    }
                }
                points.push(here.clone());
                last = Some((at, here));
            }
        }
        let tube = NodeKind::Object {
            material: Some(material),
            shape: Shape::Tube {
                points,
                radius: radius.expression,
                ends: crate::data::object::PathEnds::Round,
            },
        };
        let node = self
            .items
            .get_mut(id)
            .ok_or(ProjectError::NodeNotFound(id))?;
        Ok(replace_fields(&mut node.kind, tube, engine)?)
    }

    /// Deletes a node; the project checks that nothing is in it.
    pub(crate) fn delete(
        &mut self,
        id: NodeId,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        let node = self
            .items
            .remove(id)
            .ok_or(ProjectError::NodeNotFound(id))?;
        Ok(node.delete_fields(engine))
    }

    /// Removes every node, their fields deleted; new ones still get new
    /// ids.
    pub(crate) fn clear(&mut self, engine: &mut Engine) -> ChangeSet {
        let mut changes = ChangeSet::default();
        for node in self.items.take_all() {
            changes.merge(node.delete_fields(engine));
        }
        changes
    }

    pub(crate) fn expression_ids(&self) -> impl Iterator<Item = ExpressionId> + '_ {
        self.iter().flat_map(|(_, node)| {
            // The kind's fields: an object's shape, a copy node's steps,
            // counts and origin.
            let mut ids = field_ids(&node.transform);
            ids.extend(field_ids(&node.kind));
            ids
        })
    }

    /// Each expression with the node that owns it: `object 'board/patch'`.
    pub(crate) fn expression_owners(&self) -> impl Iterator<Item = (ExpressionId, String)> + '_ {
        self.iter().flat_map(|(id, node)| {
            let owner = format!("{} '{}'", node.kind.name(), self.path(id));
            let mut ids = field_ids(&node.transform);
            ids.extend(field_ids(&node.kind));
            ids.into_iter().map(move |id| (id, owner.clone()))
        })
    }

    /// Every field with its spec.
    pub(crate) fn field_specs(&self) -> impl Iterator<Item = (ExprField, &'static FieldSpec)> + '_ {
        self.iter().flat_map(|(_, node)| {
            let mut specs = field_specs(&node.transform);
            specs.extend(field_specs(&node.kind));
            specs
        })
    }

    /// Checks loaded nodes: names valid and unique among siblings, shapes
    /// and transforms in the axes of `dimension`, parents that exist, hold
    /// nodes and make no cycle. Material references are checked by the
    /// project.
    pub(crate) fn validate(&self, dimension: Dimension) -> Result<(), String> {
        for (id, node) in self.iter() {
            let path = format!("{} '{}'", node.kind.name(), self.path(id));
            let name = self
                .check_name(&node.name, node.parent, Some(id))
                .map_err(|error| error.to_string())?;
            if name != node.name {
                return Err(format!("node name '{}' is not trimmed", node.name));
            }
            if let Some(shape) = node.shape() {
                shape
                    .check_axes(dimension)
                    .map_err(|error| format!("{path}: {error}"))?;
            }
            node.transform
                .check_axes(dimension, "transform")
                .map_err(|error| format!("{path}: {error}"))?;
            if let Some(place) = &node.place {
                match place.on.node {
                    NodeRef::Id(target) if self.contains(target) => {}
                    _ => return Err(format!("{path}: it is placed on no stored node")),
                }
            }
            if let Some(parent) = node.parent {
                let Some(outer) = self.get(parent) else {
                    return Err(format!("{path}: there is no node {parent}"));
                };
                if !outer.kind.holds_nodes() {
                    return Err(format!("{path}: its parent is an object"));
                }
                if self.ancestors(Some(parent)).contains(&id) {
                    return Err(format!("{path} is inside itself"));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::object::Shape;

    fn nodes() -> (Nodes, Engine) {
        let mut nodes = Nodes::default();
        let mut engine = Engine::default();
        let box_shape = || Shape::rectangle(("0", "0"), ("1", "1"));
        let (outer, _) = nodes
            .create(NodeInput::group("board"), None, Dimension::Two, &mut engine)
            .unwrap();
        let (top, _) = nodes
            .create(
                NodeInput::group("top"),
                Some(outer),
                Dimension::Two,
                &mut engine,
            )
            .unwrap();
        nodes
            .create(
                NodeInput::operand("feed", box_shape()),
                Some(top),
                Dimension::Two,
                &mut engine,
            )
            .unwrap();
        (nodes, engine)
    }

    #[test]
    fn paths_name_nodes_as_ids_do() {
        let (nodes, _) = nodes();
        let feed = nodes.resolve(&"board/top/feed".into()).unwrap();
        assert_eq!(nodes.path(feed), "board/top/feed");
        assert_eq!(nodes.resolve(&NodeRef::Id(feed)).unwrap(), feed);
        assert!(nodes.resolve(&"board/feed".into()).is_err());
        assert!(nodes.resolve(&NodeRef::Id(NodeId(9))).is_err());
    }

    #[test]
    fn names_are_unique_among_siblings_only() {
        let (mut nodes, mut engine) = nodes();
        let top = nodes.resolve(&"board/top".into()).unwrap();
        // Another "feed" at the top is fine; a second in "top" is not.
        assert!(
            nodes
                .create(NodeInput::group("feed"), None, Dimension::Two, &mut engine)
                .is_ok()
        );
        assert!(
            nodes
                .create(
                    NodeInput::group("feed"),
                    Some(top),
                    Dimension::Two,
                    &mut engine
                )
                .is_err()
        );
        assert!(
            nodes
                .create(NodeInput::group("a/b"), None, Dimension::Two, &mut engine)
                .is_err()
        );
    }

    #[test]
    fn objects_hold_no_nodes_and_nothing_goes_in_itself() {
        let (nodes, _) = nodes();
        let board = nodes.resolve(&"board".into()).unwrap();
        assert!(
            nodes
                .check_parent(None, Some(&"board/top/feed".into()))
                .is_err()
        );
        assert!(
            nodes
                .check_parent(Some(board), Some(&"board/top".into()))
                .is_err()
        );
        assert!(nodes.check_parent(None, Some(&"board/top".into())).is_ok());
    }
}

//! Shapes: what an object of the geometry tree fills (see [`super::node`]).
//!
//! Shapes are given in the axes of the project's dimension (in 1D, a box is
//! an interval along z), as expression fields in the project's length unit
//! that must be constant. Where objects overlap, the later in the tree's
//! order wins (see [`super::order`]). A disabled object stays in the
//! project but not in the model.

use crate::data::{
    domain::Dimension,
    field::{FieldSet, FieldSpec, Quantity},
    geometry::{Axis, Point},
    material::MaterialId,
    node::{NodeId, NodeInput, NodePatch, NodeRef},
    project::ProjectError,
    transform::Transform,
};
use serde::{Deserialize, Serialize};

/// An object's shape, in the axes of the project's dimension, before its
/// transform. `F` is the field type: sources in requests, fields in saved
/// projects, values in the model. 1D has only boxes; 2D has the plane
/// shapes in the x–z plane, 3D boxes and the solids. Angles turn +x
/// towards +z (counterclockwise with x to the right and z up).
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Shape<F> {
    /// An axis-aligned box from `min` to `max`: an interval in 1D, a
    /// rectangle in 2D.
    Box {
        min: Point<F>,
        max: Point<F>,
    },
    /// The polygon through `points` in order, at least three, the last
    /// joined to the first.
    Polygon {
        points: Vec<Point<F>>,
    },
    Circle {
        center: Point<F>,
        radius: F,
    },
    /// Its radii along x and z.
    Ellipse {
        center: Point<F>,
        radii: Radii<F>,
    },
    /// The annulus between the radii, or its sector from `start_angle`
    /// counterclockwise to `end_angle` when both are given. An inner radius
    /// of 0 makes a disk or a pie slice.
    Ring {
        center: Point<F>,
        inner_radius: F,
        outer_radius: F,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        start_angle: Option<F>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        end_angle: Option<F>,
    },
    /// 3D: a ball.
    Sphere {
        center: Point<F>,
        radius: F,
    },
    /// 3D: its radii along x, y and z.
    Ellipsoid {
        center: Point<F>,
        radii: Radii3<F>,
    },
    /// 3D: a rod from `start` to `end`, a tube with an inner radius.
    Cylinder {
        start: Point<F>,
        end: Point<F>,
        radius: F,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        inner_radius: Option<F>,
    },
    /// 3D: a plane shape swept along `axis` from `from` to `to`. The
    /// profile's points give the plane's two other axes, in x, y, z order:
    /// y and z along x, x and z along y (as in 2D), x and y along z. Its
    /// angles turn the first towards the second.
    Extrusion {
        axis: Axis,
        from: F,
        to: F,
        #[cfg_attr(feature = "openapi", schema(no_recursion))]
        profile: Box<Shape<F>>,
    },
}

/// An ellipse's semi-axes along x and z, before its transform.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Radii<F> {
    pub x: F,
    pub z: F,
}

/// An ellipsoid's semi-axes along x, y and z, before its transform.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Radii3<F> {
    pub x: F,
    pub y: F,
    pub z: F,
}

/// `None`, without the `Default` bound `#[serde(default)]` puts on `F`.
fn none<T>() -> Option<T> {
    None
}

pub static RADIUS: FieldSpec = FieldSpec::constant("radius", Quantity::Length).positive();
pub static RADIUS_X: FieldSpec = FieldSpec::constant("x", Quantity::Length).positive();
pub static RADIUS_Y: FieldSpec = FieldSpec::constant("y", Quantity::Length).positive();
pub static FROM: FieldSpec = FieldSpec::constant("from", Quantity::Length);
pub static TO: FieldSpec = FieldSpec::constant("to", Quantity::Length);
pub static RADIUS_Z: FieldSpec = FieldSpec::constant("z", Quantity::Length).positive();
pub static INNER_RADIUS: FieldSpec =
    FieldSpec::constant("inner_radius", Quantity::Length).non_negative();
pub static OUTER_RADIUS: FieldSpec =
    FieldSpec::constant("outer_radius", Quantity::Length).positive();
pub static START_ANGLE: FieldSpec = FieldSpec::constant("start_angle", Quantity::Angle);
pub static END_ANGLE: FieldSpec = FieldSpec::constant("end_angle", Quantity::Angle);

/// The type names of shapes, as requests spell them and solvers list them.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    Box,
    Polygon,
    Circle,
    Ellipse,
    Ring,
    Sphere,
    Ellipsoid,
    Cylinder,
    Extrusion,
}

impl ShapeKind {
    pub fn name(self) -> &'static str {
        match self {
            ShapeKind::Box => "box",
            ShapeKind::Polygon => "polygon",
            ShapeKind::Circle => "circle",
            ShapeKind::Ellipse => "ellipse",
            ShapeKind::Ring => "ring",
            ShapeKind::Sphere => "sphere",
            ShapeKind::Ellipsoid => "ellipsoid",
            ShapeKind::Cylinder => "cylinder",
            ShapeKind::Extrusion => "extrusion",
        }
    }

    /// Whether the shape is a solid, 3D only; the others are plane shapes
    /// (and boxes, in every dimension).
    pub fn is_solid(self) -> bool {
        matches!(
            self,
            ShapeKind::Sphere | ShapeKind::Ellipsoid | ShapeKind::Cylinder | ShapeKind::Extrusion
        )
    }
}

fn optional<'a, F>(
    fields: &mut Vec<(String, &'static FieldSpec, &'a F)>,
    spec: &'static FieldSpec,
    value: &'a Option<F>,
) {
    if let Some(value) = value {
        fields.push((spec.name.to_owned(), spec, value));
    }
}

impl<F> FieldSet<F> for Shape<F> {
    type With<G> = Shape<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        let mut fields = Vec::new();
        match self {
            Shape::Box { min, max } => {
                fields.extend(min.prefixed_fields("min."));
                fields.extend(max.prefixed_fields("max."));
            }
            Shape::Polygon { points } => {
                for (index, point) in points.iter().enumerate() {
                    fields.extend(point.prefixed_fields(&format!("points[{index}].")));
                }
            }
            Shape::Circle { center, radius } => {
                fields.extend(center.prefixed_fields("center."));
                fields.push(("radius".to_owned(), &RADIUS, radius));
            }
            Shape::Ellipse { center, radii } => {
                fields.extend(center.prefixed_fields("center."));
                fields.push(("radii.x".to_owned(), &RADIUS_X, &radii.x));
                fields.push(("radii.z".to_owned(), &RADIUS_Z, &radii.z));
            }
            Shape::Ring {
                center,
                inner_radius,
                outer_radius,
                start_angle,
                end_angle,
            } => {
                fields.extend(center.prefixed_fields("center."));
                fields.push(("inner_radius".to_owned(), &INNER_RADIUS, inner_radius));
                fields.push(("outer_radius".to_owned(), &OUTER_RADIUS, outer_radius));
                optional(&mut fields, &START_ANGLE, start_angle);
                optional(&mut fields, &END_ANGLE, end_angle);
            }
            Shape::Sphere { center, radius } => {
                fields.extend(center.prefixed_fields("center."));
                fields.push(("radius".to_owned(), &RADIUS, radius));
            }
            Shape::Ellipsoid { center, radii } => {
                fields.extend(center.prefixed_fields("center."));
                fields.push(("radii.x".to_owned(), &RADIUS_X, &radii.x));
                fields.push(("radii.y".to_owned(), &RADIUS_Y, &radii.y));
                fields.push(("radii.z".to_owned(), &RADIUS_Z, &radii.z));
            }
            Shape::Cylinder {
                start,
                end,
                radius,
                inner_radius,
            } => {
                fields.extend(start.prefixed_fields("start."));
                fields.extend(end.prefixed_fields("end."));
                fields.push(("radius".to_owned(), &RADIUS, radius));
                optional(&mut fields, &INNER_RADIUS, inner_radius);
            }
            Shape::Extrusion {
                from, to, profile, ..
            } => {
                fields.push(("from".to_owned(), &FROM, from));
                fields.push(("to".to_owned(), &TO, to));
                fields.extend(
                    profile
                        .fields()
                        .into_iter()
                        .map(|(path, spec, value)| (format!("profile.{path}"), spec, value)),
                );
            }
        }
        fields
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Shape<G> {
        match self {
            Shape::Box { min, max } => Shape::Box {
                min: min.map(f),
                max: max.map(f),
            },
            Shape::Polygon { points } => Shape::Polygon {
                points: points.into_iter().map(|point| point.map(f)).collect(),
            },
            Shape::Circle { center, radius } => Shape::Circle {
                center: center.map(f),
                radius: f(&RADIUS, radius),
            },
            Shape::Ellipse { center, radii } => Shape::Ellipse {
                center: center.map(f),
                radii: Radii {
                    x: f(&RADIUS_X, radii.x),
                    z: f(&RADIUS_Z, radii.z),
                },
            },
            Shape::Ring {
                center,
                inner_radius,
                outer_radius,
                start_angle,
                end_angle,
            } => Shape::Ring {
                center: center.map(f),
                inner_radius: f(&INNER_RADIUS, inner_radius),
                outer_radius: f(&OUTER_RADIUS, outer_radius),
                start_angle: start_angle.map(|value| f(&START_ANGLE, value)),
                end_angle: end_angle.map(|value| f(&END_ANGLE, value)),
            },
            Shape::Sphere { center, radius } => Shape::Sphere {
                center: center.map(f),
                radius: f(&RADIUS, radius),
            },
            Shape::Ellipsoid { center, radii } => Shape::Ellipsoid {
                center: center.map(f),
                radii: Radii3 {
                    x: f(&RADIUS_X, radii.x),
                    y: f(&RADIUS_Y, radii.y),
                    z: f(&RADIUS_Z, radii.z),
                },
            },
            Shape::Cylinder {
                start,
                end,
                radius,
                inner_radius,
            } => Shape::Cylinder {
                start: start.map(f),
                end: end.map(f),
                radius: f(&RADIUS, radius),
                inner_radius: inner_radius.map(|value| f(&INNER_RADIUS, value)),
            },
            Shape::Extrusion {
                axis,
                from,
                to,
                profile,
            } => Shape::Extrusion {
                axis,
                from: f(&FROM, from),
                to: f(&TO, to),
                profile: Box::new(profile.map(f)),
            },
        }
    }
}

impl<F> Shape<F> {
    pub fn kind(&self) -> ShapeKind {
        match self {
            Shape::Box { .. } => ShapeKind::Box,
            Shape::Polygon { .. } => ShapeKind::Polygon,
            Shape::Circle { .. } => ShapeKind::Circle,
            Shape::Ellipse { .. } => ShapeKind::Ellipse,
            Shape::Ring { .. } => ShapeKind::Ring,
            Shape::Sphere { .. } => ShapeKind::Sphere,
            Shape::Ellipsoid { .. } => ShapeKind::Ellipsoid,
            Shape::Cylinder { .. } => ShapeKind::Cylinder,
            Shape::Extrusion { .. } => ShapeKind::Extrusion,
        }
    }

    /// Checks that the shape exists in `dimension` and gives exactly its
    /// axes, and that a polygon has at least three points and a ring both
    /// angles or neither.
    pub fn check_axes(&self, dimension: Dimension) -> Result<(), ProjectError> {
        let mismatch = ProjectError::DimensionMismatch;
        let kind = self.kind();
        if kind.is_solid() != (dimension == Dimension::Three) && kind != ShapeKind::Box {
            return Err(mismatch(if kind.is_solid() {
                format!(
                    "{} shapes need a 3D project; {} has no solids",
                    kind.name(),
                    dimension.label()
                )
            } else {
                format!(
                    "{} shapes are plane shapes: 3D takes them as an extrusion's profile",
                    kind.name()
                )
            }));
        }
        if dimension == Dimension::One {
            match self {
                Shape::Box { .. } => {}
                other => {
                    return Err(mismatch(format!(
                        "{} shapes need a 2D project; 1D has boxes only",
                        other.kind().name()
                    )));
                }
            }
        }
        match self {
            Shape::Box { min, max, .. } => min
                .check_plain_axes(dimension, "min")
                .and_then(|()| max.check_plain_axes(dimension, "max"))
                .map_err(mismatch),
            Shape::Polygon { points, .. } => {
                if points.len() < 3 {
                    return Err(ProjectError::InvalidShape(format!(
                        "a polygon needs at least 3 points, not {}",
                        points.len()
                    )));
                }
                points
                    .iter()
                    .enumerate()
                    .try_for_each(|(index, point)| {
                        point.check_plain_axes(dimension, &format!("points[{index}]"))
                    })
                    .map_err(mismatch)
            }
            Shape::Circle { center, .. } | Shape::Ellipse { center, .. } => center
                .check_plain_axes(dimension, "center")
                .map_err(mismatch),
            Shape::Ring {
                center,
                start_angle,
                end_angle,
                ..
            } => {
                if start_angle.is_some() != end_angle.is_some() {
                    return Err(ProjectError::InvalidShape(
                        "a ring sector needs both start_angle and end_angle".into(),
                    ));
                }
                center
                    .check_plain_axes(dimension, "center")
                    .map_err(mismatch)
            }
            Shape::Sphere { center, .. } | Shape::Ellipsoid { center, .. } => center
                .check_plain_axes(dimension, "center")
                .map_err(mismatch),
            Shape::Cylinder { start, end, .. } => start
                .check_plain_axes(dimension, "start")
                .and_then(|()| end.check_plain_axes(dimension, "end"))
                .map_err(mismatch),
            Shape::Extrusion { axis, profile, .. } => {
                if profile.kind().is_solid() {
                    return Err(ProjectError::InvalidShape(format!(
                        "an extrusion's profile is a plane shape, not a {}",
                        profile.kind().name()
                    )));
                }
                profile.check_profile_axes(*axis)
            }
        }
    }

    /// Checks a plane shape as the profile of an extrusion along `axis`: its
    /// points give the plane's two axes only.
    fn check_profile_axes(&self, axis: Axis) -> Result<(), ProjectError> {
        let plane = profile_axes(axis);
        let point = |point: &Point<F>, what: &str| {
            if point.anchor.is_some() {
                return Err(format!("profile.{what} takes no anchor"));
            }
            for each in Axis::ALL {
                match (plane.contains(&each), point.get(each).is_some()) {
                    (true, false) => {
                        return Err(format!("profile.{what} needs {}", each.name()));
                    }
                    (false, true) => {
                        return Err(format!(
                            "profile.{what} gives {}, which a profile along {} does not have",
                            each.name(),
                            axis.name()
                        ));
                    }
                    _ => {}
                }
            }
            Ok(())
        };
        let result = match self {
            Shape::Box { min, max } => point(min, "min").and_then(|()| point(max, "max")),
            Shape::Polygon { points } => {
                if points.len() < 3 {
                    return Err(ProjectError::InvalidShape(format!(
                        "a polygon needs at least 3 points, not {}",
                        points.len()
                    )));
                }
                points
                    .iter()
                    .enumerate()
                    .try_for_each(|(index, p)| point(p, &format!("points[{index}]")))
            }
            Shape::Circle { center, .. } | Shape::Ellipse { center, .. } => point(center, "center"),
            Shape::Ring {
                center,
                start_angle,
                end_angle,
                ..
            } => {
                if start_angle.is_some() != end_angle.is_some() {
                    return Err(ProjectError::InvalidShape(
                        "a ring sector needs both start_angle and end_angle".into(),
                    ));
                }
                point(center, "center")
            }
            Shape::Sphere { .. }
            | Shape::Ellipsoid { .. }
            | Shape::Cylinder { .. }
            | Shape::Extrusion { .. } => Ok(()),
        };
        result.map_err(ProjectError::DimensionMismatch)
    }
}

/// The two axes of an extrusion's profile along `axis`, in x, y, z order,
/// which is the order its angles turn: an extrusion along y reads as a 2D
/// shape in the x–z plane.
pub fn profile_axes(axis: Axis) -> [Axis; 2] {
    match axis {
        Axis::X => [Axis::Y, Axis::Z],
        Axis::Y => [Axis::X, Axis::Z],
        Axis::Z => [Axis::X, Axis::Y],
    }
}

impl Shape<String> {
    /// A box along z, as 1D projects use: the interval from `start` to
    /// `end`.
    pub fn interval(start: impl Into<String>, end: impl Into<String>) -> Self {
        Shape::Box {
            min: Point::z(start.into()),
            max: Point::z(end.into()),
        }
    }

    /// A 2D rectangle from (`x0`, `z0`) to (`x1`, `z1`).
    pub fn rectangle(
        (x0, z0): (impl Into<String>, impl Into<String>),
        (x1, z1): (impl Into<String>, impl Into<String>),
    ) -> Self {
        Shape::Box {
            min: Point::xz(x0.into(), z0.into()),
            max: Point::xz(x1.into(), z1.into()),
        }
    }
}

/// A new object, for Rust callers: a [`NodeInput`] of the object kind
/// with a material.
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectInput {
    pub name: String,
    pub material: MaterialId,
    pub shape: Shape<String>,
    pub enabled: bool,
    pub index: Option<usize>,
    pub transform: Transform<String>,
    pub parent: Option<NodeId>,
}

impl ObjectInput {
    pub fn new(name: impl Into<String>, material: MaterialId, shape: Shape<String>) -> Self {
        Self {
            name: name.into(),
            material,
            shape,
            enabled: true,
            index: None,
            transform: Transform::default(),
            parent: None,
        }
    }
}

impl From<ObjectInput> for NodeInput {
    fn from(input: ObjectInput) -> Self {
        NodeInput {
            enabled: input.enabled,
            index: input.index,
            transform: input.transform,
            parent: input.parent.map(NodeRef::Id),
            ..NodeInput::object(input.name, input.material, input.shape)
        }
    }
}

/// Changes to an object, for Rust callers: a [`NodePatch`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ObjectPatch {
    pub name: Option<String>,
    pub material: Option<MaterialId>,
    pub shape: Option<Shape<String>>,
    pub enabled: Option<bool>,
    pub index: Option<usize>,
    pub transform: Option<Transform<String>>,
    pub parent: Option<Option<NodeId>>,
}

impl From<ObjectPatch> for NodePatch {
    fn from(patch: ObjectPatch) -> Self {
        NodePatch {
            name: patch.name,
            material: patch.material.map(Some),
            shape: patch.shape,
            operation: None,
            enabled: patch.enabled,
            transform: patch.transform,
            parent: patch.parent.map(|parent| parent.map(NodeRef::Id)),
            index: patch.index,
        }
    }
}

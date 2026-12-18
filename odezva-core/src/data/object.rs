//! Objects: shapes filled with a material.
//!
//! Shapes are given in the axes of the project's dimension (in 1D, a box is
//! an interval along z), as expression fields in the project's length unit
//! that must be constant. Where objects overlap, the later in the tree's
//! order wins (see [`super::order`]). A disabled object stays in the
//! project but not in the model.

use crate::{
    data::{
        collection::{Collection, Entity, check_name, entity_id},
        domain::Dimension,
        field::{
            ExprField, ExprInfo, FieldSet, FieldSpec, Quantity, check_fields, create_fields,
            delete_fields, field_ids, field_infos, field_specs, replace_fields,
        },
        geometry::{Axis, Point},
        group::{GroupId, check_input_transform, some_or_null},
        material::MaterialId,
        project::ProjectError,
        transform::Transform,
    },
    expressions::{
        ExpressionId,
        engine::{ChangeSet, Engine},
    },
};
use serde::{Deserialize, Serialize};

entity_id!(ObjectId);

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
                .check_axes(dimension, "min")
                .and_then(|()| max.check_axes(dimension, "max"))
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
                        point.check_axes(dimension, &format!("points[{index}]"))
                    })
                    .map_err(mismatch)
            }
            Shape::Circle { center, .. } | Shape::Ellipse { center, .. } => {
                center.check_axes(dimension, "center").map_err(mismatch)
            }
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
                center.check_axes(dimension, "center").map_err(mismatch)
            }
            Shape::Sphere { center, .. } | Shape::Ellipsoid { center, .. } => {
                center.check_axes(dimension, "center").map_err(mismatch)
            }
            Shape::Cylinder { start, end, .. } => start
                .check_axes(dimension, "start")
                .and_then(|()| end.check_axes(dimension, "end"))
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

/// A new object.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObjectInput {
    pub name: String,
    pub material: MaterialId,
    pub shape: Shape<String>,
    /// Absent means enabled.
    #[serde(default = "enabled")]
    pub enabled: bool,
    /// Where it goes among the others in its group (or at the top), from
    /// 0; absent or past the end puts it last, in front.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
    /// Applied to the shape, before its groups' transforms. Absent is the
    /// identity.
    #[serde(default, skip_serializing_if = "Transform::is_identity")]
    pub transform: Transform<String>,
    /// The group it is in; absent at the top.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<GroupId>,
}

fn enabled() -> bool {
    true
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

/// Changes to an object; absent fields are kept. `parent: null` moves it to
/// the top. `index` moves it among its siblings; a new parent without one
/// puts it last.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ObjectPatch {
    pub name: Option<String>,
    pub material: Option<MaterialId>,
    pub shape: Option<Shape<String>>,
    pub enabled: Option<bool>,
    pub index: Option<usize>,
    /// Replaces the whole transform; `{}` is the identity.
    pub transform: Option<Transform<String>>,
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<GroupId>))]
    pub parent: Option<Option<GroupId>>,
}

/// An object as clients see it, with its shape in project units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObjectInfo {
    pub id: ObjectId,
    pub name: String,
    pub material: MaterialId,
    pub shape: Shape<ExprInfo>,
    /// A disabled object is not in the model.
    pub enabled: bool,
    /// Its place among its siblings, from 0; where objects overlap, the
    /// later in the tree wins.
    pub index: usize,
    pub transform: Transform<ExprInfo>,
    pub parent: Option<GroupId>,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Object {
    name: String,
    material: MaterialId,
    shape: Shape<ExprField>,
    #[serde(default = "enabled")]
    enabled: bool,
    #[serde(default, skip_serializing_if = "Transform::is_identity")]
    transform: Transform<ExprField>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<GroupId>,
}

impl Entity for Object {
    const KIND: &'static str = "object";

    fn name(&self) -> &str {
        &self.name
    }
}

impl Object {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn material(&self) -> MaterialId {
        self.material
    }

    pub fn shape(&self) -> &Shape<ExprField> {
        &self.shape
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn transform(&self) -> &Transform<ExprField> {
        &self.transform
    }

    pub fn parent(&self) -> Option<GroupId> {
        self.parent
    }

    fn info(&self, id: ObjectId, engine: &Engine) -> ObjectInfo {
        ObjectInfo {
            id,
            name: self.name.clone(),
            material: self.material,
            shape: field_infos(&self.shape, engine),
            enabled: self.enabled,
            // The project sets it from the tree's order.
            index: 0,
            transform: field_infos(&self.transform, engine),
            parent: self.parent,
        }
    }
}

/// The project's objects. Ids are stable; names are unique. Material
/// references are checked by the project, which owns both collections.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Objects {
    pub(crate) items: Collection<ObjectId, Object>,
}

#[cfg(feature = "openapi")]
crate::data::collection::collection_schema!(Objects, Object);

impl Objects {
    pub fn get(&self, id: ObjectId) -> Option<&Object> {
        self.items.get(id)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Every object, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (ObjectId, &Object)> {
        self.items.iter()
    }

    pub fn ids(&self) -> Vec<ObjectId> {
        self.items.ids()
    }

    /// All objects, in id order.
    pub fn infos(&self, engine: &Engine) -> Vec<ObjectInfo> {
        self.iter()
            .map(|(id, object)| object.info(id, engine))
            .collect()
    }

    pub fn info(&self, id: ObjectId, engine: &Engine) -> Option<ObjectInfo> {
        Some(self.get(id)?.info(id, engine))
    }

    /// The objects in `group`, by name.
    pub fn in_group(&self, group: GroupId) -> Vec<String> {
        self.iter()
            .filter(|(_, object)| object.parent == Some(group))
            .map(|(_, object)| format!("object '{}'", object.name))
            .collect()
    }

    /// Names of the objects made of `material`, in id order.
    pub fn using_material(&self, material: MaterialId) -> Vec<String> {
        self.iter()
            .filter(|(_, object)| object.material == material)
            .map(|(_, object)| object.name.clone())
            .collect()
    }

    pub fn create(
        &mut self,
        input: ObjectInput,
        dimension: Dimension,
        engine: &mut Engine,
    ) -> Result<(ObjectId, ChangeSet), ProjectError> {
        let name = self.items.check_name(&input.name, None)?;
        input.shape.check_axes(dimension)?;
        check_fields(&input.shape)?;
        check_input_transform(&input.transform, dimension)?;
        let (shape, mut changes) = create_fields(input.shape, engine)?;
        let (transform, transform_changes) = create_fields(input.transform, engine)?;
        changes.merge(transform_changes);
        let id = self.items.push(Object {
            name,
            material: input.material,
            shape,
            enabled: input.enabled,
            transform,
            parent: input.parent,
        });
        Ok((id, changes))
    }

    /// Applies a patch, all of it or nothing.
    pub fn update(
        &mut self,
        id: ObjectId,
        patch: ObjectPatch,
        dimension: Dimension,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        if !self.items.contains(id) {
            return Err(ProjectError::ObjectNotFound(id));
        }
        let name = patch
            .name
            .map(|name| self.items.check_name(&name, Some(id)))
            .transpose()?;
        if let Some(shape) = &patch.shape {
            shape.check_axes(dimension)?;
            check_fields(shape)?;
        }
        if let Some(transform) = &patch.transform {
            check_input_transform(transform, dimension)?;
        }

        let object = self.items.get_mut(id).expect("checked");
        if let Some(name) = name {
            object.name = name;
        }
        if let Some(material) = patch.material {
            object.material = material;
        }
        if let Some(enabled) = patch.enabled {
            object.enabled = enabled;
        }
        if let Some(parent) = patch.parent {
            object.parent = parent;
        }
        let mut changes = match patch.shape {
            Some(shape) => replace_fields(&mut object.shape, shape, engine)?,
            None => ChangeSet::default(),
        };
        if let Some(transform) = patch.transform {
            changes.merge(replace_fields(&mut object.transform, transform, engine)?);
        }
        Ok(changes)
    }

    pub fn delete(&mut self, id: ObjectId, engine: &mut Engine) -> Result<ChangeSet, ProjectError> {
        let object = self
            .items
            .remove(id)
            .ok_or(ProjectError::ObjectNotFound(id))?;
        let mut changes = delete_fields(&object.shape, engine);
        changes.merge(delete_fields(&object.transform, engine));
        Ok(changes)
    }

    /// Replaces all objects. The new objects get ids 0, 1, … in order.
    /// Nothing changes if any object is rejected.
    pub fn replace(
        &mut self,
        inputs: Vec<ObjectInput>,
        dimension: Dimension,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        let mut names = Vec::new();
        for input in &inputs {
            names.push(check_name(
                Object::KIND,
                &input.name,
                names.iter().map(String::as_str),
            )?);
            input.shape.check_axes(dimension)?;
            check_fields(&input.shape)?;
            check_input_transform(&input.transform, dimension)?;
        }

        let mut changes = ChangeSet::default();
        for object in self.items.take_all() {
            changes.merge(delete_fields(&object.shape, engine));
            changes.merge(delete_fields(&object.transform, engine));
        }
        for input in inputs {
            let (_, created) = self.create(input, dimension, engine).expect("checked");
            changes.merge(created);
        }
        Ok(changes)
    }

    pub(crate) fn expression_ids(&self) -> impl Iterator<Item = ExpressionId> + '_ {
        self.iter().flat_map(|(_, object)| {
            field_ids(&object.shape)
                .into_iter()
                .chain(field_ids(&object.transform))
        })
    }

    /// Every field with its spec.
    pub(crate) fn field_specs(&self) -> impl Iterator<Item = (ExprField, &'static FieldSpec)> + '_ {
        self.iter().flat_map(|(_, object)| {
            field_specs(&object.shape)
                .into_iter()
                .chain(field_specs(&object.transform))
        })
    }

    /// Checks loaded objects: valid unique names and shapes in the axes of
    /// `dimension`. Material references are checked by the project.
    pub(crate) fn validate(&self, dimension: Dimension) -> Result<(), String> {
        self.items.validate_names()?;
        for (_, object) in self.iter() {
            object
                .shape
                .check_axes(dimension)
                .map_err(|error| format!("object '{}': {error}", object.name))?;
            object
                .transform
                .check_axes(dimension, "transform")
                .map_err(|error| format!("object '{}': {error}", object.name))?;
        }
        Ok(())
    }
}

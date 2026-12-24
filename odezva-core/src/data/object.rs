//! Shapes: what an object of the geometry tree fills (see [`super::node`]).
//!
//! Shapes are given in the axes of the project's dimension (in 1D, a box is
//! an interval along z), as expression fields in the project's length unit
//! that must be constant. Where objects overlap, the later in the tree's
//! order wins (see [`super::order`]). A disabled object stays in the
//! project but not in the model.

use crate::{
    Real,
    data::{
        domain::Dimension,
        field::{FieldSet, FieldSpec, Quantity},
        geometry::{Axis, Point, X, Y, Z},
        material::MaterialId,
        node::{NodeId, NodeInput, NodePatch, NodeRef},
        project::ProjectError,
        transform::Transform,
    },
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
    /// rectangle in 2D. `bevels` round or cut its edges in 3D, its
    /// corners in 2D ([`Bevel`]).
    Box {
        min: Point<F>,
        max: Point<F>,
        #[serde(default = "Vec::new", skip_serializing_if = "Vec::is_empty")]
        bevels: Vec<Bevel<F>>,
    },
    /// The polygon through `points` in order, at least three, the last
    /// joined to the first. An edge may be an arc and a corner may be
    /// rounded or cut ([`Vertex`]). `holes` are polygons it leaves out,
    /// inside it and apart.
    Polygon {
        points: Vec<Vertex<F>>,
        #[serde(default = "Vec::new", skip_serializing_if = "Vec::is_empty")]
        holes: Vec<Vec<Vertex<F>>>,
    },
    /// A trace: the points joined in order, at least two, by a line of
    /// `width`, its bends round and its two ends `round` or `flat`. Its
    /// edges may be arcs ([`Vertex::through`]); its corners take no
    /// bevels.
    Path {
        points: Vec<Vertex<F>>,
        width: F,
        #[serde(default, skip_serializing_if = "PathEnds::is_round")]
        ends: PathEnds,
    },
    /// 3D: the points within `radius` of the line through its points, at
    /// least two: a thick wire, a rod or a pipe. Its edges may be arcs
    /// ([`Vertex::through`]); a point's fillet rounds the line's corner
    /// there, a bend radius. A line whose last point is its first is a
    /// ring, which takes no `flat` ends.
    Tube {
        points: Vec<Vertex<F>>,
        radius: F,
        #[serde(default, skip_serializing_if = "PathEnds::is_round")]
        ends: PathEnds,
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
    /// 3D: a rod from `start` to `end`; a shell makes it a tube.
    Cylinder {
        start: Point<F>,
        end: Point<F>,
        radius: F,
    },
    /// 3D: a plane shape swept along `axis` from `from` to `to`. The
    /// profile's points give the plane's two other axes, in x, y, z order:
    /// y and z along x, x and z along y (as in 2D), x and y along z. Its
    /// angles turn the first towards the second.
    ///
    /// `taper`, an angle below 90° either way, leans the sides: from
    /// `from` to `to` each side moves inward (outward when negative) by
    /// the height times its tangent, so the profile shrinks as an etched
    /// trace does. Corners pointing out stay sharp as it shrinks, those
    /// pointing in round; growing, the reverse.
    Extrusion {
        axis: Axis,
        from: F,
        to: F,
        #[cfg_attr(feature = "openapi", schema(no_recursion))]
        profile: Box<Shape<F>>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        taper: Option<F>,
    },
    /// 3D: a frustum from `start` to `end`, of `radius` at the start and
    /// `end_radius` at the end, either 0 for a point.
    Cone {
        start: Point<F>,
        end: Point<F>,
        radius: F,
        end_radius: F,
    },
    /// 3D: a ring of `tube_radius` around a circle of `radius` about
    /// `center`, in the plane across `axis`.
    Torus {
        center: Point<F>,
        axis: Axis,
        radius: F,
        tube_radius: F,
    },
    /// 3D: a plane profile turned about the line along `axis` through
    /// `origin` (the coordinate origin when absent). The profile is drawn
    /// where it starts, in the half-plane of the axis and the first of
    /// the other two axes ([`revolve_axes`]): its points give that axis
    /// and `axis`, and lie on the side of it away from the axis. Whole
    /// without angles; with both, it turns from `start_angle` to
    /// `end_angle`, the first other axis towards the second, as an
    /// extrusion's profile angles do.
    Revolve {
        axis: Axis,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        origin: Option<Point<F>>,
        #[cfg_attr(feature = "openapi", schema(no_recursion))]
        profile: Box<Shape<F>>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        start_angle: Option<F>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        end_angle: Option<F>,
    },
    /// 3D: the solid ruled between `sections` across `axis`, at rising
    /// heights, each point of one running straight to the matching point
    /// of the next; turned by `twist` about the line along `axis` through
    /// `origin`, from none at the first section to all of it at the last.
    /// The model makes it of a loft node's sheets: no object takes it.
    Loft {
        axis: Axis,
        sections: Vec<LoftSection<F>>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        twist: Option<F>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        origin: Option<Point<F>>,
    },
}

/// A loft's profile at height `at` along its axis: a plane shape whose
/// points give the plane's two other axes, as an extrusion's profile.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoftSection<F> {
    pub at: F,
    #[cfg_attr(feature = "openapi", schema(no_recursion))]
    pub profile: Shape<F>,
}

/// Edges of a box rounded (`fillet`, a radius) or cut (`chamfer`, how far
/// from the edge along both faces); one of the two. `edges` names them:
/// an edge by its two faces, `x_max·z_max` in either order; a face, as
/// `z_max`, for all its edges; or `all`. In 2D the edges are the
/// rectangle's corners, `x_min·z_min` …, a side names its two corners.
/// A later bevel replaces an earlier one on the same edge. Where three
/// fillets of one radius meet, a ball rounds the corner.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bevel<F> {
    pub edges: Vec<String>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub fillet: Option<F>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub chamfer: Option<F>,
}

/// A box's edges: twelve, numbered `4·c + 2·sa + sb` for the edge along
/// axis c between the faces of the next two axes a = c + 1 and b = c + 2
/// (mod 3), on their min (0) or max (1) sides.
pub fn box_edge(c: usize, sa: usize, sb: usize) -> usize {
    4 * c + 2 * sa + sb
}

/// The edges a bevel's `edges` name, in `dimension`, by their numbers
/// ([`box_edge`]); 2D has the four edges along y.
pub fn bevel_edges(names: &[String], dimension: Dimension) -> Result<Vec<usize>, String> {
    const AXES: [&str; 3] = ["x", "y", "z"];
    let face = |name: &str| -> Option<(usize, usize)> {
        let (axis, side) = name.trim().split_once('_')?;
        let axis = AXES.iter().position(|a| *a == axis)?;
        let side = match side {
            "min" => 0,
            "max" => 1,
            _ => return None,
        };
        Some((axis, side))
    };
    let all: Vec<usize> = if dimension == Dimension::Three {
        (0..12).collect()
    } else {
        (0..4).map(|k| box_edge(1, k / 2, k % 2)).collect()
    };
    let mut out = Vec::new();
    for name in names {
        let parts: Vec<&str> = name.split('·').collect();
        let found: Vec<usize> = match parts.as_slice() {
            ["all"] => all.clone(),
            [one] => {
                let (axis, side) = face(one).ok_or_else(|| format!("'{name}' names no face"))?;
                all.iter()
                    .copied()
                    .filter(|&e| {
                        let c = e / 4;
                        let (a, b) = ((c + 1) % 3, (c + 2) % 3);
                        (a == axis && (e / 2) % 2 == side) || (b == axis && e % 2 == side)
                    })
                    .collect()
            }
            [first, second] => {
                let (Some(f1), Some(f2)) = (face(first), face(second)) else {
                    return Err(format!("'{name}' names no edge"));
                };
                if f1.0 == f2.0 {
                    return Err(format!("'{name}' joins two faces across one axis"));
                }
                let c = 3 - f1.0 - f2.0;
                let side = |axis: usize| if f1.0 == axis { f1.1 } else { f2.1 };
                let e = box_edge(c, side((c + 1) % 3), side((c + 2) % 3));
                if !all.contains(&e) {
                    return Err(format!("'{name}' is no edge in {}", dimension.label()));
                }
                vec![e]
            }
            _ => return Err(format!("'{name}' names no edge")),
        };
        if found.is_empty() {
            return Err(format!("'{name}' names no edge in {}", dimension.label()));
        }
        out.extend(found);
    }
    Ok(out)
}

/// A profile box's edge names, in the profile's own axes `plane`, as a
/// plane shape's: the first axis as x, the second as z.
pub fn plane_edge_names(names: &[String], plane: [Axis; 2]) -> Vec<String> {
    names
        .iter()
        .map(|name| {
            name.split('·')
                .map(|part| match part.trim().split_once('_') {
                    Some((axis, side)) if axis == plane[0].name() => format!("x_{side}"),
                    Some((axis, side)) if axis == plane[1].name() => format!("z_{side}"),
                    Some((axis, side)) if axis == "x" || axis == "y" || axis == "z" => {
                        format!("{axis}?_{side}")
                    }
                    _ => part.to_owned(),
                })
                .collect::<Vec<_>>()
                .join("·")
        })
        .collect()
}

/// Checks that each bevel is a fillet or a chamfer and names edges of a
/// box in `dimension`.
fn check_bevels<F>(bevels: &[Bevel<F>], dimension: Dimension) -> Result<(), ProjectError> {
    for (index, bevel) in bevels.iter().enumerate() {
        let what = format!("bevels[{index}]");
        if bevel.fillet.is_some() == bevel.chamfer.is_some() {
            return Err(ProjectError::InvalidShape(format!(
                "{what} takes a fillet or a chamfer: one of the two"
            )));
        }
        if dimension == Dimension::One {
            return Err(ProjectError::InvalidShape(
                "an interval has no edges to bevel".into(),
            ));
        }
        if bevel.edges.is_empty() {
            return Err(ProjectError::InvalidShape(format!("{what} names no edges")));
        }
        bevel_edges(&bevel.edges, dimension)
            .map_err(|message| ProjectError::InvalidShape(format!("{what}.edges: {message}")))?;
    }
    Ok(())
}

/// The name of edge `e` ([`box_edge`]), as `x_max·z_max`.
pub fn box_edge_name(e: usize) -> String {
    const AXES: [&str; 3] = ["x", "y", "z"];
    let c = e / 4;
    let mut faces = [((c + 1) % 3, (e / 2) % 2), ((c + 2) % 3, e % 2)];
    faces.sort();
    faces
        .map(|(axis, side)| format!("{}_{}", AXES[axis], ["min", "max"][side]))
        .join("·")
}

/// The axes a revolve's profile gives, as (x, z) of a plane shape: the
/// first of the other two axes ([`profile_axes`]), along which it reaches
/// out from the axis, and the axis itself.
pub fn revolve_axes(axis: Axis) -> [Axis; 2] {
    [profile_axes(axis)[0], axis]
}

/// A polygon's or a path's point. `through` makes the edge from the
/// previous point to this one an arc passing through it (from the last
/// point, for the first), as KiCad stores arcs. `fillet` rounds the
/// polygon's corner here with an arc of that radius, `chamfer` cuts it
/// that far along both edges; both need straight edges on either side.
/// With `u` it is a stretch: its coordinates are formulas in `$u`, which
/// stand for the points at `$u` along its range.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vertex<F> {
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub x: Option<F>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub y: Option<F>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub z: Option<F>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub through: Option<Point<F>>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub fillet: Option<F>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub chamfer: Option<F>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub u: Option<Stretch<F>>,
}

/// The range a stretch's `$u` runs over, from `from` (0 when absent) to
/// `to` (1) in `segments` equal steps (32), both ends sampled.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stretch<F> {
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub from: Option<F>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub to: Option<F>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segments: Option<u32>,
}

/// A stretch's samples when it gives no `segments`.
pub const DEFAULT_SEGMENTS: u32 = 32;

/// The most samples' steps a stretch may take.
pub const MAX_SEGMENTS: u32 = 4096;

impl<F> Stretch<F> {
    /// How many steps it takes: one point more than that.
    pub fn segments(&self) -> u32 {
        self.segments.unwrap_or(DEFAULT_SEGMENTS)
    }
}

pub static STRETCH_X: FieldSpec = X.with_u();
pub static STRETCH_Y: FieldSpec = Y.with_u();
pub static STRETCH_Z: FieldSpec = Z.with_u();
pub static U_FROM: FieldSpec = FieldSpec::constant("from", Quantity::Dimensionless).per_copy();
pub static U_TO: FieldSpec = FieldSpec::constant("to", Quantity::Dimensionless).per_copy();

impl<F> From<Point<F>> for Vertex<F> {
    fn from(point: Point<F>) -> Self {
        Vertex {
            x: point.x,
            y: point.y,
            z: point.z,
            through: None,
            fillet: None,
            chamfer: None,
            u: None,
        }
    }
}

impl<F> Vertex<F> {
    /// The vertex with these bevels.
    pub fn with_bevels(self, fillet: Option<F>, chamfer: Option<F>) -> Self {
        Vertex {
            fillet,
            chamfer,
            ..self
        }
    }

    /// The point itself, borrowed.
    pub fn at(&self) -> Point<&F> {
        Point {
            anchor: None,
            x: self.x.as_ref(),
            y: self.y.as_ref(),
            z: self.z.as_ref(),
        }
    }

    /// How many points it stands for: 1, or a stretch's samples.
    pub fn samples(&self) -> usize {
        self.u
            .as_ref()
            .map_or(1, |stretch| stretch.segments() as usize + 1)
    }

    /// The specs of its coordinates: a stretch's may use `$u`.
    fn coordinate_specs(&self) -> [&'static FieldSpec; 3] {
        match self.u {
            Some(_) => [&STRETCH_X, &STRETCH_Y, &STRETCH_Z],
            None => [&X, &Y, &Z],
        }
    }

    pub(crate) fn prefixed_fields(&self, prefix: &str) -> Vec<(String, &'static FieldSpec, &F)> {
        let [sx, sy, sz] = self.coordinate_specs();
        let mut fields: Vec<_> = [(sx, &self.x), (sy, &self.y), (sz, &self.z)]
            .into_iter()
            .filter_map(|(spec, value)| {
                value
                    .as_ref()
                    .map(|value| (format!("{prefix}{}", spec.name), spec, value))
            })
            .collect();
        if let Some(stretch) = &self.u {
            for (spec, value) in [(&U_FROM, &stretch.from), (&U_TO, &stretch.to)] {
                if let Some(value) = value {
                    fields.push((format!("{prefix}u.{}", spec.name), spec, value));
                }
            }
        }
        if let Some(through) = &self.through {
            fields.extend(through.prefixed_fields(&format!("{prefix}through.")));
        }
        for (spec, value) in [(&FILLET, &self.fillet), (&CHAMFER, &self.chamfer)] {
            if let Some(value) = value {
                fields.push((format!("{prefix}{}", spec.name), spec, value));
            }
        }
        fields
    }

    pub(crate) fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Vertex<G> {
        let [sx, sy, sz] = self.coordinate_specs();
        Vertex {
            x: self.x.map(|value| f(sx, value)),
            y: self.y.map(|value| f(sy, value)),
            z: self.z.map(|value| f(sz, value)),
            through: self.through.map(|through| through.map(f)),
            fillet: self.fillet.map(|value| f(&FILLET, value)),
            chamfer: self.chamfer.map(|value| f(&CHAMFER, value)),
            u: self.u.map(|stretch| Stretch {
                from: stretch.from.map(|value| f(&U_FROM, value)),
                to: stretch.to.map(|value| f(&U_TO, value)),
                segments: stretch.segments,
            }),
        }
    }

    /// Checks the point and its arc's point with `check`, and that it does
    /// not both round and cut its corner, nor bevel a path's, nor cut a
    /// tube's.
    pub(crate) fn check(
        &self,
        what: &str,
        kind: Points,
        check: &impl Fn(&Point<&F>, &str) -> Result<(), String>,
    ) -> Result<(), ProjectError> {
        let shape = ProjectError::InvalidShape;
        if let Some(stretch) = &self.u {
            if self.through.is_some() || self.fillet.is_some() || self.chamfer.is_some() {
                return Err(shape(format!(
                    "{what} is a stretch, already a curve: it takes no through, fillet or chamfer"
                )));
            }
            let segments = stretch.segments();
            if !(1..=MAX_SEGMENTS).contains(&segments) {
                return Err(shape(format!(
                    "{what}.u.segments must be 1 to {MAX_SEGMENTS}, not {segments}"
                )));
            }
        }
        if self.fillet.is_some() && self.chamfer.is_some() {
            return Err(shape(format!(
                "{what} takes a fillet or a chamfer, not both"
            )));
        }
        if kind == Points::Path && (self.fillet.is_some() || self.chamfer.is_some()) {
            return Err(shape(format!(
                "{what}: a path's bends are round and take no fillet or chamfer"
            )));
        }
        if kind == Points::Tube && self.chamfer.is_some() {
            return Err(shape(format!(
                "{what}: a tube's bends take a fillet, a bend radius, and no chamfer"
            )));
        }
        check(&self.at(), what).map_err(ProjectError::DimensionMismatch)?;
        if let Some(through) = &self.through {
            let through = Point {
                anchor: through.anchor.clone(),
                x: through.x.as_ref(),
                y: through.y.as_ref(),
                z: through.z.as_ref(),
            };
            check(&through, &format!("{what}.through")).map_err(ProjectError::DimensionMismatch)?;
        }
        Ok(())
    }
}

/// How a path ends: round caps of its half width, or cut square at its
/// first and last points.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathEnds {
    #[default]
    Round,
    Flat,
}

impl PathEnds {
    fn is_round(&self) -> bool {
        *self == PathEnds::Round
    }
}

/// What a list of points outlines, which says what its points take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Points {
    Polygon,
    Path,
    Tube,
    Wire,
}

/// Checks a polygon's, a path's or a tube's points with `check`: at least
/// three for a polygon, two for a line.
fn check_vertices<F>(
    points: &[Vertex<F>],
    holes: &[Vec<Vertex<F>>],
    kind: Points,
    check: &impl Fn(&Point<&F>, &str) -> Result<(), String>,
) -> Result<(), ProjectError> {
    let path = kind != Points::Polygon;
    let least = if path { 2 } else { 3 };
    let what = match kind {
        Points::Polygon => "a polygon",
        Points::Tube => "a tube",
        _ => "a path",
    };
    // A stretch stands for its samples.
    let count = |points: &[Vertex<F>]| -> usize { points.iter().map(Vertex::samples).sum() };
    if count(points) < least {
        return Err(ProjectError::InvalidShape(format!(
            "{what} needs at least {least} points, not {}",
            count(points)
        )));
    }
    for (index, point) in points.iter().enumerate() {
        point.check(&format!("points[{index}]"), kind, check)?;
    }
    if path && points[0].through.is_some() {
        return Err(ProjectError::InvalidShape(format!(
            "points[0].through: no edge comes into {what}'s first point"
        )));
    }
    for (h, hole) in holes.iter().enumerate() {
        if count(hole) < 3 {
            return Err(ProjectError::InvalidShape(format!(
                "holes[{h}] needs at least 3 points, not {}",
                count(hole)
            )));
        }
        for (index, point) in hole.iter().enumerate() {
            point.check(&format!("holes[{h}][{index}]"), Points::Polygon, check)?;
        }
    }
    Ok(())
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

pub static RADIUS: FieldSpec = FieldSpec::constant("radius", Quantity::Length)
    .positive()
    .per_copy();
pub static RADIUS_X: FieldSpec = FieldSpec::constant("x", Quantity::Length)
    .positive()
    .per_copy();
pub static RADIUS_Y: FieldSpec = FieldSpec::constant("y", Quantity::Length)
    .positive()
    .per_copy();
pub static FROM: FieldSpec = FieldSpec::constant("from", Quantity::Length).per_copy();
pub static TO: FieldSpec = FieldSpec::constant("to", Quantity::Length).per_copy();
pub static RADIUS_Z: FieldSpec = FieldSpec::constant("z", Quantity::Length)
    .positive()
    .per_copy();
pub static INNER_RADIUS: FieldSpec = FieldSpec::constant("inner_radius", Quantity::Length)
    .non_negative()
    .per_copy();
pub static OUTER_RADIUS: FieldSpec = FieldSpec::constant("outer_radius", Quantity::Length)
    .positive()
    .per_copy();
pub static START_ANGLE: FieldSpec = FieldSpec::constant("start_angle", Quantity::Angle).per_copy();
pub static END_ANGLE: FieldSpec = FieldSpec::constant("end_angle", Quantity::Angle).per_copy();
pub static FILLET: FieldSpec = FieldSpec::constant("fillet", Quantity::Length)
    .positive()
    .per_copy();
pub static CHAMFER: FieldSpec = FieldSpec::constant("chamfer", Quantity::Length)
    .positive()
    .per_copy();
pub static WIDTH: FieldSpec = FieldSpec::constant("width", Quantity::Length)
    .positive()
    .per_copy();
pub static TAPER: FieldSpec = FieldSpec::constant("taper", Quantity::Angle).per_copy();
pub static TWIST: FieldSpec = FieldSpec::constant("twist", Quantity::Angle).per_copy();
pub static AT: FieldSpec = FieldSpec::constant("at", Quantity::Length).per_copy();
pub static CONE_RADIUS: FieldSpec = FieldSpec::constant("radius", Quantity::Length)
    .non_negative()
    .per_copy();
pub static END_RADIUS: FieldSpec = FieldSpec::constant("end_radius", Quantity::Length)
    .non_negative()
    .per_copy();
pub static TUBE_RADIUS: FieldSpec = FieldSpec::constant("tube_radius", Quantity::Length)
    .positive()
    .per_copy();

/// The type names of shapes, as requests spell them and solvers list them.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    Box,
    Polygon,
    Path,
    Tube,
    Circle,
    Ellipse,
    Ring,
    Sphere,
    Ellipsoid,
    Cylinder,
    Extrusion,
    Cone,
    Torus,
    Revolve,
    Loft,
}

impl ShapeKind {
    pub fn name(self) -> &'static str {
        match self {
            ShapeKind::Box => "box",
            ShapeKind::Polygon => "polygon",
            ShapeKind::Path => "path",
            ShapeKind::Tube => "tube",
            ShapeKind::Circle => "circle",
            ShapeKind::Ellipse => "ellipse",
            ShapeKind::Ring => "ring",
            ShapeKind::Sphere => "sphere",
            ShapeKind::Ellipsoid => "ellipsoid",
            ShapeKind::Cylinder => "cylinder",
            ShapeKind::Extrusion => "extrusion",
            ShapeKind::Cone => "cone",
            ShapeKind::Torus => "torus",
            ShapeKind::Revolve => "revolve",
            ShapeKind::Loft => "loft",
        }
    }

    /// Whether the shape is a solid, 3D only; the others are plane shapes
    /// (and boxes, in every dimension).
    pub fn is_solid(self) -> bool {
        matches!(
            self,
            ShapeKind::Sphere
                | ShapeKind::Tube
                | ShapeKind::Ellipsoid
                | ShapeKind::Cylinder
                | ShapeKind::Extrusion
                | ShapeKind::Cone
                | ShapeKind::Torus
                | ShapeKind::Revolve
                | ShapeKind::Loft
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
            Shape::Box { min, max, bevels } => {
                fields.extend(min.prefixed_fields("min."));
                fields.extend(max.prefixed_fields("max."));
                for (index, bevel) in bevels.iter().enumerate() {
                    if let Some(fillet) = &bevel.fillet {
                        fields.push((format!("bevels[{index}].fillet"), &FILLET, fillet));
                    }
                    if let Some(chamfer) = &bevel.chamfer {
                        fields.push((format!("bevels[{index}].chamfer"), &CHAMFER, chamfer));
                    }
                }
            }
            Shape::Polygon { points, holes } => {
                for (index, point) in points.iter().enumerate() {
                    fields.extend(point.prefixed_fields(&format!("points[{index}].")));
                }
                for (h, hole) in holes.iter().enumerate() {
                    for (index, point) in hole.iter().enumerate() {
                        fields.extend(point.prefixed_fields(&format!("holes[{h}][{index}].")));
                    }
                }
            }
            Shape::Path { points, width, .. } => {
                for (index, point) in points.iter().enumerate() {
                    fields.extend(point.prefixed_fields(&format!("points[{index}].")));
                }
                fields.push(("width".to_owned(), &WIDTH, width));
            }
            Shape::Tube { points, radius, .. } => {
                for (index, point) in points.iter().enumerate() {
                    fields.extend(point.prefixed_fields(&format!("points[{index}].")));
                }
                fields.push(("radius".to_owned(), &RADIUS, radius));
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
            Shape::Cylinder { start, end, radius } => {
                fields.extend(start.prefixed_fields("start."));
                fields.extend(end.prefixed_fields("end."));
                fields.push(("radius".to_owned(), &RADIUS, radius));
            }
            Shape::Extrusion {
                from,
                to,
                profile,
                taper,
                ..
            } => {
                fields.push(("from".to_owned(), &FROM, from));
                fields.push(("to".to_owned(), &TO, to));
                optional(&mut fields, &TAPER, taper);
                fields.extend(
                    profile
                        .fields()
                        .into_iter()
                        .map(|(path, spec, value)| (format!("profile.{path}"), spec, value)),
                );
            }
            Shape::Cone {
                start,
                end,
                radius,
                end_radius,
            } => {
                fields.extend(start.prefixed_fields("start."));
                fields.extend(end.prefixed_fields("end."));
                fields.push(("radius".to_owned(), &CONE_RADIUS, radius));
                fields.push(("end_radius".to_owned(), &END_RADIUS, end_radius));
            }
            Shape::Torus {
                center,
                radius,
                tube_radius,
                ..
            } => {
                fields.extend(center.prefixed_fields("center."));
                fields.push(("radius".to_owned(), &RADIUS, radius));
                fields.push(("tube_radius".to_owned(), &TUBE_RADIUS, tube_radius));
            }
            Shape::Revolve {
                origin,
                profile,
                start_angle,
                end_angle,
                ..
            } => {
                if let Some(origin) = origin {
                    fields.extend(origin.prefixed_fields("origin."));
                }
                optional(&mut fields, &START_ANGLE, start_angle);
                optional(&mut fields, &END_ANGLE, end_angle);
                fields.extend(
                    profile
                        .fields()
                        .into_iter()
                        .map(|(path, spec, value)| (format!("profile.{path}"), spec, value)),
                );
            }
            Shape::Loft {
                sections,
                twist,
                origin,
                ..
            } => {
                for (k, section) in sections.iter().enumerate() {
                    fields.push((format!("sections[{k}].at"), &AT, &section.at));
                    fields.extend(section.profile.fields().into_iter().map(
                        |(path, spec, value)| {
                            (format!("sections[{k}].profile.{path}"), spec, value)
                        },
                    ));
                }
                optional(&mut fields, &TWIST, twist);
                if let Some(origin) = origin {
                    fields.extend(origin.prefixed_fields("origin."));
                }
            }
        }
        fields
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Shape<G> {
        match self {
            Shape::Box { min, max, bevels } => Shape::Box {
                min: min.map(f),
                max: max.map(f),
                bevels: bevels
                    .into_iter()
                    .map(|bevel| Bevel {
                        edges: bevel.edges,
                        fillet: bevel.fillet.map(|value| f(&FILLET, value)),
                        chamfer: bevel.chamfer.map(|value| f(&CHAMFER, value)),
                    })
                    .collect(),
            },
            Shape::Polygon { points, holes } => Shape::Polygon {
                points: points.into_iter().map(|point| point.map(f)).collect(),
                holes: holes
                    .into_iter()
                    .map(|hole| hole.into_iter().map(|point| point.map(f)).collect())
                    .collect(),
            },
            Shape::Path {
                points,
                width,
                ends,
            } => Shape::Path {
                points: points.into_iter().map(|point| point.map(f)).collect(),
                width: f(&WIDTH, width),
                ends,
            },
            Shape::Tube {
                points,
                radius,
                ends,
            } => Shape::Tube {
                points: points.into_iter().map(|point| point.map(f)).collect(),
                radius: f(&RADIUS, radius),
                ends,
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
            Shape::Cylinder { start, end, radius } => Shape::Cylinder {
                start: start.map(f),
                end: end.map(f),
                radius: f(&RADIUS, radius),
            },
            Shape::Extrusion {
                axis,
                from,
                to,
                profile,
                taper,
            } => Shape::Extrusion {
                axis,
                from: f(&FROM, from),
                to: f(&TO, to),
                profile: Box::new(profile.map(f)),
                taper: taper.map(|value| f(&TAPER, value)),
            },
            Shape::Cone {
                start,
                end,
                radius,
                end_radius,
            } => Shape::Cone {
                start: start.map(f),
                end: end.map(f),
                radius: f(&CONE_RADIUS, radius),
                end_radius: f(&END_RADIUS, end_radius),
            },
            Shape::Torus {
                center,
                axis,
                radius,
                tube_radius,
            } => Shape::Torus {
                center: center.map(f),
                axis,
                radius: f(&RADIUS, radius),
                tube_radius: f(&TUBE_RADIUS, tube_radius),
            },
            Shape::Revolve {
                axis,
                origin,
                profile,
                start_angle,
                end_angle,
            } => Shape::Revolve {
                axis,
                origin: origin.map(|origin| origin.map(f)),
                profile: Box::new(profile.map(f)),
                start_angle: start_angle.map(|value| f(&START_ANGLE, value)),
                end_angle: end_angle.map(|value| f(&END_ANGLE, value)),
            },
            Shape::Loft {
                axis,
                sections,
                twist,
                origin,
            } => Shape::Loft {
                axis,
                sections: sections
                    .into_iter()
                    .map(|section| LoftSection {
                        at: f(&AT, section.at),
                        profile: section.profile.map(f),
                    })
                    .collect(),
                twist: twist.map(|value| f(&TWIST, value)),
                origin: origin.map(|origin| origin.map(f)),
            },
        }
    }
}

impl<F> Shape<F> {
    /// The polygon through `points`, without arcs, bevels or holes.
    pub fn polygon(points: impl IntoIterator<Item = Point<F>>) -> Self {
        Shape::Polygon {
            points: points.into_iter().map(Vertex::from).collect(),
            holes: Vec::new(),
        }
    }

    pub fn kind(&self) -> ShapeKind {
        match self {
            Shape::Box { .. } => ShapeKind::Box,
            Shape::Polygon { .. } => ShapeKind::Polygon,
            Shape::Path { .. } => ShapeKind::Path,
            Shape::Tube { .. } => ShapeKind::Tube,
            Shape::Circle { .. } => ShapeKind::Circle,
            Shape::Ellipse { .. } => ShapeKind::Ellipse,
            Shape::Ring { .. } => ShapeKind::Ring,
            Shape::Sphere { .. } => ShapeKind::Sphere,
            Shape::Ellipsoid { .. } => ShapeKind::Ellipsoid,
            Shape::Cylinder { .. } => ShapeKind::Cylinder,
            Shape::Extrusion { .. } => ShapeKind::Extrusion,
            Shape::Cone { .. } => ShapeKind::Cone,
            Shape::Torus { .. } => ShapeKind::Torus,
            Shape::Revolve { .. } => ShapeKind::Revolve,
            Shape::Loft { .. } => ShapeKind::Loft,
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
            Shape::Box { min, max, bevels } => {
                min.check_plain_axes(dimension, "min")
                    .and_then(|()| max.check_plain_axes(dimension, "max"))
                    .map_err(mismatch)?;
                check_bevels(bevels, dimension)
            }
            Shape::Polygon { points, holes } => {
                check_vertices(points, holes, Points::Polygon, &|point, what| {
                    point.check_plain_axes(dimension, what)
                })
            }
            Shape::Path { points, .. } => {
                check_vertices(points, &[], Points::Path, &|point, what| {
                    point.check_plain_axes(dimension, what)
                })
            }
            Shape::Tube { points, .. } => {
                check_vertices(points, &[], Points::Tube, &|point, what| {
                    point.check_plain_axes(dimension, what)
                })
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
                profile.check_profile_axes(profile_axes(*axis), "a profile along", *axis)
            }
            Shape::Cone { start, end, .. } => start
                .check_plain_axes(dimension, "start")
                .and_then(|()| end.check_plain_axes(dimension, "end"))
                .map_err(mismatch),
            Shape::Torus { center, .. } => center
                .check_plain_axes(dimension, "center")
                .map_err(mismatch),
            Shape::Revolve {
                axis,
                origin,
                profile,
                start_angle,
                end_angle,
            } => {
                if start_angle.is_some() != end_angle.is_some() {
                    return Err(ProjectError::InvalidShape(
                        "a revolve's sector needs both start_angle and end_angle".into(),
                    ));
                }
                if let Some(origin) = origin {
                    origin
                        .check_plain_axes(dimension, "origin")
                        .map_err(mismatch)?;
                }
                if profile.kind().is_solid() {
                    return Err(ProjectError::InvalidShape(format!(
                        "a revolve's profile is a plane shape, not a {}",
                        profile.kind().name()
                    )));
                }
                profile.check_profile_axes(revolve_axes(*axis), "a profile about", *axis)
            }
            Shape::Loft { axis, sections, .. } => sections.iter().try_for_each(|section| {
                section
                    .profile
                    .check_profile_axes(profile_axes(*axis), "a profile along", *axis)
            }),
        }
    }

    /// Checks a plane shape as a profile in the plane of `plane`, an
    /// extrusion's along `axis` or a revolve's about it (`what`): its
    /// points give those two axes only.
    pub(crate) fn check_profile_axes(
        &self,
        plane: [Axis; 2],
        what_profile: &str,
        axis: Axis,
    ) -> Result<(), ProjectError> {
        let point = |point: &Point<&F>, what: &str| {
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
                            "profile.{what} gives {}, which {what_profile} {} does not have",
                            each.name(),
                            axis.name()
                        ));
                    }
                    _ => {}
                }
            }
            Ok(())
        };
        fn borrowed<F>(p: &Point<F>) -> Point<&F> {
            Point {
                anchor: p.anchor.clone(),
                x: p.x.as_ref(),
                y: p.y.as_ref(),
                z: p.z.as_ref(),
            }
        }
        let result = match self {
            Shape::Box { min, max, bevels } => {
                point(&borrowed(min), "min")
                    .and_then(|()| point(&borrowed(max), "max"))
                    .map_err(ProjectError::DimensionMismatch)?;
                let bevels: Vec<_> = bevels
                    .iter()
                    .map(|bevel| Bevel {
                        edges: plane_edge_names(&bevel.edges, plane),
                        fillet: bevel.fillet.as_ref(),
                        chamfer: bevel.chamfer.as_ref(),
                    })
                    .collect();
                return check_bevels(&bevels, Dimension::Two);
            }
            Shape::Polygon { points, holes } => {
                return check_vertices(
                    points,
                    holes,
                    Points::Polygon,
                    &|p: &Point<&F>, what: &str| point(p, what),
                );
            }
            Shape::Path { points, .. } => {
                return check_vertices(points, &[], Points::Path, &|p: &Point<&F>, what: &str| {
                    point(p, what)
                });
            }
            Shape::Circle { center, .. } | Shape::Ellipse { center, .. } => {
                point(&borrowed(center), "center")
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
                point(&borrowed(center), "center")
            }
            Shape::Sphere { .. }
            | Shape::Tube { .. }
            | Shape::Ellipsoid { .. }
            | Shape::Cylinder { .. }
            | Shape::Extrusion { .. }
            | Shape::Cone { .. }
            | Shape::Torus { .. }
            | Shape::Revolve { .. }
            | Shape::Loft { .. } => Ok(()),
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

impl Shape<Real> {
    /// A 2D rectangle of values from (`x0`, `z0`) to (`x1`, `z1`).
    pub fn rectangle_values((x0, z0): (Real, Real), (x1, z1): (Real, Real)) -> Self {
        Shape::Box {
            min: Point::xz(x0, z0),
            max: Point::xz(x1, z1),
            bevels: Vec::new(),
        }
    }
}

impl Shape<String> {
    /// A box along z, as 1D projects use: the interval from `start` to
    /// `end`.
    pub fn interval(start: impl Into<String>, end: impl Into<String>) -> Self {
        Shape::Box {
            min: Point::z(start.into()),
            max: Point::z(end.into()),
            bevels: Vec::new(),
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
            bevels: Vec::new(),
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
            enabled: patch.enabled,
            transform: patch.transform,
            parent: patch.parent.map(|parent| parent.map(NodeRef::Id)),
            index: patch.index,
            ..NodePatch::default()
        }
    }
}

//! Shapes as geometry: their outlines in meters and radians, with bounds,
//! containment and the checks that make a shape valid. The model uses them
//! for the domain's extent and its issues; solvers, to fill their cells.

use crate::{
    Real,
    data::{
        contours::{self, Piece},
        domain::Dimension,
        field::FieldSet,
        geometry::{Axis, Bounds, Point},
        model::{Body, ModelObject},
        node::Operation,
        object::{
            Bevel, PathEnds, Shape, Vertex, bevel_edges, box_edge, box_edge_name, plane_edge_names,
            profile_axes, revolve_axes,
        },
        transform::Affine,
    },
    expressions::engine::ExpressionValue,
};
use std::f64::consts::TAU;

mod distance;
pub mod loft;
pub mod tube;

pub use distance::{Exact, Face};

/// A shape's outline, its fields evaluated in SI units.
#[derive(Debug, Clone, PartialEq)]
pub enum Outline {
    /// A 1D box: the interval along z.
    Interval { start: Real, end: Real },
    /// Vertices in order, the last joined to the first, as (x, z).
    Polygon(Vec<[Real; 2]>),
    /// The points `center + axes·(cos t, sin t)`: `axes` holds rows, its
    /// columns are the two semi-axes, which a transform may skew.
    Ellipse {
        center: [Real; 2],
        axes: [[Real; 2]; 2],
    },
    /// The points `center + axes·(r cos t, r sin t)` for r between the
    /// radii, and t in the sector from `start` over `sweep` (below a full
    /// turn) when there is one. Untransformed, `axes` is the identity and t
    /// turns counterclockwise.
    Ring {
        center: [Real; 2],
        axes: [[Real; 2]; 2],
        inner: Real,
        outer: Real,
        sector: Option<(Real, Real)>,
    },
    /// Loops of straight and circular pieces in the shape's own (x, z),
    /// at `center + axes·q`: what is inside an odd number of them. A
    /// polygon with arcs, bevels or holes.
    Contour {
        center: [Real; 2],
        axes: [[Real; 2]; 2],
        loops: Vec<Vec<Piece>>,
    },
    /// The points within `half` of the line of `pieces`, in the shape's
    /// own (x, z), at `center + axes·q`, its ends as `ends` says: a path.
    Trace {
        center: [Real; 2],
        axes: [[Real; 2]; 2],
        pieces: Vec<Piece>,
        half: Real,
        ends: PathEnds,
    },
    /// A 3D shape: `solid` as written, moved by `map`. `inverse` takes a
    /// point back into the solid's own coordinates.
    Solid {
        solid: Solid,
        map: Affine,
        inverse: Affine,
    },
    /// Its operands combined, in order, plane or solid alike: never empty.
    Boolean {
        operation: Operation,
        operands: Vec<Outline>,
    },
    /// A 3D boolean with edges beveled: `inner` turned over where each
    /// cut says, in order.
    Beveled {
        inner: Box<Outline>,
        cuts: Vec<crate::data::edge_bevels::EdgeCut>,
    },
    /// The points within `distance` of `inner` outside it, or at least
    /// −`distance` inside it when negative.
    Offset { inner: Box<Outline>, distance: Real },
    /// A wall along `inner`'s surface, reaching `out` outside it and
    /// `into` it; `open` faces of its solid have none, the wall flush
    /// with them.
    Shell {
        inner: Box<Outline>,
        out: Real,
        into: Real,
        open: Vec<Face>,
    },
}

/// A 3D shape in its own coordinates, before its transform.
#[derive(Debug, Clone, PartialEq)]
pub enum Solid {
    /// `bevels` by edge number ([`box_edge`]).
    Box {
        min: [Real; 3],
        max: [Real; 3],
        bevels: Box<[Option<EdgeBevel>; 12]>,
    },
    /// A sphere has equal radii.
    Ellipsoid {
        center: [Real; 3],
        radii: [Real; 3],
    },
    Cylinder {
        start: [Real; 3],
        end: [Real; 3],
        radius: Real,
    },
    /// `profile` is a plane outline whose (x, z) are the profile's two
    /// axes ([`profile_axes`]).
    /// `taper` is how far the sides move in per unit along the axis, from
    /// `from`: the tangent of the taper angle.
    Extrusion {
        axis: Axis,
        from: Real,
        to: Real,
        profile: Box<Outline>,
        taper: Real,
    },
    /// Radii at the start and the end.
    Cone {
        start: [Real; 3],
        end: [Real; 3],
        radii: [Real; 2],
    },
    Torus {
        center: [Real; 3],
        axis: Axis,
        radius: Real,
        tube: Real,
    },
    /// `profile` is a plane outline in (x, z) = ([`revolve_axes`]),
    /// absolute: its x is `origin`'s plus the distance from the axis.
    /// `sector` is (start, sweep) below a full turn, the first other axis
    /// turning towards the second.
    Revolve {
        axis: Axis,
        origin: [Real; 3],
        profile: Box<Outline>,
        sector: Option<(Real, Real)>,
    },
    /// A closed triangle mesh.
    Mesh(crate::data::mesh::MeshData),
    /// The points within a radius of a line.
    Tube(tube::TubeSolid),
    Loft(loft::LoftSolid),
}

/// A box edge's bevel: a fillet of radius `size`, or a chamfer `size`
/// from the edge along both faces.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EdgeBevel {
    pub fillet: bool,
    pub size: Real,
}

/// The bevels a box's `bevels` give each edge, later ones replacing
/// earlier; a box's edges named by its own `plane` axes when it is a
/// profile.
fn edge_bevels(
    bevels: &[Bevel<Real>],
    dimension: Dimension,
) -> Result<[Option<EdgeBevel>; 12], ShapeError> {
    let mut out = [None; 12];
    for (index, bevel) in bevels.iter().enumerate() {
        let edges = bevel_edges(&bevel.edges, dimension)
            .map_err(|message| ShapeError::Invalid(format!("bevels[{index}].edges: {message}")))?;
        let value = match (bevel.fillet, bevel.chamfer) {
            (Some(size), None) => EdgeBevel { fillet: true, size },
            (None, Some(size)) => EdgeBevel {
                fillet: false,
                size,
            },
            _ => {
                return Err(ShapeError::Invalid(format!(
                    "bevels[{index}] takes a fillet or a chamfer: one of the two"
                )));
            }
        };
        for e in edges {
            out[e] = Some(value);
        }
    }
    Ok(out)
}

/// Checks that bevels along each face fit: two on parallel edges of a
/// face need no more than its width between them.
fn check_bevel_room(
    min: [Real; 3],
    max: [Real; 3],
    bevels: &[Option<EdgeBevel>; 12],
) -> Result<(), ShapeError> {
    for c in 0..3 {
        let (a, b) = ((c + 1) % 3, (c + 2) % 3);
        for sa in 0..2 {
            for sb in 0..2 {
                let e = box_edge(c, sa, sb);
                let Some(here) = bevels[e] else { continue };
                // Across a (on the face of b) and across b (on the face of a).
                for (other, across) in [(box_edge(c, 1 - sa, sb), a), (box_edge(c, sa, 1 - sb), b)]
                {
                    let there = bevels[other];
                    if there.is_some() && other < e {
                        continue;
                    }
                    let there = there.map_or(0.0, |bevel| bevel.size);
                    let width = max[across] - min[across];
                    if here.size + there > width * (1.0 + 1e-12) {
                        let between = if there > 0.0 {
                            format!("{} and {}", box_edge_name(e), box_edge_name(other))
                        } else {
                            box_edge_name(e)
                        };
                        return Err(ShapeError::Invalid(format!(
                            "the bevels on {between} need more than the {} along {}",
                            crate::data::units::length_text(width),
                            ["x", "y", "z"][across]
                        )));
                    }
                }
            }
        }
    }
    Ok(())
}

/// The radial unit vectors of the plane across `axis`: its first and
/// second other axes ([`profile_axes`]).
fn across(axis: Axis) -> (usize, usize, usize) {
    let [a, b] = profile_axes(axis);
    (index(a), index(b), index(axis))
}

fn xyz(point: &Point<Real>) -> [Real; 3] {
    [
        point.x.unwrap_or(0.0),
        point.y.unwrap_or(0.0),
        point.z.unwrap_or(0.0),
    ]
}

fn index(axis: Axis) -> usize {
    match axis {
        Axis::X => 0,
        Axis::Y => 1,
        Axis::Z => 2,
    }
}

impl Solid {
    fn new(shape: &Shape<Real>) -> Result<Self, ShapeError> {
        let invalid = |message: String| Err(ShapeError::Invalid(message));
        match shape {
            Shape::Box { min, max, bevels } => {
                let (min, max) = (xyz(min), xyz(max));
                for axis in Axis::ALL {
                    let (start, end) = (min[index(axis)], max[index(axis)]);
                    if start >= end {
                        return Err(ShapeError::Empty { axis, start, end });
                    }
                }
                let bevels = edge_bevels(bevels, Dimension::Three)?;
                check_bevel_room(min, max, &bevels)?;
                Ok(Solid::Box {
                    min,
                    max,
                    bevels: Box::new(bevels),
                })
            }
            Shape::Cone {
                start,
                end,
                radius,
                end_radius,
            } => {
                let (start, end) = (xyz(start), xyz(end));
                let radii = [*radius, *end_radius];
                if radii[0] <= 0.0 && radii[1] <= 0.0 {
                    return invalid("a cone needs a radius above 0 at one end at least".into());
                }
                let length = (0..3)
                    .map(|i| (end[i] - start[i]).powi(2))
                    .sum::<Real>()
                    .sqrt();
                if length <= 1e-12 * radius.max(*end_radius) {
                    return invalid("the cone's start and end are the same point".into());
                }
                Ok(Solid::Cone { start, end, radii })
            }
            Shape::Torus {
                center,
                axis,
                radius,
                tube_radius,
            } => {
                if tube_radius > radius {
                    return invalid(format!(
                        "the tube radius {} is above the radius {}",
                        crate::data::units::length_text(*tube_radius),
                        crate::data::units::length_text(*radius)
                    ));
                }
                Ok(Solid::Torus {
                    center: xyz(center),
                    axis: *axis,
                    radius: *radius,
                    tube: *tube_radius,
                })
            }
            Shape::Revolve {
                axis,
                origin,
                profile,
                start_angle,
                end_angle,
            } => {
                let origin = origin.as_ref().map_or([0.0; 3], xyz);
                let profile = plane_profile(profile, revolve_axes(*axis), "a revolve's")?;
                let bounds = profile.bounds();
                let (u, _, _) = across(*axis);
                let reach = bounds.max.x.unwrap_or(0.0) - origin[u];
                let near = bounds.min.x.unwrap_or(0.0) - origin[u];
                if near < -1e-9 * reach.abs().max(Real::MIN_POSITIVE) {
                    return invalid(format!(
                        "the profile reaches {} across the axis; it lies on one side of it",
                        crate::data::units::length_text(-near)
                    ));
                }
                if reach <= 0.0 {
                    return invalid("the profile lies on the axis".into());
                }
                let sector = match (start_angle, end_angle) {
                    (Some(start), Some(end)) => {
                        let delta = end - start;
                        let sweep = delta.rem_euclid(TAU);
                        (delta.abs() < TAU - 1e-12 && sweep > 1e-12)
                            .then(|| (start.rem_euclid(TAU), sweep))
                    }
                    _ => None,
                };
                Ok(Solid::Revolve {
                    axis: *axis,
                    origin,
                    profile: Box::new(profile),
                    sector,
                })
            }
            Shape::Sphere { center, radius } => Ok(Solid::Ellipsoid {
                center: xyz(center),
                radii: [*radius; 3],
            }),
            Shape::Ellipsoid { center, radii } => Ok(Solid::Ellipsoid {
                center: xyz(center),
                radii: [radii.x, radii.y, radii.z],
            }),
            Shape::Tube {
                points,
                radius,
                ends,
            } => {
                let line = tube::tube_line(points).map_err(ShapeError::Invalid)?;
                if line.closed && *ends == PathEnds::Flat {
                    return invalid(
                        "a tube whose last point is its first is a ring, with no ends to cut flat"
                            .into(),
                    );
                }
                Ok(Solid::Tube(tube::TubeSolid {
                    line,
                    radius: *radius,
                    flat: *ends == PathEnds::Flat,
                }))
            }
            Shape::Loft {
                axis,
                sections,
                twist,
                origin,
            } => {
                let plane = profile_axes(*axis);
                let sections = sections
                    .iter()
                    .enumerate()
                    .map(|(k, section)| {
                        loft::profile_loops(&section.profile, plane)
                            .map(|loops| (section.at, loops))
                            .map_err(|reason| format!("sheet {k}: {reason}"))
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(ShapeError::Invalid)?;
                let origin = origin.as_ref().map_or([0.0; 2], |origin| {
                    plane.map(|axis| origin.get(axis).copied().unwrap_or(0.0))
                });
                loft::LoftSolid::new(*axis, plane, sections, twist.unwrap_or(0.0), origin)
                    .map(Solid::Loft)
                    .map_err(ShapeError::Invalid)
            }
            Shape::Cylinder { start, end, radius } => {
                let (start, end) = (xyz(start), xyz(end));
                let length = (0..3)
                    .map(|i| (end[i] - start[i]).powi(2))
                    .sum::<Real>()
                    .sqrt();
                if length <= 1e-12 * radius {
                    return invalid("the cylinder's start and end are the same point".into());
                }
                Ok(Solid::Cylinder {
                    start,
                    end,
                    radius: *radius,
                })
            }
            Shape::Extrusion {
                axis,
                from,
                to,
                profile,
                taper,
            } => {
                if from >= to {
                    return Err(ShapeError::Empty {
                        axis: *axis,
                        start: *from,
                        end: *to,
                    });
                }
                let profile = plane_profile(profile, profile_axes(*axis), "an extrusion's")?;
                let taper = match taper {
                    None => 0.0,
                    Some(angle) => {
                        if angle.abs() >= std::f64::consts::FRAC_PI_2 - 1e-9 {
                            return invalid(format!(
                                "the taper of {}° is not below 90° either way",
                                angle.to_degrees()
                            ));
                        }
                        if *angle != 0.0 && profile.depth([0.0, 0.0]).is_none() {
                            return invalid(
                                "a taper needs a polygon, a path, a box, a circle or a ring \
                                 as the profile"
                                    .into(),
                            );
                        }
                        angle.tan()
                    }
                };
                Ok(Solid::Extrusion {
                    axis: *axis,
                    from: *from,
                    to: *to,
                    profile: Box::new(profile),
                    taper,
                })
            }
            other => invalid(format!("{} shapes are not solids", other.kind().name())),
        }
    }

    /// The smallest axis-aligned box around the solid, in its own
    /// coordinates.
    fn bounds(&self) -> ([Real; 3], [Real; 3]) {
        match self {
            Solid::Box { min, max, .. } => (*min, *max),
            Solid::Mesh(mesh) => mesh.0.bounds(),
            Solid::Tube(tube) => tube.bounds(),
            Solid::Loft(loft) => loft.bounds(),
            Solid::Cone {
                start, end, radii, ..
            } => {
                let d: [Real; 3] = std::array::from_fn(|i| end[i] - start[i]);
                let length = d.iter().map(|v| v * v).sum::<Real>().sqrt();
                let reach = |r: Real, i: usize| r * (1.0 - (d[i] / length).powi(2)).max(0.0).sqrt();
                (
                    std::array::from_fn(|i| {
                        (start[i] - reach(radii[0], i)).min(end[i] - reach(radii[1], i))
                    }),
                    std::array::from_fn(|i| {
                        (start[i] + reach(radii[0], i)).max(end[i] + reach(radii[1], i))
                    }),
                )
            }
            Solid::Torus {
                center,
                axis,
                radius,
                tube,
            } => {
                let w = index(*axis);
                let reach: [Real; 3] =
                    std::array::from_fn(|i| if i == w { *tube } else { radius + tube });
                (
                    std::array::from_fn(|i| center[i] - reach[i]),
                    std::array::from_fn(|i| center[i] + reach[i]),
                )
            }
            Solid::Revolve {
                axis,
                origin,
                profile,
                sector,
            } => {
                let (u, v, w) = across(*axis);
                let flat = profile.bounds();
                let near = (flat.min.x.unwrap_or(0.0) - origin[u]).max(0.0);
                let far = flat.max.x.unwrap_or(0.0) - origin[u];
                let mut min = [0.0; 3];
                let mut max = [0.0; 3];
                min[w] = flat.min.z.unwrap_or(0.0);
                max[w] = flat.max.z.unwrap_or(0.0);
                let (start, sweep) = sector.unwrap_or((0.0, TAU));
                // Its ends at both radii, and its far edge where the sector
                // holds each way across.
                let mut angles = vec![start, start + sweep];
                for k in 0..4 {
                    let angle = k as Real * std::f64::consts::FRAC_PI_2;
                    if (angle - start).rem_euclid(TAU) <= sweep {
                        angles.push(angle);
                    }
                }
                let (mut lo, mut hi) = ([Real::INFINITY; 2], [Real::NEG_INFINITY; 2]);
                for angle in angles {
                    for r in [near, far] {
                        let at = [r * angle.cos(), r * angle.sin()];
                        for k in 0..2 {
                            lo[k] = lo[k].min(at[k]);
                            hi[k] = hi[k].max(at[k]);
                        }
                    }
                }
                for (k, i) in [(0, u), (1, v)] {
                    min[i] = origin[i] + lo[k];
                    max[i] = origin[i] + hi[k];
                }
                (min, max)
            }
            Solid::Ellipsoid { center, radii } => (
                std::array::from_fn(|i| center[i] - radii[i]),
                std::array::from_fn(|i| center[i] + radii[i]),
            ),
            Solid::Cylinder {
                start, end, radius, ..
            } => {
                let d: [Real; 3] = std::array::from_fn(|i| end[i] - start[i]);
                let length = d.iter().map(|v| v * v).sum::<Real>().sqrt();
                // A disk of the radius normal to the axis reaches
                // r·√(1 − dᵢ²) along each axis.
                let reach: [Real; 3] = std::array::from_fn(|i| {
                    radius * (1.0 - (d[i] / length).powi(2)).max(0.0).sqrt()
                });
                (
                    std::array::from_fn(|i| start[i].min(end[i]) - reach[i]),
                    std::array::from_fn(|i| start[i].max(end[i]) + reach[i]),
                )
            }
            Solid::Extrusion {
                axis,
                from,
                to,
                profile,
                taper,
            } => {
                let flat = profile.bounds();
                // A side leaning out reaches past the profile at the far end.
                let grow = (-(to - from) * taper).max(0.0);
                let [a, b] = profile_axes(*axis);
                let mut min = [0.0; 3];
                let mut max = [0.0; 3];
                min[index(*axis)] = *from;
                max[index(*axis)] = *to;
                min[index(a)] = flat.min.x.unwrap_or(0.0) - grow;
                max[index(a)] = flat.max.x.unwrap_or(0.0) + grow;
                min[index(b)] = flat.min.z.unwrap_or(0.0) - grow;
                max[index(b)] = flat.max.z.unwrap_or(0.0) + grow;
                (min, max)
            }
        }
    }

    /// Whether `p`, in the solid's own coordinates, lies in it, its surface
    /// included.
    fn contains(&self, p: [Real; 3]) -> bool {
        match self {
            Solid::Mesh(mesh) => mesh.0.contains(p),
            Solid::Tube(tube) => tube.contains(p),
            Solid::Loft(loft) => loft.contains(p),
            Solid::Box { min, max, bevels } => {
                (0..3).all(|i| p[i] >= min[i] && p[i] <= max[i])
                    && (bevels.iter().all(Option::is_none)
                        || beveled_box(min, max, bevels, p).0
                            <= 1e-12 * (0..3).map(|i| max[i] - min[i]).fold(0.0, Real::max))
            }
            Solid::Cone { start, end, radii } => {
                let d: [Real; 3] = std::array::from_fn(|i| end[i] - start[i]);
                let w: [Real; 3] = std::array::from_fn(|i| p[i] - start[i]);
                let dd: Real = d.iter().map(|v| v * v).sum();
                let t = (0..3).map(|i| w[i] * d[i]).sum::<Real>() / dd;
                let tolerance = 1e-12;
                if !(-tolerance..=1.0 + tolerance).contains(&t) {
                    return false;
                }
                let r = (0..3)
                    .map(|i| (w[i] - t * d[i]).powi(2))
                    .sum::<Real>()
                    .sqrt();
                let at = |pair: &[Real; 2]| pair[0] + (pair[1] - pair[0]) * t;
                let slack = tolerance * radii[0].max(radii[1]);
                r <= at(radii) + slack
            }
            Solid::Torus {
                center,
                axis,
                radius,
                tube,
            } => {
                let (u, v, w) = across(*axis);
                let rho = (p[u] - center[u]).hypot(p[v] - center[v]);
                (rho - radius).hypot(p[w] - center[w]) <= tube * (1.0 + 1e-12)
            }
            Solid::Revolve {
                axis,
                origin,
                profile,
                sector,
            } => {
                let (u, v, w) = across(*axis);
                let (du, dv) = (p[u] - origin[u], p[v] - origin[v]);
                let rho = du.hypot(dv);
                if let Some((start, sweep)) = sector
                    && rho > 0.0
                    && (dv.atan2(du) - start).rem_euclid(TAU) > sweep + 1e-12
                {
                    return false;
                }
                profile.contains(&Point::xz(origin[u] + rho, p[w]))
            }
            Solid::Ellipsoid { center, radii } => {
                (0..3)
                    .map(|i| ((p[i] - center[i]) / radii[i]).powi(2))
                    .sum::<Real>()
                    <= 1.0 + 1e-12
            }
            Solid::Cylinder { start, end, radius } => {
                let d: [Real; 3] = std::array::from_fn(|i| end[i] - start[i]);
                let w: [Real; 3] = std::array::from_fn(|i| p[i] - start[i]);
                let dd: Real = d.iter().map(|v| v * v).sum();
                let t = (0..3).map(|i| w[i] * d[i]).sum::<Real>() / dd;
                let tolerance = 1e-12;
                if !(-tolerance..=1.0 + tolerance).contains(&t) {
                    return false;
                }
                let r2: Real = (0..3).map(|i| (w[i] - t * d[i]).powi(2)).sum();
                let slack = tolerance * radius;
                r2 <= (radius + slack).powi(2)
            }
            Solid::Extrusion {
                axis,
                from,
                to,
                profile,
                taper,
            } => {
                let w = p[index(*axis)];
                // A sheet's plane, against rounding where a map moved it.
                let slack = if from == to {
                    1e-9 * from.abs().max(1e-3)
                } else {
                    0.0
                };
                if w < from - slack || w > to + slack {
                    return false;
                }
                let [a, b] = profile_axes(*axis);
                profile.contains_at([p[index(a)], p[index(b)]], (w - from) * taper)
            }
        }
    }
}

/// A profile in the plane of `plane` as a plane outline: its first axis
/// as x, its second as z.
pub(crate) fn plane_profile(
    profile: &Shape<Real>,
    plane: [Axis; 2],
    whose: &str,
) -> Result<Outline, ShapeError> {
    let [a, b] = plane;
    let flat_point = |point: Point<Real>| Point {
        anchor: None,
        x: point.get(a).copied(),
        y: None,
        z: point.get(b).copied(),
    };
    let vertex = |v: Vertex<Real>| {
        let at = Point {
            anchor: None,
            x: v.x,
            y: v.y,
            z: v.z,
        };
        Vertex {
            through: v.through.map(flat_point),
            ..Vertex::from(flat_point(at))
        }
        .with_bevels(v.fillet, v.chamfer)
    };
    let vertices = |points: Vec<Vertex<Real>>| points.into_iter().map(vertex).collect();
    let flat = match profile.clone() {
        Shape::Box { min, max, bevels } => Shape::Box {
            min: flat_point(min),
            max: flat_point(max),
            bevels: bevels
                .into_iter()
                .map(|bevel| Bevel {
                    edges: plane_edge_names(&bevel.edges, plane),
                    ..bevel
                })
                .collect(),
        },
        Shape::Polygon { points, holes } => Shape::Polygon {
            points: vertices(points),
            holes: holes.into_iter().map(vertices).collect(),
        },
        Shape::Path {
            points,
            width,
            ends,
        } => Shape::Path {
            points: vertices(points),
            width,
            ends,
        },
        Shape::Circle { center, radius } => Shape::Circle {
            center: flat_point(center),
            radius,
        },
        Shape::Ellipse { center, radii } => Shape::Ellipse {
            center: flat_point(center),
            radii,
        },
        Shape::Ring {
            center,
            inner_radius,
            outer_radius,
            start_angle,
            end_angle,
        } => Shape::Ring {
            center: flat_point(center),
            inner_radius,
            outer_radius,
            start_angle,
            end_angle,
        },
        other => {
            return Err(ShapeError::Invalid(format!(
                "{whose} profile is a plane shape, not a {}",
                other.kind().name()
            )));
        }
    };
    Outline::new(&flat, Dimension::Two)
}

/// How far `p` lies outside a beveled box, its surface at 0 (negative
/// inside), and the outward normal of the face, edge or corner nearest:
/// the most violated of its faces, its bevels' round or flat cuts, and the
/// balls of corners where three fillets of one radius meet.
pub(crate) fn beveled_box(
    min: &[Real; 3],
    max: &[Real; 3],
    bevels: &[Option<EdgeBevel>; 12],
    p: [Real; 3],
) -> (Real, [Real; 3]) {
    // Inward distance to each face, and its outward normal's sign.
    let depth = |axis: usize, side: usize| {
        if side == 0 {
            p[axis] - min[axis]
        } else {
            max[axis] - p[axis]
        }
    };
    let sign = |side: usize| if side == 0 { -1.0 } else { 1.0 };
    let mut best = (Real::NEG_INFINITY, [0.0; 3]);
    let mut consider = |value: Real, normal: [Real; 3]| {
        if value > best.0 {
            best = (value, normal);
        }
    };
    for axis in 0..3 {
        for side in 0..2 {
            let mut normal = [0.0; 3];
            normal[axis] = sign(side);
            consider(-depth(axis, side), normal);
        }
    }
    for c in 0..3 {
        let (a, b) = ((c + 1) % 3, (c + 2) % 3);
        for sa in 0..2 {
            for sb in 0..2 {
                let Some(bevel) = bevels[box_edge(c, sa, sb)] else {
                    continue;
                };
                let (da, db) = (depth(a, sa), depth(b, sb));
                let s = bevel.size;
                if da >= s || db >= s {
                    continue;
                }
                let mut normal = [0.0; 3];
                if bevel.fillet {
                    let (ea, eb) = (s - da, s - db);
                    let reach = ea.hypot(eb);
                    if reach > 0.0 {
                        normal[a] = sign(sa) * ea / reach;
                        normal[b] = sign(sb) * eb / reach;
                    }
                    consider(reach - s, normal);
                } else {
                    let half = std::f64::consts::FRAC_1_SQRT_2;
                    normal[a] = sign(sa) * half;
                    normal[b] = sign(sb) * half;
                    consider((s - da - db) * half, normal);
                }
            }
        }
    }
    for corner in 0..8 {
        let sides = [corner & 1, (corner >> 1) & 1, (corner >> 2) & 1];
        let edges = (0..3).map(|c| bevels[box_edge(c, sides[(c + 1) % 3], sides[(c + 2) % 3])]);
        let mut radius = None;
        let mut ball = true;
        for edge in edges {
            match (edge, radius) {
                (Some(EdgeBevel { fillet: true, size }), None) => radius = Some(size),
                (Some(EdgeBevel { fillet: true, size }), Some(r))
                    if (size - r).abs() <= 1e-12 * r => {}
                _ => ball = false,
            }
        }
        let Some(r) = radius.filter(|_| ball) else {
            continue;
        };
        let e: [Real; 3] = std::array::from_fn(|axis| r - depth(axis, sides[axis]));
        if e.iter().any(|&v| v <= 0.0) {
            continue;
        }
        let reach = (e[0] * e[0] + e[1] * e[1] + e[2] * e[2]).sqrt();
        consider(
            reach - r,
            std::array::from_fn(|axis| sign(sides[axis]) * e[axis] / reach),
        );
    }
    best
}

/// Why a shape is not valid, for the model's issues.
#[derive(Debug, Clone, PartialEq)]
pub enum ShapeError {
    /// A box no wider than zero along `axis`.
    Empty {
        axis: Axis,
        start: Real,
        end: Real,
    },
    Invalid(String),
}

/// The shape's values when every field is constant.
pub fn constant_shape(shape: &Shape<ExpressionValue>) -> Option<Shape<Real>> {
    let values = shape.clone().map(&mut |_, value| value.constant());
    values
        .fields()
        .iter()
        .all(|(_, _, value)| value.is_some())
        .then(|| values.map(&mut |_, value| value.expect("checked")))
}

const IDENTITY: [[Real; 2]; 2] = [[1.0, 0.0], [0.0, 1.0]];

fn times(m: &[[Real; 2]; 2], [x, z]: [Real; 2]) -> [Real; 2] {
    [m[0][0] * x + m[0][1] * z, m[1][0] * x + m[1][1] * z]
}

fn product(a: &[[Real; 2]; 2], b: &[[Real; 2]; 2]) -> [[Real; 2]; 2] {
    std::array::from_fn(|row| {
        std::array::from_fn(|col| a[row][0] * b[0][col] + a[row][1] * b[1][col])
    })
}

/// (x, z) in the frame of `axes` about `center`, or `None` when `axes` is
/// singular.
fn local(axes: &[[Real; 2]; 2], center: [Real; 2], [x, z]: [Real; 2]) -> Option<[Real; 2]> {
    let det = axes[0][0] * axes[1][1] - axes[0][1] * axes[1][0];
    if det == 0.0 {
        return None;
    }
    let (dx, dz) = (x - center[0], z - center[1]);
    Some([
        (axes[1][1] * dx - axes[0][1] * dz) / det,
        (axes[0][0] * dz - axes[1][0] * dx) / det,
    ])
}

/// Half the extent along x and z of `axes·(cos t, sin t)` over every t.
fn half_extent(axes: &[[Real; 2]; 2]) -> [Real; 2] {
    [axes[0][0].hypot(axes[0][1]), axes[1][0].hypot(axes[1][1])]
}

fn xz(point: &Point<Real>) -> [Real; 2] {
    [point.x.unwrap_or(0.0), point.z.unwrap_or(0.0)]
}

/// Twice the signed area of a polygon.
fn twice_area(points: &[[Real; 2]]) -> Real {
    points
        .iter()
        .enumerate()
        .map(|(index, a)| {
            let b = points[(index + 1) % points.len()];
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

fn orientation(a: [Real; 2], b: [Real; 2], c: [Real; 2]) -> Real {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Whether segments a–b and c–d share a point.
fn segments_meet(a: [Real; 2], b: [Real; 2], c: [Real; 2], d: [Real; 2]) -> bool {
    let within = |p: [Real; 2], q: [Real; 2], r: [Real; 2]| {
        r[0] >= p[0].min(q[0])
            && r[0] <= p[0].max(q[0])
            && r[1] >= p[1].min(q[1])
            && r[1] <= p[1].max(q[1])
    };
    let (o1, o2, o3, o4) = (
        orientation(a, b, c),
        orientation(a, b, d),
        orientation(c, d, a),
        orientation(c, d, b),
    );
    if o1 * o2 < 0.0 && o3 * o4 < 0.0 {
        return true;
    }
    (o1 == 0.0 && within(a, b, c))
        || (o2 == 0.0 && within(a, b, d))
        || (o3 == 0.0 && within(c, d, a))
        || (o4 == 0.0 && within(c, d, b))
}

/// The first two edges that cross or touch, other than neighbors at their
/// shared vertex.
fn crossing_edges(points: &[[Real; 2]]) -> Option<(usize, usize)> {
    let n = points.len();
    for i in 0..n {
        for j in i + 1..n {
            let neighbors = j == i + 1 || (i == 0 && j == n - 1);
            if neighbors {
                continue;
            }
            if segments_meet(
                points[i],
                points[(i + 1) % n],
                points[j],
                points[(j + 1) % n],
            ) {
                return Some((i, j));
            }
        }
    }
    None
}

fn place(center: &[Real; 2], axes: &[[Real; 2]; 2], q: [Real; 2]) -> [Real; 2] {
    let m = times(axes, q);
    [center[0] + m[0], center[1] + m[1]]
}

/// The box around pieces at `center + axes·q`, grown by `half` of their
/// own units either side, as a trace's width is.
fn pieces_bounds<'a>(
    center: &[Real; 2],
    axes: &[[Real; 2]; 2],
    pieces: impl Iterator<Item = &'a Piece>,
    half: Real,
) -> ([Real; 2], [Real; 2]) {
    let mut low = [Real::INFINITY; 2];
    let mut high = [Real::NEG_INFINITY; 2];
    let reach = half_extent(axes).map(|r| r * half);
    for piece in pieces {
        for (i, row) in axes.iter().enumerate() {
            for q in piece.extremes(*row) {
                let p = place(center, axes, q);
                low[i] = low[i].min(p[i] - reach[i]);
                high[i] = high[i].max(p[i] + reach[i]);
            }
        }
    }
    (low, high)
}

/// The largest coordinate of the pieces' ends, for tolerances.
fn pieces_size<'a>(pieces: impl Iterator<Item = &'a Piece>) -> Real {
    pieces
        .flat_map(|piece| [piece.start(), piece.end()])
        .flat_map(|p| p.map(Real::abs))
        .fold(Real::MIN_POSITIVE, Real::max)
}

/// The angle of (dx, dz) from +x towards +z, in [0, τ).
fn angle_of(dx: Real, dz: Real) -> Real {
    dz.atan2(dx).rem_euclid(TAU)
}

impl ModelObject {
    /// The object's outline where it is, transformed; `None` while a field
    /// is not constant or a shape is not valid.
    pub fn outline(&self, dimension: Dimension) -> Option<Outline> {
        self.body.outline(dimension)
    }
}

impl Body {
    /// The body's outline where it is; `None` while a field is not
    /// constant or a shape is not valid.
    pub fn outline(&self, dimension: Dimension) -> Option<Outline> {
        match self {
            Body::Shape {
                shape, transform, ..
            } => {
                let shape = constant_shape(shape)?;
                Some(Outline::new(&shape, dimension).ok()?.transformed(transform))
            }
            Body::Boolean {
                operation,
                operands,
            } => Some(Outline::Boolean {
                operation: *operation,
                operands: operands
                    .iter()
                    .map(|operand| operand.outline(dimension))
                    .collect::<Option<_>>()?,
            }),
            Body::Mesh {
                mesh, transform, ..
            } => Some(
                Outline::Solid {
                    solid: Solid::Mesh(mesh.clone()),
                    map: Affine::IDENTITY,
                    inverse: Affine::IDENTITY,
                }
                .transformed(transform),
            ),
            Body::Beveled { .. } => Some(self.beveled(dimension)?.0),
            Body::Offset {
                inner, distance, ..
            } => Some(Outline::Offset {
                inner: Box::new(inner.outline(dimension)?),
                distance: distance.constant()?,
            }),
            Body::Shell {
                inner,
                thickness,
                side,
                open,
                ..
            } => {
                let inner = inner.outline(dimension)?;
                let (out, into) = side.reach(thickness.constant()?);
                Some(Outline::Shell {
                    open: open_faces(&inner, open).ok()?,
                    inner: Box::new(inner),
                    out,
                    into,
                })
            }
        }
    }

    /// Why a beveled boolean's bevels find no edge, where its fields are
    /// constant.
    pub fn bevel_check(&self) -> Result<(), String> {
        match self.beveled(Dimension::Three) {
            Some((_, errors)) if !errors.is_empty() => Err(errors.join("; ")),
            _ => Ok(()),
        }
    }

    /// A beveled boolean's outline with the cuts found, and why the others
    /// were not.
    fn beveled(&self, dimension: Dimension) -> Option<(Outline, Vec<String>)> {
        let Body::Beveled { inner, bevels, .. } = self else {
            return Some((self.outline(dimension)?, Vec::new()));
        };
        let outline = inner.outline(dimension)?;
        let leaves = inner.leaves();
        let mut cuts = Vec::new();
        let mut errors = Vec::new();
        for (k, bevel) in bevels.iter().enumerate() {
            let size = bevel.size.constant()?;
            let surfaces = |face: &crate::data::model::ModelFace| -> Result<Vec<_>, String> {
                let mut out = Vec::new();
                for (_, shape, transform) in leaves.iter().filter(|(id, ..)| *id == face.node) {
                    let shape = constant_shape(shape).ok_or_else(String::new)?;
                    out.push(crate::data::edge_bevels::face_surface(
                        &shape, &face.face, transform,
                    )?);
                }
                Ok(out)
            };
            let (a, b) = match (surfaces(&bevel.faces[0]), surfaces(&bevel.faces[1])) {
                (Ok(a), Ok(b)) => (a, b),
                (Err(reason), _) | (_, Err(reason)) => {
                    if !reason.is_empty() {
                        errors.push(format!("bevels[{k}]: {reason}"));
                    }
                    continue;
                }
            };
            let mut first = None;
            let before = cuts.len();
            for a in &a {
                for b in &b {
                    match crate::data::edge_bevels::EdgeCut::new(
                        &outline,
                        *a,
                        *b,
                        bevel.fillet,
                        size,
                    ) {
                        Ok(cut) => cuts.push(cut),
                        Err(reason) => {
                            first.get_or_insert(reason);
                        }
                    }
                }
            }
            if cuts.len() == before {
                errors.push(format!(
                    "bevels[{k}]: {}",
                    first.unwrap_or_else(|| "its faces meet in no edge".into())
                ));
            }
        }
        let outline = if cuts.is_empty() {
            outline
        } else {
            Outline::Beveled {
                inner: Box::new(outline),
                cuts,
            }
        };
        Some((outline, errors))
    }
}

/// The faces `names` names of a shell's child, which must be one solid
/// whose map scales all axes alike; or why not.
pub fn open_faces(inner: &Outline, names: &[String]) -> Result<Vec<Face>, String> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let Outline::Solid { solid, map, .. } = inner else {
        return Err(
            "open faces are faces of one shape: a box, a cylinder, a cone, an \
                    extrusion or a partial revolve, not a boolean, group or plane profile"
                .into(),
        );
    };
    if distance::similarity(&map.matrix).is_none() {
        return Err(
            "its child is scaled unevenly, so its open faces can't keep an even wall".into(),
        );
    }
    names
        .iter()
        .map(|name| {
            Face::named(solid, name).map_err(|faces| {
                if faces.is_empty() {
                    format!("its child has no faces to leave open, so not '{name}'")
                } else {
                    format!(
                        "its child has no face '{name}'; it has {}",
                        faces.join(", ")
                    )
                }
            })
        })
        .collect()
}

/// A box grown by `by` on every side, along the axes it has.
fn grown(bounds: Bounds, by: Real) -> Bounds {
    let moved = |point: &Point<Real>, by: Real| Point {
        x: point.x.map(|v| v + by),
        y: point.y.map(|v| v + by),
        z: point.z.map(|v| v + by),
        ..point.clone()
    };
    Bounds {
        min: moved(&bounds.min, -by),
        max: moved(&bounds.max, by),
    }
}

/// Two boxes' corners combined per axis: `low` of the mins, `high` of the
/// maxes. An intersection that misses is left inverted, which contains no
/// point.
fn join(
    a: &Bounds,
    b: &Bounds,
    low: fn(Real, Real) -> Real,
    high: fn(Real, Real) -> Real,
) -> Bounds {
    let each = |p: &Point<Real>, q: &Point<Real>, f: fn(Real, Real) -> Real| Point {
        anchor: None,
        x: p.x.zip(q.x).map(|(p, q)| f(p, q)).or(p.x),
        y: p.y.zip(q.y).map(|(p, q)| f(p, q)).or(p.y),
        z: p.z.zip(q.z).map(|(p, q)| f(p, q)).or(p.z),
    };
    Bounds {
        min: each(&a.min, &b.min, low),
        max: each(&a.max, &b.max, high),
    }
}

impl Outline {
    /// The straight edges, as placed, of an extrusion of a polygon (with
    /// or without arcs and bevels) that does not taper: each side's line
    /// at both ends. None for other outlines.
    pub fn straight_edges(&self) -> Vec<[[Real; 3]; 2]> {
        let Outline::Solid {
            solid:
                Solid::Extrusion {
                    axis,
                    from,
                    to,
                    profile,
                    taper,
                },
            map,
            ..
        } = self
        else {
            return Vec::new();
        };
        if *taper != 0.0 {
            return Vec::new();
        }
        let flat: Vec<[[Real; 2]; 2]> = match profile.as_ref() {
            Outline::Polygon(points) => (0..points.len())
                .map(|k| [points[k], points[(k + 1) % points.len()]])
                .collect(),
            Outline::Contour {
                center,
                axes,
                loops,
            } => {
                let place = |q: [Real; 2]| -> [Real; 2] {
                    std::array::from_fn(|i| center[i] + axes[i][0] * q[0] + axes[i][1] * q[1])
                };
                loops
                    .iter()
                    .flatten()
                    .filter_map(|piece| match piece {
                        Piece::Line { a, b } => Some([place(*a), place(*b)]),
                        Piece::Arc { .. } => None,
                    })
                    .collect()
            }
            _ => return Vec::new(),
        };
        let (a, b, n) = across(*axis);
        let lift = |q: [Real; 2], at: Real| {
            let mut p = [0.0; 3];
            p[a] = q[0];
            p[b] = q[1];
            p[n] = at;
            map.apply(p)
        };
        flat.iter()
            .flat_map(|&[p, q]| [*from, *to].map(|at| [lift(p, at), lift(q, at)]))
            .collect()
    }

    /// The outline and, for a boolean, every outline in it, depth first:
    /// what mesh lines and facets come from.
    pub fn leaves(&self) -> Vec<&Outline> {
        match self {
            Outline::Boolean { operands, .. } => {
                operands.iter().flat_map(Outline::leaves).collect()
            }
            // Its own facets carry its bevels.
            _ => vec![self],
        }
    }

    /// How far inside a plane outline (x, z) lies, as a profile is taken:
    /// the distance to its boundary, negative outside. `None` for outlines
    /// that do not give it: ellipses that are not circles, intervals,
    /// solids and booleans.
    pub fn depth(&self, q: [Real; 2]) -> Option<Real> {
        let inside = self.contains(&Point::xz(q[0], q[1]));
        let distance = match self {
            Outline::Beveled { .. } | Outline::Offset { .. } | Outline::Shell { .. } => {
                return None;
            }
            Outline::Polygon(points) => (0..points.len())
                .map(|i| {
                    Piece::Line {
                        a: points[i],
                        b: points[(i + 1) % points.len()],
                    }
                    .distance(q)
                })
                .fold(Real::INFINITY, Real::min),
            Outline::Contour {
                center,
                axes,
                loops,
            } => contours::distance(
                &loops.iter().flatten().copied().collect::<Vec<_>>(),
                local(axes, *center, q)?,
            ),
            Outline::Trace {
                center,
                axes,
                pieces,
                half,
                ..
            } => return Some(half - contours::distance(pieces, local(axes, *center, q)?)),
            Outline::Ellipse { center, axes } => {
                let r = axes[0][0];
                if axes[0][1] != 0.0 || axes[1][0] != 0.0 || axes[1][1] != r {
                    return None;
                }
                (r - (q[0] - center[0]).hypot(q[1] - center[1])).abs()
            }
            Outline::Ring {
                center,
                axes,
                inner,
                outer,
                sector,
            } => {
                if *axes != IDENTITY {
                    return None;
                }
                let (start, sweep) = sector.unwrap_or((0.0, TAU));
                let arc = |radius: Real| Piece::Arc {
                    center: *center,
                    radius,
                    start,
                    sweep,
                };
                let mut pieces = vec![arc(*outer)];
                if *inner > 0.0 {
                    pieces.push(arc(*inner));
                }
                if sector.is_some() {
                    let at = |r: Real, t: Real| [center[0] + r * t.cos(), center[1] + r * t.sin()];
                    for t in [start, start + sweep] {
                        pieces.push(Piece::Line {
                            a: at(*inner, t),
                            b: at(*outer, t),
                        });
                    }
                }
                contours::distance(&pieces, q)
            }
            Outline::Interval { .. } | Outline::Solid { .. } | Outline::Boolean { .. } => {
                return None;
            }
        };
        Some(if inside { distance } else { -distance })
    }

    /// Whether a profile holds (x, z) with its sides moved `inward` in
    /// (out when negative), as a taper moves them.
    pub fn contains_at(&self, q: [Real; 2], inward: Real) -> bool {
        if inward == 0.0 {
            return self.contains(&Point::xz(q[0], q[1]));
        }
        let bounds = self.bounds();
        let size = [bounds.min.x, bounds.min.z, bounds.max.x, bounds.max.z]
            .into_iter()
            .flatten()
            .map(Real::abs)
            .fold(Real::MIN_POSITIVE, Real::max);
        self.depth(q)
            .is_some_and(|depth| depth >= inward - 1e-12 * size)
    }

    /// A plane outline's corners and the ends of its pieces, where they
    /// are, for mesh lines; a trace's, its line's ends and bends either
    /// side of it. Empty for curves without corners.
    pub fn corners(&self) -> Vec<[Real; 2]> {
        match self {
            Outline::Polygon(points) => points.clone(),
            Outline::Contour {
                center,
                axes,
                loops,
            } => loops
                .iter()
                .flatten()
                .map(|piece| place(center, axes, piece.start()))
                .collect(),
            Outline::Trace {
                center,
                axes,
                pieces,
                half,
                ..
            } => {
                let half = *half;
                pieces
                    .iter()
                    .flat_map(|piece| [piece.start(), piece.end()])
                    .flat_map(|p| {
                        [[half, 0.0], [-half, 0.0], [0.0, half], [0.0, -half]]
                            .map(|[u, v]| place(center, axes, [p[0] + u, p[1] + v]))
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// The outline of a shape whose fields are constant, in `dimension`;
    /// an error when it is empty or not a simple figure.
    /// A sheet: `profile` laid flat at `at` across `axis`, as a solid of no
    /// thickness, whose surface is the sheet. In 2D the profile is a box
    /// along the plane's other axis, and the sheet the segment it spans.
    pub fn sheet(
        axis: Axis,
        at: Real,
        profile: &Shape<Real>,
        dimension: Dimension,
    ) -> Result<Self, ShapeError> {
        let plane = profile_axes(axis);
        let profile = if dimension == Dimension::Three {
            plane_profile(profile, plane, "a sheet's")?
        } else {
            let Shape::Box { min, max, .. } = profile else {
                return Err(ShapeError::Invalid("a 2D sheet's profile is a box".into()));
            };
            let along = if axis == Axis::X { Axis::Z } else { Axis::X };
            let (start, end) = (
                min.get(along).copied().unwrap_or(0.0),
                max.get(along).copied().unwrap_or(0.0),
            );
            if start >= end {
                return Err(ShapeError::Empty {
                    axis: along,
                    start,
                    end,
                });
            }
            // A polygon of two points: the segment, both ways.
            let point = |value: Real| {
                if plane[0] == along {
                    [value, 0.0]
                } else {
                    [0.0, value]
                }
            };
            Outline::Polygon(vec![point(start), point(end)])
        };
        Ok(Outline::Solid {
            solid: Solid::Extrusion {
                axis,
                from: at,
                to: at,
                profile: Box::new(profile),
                taper: 0.0,
            },
            map: Affine::IDENTITY,
            inverse: Affine::IDENTITY,
        })
    }

    pub fn new(shape: &Shape<Real>, dimension: Dimension) -> Result<Self, ShapeError> {
        let invalid = |message: String| Err(ShapeError::Invalid(message));
        if dimension == Dimension::One {
            let Shape::Box { min, max, .. } = shape else {
                return invalid("1D has boxes only".into());
            };
            let (start, end) = (min.z.unwrap_or(0.0), max.z.unwrap_or(0.0));
            if start >= end {
                return Err(ShapeError::Empty {
                    axis: Axis::Z,
                    start,
                    end,
                });
            }
            return Ok(Outline::Interval { start, end });
        }
        if dimension == Dimension::Three {
            return Ok(Outline::Solid {
                solid: Solid::new(shape)?,
                map: Affine::IDENTITY,
                inverse: Affine::IDENTITY,
            });
        }
        match shape {
            Shape::Box { min, max, bevels } => {
                let ([x0, z0], [x1, z1]) = (xz(min), xz(max));
                for (axis, start, end) in [(Axis::X, x0, x1), (Axis::Z, z0, z1)] {
                    if start >= end {
                        return Err(ShapeError::Empty { axis, start, end });
                    }
                }
                let corners = [[x0, z0], [x1, z0], [x1, z1], [x0, z1]];
                if bevels.is_empty() {
                    return Ok(Outline::Polygon(corners.to_vec()));
                }
                // The corners are the edges along y: z's side, then x's.
                let edges = edge_bevels(bevels, Dimension::Two)?;
                check_bevel_room([x0, 0.0, z0], [x1, 1.0, z1], &edges)?;
                let sides = [(0, 0), (1, 0), (1, 1), (0, 1)];
                let points: Vec<Vertex<Real>> = corners
                    .iter()
                    .zip(sides)
                    .map(|(&[x, z], (sx, sz))| {
                        let bevel = edges[box_edge(1, sz, sx)];
                        Vertex::from(Point::xz(x, z)).with_bevels(
                            bevel.filter(|b| b.fillet).map(|b| b.size),
                            bevel.filter(|b| !b.fillet).map(|b| b.size),
                        )
                    })
                    .collect();
                Ok(Outline::Contour {
                    center: [0.0, 0.0],
                    axes: IDENTITY,
                    loops: contours::polygon_loops(&points, &[]).map_err(ShapeError::Invalid)?,
                })
            }
            Shape::Polygon { points, holes } => {
                let plain = holes.is_empty()
                    && points
                        .iter()
                        .all(|v| v.through.is_none() && v.fillet.is_none() && v.chamfer.is_none());
                if !plain {
                    return Ok(Outline::Contour {
                        center: [0.0, 0.0],
                        axes: IDENTITY,
                        loops: contours::polygon_loops(points, holes)
                            .map_err(ShapeError::Invalid)?,
                    });
                }
                let points: Vec<_> = points.iter().map(|v| xz(&v.at().cloned())).collect();
                let twice_area = twice_area(&points);
                let scale = points
                    .iter()
                    .flat_map(|p| p.map(Real::abs))
                    .fold(0.0, Real::max)
                    .max(Real::MIN_POSITIVE);
                if let Some((a, b)) = crossing_edges(&points) {
                    return invalid(format!(
                        "the polygon's edges {a}–{} and {b}–{} cross",
                        (a + 1) % points.len(),
                        (b + 1) % points.len()
                    ));
                }
                if twice_area.abs() <= 1e-12 * scale * scale {
                    return invalid("the polygon has no area".into());
                }
                Ok(Outline::Polygon(points))
            }
            Shape::Path {
                points,
                width,
                ends,
            } => Ok(Outline::Trace {
                center: [0.0, 0.0],
                axes: IDENTITY,
                pieces: contours::path_line(points).map_err(ShapeError::Invalid)?,
                half: width / 2.0,
                ends: *ends,
            }),
            Shape::Circle { center, radius } => Ok(Outline::Ellipse {
                center: xz(center),
                axes: [[*radius, 0.0], [0.0, *radius]],
            }),
            Shape::Ellipse { center, radii } => Ok(Outline::Ellipse {
                center: xz(center),
                axes: [[radii.x, 0.0], [0.0, radii.z]],
            }),
            Shape::Ring {
                center,
                inner_radius,
                outer_radius,
                start_angle,
                end_angle,
            } => {
                if inner_radius >= outer_radius {
                    return invalid(format!(
                        "the inner radius {} is not below the outer {}",
                        crate::data::units::length_text(*inner_radius),
                        crate::data::units::length_text(*outer_radius)
                    ));
                }
                let sector = match (start_angle, end_angle) {
                    (Some(start), Some(end)) => {
                        let sweep = (end - start).rem_euclid(TAU);
                        let full = (end - start).abs() >= TAU - 1e-12 || sweep <= 1e-12;
                        (!full).then(|| (start.rem_euclid(TAU), sweep))
                    }
                    _ => None,
                };
                Ok(Outline::Ring {
                    center: xz(center),
                    axes: IDENTITY,
                    inner: *inner_radius,
                    outer: *outer_radius,
                    sector,
                })
            }
            Shape::Sphere { .. }
            | Shape::Tube { .. }
            | Shape::Loft { .. }
            | Shape::Ellipsoid { .. }
            | Shape::Cylinder { .. }
            | Shape::Extrusion { .. }
            | Shape::Cone { .. }
            | Shape::Torus { .. }
            | Shape::Revolve { .. } => {
                invalid(format!("{} shapes need a 3D project", shape.kind().name()))
            }
        }
    }

    /// The outline moved by `map`, which must not be singular.
    pub fn transformed(self, map: &Affine) -> Self {
        if map.is_identity() {
            return self;
        }
        if let Outline::Boolean {
            operation,
            operands,
        } = self
        {
            return Outline::Boolean {
                operation,
                operands: operands
                    .into_iter()
                    .map(|operand| operand.transformed(map))
                    .collect(),
            };
        }
        if let Outline::Beveled { inner, cuts } = self {
            return Outline::Beveled {
                inner: Box::new(inner.transformed(map)),
                cuts: cuts.iter().map(|cut| cut.mapped(map)).collect(),
            };
        }
        // An offset's distances scale with the map, which keeps them
        // only when it scales all axes alike.
        let scale = distance::similarity(&map.matrix).unwrap_or(1.0);
        if let Outline::Offset { inner, distance } = self {
            return Outline::Offset {
                inner: Box::new(inner.transformed(map)),
                distance: distance * scale,
            };
        }
        if let Outline::Shell {
            inner,
            out,
            into,
            open,
        } = self
        {
            return Outline::Shell {
                inner: Box::new(inner.transformed(map)),
                out: out * scale,
                into: into * scale,
                open,
            };
        }
        if let Outline::Solid {
            solid, map: inner, ..
        } = self
        {
            let map = map.then_after(&inner);
            let inverse = map.inverse().unwrap_or(Affine::IDENTITY);
            return Outline::Solid {
                solid,
                map,
                inverse,
            };
        }
        let (matrix, offset) = map.plane();
        let point = |p: [Real; 2]| {
            let q = times(&matrix, p);
            [q[0] + offset[0], q[1] + offset[1]]
        };
        match self {
            Outline::Interval { start, end } => {
                let along = |z: Real| map.matrix[2][2] * z + map.offset[2];
                let (a, b) = (along(start), along(end));
                Outline::Interval {
                    start: a.min(b),
                    end: a.max(b),
                }
            }
            Outline::Polygon(points) => Outline::Polygon(points.into_iter().map(point).collect()),
            Outline::Solid { .. }
            | Outline::Boolean { .. }
            | Outline::Beveled { .. }
            | Outline::Offset { .. }
            | Outline::Shell { .. } => {
                unreachable!("moved above")
            }
            Outline::Ellipse { center, axes } => Outline::Ellipse {
                center: point(center),
                axes: product(&matrix, &axes),
            },
            Outline::Ring {
                center,
                axes,
                inner,
                outer,
                sector,
            } => Outline::Ring {
                center: point(center),
                axes: product(&matrix, &axes),
                inner,
                outer,
                sector,
            },
            Outline::Contour {
                center,
                axes,
                loops,
            } => Outline::Contour {
                center: point(center),
                axes: product(&matrix, &axes),
                loops,
            },
            Outline::Trace {
                center,
                axes,
                pieces,
                half,
                ends,
            } => Outline::Trace {
                center: point(center),
                axes: product(&matrix, &axes),
                pieces,
                half,
                ends,
            },
        }
    }

    /// The smallest axis-aligned box around the outline; a boolean's may
    /// be larger, around what its operands allow.
    pub fn bounds(&self) -> Bounds {
        let ([x0, z0], [x1, z1]) = match self {
            Outline::Beveled { inner, .. } => return inner.bounds(),
            Outline::Offset { inner, distance } => return grown(inner.bounds(), distance.max(0.0)),
            Outline::Shell { inner, out, .. } => return grown(inner.bounds(), *out),
            Outline::Boolean {
                operation,
                operands,
            } => {
                let mut boxes = operands.iter().map(Outline::bounds);
                let first = boxes.next().expect("a boolean has operands");
                return match operation {
                    Operation::Subtract => first,
                    Operation::Union => {
                        boxes.fold(first, |a, b| join(&a, &b, Real::min, Real::max))
                    }
                    Operation::Intersect => {
                        boxes.fold(first, |a, b| join(&a, &b, Real::max, Real::min))
                    }
                };
            }
            Outline::Solid { solid, map, .. } => {
                // The corners of the solid's own box, moved: exact unless
                // the map turns it.
                let (low, high) = solid.bounds();
                let mut min = [Real::INFINITY; 3];
                let mut max = [Real::NEG_INFINITY; 3];
                for corner in 0..8 {
                    let p: [Real; 3] = std::array::from_fn(|i| {
                        if corner >> i & 1 == 0 {
                            low[i]
                        } else {
                            high[i]
                        }
                    });
                    let q = map.apply(p);
                    for i in 0..3 {
                        min[i] = min[i].min(q[i]);
                        max[i] = max[i].max(q[i]);
                    }
                }
                let point = |p: [Real; 3]| Point {
                    anchor: None,
                    x: Some(p[0]),
                    y: Some(p[1]),
                    z: Some(p[2]),
                };
                return Bounds {
                    min: point(min),
                    max: point(max),
                };
            }
            Outline::Interval { start, end } => {
                return Bounds {
                    min: Point::z(*start),
                    max: Point::z(*end),
                };
            }
            Outline::Contour {
                center,
                axes,
                loops,
            } => pieces_bounds(center, axes, loops.iter().flatten(), 0.0),
            Outline::Trace {
                center,
                axes,
                pieces,
                half,
                ..
            } => pieces_bounds(center, axes, pieces.iter(), *half),
            Outline::Polygon(points) => points.iter().fold(
                ([Real::INFINITY; 2], [Real::NEG_INFINITY; 2]),
                |(low, high), p| {
                    (
                        [low[0].min(p[0]), low[1].min(p[1])],
                        [high[0].max(p[0]), high[1].max(p[1])],
                    )
                },
            ),
            Outline::Ellipse { center, axes } => {
                let [hx, hz] = half_extent(axes);
                (
                    [center[0] - hx, center[1] - hz],
                    [center[0] + hx, center[1] + hz],
                )
            }
            Outline::Ring {
                center,
                axes,
                inner,
                outer,
                sector,
            } => match sector {
                None => {
                    let [hx, hz] = half_extent(axes);
                    (
                        [center[0] - outer * hx, center[1] - outer * hz],
                        [center[0] + outer * hx, center[1] + outer * hz],
                    )
                }
                Some((start, sweep)) => {
                    let at = |radius: Real, angle: Real| {
                        let q = times(axes, [radius * angle.cos(), radius * angle.sin()]);
                        [center[0] + q[0], center[1] + q[1]]
                    };
                    let mut points = vec![
                        at(*inner, *start),
                        at(*inner, start + sweep),
                        at(*outer, *start),
                        at(*outer, start + sweep),
                    ];
                    // The outer arc's extremes along x and z, where the
                    // sector holds them.
                    for row in axes {
                        let peak = row[1].atan2(row[0]);
                        for angle in [peak, peak + TAU / 2.0] {
                            if (angle - start).rem_euclid(TAU) <= *sweep {
                                points.push(at(*outer, angle));
                            }
                        }
                    }
                    return Outline::Polygon(points).bounds();
                }
            },
        };
        Bounds {
            min: Point::xz(x0, z0),
            max: Point::xz(x1, z1),
        }
    }

    /// Whether a boolean holds a point, as the closure of its inside: the
    /// raw combination holds a hair away from it, diagonally, the hair a
    /// billionth of its size. A body so keeps the faces it shares with
    /// what is cut from it, and faces of no thickness, as where two
    /// operands merely touch, are dropped.
    fn boolean_contains(
        &self,
        operation: Operation,
        operands: &[Outline],
        point: &Point<Real>,
    ) -> bool {
        let raw = |point: &Point<Real>| match operation {
            Operation::Union => operands.iter().any(|operand| operand.contains(point)),
            Operation::Intersect => operands.iter().all(|operand| operand.contains(point)),
            Operation::Subtract => {
                operands[0].contains(point)
                    && !operands[1..].iter().any(|operand| operand.contains(point))
            }
        };
        let bounds = self.bounds();
        let span = |min: Option<Real>, max: Option<Real>| match (min, max) {
            (Some(min), Some(max)) => (max - min).abs(),
            _ => 0.0,
        };
        let size = span(bounds.min.x, bounds.max.x)
            .max(span(bounds.min.y, bounds.max.y))
            .max(span(bounds.min.z, bounds.max.z));
        let hair = 1e-9 * size.max(Real::MIN_POSITIVE);
        // The corners of a hair's box round it: on a face, at least one
        // lies off it on each side.
        (0..8).any(|corner: usize| {
            let by = |axis: usize| if corner >> axis & 1 == 1 { hair } else { -hair };
            let moved = Point {
                anchor: None,
                x: point.x.map(|x| x + by(0)),
                y: point.y.map(|y| y + by(1)),
                z: point.z.map(|z| z + by(2)),
            };
            raw(&moved)
        })
    }

    /// Whether `point` lies in the outline, its edge included; for a
    /// subtraction, the operands taken away keep their edges.
    pub fn contains(&self, point: &Point<Real>) -> bool {
        let [x, z] = xz(point);
        match self {
            Outline::Boolean {
                operation,
                operands,
            } => self.boolean_contains(*operation, operands, point),
            Outline::Beveled { inner, cuts } => {
                let inside = inner.contains(point);
                let p = xyz(point);
                inside != cuts.iter().any(|cut| cut.flips(inner, p, inside))
            }
            Outline::Solid { solid, inverse, .. } => solid.contains(inverse.apply(xyz(point))),
            Outline::Offset { inner, distance } => inner.signed_distance(point) <= *distance,
            Outline::Shell { .. } => self.in_wall(point),
            Outline::Interval { start, end } => (start..=end).contains(&&z),
            Outline::Polygon(points) => {
                // Even–odd crossings of a ray towards +x, and the edges
                // themselves.
                let mut inside = false;
                for (index, &a) in points.iter().enumerate() {
                    let b = points[(index + 1) % points.len()];
                    if orientation(a, b, [x, z]) == 0.0
                        && x >= a[0].min(b[0])
                        && x <= a[0].max(b[0])
                        && z >= a[1].min(b[1])
                        && z <= a[1].max(b[1])
                    {
                        return true;
                    }
                    if (a[1] > z) != (b[1] > z) {
                        let cross = a[0] + (z - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
                        if x < cross {
                            inside = !inside;
                        }
                    }
                }
                inside
            }
            Outline::Ellipse { center, axes } => {
                local(axes, *center, [x, z]).is_some_and(|[u, v]| u * u + v * v <= 1.0 + 1e-12)
            }
            Outline::Contour {
                center,
                axes,
                loops,
            } => local(axes, *center, [x, z]).is_some_and(|q| {
                contours::loops_contain(loops, q, 1e-12 * pieces_size(loops.iter().flatten()))
            }),
            Outline::Trace {
                center,
                axes,
                pieces,
                half,
                ends,
            } => local(axes, *center, [x, z])
                .is_some_and(|q| contours::trace_contains(pieces, *half, *ends, q)),
            Outline::Ring {
                center,
                axes,
                inner,
                outer,
                sector,
            } => {
                let Some([dx, dz]) = local(axes, *center, [x, z]) else {
                    return false;
                };
                let radius = dx.hypot(dz);
                let tolerance = 1e-12 * outer;
                if radius < inner - tolerance || radius > outer + tolerance {
                    return false;
                }
                match sector {
                    None => true,
                    Some((start, sweep)) => {
                        radius <= tolerance
                            || (angle_of(dx, dz) - start).rem_euclid(TAU) <= sweep + 1e-12
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{
        object::Radii,
        transform::{Scale, Transform},
    };

    fn outline(shape: Shape<Real>) -> Outline {
        Outline::new(&shape, Dimension::Two).unwrap()
    }

    /// Turned by `angle` about `pivot`.
    fn turned(shape: Shape<Real>, angle: Real, pivot: Point<Real>) -> Outline {
        outline(shape).transformed(&Affine::of(&Transform {
            rotate: Some(angle),
            origin: Some(pivot),
            ..Default::default()
        }))
    }

    fn p(x: Real, z: Real) -> Point<Real> {
        Point::xz(x, z)
    }

    fn close(a: Real, b: Real) -> bool {
        (a - b).abs() < 1e-12
    }

    #[test]
    fn a_rotated_box_turns_counterclockwise_about_its_pivot() {
        let square = turned(
            Shape::Box {
                min: p(-1.0, -1.0),
                max: p(1.0, 1.0),
                bevels: Vec::new(),
            },
            TAU / 8.0,
            p(0.0, 0.0),
        );
        let bounds = square.bounds();
        let half = 2.0_f64.sqrt();
        assert!(close(bounds.max.x.unwrap(), half) && close(bounds.min.z.unwrap(), -half));
        assert!(square.contains(&p(0.0, 1.3)));
        assert!(!square.contains(&p(0.95, 0.95)));

        // +x turns towards +z: a bar along x leans up to the right.
        let bar = turned(
            Shape::Box {
                min: p(-2.0, -0.1),
                max: p(2.0, 0.1),
                bevels: Vec::new(),
            },
            TAU / 8.0,
            p(0.0, 0.0),
        );
        assert!(bar.contains(&p(1.0, 1.0)) && !bar.contains(&p(1.0, -1.0)));
    }

    #[test]
    fn polygons_contain_their_inside_and_edges_and_refuse_crossings() {
        let l_shape = outline(Shape::polygon(vec![
            p(0.0, 0.0),
            p(2.0, 0.0),
            p(2.0, 1.0),
            p(1.0, 1.0),
            p(1.0, 2.0),
            p(0.0, 2.0),
        ]));
        assert!(l_shape.contains(&p(0.5, 1.5)));
        assert!(!l_shape.contains(&p(1.5, 1.5)));
        assert!(l_shape.contains(&p(2.0, 0.5)));

        let bow_tie = Shape::polygon(vec![p(0.0, 0.0), p(1.0, 1.0), p(1.0, 0.0), p(0.0, 1.0)]);
        assert!(matches!(
            Outline::new(&bow_tie, Dimension::Two),
            Err(ShapeError::Invalid(message)) if message.contains("cross")
        ));
        let flat = Shape::polygon(vec![p(0.0, 0.0), p(1.0, 0.0), p(2.0, 0.0)]);
        assert!(Outline::new(&flat, Dimension::Two).is_err());
    }

    #[test]
    fn a_polygon_turns_about_its_pivot() {
        let triangle = turned(
            Shape::polygon(vec![p(0.0, 0.0), p(3.0, 0.0), p(0.0, 3.0)]),
            TAU / 2.0,
            p(1.0, 1.0),
        );
        // Turned half a turn about (1, 1): the corner (0, 0) goes to (2, 2).
        let Outline::Polygon(points) = &triangle else {
            panic!()
        };
        assert!(close(points[0][0], 2.0) && close(points[0][1], 2.0));
    }

    #[test]
    fn ellipses_bound_their_rotation() {
        let ellipse = turned(
            Shape::Ellipse {
                center: p(1.0, 0.0),
                radii: Radii { x: 2.0, z: 1.0 },
            },
            TAU / 4.0,
            p(1.0, 0.0),
        );
        let bounds = ellipse.bounds();
        assert!(close(bounds.max.x.unwrap(), 2.0) && close(bounds.max.z.unwrap(), 2.0));
        assert!(ellipse.contains(&p(1.0, 1.9)) && !ellipse.contains(&p(2.5, 0.0)));
        let circle = outline(Shape::Circle {
            center: p(0.0, 0.0),
            radius: 1.0,
        });
        assert!(circle.contains(&p(0.6, 0.8)) && !circle.contains(&p(0.8, 0.8)));
    }

    #[test]
    fn ring_sectors_run_counterclockwise_from_their_start() {
        let quarter = outline(Shape::Ring {
            center: p(0.0, 0.0),
            inner_radius: 1.0,
            outer_radius: 2.0,
            start_angle: Some(0.0),
            end_angle: Some(TAU / 4.0),
        });
        assert!(quarter.contains(&p(1.0, 1.0)));
        assert!(!quarter.contains(&p(-1.0, 1.0)) && !quarter.contains(&p(0.5, 0.5)));
        let bounds = quarter.bounds();
        assert!(close(bounds.min.x.unwrap(), 0.0) && close(bounds.max.x.unwrap(), 2.0));
        assert!(close(bounds.min.z.unwrap(), 0.0) && close(bounds.max.z.unwrap(), 2.0));

        // From 270° to 90° wraps through 0°.
        let right = outline(Shape::Ring {
            center: p(0.0, 0.0),
            inner_radius: 0.0,
            outer_radius: 1.0,
            start_angle: Some(3.0 * TAU / 4.0),
            end_angle: Some(TAU / 4.0),
        });
        assert!(right.contains(&p(0.5, 0.0)) && !right.contains(&p(-0.5, 0.0)));
        assert!(right.contains(&p(0.0, 0.0)));

        let whole = outline(Shape::Ring {
            center: p(0.0, 0.0),
            inner_radius: 1.0,
            outer_radius: 2.0,
            start_angle: Some(0.0),
            end_angle: Some(TAU),
        });
        assert!(whole.contains(&p(-1.5, 0.0)));

        let inverted = Shape::Ring {
            center: p(0.0, 0.0),
            inner_radius: 2.0,
            outer_radius: 1.0,
            start_angle: None,
            end_angle: None,
        };
        assert!(Outline::new(&inverted, Dimension::Two).is_err());
    }

    #[test]
    fn scaled_and_turned_ring_sectors_keep_exact_bounds() {
        // A quarter ring, stretched twice along x, then turned a quarter
        // turn: x ∈ [0, 2] becomes z ∈ [0, 4], z ∈ [0, 2] becomes x ∈ [-2, 0].
        let ring = outline(Shape::Ring {
            center: p(0.0, 0.0),
            inner_radius: 1.0,
            outer_radius: 2.0,
            start_angle: Some(0.0),
            end_angle: Some(TAU / 4.0),
        })
        .transformed(&Affine::of(&Transform {
            rotate: Some(TAU / 4.0),
            scale: Some(Scale {
                x: Some(2.0),
                y: None,
                z: None,
            }),
            ..Default::default()
        }));
        let bounds = ring.bounds();
        assert!(close(bounds.min.x.unwrap(), -2.0) && close(bounds.max.x.unwrap(), 0.0));
        assert!(close(bounds.min.z.unwrap(), 0.0) && close(bounds.max.z.unwrap(), 4.0));
        assert!(ring.contains(&p(-1.0, 3.0)) && !ring.contains(&p(1.0, 3.0)));

        // Mirrored, the sector stays where its points went.
        let mirrored = outline(Shape::Ring {
            center: p(0.0, 0.0),
            inner_radius: 0.0,
            outer_radius: 1.0,
            start_angle: Some(0.0),
            end_angle: Some(TAU / 4.0),
        })
        .transformed(&Affine::of(&Transform {
            scale: Some(Scale {
                x: Some(-1.0),
                y: None,
                z: None,
            }),
            ..Default::default()
        }));
        assert!(mirrored.contains(&p(-0.5, 0.5)) && !mirrored.contains(&p(0.5, 0.5)));
    }

    #[test]
    fn one_dimensional_boxes_are_intervals() {
        let interval = Outline::new(
            &Shape::Box {
                min: Point::z(1.0),
                max: Point::z(2.0),
                bevels: Vec::new(),
            },
            Dimension::One,
        )
        .unwrap();
        assert!(interval.contains(&Point::z(1.5)) && !interval.contains(&Point::z(2.5)));
        let empty = Shape::Box {
            min: Point::z(2.0),
            max: Point::z(1.0),
            bevels: Vec::new(),
        };
        assert!(matches!(
            Outline::new(&empty, Dimension::One),
            Err(ShapeError::Empty { axis: Axis::Z, .. })
        ));
    }

    fn xyz(x: Real, y: Real, z: Real) -> Point<Real> {
        Point {
            anchor: None,
            x: Some(x),
            y: Some(y),
            z: Some(z),
        }
    }

    #[test]
    fn spheres_and_cylinders_hold_their_insides() {
        let sphere = Outline::new(
            &Shape::Sphere {
                center: xyz(1.0, 2.0, 3.0),
                radius: 0.5,
            },
            Dimension::Three,
        )
        .unwrap();
        assert!(sphere.contains(&xyz(1.0, 2.0, 3.4)));
        assert!(!sphere.contains(&xyz(1.4, 2.4, 3.0)));
        assert_eq!(sphere.bounds().min, xyz(0.5, 1.5, 2.5));

        // A tube from the origin along (1, 1, 0): a rod shelled inside,
        // open at both ends.
        let tube = Outline::Shell {
            inner: Box::new(
                Outline::new(
                    &Shape::Cylinder {
                        start: xyz(0.0, 0.0, 0.0),
                        end: xyz(1.0, 1.0, 0.0),
                        radius: 0.2,
                    },
                    Dimension::Three,
                )
                .unwrap(),
            ),
            out: 0.0,
            into: 0.1,
            open: vec![Face::Start, Face::End],
        };
        assert!(tube.contains(&xyz(0.5, 0.5, 0.15)));
        assert!(!tube.contains(&xyz(0.5, 0.5, 0.05)), "inside the bore");
        assert!(!tube.contains(&xyz(1.2, 1.2, 0.15)), "past its end");
        let bounds = tube.bounds();
        let reach = 0.2 * (0.5 as Real).sqrt();
        assert!((bounds.min.x.unwrap() + reach).abs() < 1e-12);
        assert!((bounds.max.z.unwrap() - 0.2).abs() < 1e-12);
    }

    #[test]
    fn cones_tori_and_revolves_hold_their_insides() {
        let three = |shape: Shape<Real>| Outline::new(&shape, Dimension::Three);
        // A hollow frustum along y, its wall 0.5 across throughout: a
        // cone less one inside it.
        let cone = |radius: Real, end_radius: Real| {
            three(Shape::Cone {
                start: xyz(0.0, 0.0, 0.0),
                end: xyz(0.0, 4.0, 0.0),
                radius,
                end_radius,
            })
            .unwrap()
        };
        let horn = Outline::Boolean {
            operation: Operation::Subtract,
            operands: vec![cone(1.0, 3.0), cone(0.5, 2.5)],
        };
        assert!(horn.contains(&xyz(0.75, 0.0, 0.0)));
        assert!(!horn.contains(&xyz(0.25, 0.0, 0.0)), "in the bore");
        assert!(horn.contains(&xyz(2.75, 4.0, 0.0)));
        assert!(
            !horn.contains(&xyz(2.25, 4.0, 0.0)),
            "the bore keeps the wall"
        );
        assert!(!horn.contains(&xyz(1.9, 1.0, 0.0)), "outside the slant");
        assert_eq!(horn.bounds().max, xyz(3.0, 4.0, 3.0));

        let ring = three(Shape::Torus {
            center: xyz(0.0, 0.0, 1.0),
            axis: Axis::Z,
            radius: 2.0,
            tube_radius: 0.5,
        })
        .unwrap();
        assert!(ring.contains(&xyz(0.0, 2.2, 1.3)));
        assert!(!ring.contains(&xyz(0.0, 0.0, 1.0)), "the hole");
        assert_eq!(ring.bounds().min, xyz(-2.5, -2.5, 0.5));
        assert!(
            three(Shape::Torus {
                center: xyz(0.0, 0.0, 0.0),
                axis: Axis::Z,
                radius: 1.0,
                tube_radius: 2.0,
            })
            .is_err()
        );

        // A disk turned a quarter about z, through x = 2 at y = 0, from +x
        // towards +y: a quarter of a ring of a doughnut.
        let profile = |x: Real| {
            Box::new(Shape::Circle {
                center: Point {
                    anchor: None,
                    x: Some(x),
                    y: None,
                    z: Some(0.0),
                },
                radius: 0.5,
            })
        };
        let bend = three(Shape::Revolve {
            axis: Axis::Z,
            origin: Some(xyz(1.0, 0.0, 0.0)),
            profile: profile(3.0),
            start_angle: Some(0.0),
            end_angle: Some(std::f64::consts::FRAC_PI_2),
        })
        .unwrap();
        assert!(bend.contains(&xyz(3.0, 0.0, 0.2)));
        assert!(bend.contains(&xyz(1.0, 2.0, 0.0)));
        assert!(!bend.contains(&xyz(1.0, -2.0, 0.0)), "outside the sector");
        let bounds = bend.bounds();
        assert!((bounds.max.x.unwrap() - 3.5).abs() < 1e-12);
        assert!((bounds.min.y.unwrap()).abs() < 1e-12);
        // The profile must stay on one side of the axis.
        assert!(
            three(Shape::Revolve {
                axis: Axis::Z,
                origin: Some(xyz(2.8, 0.0, 0.0)),
                profile: profile(3.0),
                start_angle: None,
                end_angle: None,
            })
            .is_err()
        );
    }

    #[test]
    fn bevels_round_and_cut_box_edges_and_balls_round_corners() {
        let bevel = |edges: &str, fillet: Option<Real>, chamfer: Option<Real>| Bevel {
            edges: vec![edges.into()],
            fillet,
            chamfer,
        };
        let cube = |bevels: Vec<Bevel<Real>>| {
            Outline::new(
                &Shape::Box {
                    min: xyz(0.0, 0.0, 0.0),
                    max: xyz(2.0, 2.0, 2.0),
                    bevels,
                },
                Dimension::Three,
            )
        };
        let round = cube(vec![bevel("all", Some(1.0), None)]).unwrap();
        // A ball of radius 1, as every edge and corner is rounded by it.
        assert!(round.contains(&xyz(1.0, 1.0, 1.95)));
        assert!(!round.contains(&xyz(0.2, 0.2, 1.0)), "off the rounded edge");
        assert!(!round.contains(&xyz(0.4, 0.4, 0.4)), "off the ball");
        assert!(round.contains(&xyz(0.5, 0.5, 0.5)));

        // One edge cut, a later bevel replacing it with a round.
        let cut = cube(vec![bevel("x_max·y_max", None, Some(1.0))]).unwrap();
        assert!(!cut.contains(&xyz(1.6, 1.6, 0.0)));
        assert!(cut.contains(&xyz(1.4, 1.4, 0.0)));
        assert!(cut.contains(&xyz(0.1, 1.95, 0.0)), "the other edges stay");
        let replaced = cube(vec![
            bevel("z_min", None, Some(0.5)),
            bevel("y_max·z_min", Some(0.5), None),
        ])
        .unwrap();
        assert!(replaced.contains(&xyz(1.0, 1.75, 0.15)), "inside the round");
        assert!(!replaced.contains(&xyz(1.0, 0.1, 0.1)), "cut on y_min");

        // Bevels must fit: here two of 1.5 on a face 2 wide.
        assert!(cube(vec![bevel("y_max", Some(1.5), None)]).is_err());
        assert!(cube(vec![bevel("y_max·y_min", Some(0.5), None)]).is_err());

        // In 2D the corners: a rectangle with a round and a cut corner.
        let plate = Outline::new(
            &Shape::Box {
                min: Point::xz(0.0, 0.0),
                max: Point::xz(4.0, 2.0),
                bevels: vec![
                    bevel("x_max·z_max", Some(1.0), None),
                    bevel("x_min·z_min", None, Some(1.0)),
                ],
            },
            Dimension::Two,
        )
        .unwrap();
        assert!(!plate.contains(&Point::xz(3.9, 1.9)));
        assert!(plate.contains(&Point::xz(3.5, 1.5)));
        assert!(!plate.contains(&Point::xz(0.4, 0.4)));
        assert!(plate.contains(&Point::xz(0.6, 0.6)));
        assert!(
            Outline::new(
                &Shape::Box {
                    min: Point::xz(0.0, 0.0),
                    max: Point::xz(4.0, 2.0),
                    bevels: vec![bevel("x_max·y_max", Some(1.0), None)],
                },
                Dimension::Two,
            )
            .is_err()
        );
    }

    #[test]
    fn extrusions_sweep_their_profile_in_the_other_two_axes() {
        // A circle of radius 1 about (x, y) = (2, 3), from z = 0 to 5.
        let rod = Outline::new(
            &Shape::Extrusion {
                axis: Axis::Z,
                from: 0.0,
                to: 5.0,
                profile: Box::new(Shape::Circle {
                    center: Point {
                        anchor: None,
                        x: Some(2.0),
                        y: Some(3.0),
                        z: None,
                    },
                    radius: 1.0,
                }),
                taper: None,
            },
            Dimension::Three,
        )
        .unwrap();
        assert!(rod.contains(&xyz(2.5, 3.5, 4.0)));
        assert!(!rod.contains(&xyz(2.5, 3.5, 5.5)));
        assert!(!rod.contains(&xyz(3.5, 3.0, 1.0)));
        let bounds = rod.bounds();
        assert_eq!(bounds.min, xyz(1.0, 2.0, 0.0));
        assert_eq!(bounds.max, xyz(3.0, 4.0, 5.0));
    }

    #[test]
    fn solids_turn_about_the_axis_their_transform_names() {
        use crate::data::transform::Affine;
        // A box along x, turned a quarter about z, lies along y.
        let bar = Outline::new(
            &Shape::Box {
                min: xyz(0.0, -0.1, -0.1),
                max: xyz(1.0, 0.1, 0.1),
                bevels: Vec::new(),
            },
            Dimension::Three,
        )
        .unwrap()
        .transformed(&Affine::of(&Transform {
            rotate: Some(std::f64::consts::FRAC_PI_2),
            axis: Some(Axis::Z),
            ..Default::default()
        }));
        assert!(bar.contains(&xyz(0.0, 0.9, 0.0)));
        assert!(!bar.contains(&xyz(0.9, 0.0, 0.0)));
        let bounds = bar.bounds();
        assert!((bounds.max.y.unwrap() - 1.0).abs() < 1e-12);
        assert!(bounds.max.x.unwrap() < 0.1 + 1e-12);
    }
}

//! Signed distances of outlines, for offsets and shells: how far a point
//! is from the surface, positive outside, and on which sides that is exact.

use super::{Outline, Solid, across, index, local};
use crate::{
    Real,
    data::{
        contours::{self, Piece},
        geometry::{Axis, Point},
        node::Operation,
        object::profile_axes,
    },
};
use std::f64::consts::TAU;

/// On which sides of its surface an outline's distance is exact: outside
/// for growing it, inside for shrinking it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exact {
    pub inside: bool,
    pub outside: bool,
}

impl Exact {
    const BOTH: Exact = Exact {
        inside: true,
        outside: true,
    };
    const NONE: Exact = Exact {
        inside: false,
        outside: false,
    };
    const INSIDE: Exact = Exact {
        inside: true,
        outside: false,
    };
}

/// A face of a solid that a shell may leave open: one of a box's, or the
/// start or end cap of a cylinder, a cone, an extrusion or a revolve
/// short of a whole turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Box { axis: usize, max: bool },
    Start,
    End,
}

impl Face {
    /// The face of `solid` that `name` names, or the faces it has.
    pub fn named(solid: &Solid, name: &str) -> Result<Face, Vec<&'static str>> {
        let names: Vec<&'static str> = match solid {
            Solid::Box { .. } => vec!["x_min", "x_max", "y_min", "y_max", "z_min", "z_max"],
            Solid::Cylinder { .. } | Solid::Cone { .. } => vec!["start", "end"],
            Solid::Tube(tube) if tube.flat && !tube.line.closed => vec!["start", "end"],
            Solid::Extrusion { .. } => vec!["start", "end"],
            Solid::Revolve {
                sector: Some(_), ..
            } => vec!["start", "end"],
            _ => Vec::new(),
        };
        let name = name.trim();
        if !names.contains(&name) {
            return Err(names);
        }
        Ok(match name {
            "start" => Face::Start,
            "end" => Face::End,
            _ => {
                let axis = match &name[..1] {
                    "x" => 0,
                    "y" => 1,
                    _ => 2,
                };
                Face::Box {
                    axis,
                    max: name.ends_with("max"),
                }
            }
        })
    }
}

fn dot<const N: usize>(a: [Real; N], b: [Real; N]) -> Real {
    (0..N).map(|i| a[i] * b[i]).sum()
}

fn norm<const N: usize>(a: [Real; N]) -> Real {
    dot(a, a).sqrt()
}

/// The factor a linear map scales every length by, when it is a
/// similarity: turns, mirrors and one scale for all axes.
pub(super) fn similarity<const N: usize>(rows: &[[Real; N]; N]) -> Option<Real> {
    let column = |c: usize| -> [Real; N] { std::array::from_fn(|r| rows[r][c]) };
    let s2 = dot(column(0), column(0));
    let tolerance = 1e-9 * s2;
    for a in 0..N {
        for b in a..N {
            let expected = if a == b { s2 } else { 0.0 };
            if (dot(column(a), column(b)) - expected).abs() > tolerance {
                return None;
            }
        }
    }
    (s2 > 0.0).then(|| s2.sqrt())
}

/// The distance from `y` to the ellipsoid (or ellipse) of semi-axes
/// `radii` about the origin, unsigned: through the closest point, from the
/// root of Eberly's function in the Lagrange multiplier.
fn ellipsoid_distance<const N: usize>(radii: [Real; N], y: [Real; N]) -> Real {
    let y = y.map(Real::abs);
    let small = radii.iter().copied().fold(Real::INFINITY, Real::min);
    let large = radii.iter().copied().fold(0.0, Real::max);
    if large - small <= 1e-12 * large {
        return (norm(y) - large).abs();
    }
    let closest = |t: Real| -> [Real; N] {
        std::array::from_fn(|i| {
            let d = t + radii[i] * radii[i];
            if d > 0.0 {
                radii[i] * radii[i] * y[i] / d
            } else {
                0.0
            }
        })
    };
    let f = |t: Real| -> Real {
        (0..N)
            .map(|i| {
                let d = t + radii[i] * radii[i];
                if d > 0.0 {
                    (radii[i] * y[i] / d).powi(2)
                } else if y[i] > 0.0 {
                    Real::INFINITY
                } else {
                    0.0
                }
            })
            .sum::<Real>()
            - 1.0
    };
    let lower = -small * small;
    // Where the point lies on the smallest axes' plane, the closest point
    // may leave it: then it is found apart.
    let flat = (0..N).all(|i| radii[i] - small > 1e-12 * large || y[i] == 0.0);
    if flat && f(lower) < 0.0 {
        let mut x = [0.0; N];
        let mut rest = 1.0;
        let mut first = None;
        for i in 0..N {
            if radii[i] - small > 1e-12 * large {
                x[i] = radii[i] * radii[i] * y[i] / (radii[i] * radii[i] - small * small);
                rest -= (x[i] / radii[i]).powi(2);
            } else if first.is_none() {
                first = Some(i);
            }
        }
        if let Some(k) = first {
            x[k] = small * rest.max(0.0).sqrt();
        }
        return norm(std::array::from_fn::<Real, N, _>(|i| x[i] - y[i]));
    }
    let (mut lo, mut hi) = (lower, large * norm(y).max(large));
    while f(hi) > 0.0 {
        hi *= 2.0;
    }
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if mid <= lo || mid >= hi {
            break;
        }
        if f(mid) > 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let x = closest(0.5 * (lo + hi));
    norm(std::array::from_fn::<Real, N, _>(|i| x[i] - y[i]))
}

/// The distance from `q` to the ray from `origin` along unit `along`.
fn ray_distance(q: [Real; 2], origin: [Real; 2], along: [Real; 2]) -> Real {
    let w = [q[0] - origin[0], q[1] - origin[1]];
    let t = dot(w, along).max(0.0);
    norm([w[0] - t * along[0], w[1] - t * along[1]])
}

/// A sloped prism's coordinates, for a taper: how deep the profile holds
/// a point, `g`, and the height `h` over the start, with the slope `k` and
/// the height `top`. The solid is g ≥ k·h for h in [0, top], which a
/// taper's sides keep in the plane of g and h.
fn sloped_distance(g: Real, h: Real, k: Real, top: Real) -> Real {
    let inside = g >= k * h && (0.0..=top).contains(&h);
    let slope = [k, 1.0];
    let length = norm(slope);
    let side = {
        // The segment from (0, 0) to (k·top, top), in (g, h).
        let t = (dot([g, h], slope) / (length * length)).clamp(0.0, top);
        norm([g - t * k, h - t])
    };
    let bottom = ray_distance([g, h], [0.0, 0.0], [1.0, 0.0]);
    let cap = ray_distance([g, h], [k * top, top], [1.0, 0.0]);
    let distance = side.min(bottom).min(cap);
    if inside { -distance } else { distance }
}

impl Solid {
    /// On which sides [`Self::signed_distance`] is exact.
    pub fn exact(&self) -> Exact {
        match self {
            Solid::Box { bevels, .. } => {
                if bevels.iter().all(Option::is_none) {
                    Exact::BOTH
                } else {
                    Exact::NONE
                }
            }
            Solid::Ellipsoid { .. }
            | Solid::Torus { .. }
            | Solid::Cylinder { .. }
            | Solid::Cone { .. } => Exact::BOTH,
            Solid::Extrusion { profile, taper, .. } => {
                let plane = profile.plane_exact();
                if !plane.inside {
                    Exact::NONE
                } else if *taper == 0.0 || (*taper < 0.0 && profile.is_convex()) {
                    // Outside a slope that moves in, a profile's corners
                    // stay sharp, which the distance in the profile rounds.
                    Exact {
                        inside: true,
                        outside: plane.outside,
                    }
                } else {
                    Exact::INSIDE
                }
            }
            Solid::Revolve {
                profile, sector, ..
            } => {
                let plane = profile.plane_exact();
                // Outside a sector, the nearest point may lie on an edge
                // where an end meets the turned profile.
                Exact {
                    inside: plane.inside,
                    outside: plane.outside && sector.is_none(),
                }
            }
            // Its sides are ruled, with no distance in closed form.
            Solid::Mesh(_) | Solid::Loft(_) => Exact::NONE,
            // By radius, as the tube's offsets and shells are.
            Solid::Tube(_) => Exact::BOTH,
        }
    }

    /// How far `p` lies from the surface, in the solid's own coordinates:
    /// positive outside. Exact on the sides [`Self::exact`] says.
    pub fn signed_distance(&self, p: [Real; 3]) -> Real {
        self.depth_without(p, &[])
            .map_or_else(|| self.outside_distance(p), |depth| -depth)
    }

    /// How far `p` lies outside, or `None` inside.
    fn outside_distance(&self, p: [Real; 3]) -> Real {
        match self {
            Solid::Box { min, max, .. } => {
                let out: [Real; 3] =
                    std::array::from_fn(|i| (min[i] - p[i]).max(p[i] - max[i]).max(0.0));
                norm(out)
            }
            Solid::Ellipsoid { center, radii } => {
                ellipsoid_distance(*radii, std::array::from_fn(|i| p[i] - center[i]))
            }
            Solid::Torus {
                center,
                axis,
                radius,
                tube,
            } => {
                let (u, v, w) = across(*axis);
                let rho = (p[u] - center[u]).hypot(p[v] - center[v]);
                ((rho - radius).hypot(p[w] - center[w]) - tube).max(0.0)
            }
            Solid::Cylinder {
                start, end, radius, ..
            } => {
                let (r, h, length) = radial(*start, *end, p);
                (r - radius).max(0.0).hypot((-h).max(h - length).max(0.0))
            }
            Solid::Cone {
                start, end, radii, ..
            } => {
                let (r, h, length) = radial(*start, *end, p);
                [
                    Piece::Line {
                        a: [0.0, 0.0],
                        b: [radii[0], 0.0],
                    },
                    Piece::Line {
                        a: [radii[0], 0.0],
                        b: [radii[1], length],
                    },
                    Piece::Line {
                        a: [radii[1], length],
                        b: [0.0, length],
                    },
                ]
                .iter()
                .map(|piece| piece.distance([r, h]))
                .fold(Real::INFINITY, Real::min)
            }
            Solid::Extrusion {
                axis,
                from,
                to,
                profile,
                taper,
            } => {
                let w = p[index(*axis)];
                let [a, b] = profile_axes(*axis);
                let g = profile
                    .plane_depth([p[index(a)], p[index(b)]], None)
                    .unwrap_or(Real::NEG_INFINITY);
                sloped_distance(g, w - from, *taper, to - from).max(0.0)
            }
            Solid::Revolve {
                axis,
                origin,
                profile,
                sector,
            } => {
                // Outside a sector this is a lower bound only: not exact.
                let _ = sector;
                let (u, _, w) = across(*axis);
                let (rho, _) = polar(*axis, *origin, p);
                (-profile
                    .plane_depth([origin[u] + rho, p[w]], Some(origin[u]))
                    .unwrap_or(Real::NEG_INFINITY))
                .max(0.0)
            }
            Solid::Mesh(_) | Solid::Loft(_) => 0.0,
            Solid::Tube(tube) => tube.outside_distance(p),
        }
    }

    /// How deep `p` lies inside, measured to every face but `open`, as a
    /// shell leaves them; `None` outside.
    pub fn depth_without(&self, p: [Real; 3], open: &[Face]) -> Option<Real> {
        if !self.contains(p) {
            return None;
        }
        let is_open = |face: Face| open.contains(&face);
        Some(match self {
            Solid::Box { min, max, .. } => (0..3)
                .flat_map(|axis| {
                    [
                        (!is_open(Face::Box { axis, max: false })).then(|| p[axis] - min[axis]),
                        (!is_open(Face::Box { axis, max: true })).then(|| max[axis] - p[axis]),
                    ]
                })
                .flatten()
                .fold(Real::INFINITY, Real::min)
                .max(0.0),
            Solid::Ellipsoid { center, radii } => {
                ellipsoid_distance(*radii, std::array::from_fn(|i| p[i] - center[i]))
            }
            Solid::Torus {
                center,
                axis,
                radius,
                tube,
            } => {
                let (u, v, w) = across(*axis);
                let rho = (p[u] - center[u]).hypot(p[v] - center[v]);
                (tube - (rho - radius).hypot(p[w] - center[w])).max(0.0)
            }
            Solid::Cylinder {
                start, end, radius, ..
            } => {
                let (r, h, length) = radial(*start, *end, p);
                let mut depth = radius - r;
                if !is_open(Face::Start) {
                    depth = depth.min(h);
                }
                if !is_open(Face::End) {
                    depth = depth.min(length - h);
                }
                depth.max(0.0)
            }
            Solid::Cone {
                start, end, radii, ..
            } => {
                // Convex: the depth is the least to its side's cone and
                // its caps' planes.
                let (r, h, length) = radial(*start, *end, p);
                let k = (radii[1] - radii[0]) / length;
                let mut depth = (radii[0] + k * h - r) / k.hypot(1.0);
                if !is_open(Face::Start) {
                    depth = depth.min(h);
                }
                if !is_open(Face::End) {
                    depth = depth.min(length - h);
                }
                depth.max(0.0)
            }
            Solid::Extrusion {
                axis,
                from,
                to,
                profile,
                taper,
            } => {
                let w = p[index(*axis)];
                let [a, b] = profile_axes(*axis);
                let g = profile
                    .plane_depth([p[index(a)], p[index(b)]], None)
                    .unwrap_or(0.0);
                let mut depth = (g - taper * (w - from)) / taper.hypot(1.0);
                if !is_open(Face::Start) {
                    depth = depth.min(w - from);
                }
                if !is_open(Face::End) {
                    depth = depth.min(to - w);
                }
                depth.max(0.0)
            }
            Solid::Revolve {
                axis,
                origin,
                profile,
                sector,
            } => {
                let (u, v, w) = across(*axis);
                let (rho, _) = polar(*axis, *origin, p);
                let mut depth = profile
                    .plane_depth([origin[u] + rho, p[w]], Some(origin[u]))
                    .unwrap_or(0.0);
                if let Some((start, sweep)) = sector {
                    let q = [p[u] - origin[u], p[v] - origin[v]];
                    for (face, angle) in [(Face::Start, *start), (Face::End, start + sweep)] {
                        if !is_open(face) {
                            depth =
                                depth.min(ray_distance(q, [0.0, 0.0], [angle.cos(), angle.sin()]));
                        }
                    }
                }
                depth.max(0.0)
            }
            Solid::Mesh(_) | Solid::Loft(_) => 0.0,
            Solid::Tube(tube) => tube.depth(p, [is_open(Face::Start), is_open(Face::End)]),
        })
    }

    /// Whether `p` lies on the solid's side of each face in `open`, where a
    /// grown shell stops flush with them.
    pub fn behind(&self, p: [Real; 3], open: &[Face]) -> bool {
        open.iter().all(|face| match (self, face) {
            (Solid::Box { min, max, .. }, Face::Box { axis, max: high }) => {
                if *high {
                    p[*axis] <= max[*axis]
                } else {
                    p[*axis] >= min[*axis]
                }
            }
            (Solid::Cylinder { start, end, .. } | Solid::Cone { start, end, .. }, face) => {
                let (_, h, length) = radial(*start, *end, p);
                match face {
                    Face::Start => h >= 0.0,
                    _ => h <= length,
                }
            }
            (Solid::Tube(tube), face) => tube.behind(p, [*face == Face::Start, *face == Face::End]),
            (Solid::Extrusion { axis, from, to, .. }, face) => {
                let w = p[index(*axis)];
                match face {
                    Face::Start => w >= *from,
                    _ => w <= *to,
                }
            }
            (
                Solid::Revolve {
                    axis,
                    origin,
                    sector: Some((start, sweep)),
                    ..
                },
                face,
            ) => {
                // The half of the gap next to the open end is cut away.
                let (_, angle) = polar(*axis, *origin, p);
                let along = (angle - start).rem_euclid(TAU);
                let gap = TAU - sweep;
                match face {
                    Face::Start => along <= *sweep || along >= sweep + gap / 2.0,
                    _ => along <= sweep + gap / 2.0,
                }
            }
            _ => true,
        })
    }
}

/// A point's distance from the line from `start` to `end`, its height
/// along it from `start`, and the line's length.
fn radial(start: [Real; 3], end: [Real; 3], p: [Real; 3]) -> (Real, Real, Real) {
    let d: [Real; 3] = std::array::from_fn(|i| end[i] - start[i]);
    let length = norm(d);
    let w: [Real; 3] = std::array::from_fn(|i| p[i] - start[i]);
    let h = dot(w, d) / length;
    let r = norm(std::array::from_fn::<Real, 3, _>(|i| {
        w[i] - h * d[i] / length
    }));
    (r, h, length)
}

/// A point's distance from a revolve's axis and its angle about it.
fn polar(axis: Axis, origin: [Real; 3], p: [Real; 3]) -> (Real, Real) {
    let (u, v, _) = across(axis);
    let (du, dv) = (p[u] - origin[u], p[v] - origin[v]);
    (du.hypot(dv), dv.atan2(du))
}

impl Outline {
    /// On which sides a plane outline's distance is exact.
    fn plane_exact(&self) -> Exact {
        let similar = |axes: &[[Real; 2]; 2]| similarity(axes).is_some();
        match self {
            Outline::Interval { .. } | Outline::Polygon(_) => Exact::BOTH,
            Outline::Contour { axes, .. }
            | Outline::Trace { axes, .. }
            | Outline::Ring { axes, .. } => {
                if similar(axes) {
                    Exact::BOTH
                } else {
                    Exact::NONE
                }
            }
            Outline::Ellipse { axes, .. } => {
                let columns = [[axes[0][0], axes[1][0]], [axes[0][1], axes[1][1]]];
                if dot(columns[0], columns[1]).abs() <= 1e-9 * dot(columns[0], columns[0]) {
                    Exact::BOTH
                } else {
                    Exact::NONE
                }
            }
            _ => Exact::NONE,
        }
    }

    /// Whether a plane outline is convex: an ellipse, or a polygon whose
    /// turns all go one way.
    fn is_convex(&self) -> bool {
        match self {
            Outline::Ellipse { .. } => true,
            Outline::Polygon(points) => {
                let n = points.len();
                let turns: Vec<Real> = (0..n)
                    .map(|i| {
                        let (a, b, c) = (points[i], points[(i + 1) % n], points[(i + 2) % n]);
                        (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0])
                    })
                    .collect();
                turns.iter().all(|t| *t >= 0.0) || turns.iter().all(|t| *t <= 0.0)
            }
            _ => false,
        }
    }

    /// How deep (x, z) lies in a plane outline: its distance to the
    /// boundary, negative outside. With `axis`, sides that lie along the
    /// line x = axis are no boundary, as a revolve's profile turns about
    /// it. `None` where the outline gives none.
    pub(super) fn plane_depth(&self, q: [Real; 2], axis: Option<Real>) -> Option<Real> {
        let inside = self.contains(&Point::xz(q[0], q[1]));
        let on_axis = |a: [Real; 2], b: [Real; 2], size: Real| {
            axis.is_some_and(|x| {
                (a[0] - x).abs() <= 1e-12 * size && (b[0] - x).abs() <= 1e-12 * size
            })
        };
        let distance = match self {
            Outline::Interval { start, end } => {
                let z = q[1];
                return Some((z - start).min(end - z));
            }
            Outline::Polygon(points) => {
                let size = points
                    .iter()
                    .flat_map(|p| p.map(Real::abs))
                    .fold(Real::MIN_POSITIVE, Real::max);
                (0..points.len())
                    .map(|i| (points[i], points[(i + 1) % points.len()]))
                    .filter(|(a, b)| !on_axis(*a, *b, size))
                    .map(|(a, b)| Piece::Line { a, b }.distance(q))
                    .fold(Real::INFINITY, Real::min)
            }
            Outline::Contour {
                center,
                axes,
                loops,
            } => {
                let s = similarity(axes)?;
                let at = |p: [Real; 2]| super::place(center, axes, p);
                let pieces: Vec<Piece> = loops
                    .iter()
                    .flatten()
                    .copied()
                    .filter(|piece| match piece {
                        Piece::Line { a, b } => {
                            let size = s * norm(*a).max(norm(*b)).max(Real::MIN_POSITIVE)
                                + center[0].abs();
                            !on_axis(at(*a), at(*b), size)
                        }
                        Piece::Arc { .. } => true,
                    })
                    .collect();
                s * contours::distance(&pieces, local(axes, *center, q)?)
            }
            Outline::Trace {
                center,
                axes,
                pieces,
                half,
                ..
            } => {
                let s = similarity(axes)?;
                return Some(s * (half - contours::distance(pieces, local(axes, *center, q)?)));
            }
            Outline::Ellipse { center, axes } => {
                let columns = [[axes[0][0], axes[1][0]], [axes[0][1], axes[1][1]]];
                if dot(columns[0], columns[1]).abs() > 1e-9 * dot(columns[0], columns[0]) {
                    return None;
                }
                let radii = [norm(columns[0]), norm(columns[1])];
                let w = [q[0] - center[0], q[1] - center[1]];
                let y = [dot(w, columns[0]) / radii[0], dot(w, columns[1]) / radii[1]];
                ellipsoid_distance(radii, y)
            }
            Outline::Ring {
                center,
                axes,
                inner,
                outer,
                sector,
            } => {
                let s = similarity(axes)?;
                let (start, sweep) = sector.unwrap_or((0.0, TAU));
                let arc = |radius: Real| Piece::Arc {
                    center: [0.0, 0.0],
                    radius,
                    start,
                    sweep,
                };
                let mut pieces = vec![arc(*outer)];
                if *inner > 0.0 {
                    pieces.push(arc(*inner));
                }
                if sector.is_some() {
                    let at = |r: Real, t: Real| [r * t.cos(), r * t.sin()];
                    for t in [start, start + sweep] {
                        pieces.push(Piece::Line {
                            a: at(*inner, t),
                            b: at(*outer, t),
                        });
                    }
                }
                s * contours::distance(&pieces, local(axes, *center, q)?)
            }
            _ => return None,
        };
        Some(if inside { distance } else { -distance })
    }

    /// On which sides [`Self::signed_distance`] is exact: booleans keep it
    /// outside a union and inside an intersection or a subtract, maps keep
    /// it when they scale all axes alike.
    pub fn exact(&self) -> Exact {
        match self {
            Outline::Solid { solid, map, .. } => {
                if similarity(&map.matrix).is_some() {
                    solid.exact()
                } else {
                    Exact::NONE
                }
            }
            Outline::Boolean {
                operation,
                operands,
            } => {
                let all = |f: fn(Exact) -> bool| operands.iter().all(|o| f(o.exact()));
                match operation {
                    Operation::Union => Exact {
                        inside: false,
                        outside: all(|e| e.outside),
                    },
                    Operation::Intersect => Exact {
                        inside: all(|e| e.inside),
                        outside: false,
                    },
                    Operation::Subtract => Exact {
                        inside: operands[0].exact().inside
                            && operands[1..].iter().all(|o| o.exact().outside),
                        outside: false,
                    },
                }
            }
            Outline::Beveled { .. } | Outline::Shell { .. } => Exact::NONE,
            // An offset of an exact distance is exact on the side it
            // moves away from.
            Outline::Offset { inner, distance } => {
                let exact = inner.exact();
                if *distance >= 0.0 {
                    Exact {
                        inside: false,
                        outside: exact.outside,
                    }
                } else {
                    Exact {
                        inside: exact.inside,
                        outside: false,
                    }
                }
            }
            plane => plane.plane_exact(),
        }
    }

    /// How far `point` lies from the outline's surface: positive outside,
    /// negative inside, exact on the sides [`Self::exact`] says.
    pub fn signed_distance(&self, point: &Point<Real>) -> Real {
        match self {
            Outline::Solid {
                solid,
                map,
                inverse,
            } => {
                let s = similarity(&map.matrix).unwrap_or(1.0);
                let p = [
                    point.x.unwrap_or(0.0),
                    point.y.unwrap_or(0.0),
                    point.z.unwrap_or(0.0),
                ];
                s * solid.signed_distance(inverse.apply(p))
            }
            Outline::Boolean {
                operation,
                operands,
            } => {
                let mut distances = operands.iter().map(|o| o.signed_distance(point));
                let first = distances.next().unwrap_or(Real::INFINITY);
                match operation {
                    Operation::Union => distances.fold(first, Real::min),
                    Operation::Intersect => distances.fold(first, Real::max),
                    Operation::Subtract => distances.fold(first, |a, b| a.max(-b)),
                }
            }
            Outline::Beveled { inner, .. } => inner.signed_distance(point),
            Outline::Offset { inner, distance } => inner.signed_distance(point) - distance,
            Outline::Shell {
                inner, out, into, ..
            } => {
                let d = inner.signed_distance(point);
                (d - out).max(-into - d)
            }
            plane => {
                let q = [point.x.unwrap_or(0.0), point.z.unwrap_or(0.0)];
                plane
                    .plane_depth(q, None)
                    .map_or(Real::INFINITY, |depth| -depth)
            }
        }
    }
}

impl Outline {
    /// Whether `point` lies in a shell's wall.
    pub(super) fn in_wall(&self, point: &Point<Real>) -> bool {
        let Outline::Shell {
            inner,
            out,
            into,
            open,
        } = self
        else {
            return false;
        };
        if let (
            false,
            Outline::Solid {
                solid,
                map,
                inverse,
            },
        ) = (open.is_empty(), &**inner)
        {
            let s = similarity(&map.matrix).unwrap_or(1.0);
            let p = inverse.apply([
                point.x.unwrap_or(0.0),
                point.y.unwrap_or(0.0),
                point.z.unwrap_or(0.0),
            ]);
            return match solid.depth_without(p, open) {
                Some(depth) => s * depth <= *into,
                None => solid.behind(p, open) && s * solid.signed_distance(p) <= *out,
            };
        }
        let d = inner.signed_distance(point);
        -into <= d && d <= *out
    }

    /// What a shell or an offset needs of its child that it lacks: a
    /// distance exact on the sides it moves into. `None` when it has it.
    pub fn offset_refusal(&self) -> Option<String> {
        let (grows, shrinks) = match self {
            Outline::Offset { distance, .. } => (*distance > 0.0, *distance < 0.0),
            Outline::Shell { out, into, .. } => (*out > 0.0, *into > 0.0),
            _ => return None,
        };
        let (Outline::Offset { inner, .. } | Outline::Shell { inner, .. }) = self else {
            unreachable!("matched above")
        };
        let exact = inner.exact();
        let mut lacks = Vec::new();
        if grows && !exact.outside {
            lacks.push("grow");
        }
        if shrinks && !exact.inside {
            lacks.push("shrink");
        }
        (!lacks.is_empty()).then(|| {
            format!(
                "its child can't {} exactly: an offset grows through unions and shrinks through \
                 intersections and subtracts, of shapes without bevels, scaled alike along \
                 every axis",
                lacks.join(" or ")
            )
        })
    }

    /// Whether an offset shrinks its child to nothing.
    pub fn is_empty_offset(&self) -> bool {
        match self {
            Outline::Offset { inner, distance } if *distance < 0.0 => {
                !inner.reaches_deeper(-distance)
            }
            _ => false,
        }
    }

    /// Whether a shell's wall reaches inward through all of its child,
    /// so that it fills the child whole.
    pub fn is_solid_shell(&self) -> bool {
        match self {
            Outline::Shell { inner, into, .. } if *into > 0.0 => !inner.reaches_deeper(*into),
            _ => false,
        }
    }

    /// Whether some point inside lies deeper than `reach`, by samples
    /// whose spacing bounds what they can miss: true when unsure.
    fn reaches_deeper(&self, reach: Real) -> bool {
        let bounds = self.bounds();
        let low = [bounds.min.x, bounds.min.y, bounds.min.z];
        let high = [bounds.max.x, bounds.max.y, bounds.max.z];
        let axes: Vec<usize> = (0..3).filter(|&i| low[i].is_some()).collect();
        const N: usize = 24;
        let half: Vec<Real> = axes
            .iter()
            .map(|&i| (high[i].unwrap_or(0.0) - low[i].unwrap_or(0.0)) / N as Real / 2.0)
            .collect();
        let mut index = vec![0usize; axes.len()];
        loop {
            let center: Vec<Real> = axes
                .iter()
                .enumerate()
                .map(|(k, &i)| low[i].unwrap_or(0.0) + half[k] * (2 * index[k] + 1) as Real)
                .collect();
            if self.cell_reaches(&axes, &center, &half, reach, 0) {
                return true;
            }
            let mut k = 0;
            loop {
                if k == index.len() {
                    return false;
                }
                index[k] += 1;
                if index[k] < N {
                    break;
                }
                index[k] = 0;
                k += 1;
            }
        }
    }

    /// Whether a point of the cell about `center` may lie deeper than
    /// `reach`: the depth changes no faster than the point moves, so
    /// its center's depth bounds the cell's, and cells that can't tell
    /// are split, a few times at most.
    fn cell_reaches(
        &self,
        axes: &[usize],
        center: &[Real],
        half: &[Real],
        reach: Real,
        level: usize,
    ) -> bool {
        let mut at = [None; 3];
        for (k, &i) in axes.iter().enumerate() {
            at[i] = Some(center[k]);
        }
        let depth = -self.signed_distance(&Point::new(at[0], at[1], at[2]));
        if depth >= reach {
            return true;
        }
        if depth + norm_slice(half) < reach {
            return false;
        }
        if level == 6 {
            return true;
        }
        let half: Vec<Real> = half.iter().map(|h| h / 2.0).collect();
        (0..1usize << axes.len()).any(|corner| {
            let center: Vec<Real> = (0..axes.len())
                .map(|k| {
                    center[k]
                        + if corner >> k & 1 == 1 {
                            half[k]
                        } else {
                            -half[k]
                        }
                })
                .collect();
            self.cell_reaches(axes, &center, &half, reach, level + 1)
        })
    }
}

/// The most grid cells along an axis that an offset's surface is
/// sampled on.
const MAX_CELLS: usize = 160;

impl Outline {
    /// A 3D outline's surface as triangles about `step` across,
    /// found on a grid by marching tetrahedra, each corner placed on the
    /// surface by bisection; empty in 2D and 1D.
    pub(crate) fn level_facets(&self, step: Real) -> Vec<crate::data::facets::Facet> {
        let bounds = self.bounds();
        let (Some(x0), Some(y0), Some(z0), Some(x1), Some(y1), Some(z1)) = (
            bounds.min.x,
            bounds.min.y,
            bounds.min.z,
            bounds.max.x,
            bounds.max.y,
            bounds.max.z,
        ) else {
            return Vec::new();
        };
        let (low, high) = ([x0, y0, z0], [x1, y1, z1]);
        let size = (0..3).map(|i| high[i] - low[i]).fold(0.0, Real::max);
        if !(size > 0.0) || !size.is_finite() {
            return Vec::new();
        }
        let step = step.max(size / MAX_CELLS as Real);
        // One cell beyond the bounds each way, so the surface closes.
        let n: [usize; 3] =
            std::array::from_fn(|i| ((high[i] - low[i]) / step).ceil() as usize + 2);
        let at = |c: [usize; 3]| -> [Real; 3] {
            std::array::from_fn(|i| low[i] - step + c[i] as Real * step)
        };
        let inside_at =
            |p: [Real; 3]| self.contains(&Point::new(Some(p[0]), Some(p[1]), Some(p[2])));
        let stride = |c: [usize; 3]| (c[0] * (n[1] + 1) + c[1]) * (n[2] + 1) + c[2];
        let mut inside = vec![false; (n[0] + 1) * (n[1] + 1) * (n[2] + 1)];
        for i in 0..=n[0] {
            for j in 0..=n[1] {
                for k in 0..=n[2] {
                    inside[stride([i, j, k])] = inside_at(at([i, j, k]));
                }
            }
        }
        // Where the surface crosses from `a`, inside, to `b`.
        let crossing = |a: [Real; 3], b: [Real; 3]| -> [Real; 3] {
            let (mut t0, mut t1) = (0.0, 1.0);
            for _ in 0..16 {
                let t = 0.5 * (t0 + t1);
                if inside_at(std::array::from_fn(|i| a[i] + t * (b[i] - a[i]))) {
                    t0 = t;
                } else {
                    t1 = t;
                }
            }
            let t = 0.5 * (t0 + t1);
            std::array::from_fn(|i| a[i] + t * (b[i] - a[i]))
        };
        // A cube's six tetrahedra about its diagonal from corner 0 to 7,
        // corners numbered by their offsets' bits (x 1, y 2, z 4).
        const TETS: [[usize; 4]; 6] = [
            [0, 1, 3, 7],
            [0, 3, 2, 7],
            [0, 2, 6, 7],
            [0, 6, 4, 7],
            [0, 4, 5, 7],
            [0, 5, 1, 7],
        ];
        let mut facets = Vec::new();
        for i in 0..n[0] {
            for j in 0..n[1] {
                for k in 0..n[2] {
                    let corner = |b: usize| [i + (b & 1), j + ((b >> 1) & 1), k + ((b >> 2) & 1)];
                    let flags: [bool; 8] = std::array::from_fn(|b| inside[stride(corner(b))]);
                    if flags.iter().all(|f| *f) || flags.iter().all(|f| !*f) {
                        continue;
                    }
                    for tet in TETS {
                        let ins: Vec<usize> = tet.iter().copied().filter(|&b| flags[b]).collect();
                        let outs: Vec<usize> = tet.iter().copied().filter(|&b| !flags[b]).collect();
                        if ins.is_empty() || outs.is_empty() {
                            continue;
                        }
                        let mut points = Vec::with_capacity(4);
                        for &a in &ins {
                            for &b in &outs {
                                points.push(crossing(at(corner(a)), at(corner(b))));
                            }
                        }
                        let inner: [Real; 3] = std::array::from_fn(|d| {
                            ins.iter().map(|&b| at(corner(b))[d]).sum::<Real>() / ins.len() as Real
                        });
                        // Three crossings make a triangle; four a
                        // quadrilateral in order a0b0, a0b1, a1b1, a1b0.
                        let triangles: Vec<[[Real; 3]; 3]> = if points.len() == 3 {
                            vec![[points[0], points[1], points[2]]]
                        } else {
                            vec![
                                [points[0], points[1], points[3]],
                                [points[0], points[3], points[2]],
                            ]
                        };
                        for mut corners in triangles {
                            let e1: [Real; 3] =
                                std::array::from_fn(|d| corners[1][d] - corners[0][d]);
                            let e2: [Real; 3] =
                                std::array::from_fn(|d| corners[2][d] - corners[0][d]);
                            let mut normal = [
                                e1[1] * e2[2] - e1[2] * e2[1],
                                e1[2] * e2[0] - e1[0] * e2[2],
                                e1[0] * e2[1] - e1[1] * e2[0],
                            ];
                            let length = norm(normal);
                            if length == 0.0 {
                                continue;
                            }
                            let centroid: [Real; 3] = std::array::from_fn(|d| {
                                (corners[0][d] + corners[1][d] + corners[2][d]) / 3.0
                            });
                            let towards: [Real; 3] =
                                std::array::from_fn(|d| inner[d] - centroid[d]);
                            if dot(normal, towards) > 0.0 {
                                corners.swap(1, 2);
                                normal = normal.map(|v| -v);
                            }
                            facets.push(crate::data::facets::Facet {
                                corners,
                                at: centroid,
                                normal: normal.map(|v| v / length),
                                shape: [[0.0; 3]; 3],
                            });
                        }
                    }
                }
            }
        }
        facets
    }
}

impl Outline {
    /// A 2D outline's boundary as closed loops of (x, z) points
    /// about `step` apart, found on a grid by marching squares, each point
    /// placed on the boundary by bisection; empty in 3D and 1D.
    pub(crate) fn level_loops(&self, step: Real) -> Vec<Vec<[Real; 2]>> {
        let bounds = self.bounds();
        let (Some(x0), None, Some(z0), Some(x1), Some(z1)) = (
            bounds.min.x,
            bounds.min.y,
            bounds.min.z,
            bounds.max.x,
            bounds.max.z,
        ) else {
            return Vec::new();
        };
        let size = (x1 - x0).max(z1 - z0);
        if !(size > 0.0) || !size.is_finite() {
            return Vec::new();
        }
        let step = step.max(size / (4 * MAX_CELLS) as Real);
        let n = [
            ((x1 - x0) / step).ceil() as usize + 2,
            ((z1 - z0) / step).ceil() as usize + 2,
        ];
        let at = |i: usize, j: usize| [x0 - step + i as Real * step, z0 - step + j as Real * step];
        let inside_at = |q: [Real; 2]| self.contains(&Point::xz(q[0], q[1]));
        let mut inside = vec![false; (n[0] + 1) * (n[1] + 1)];
        for i in 0..=n[0] {
            for j in 0..=n[1] {
                inside[i * (n[1] + 1) + j] = inside_at(at(i, j));
            }
        }
        let flag = |i: usize, j: usize| inside[i * (n[1] + 1) + j];
        // A grid edge by its lower corner and direction: 0 along x, 1
        // along z.
        type Edge = (usize, usize, u8);
        let ends = |(i, j, d): Edge| {
            if d == 0 {
                ((i, j), (i + 1, j))
            } else {
                ((i, j), (i, j + 1))
            }
        };
        let mut segments: Vec<[Edge; 2]> = Vec::new();
        for i in 0..n[0] {
            for j in 0..n[1] {
                // Corners counterclockwise from the lower left, and the
                // edges between them: bottom, right, top, left.
                let corners = [
                    flag(i, j),
                    flag(i + 1, j),
                    flag(i + 1, j + 1),
                    flag(i, j + 1),
                ];
                let edges: [Edge; 4] = [(i, j, 0), (i + 1, j, 1), (i, j + 1, 0), (i, j, 1)];
                let crossed: Vec<usize> = (0..4)
                    .filter(|&e| corners[e] != corners[(e + 1) % 4])
                    .collect();
                match crossed.len() {
                    2 => segments.push([edges[crossed[0]], edges[crossed[1]]]),
                    4 => {
                        // A saddle: the center decides which corners join.
                        let c = at(i, j);
                        let center = inside_at([c[0] + step / 2.0, c[1] + step / 2.0]);
                        if center == corners[0] {
                            segments.push([edges[0], edges[1]]);
                            segments.push([edges[2], edges[3]]);
                        } else {
                            segments.push([edges[3], edges[0]]);
                            segments.push([edges[1], edges[2]]);
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut by_edge: std::collections::HashMap<Edge, Vec<usize>> =
            std::collections::HashMap::new();
        for (k, segment) in segments.iter().enumerate() {
            for edge in segment {
                by_edge.entry(*edge).or_default().push(k);
            }
        }
        let point = |edge: Edge| -> [Real; 2] {
            let ((ai, aj), (bi, bj)) = ends(edge);
            let (mut a, mut b) = (at(ai, aj), at(bi, bj));
            if !flag(ai, aj) {
                std::mem::swap(&mut a, &mut b);
            }
            let (mut t0, mut t1) = (0.0, 1.0);
            for _ in 0..16 {
                let t = 0.5 * (t0 + t1);
                if inside_at([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]) {
                    t0 = t;
                } else {
                    t1 = t;
                }
            }
            let t = 0.5 * (t0 + t1);
            [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]
        };
        let mut used = vec![false; segments.len()];
        let mut loops = Vec::new();
        for start in 0..segments.len() {
            if used[start] {
                continue;
            }
            used[start] = true;
            let first = segments[start][0];
            let mut edge = segments[start][1];
            let mut points = vec![point(first)];
            while edge != first {
                points.push(point(edge));
                let Some(&next) = by_edge[&edge].iter().find(|&&k| !used[k]) else {
                    break;
                };
                used[next] = true;
                edge = if segments[next][0] == edge {
                    segments[next][1]
                } else {
                    segments[next][0]
                };
            }
            if points.len() >= 3 {
                loops.push(points);
            }
        }
        loops
    }
}

fn norm_slice(v: &[Real]) -> Real {
    v.iter().map(|x| x * x).sum::<Real>().sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{
        domain::Dimension,
        geometry::Point,
        object::Shape,
        transform::{Affine, Transform},
    };

    fn xyz(x: Real, y: Real, z: Real) -> Point<Real> {
        Point::new(Some(x), Some(y), Some(z))
    }

    fn outline(shape: Shape<Real>) -> Outline {
        Outline::new(&shape, Dimension::Three).unwrap()
    }

    fn close(a: Real, b: Real) -> bool {
        (a - b).abs() <= 1e-9 * (1.0 + b.abs())
    }

    /// The distance checked against brute force: the nearest of many
    /// points that lie on the other side of the surface.
    fn brute(o: &Outline, p: [Real; 3], reach: Real) -> Real {
        let inside = o.contains(&xyz(p[0], p[1], p[2]));
        let n = 40;
        let mut best = Real::INFINITY;
        for i in 0..=n {
            for j in 0..=n {
                for k in 0..=n {
                    let q = [i, j, k].map(|v| -reach + 2.0 * reach * v as Real / n as Real);
                    let at = [p[0] + q[0], p[1] + q[1], p[2] + q[2]];
                    if o.contains(&xyz(at[0], at[1], at[2])) != inside {
                        best = best.min(norm(q));
                    }
                }
            }
        }
        best
    }

    #[test]
    fn boxes_cylinders_and_cones_measure_exactly_both_ways() {
        let cuboid = outline(Shape::Box {
            min: xyz(0.0, 0.0, 0.0),
            max: xyz(4.0, 2.0, 1.0),
            bevels: Vec::new(),
        });
        assert_eq!(cuboid.exact(), Exact::BOTH);
        assert!(close(cuboid.signed_distance(&xyz(1.0, 1.0, 0.5)), -0.5));
        assert!(close(
            cuboid.signed_distance(&xyz(5.0, 3.0, 0.5)),
            2f64.sqrt()
        ));
        let cylinder = outline(Shape::Cylinder {
            start: xyz(0.0, 0.0, 0.0),
            end: xyz(0.0, 0.0, 10.0),
            radius: 2.0,
        });
        assert!(close(cylinder.signed_distance(&xyz(0.5, 0.0, 5.0)), -1.5));
        assert!(close(cylinder.signed_distance(&xyz(5.0, 0.0, 14.0)), 5.0));
        let cone = outline(Shape::Cone {
            start: xyz(0.0, 0.0, 0.0),
            end: xyz(0.0, 0.0, 4.0),
            radius: 3.0,
            end_radius: 0.0,
        });
        // Its side runs from (3, 0) to (0, 4): 5 long, normal (4, 3)/5.
        assert!(close(cone.signed_distance(&xyz(0.0, 0.0, 1.0)), -1.0));
        assert!(close(cone.signed_distance(&xyz(3.0 + 4.0, 0.0, 3.0)), 5.0));
        for p in [[0.5, 0.3, 1.2], [3.5, -1.0, 2.0], [0.2, 0.1, 4.5]] {
            let d = cone.signed_distance(&xyz(p[0], p[1], p[2])).abs();
            assert!((d - brute(&cone, p, 2.0)).abs() < 0.11, "{p:?}: {d}");
        }
    }

    #[test]
    fn ellipsoids_and_tori_measure_their_nearest_point() {
        let ellipsoid = outline(Shape::Ellipsoid {
            center: xyz(0.0, 0.0, 0.0),
            radii: crate::data::object::Radii3 {
                x: 3.0,
                y: 2.0,
                z: 1.0,
            },
        });
        assert!(close(ellipsoid.signed_distance(&xyz(0.0, 0.0, 3.0)), 2.0));
        assert!(close(ellipsoid.signed_distance(&xyz(0.0, 0.0, 0.0)), -1.0));
        for p in [
            [1.0, 1.0, 0.5],
            [3.5, 0.5, 0.2],
            [0.0, 0.3, 0.0],
            [2.0, 0.0, 0.0],
        ] {
            let d = ellipsoid.signed_distance(&xyz(p[0], p[1], p[2])).abs();
            assert!((d - brute(&ellipsoid, p, 2.0)).abs() < 0.11, "{p:?}: {d}");
        }
        let torus = outline(Shape::Torus {
            center: xyz(0.0, 0.0, 0.0),
            axis: Axis::Z,
            radius: 5.0,
            tube_radius: 1.0,
        });
        assert!(close(torus.signed_distance(&xyz(5.0, 0.0, 0.0)), -1.0));
        assert!(close(torus.signed_distance(&xyz(0.0, 0.0, 0.0)), 4.0));
    }

    #[test]
    fn maps_keep_distances_only_when_they_scale_alike() {
        let cube = Shape::Box {
            min: xyz(0.0, 0.0, 0.0),
            max: xyz(1.0, 1.0, 1.0),
            bevels: Vec::new(),
        };
        let scaled = |s: [Real; 3]| {
            outline(cube.clone()).transformed(&Affine::of(&Transform {
                scale: Some(crate::data::transform::Scale {
                    x: Some(s[0]),
                    y: Some(s[1]),
                    z: Some(s[2]),
                }),
                rotate: Some(0.5),
                axis: Some(Axis::Z),
                ..Transform::default()
            }))
        };
        let even = scaled([2.0, 2.0, 2.0]);
        assert_eq!(even.exact(), Exact::BOTH);
        assert!(close(even.signed_distance(&xyz(0.0, 0.0, 3.0)), 1.0));
        assert_eq!(scaled([2.0, 1.0, 1.0]).exact(), Exact::NONE);
    }

    #[test]
    fn booleans_are_exact_on_one_side() {
        let cuboid = |x: Real| {
            outline(Shape::Box {
                min: xyz(x, 0.0, 0.0),
                max: xyz(x + 2.0, 2.0, 2.0),
                bevels: Vec::new(),
            })
        };
        let boolean = |operation| Outline::Boolean {
            operation,
            operands: vec![cuboid(0.0), cuboid(1.0)],
        };
        let union = boolean(Operation::Union);
        assert_eq!(
            union.exact(),
            Exact {
                inside: false,
                outside: true
            }
        );
        assert!(close(union.signed_distance(&xyz(5.0, 1.0, 1.0)), 2.0));
        let intersect = boolean(Operation::Intersect);
        assert_eq!(intersect.exact(), Exact::INSIDE);
        assert!(close(intersect.signed_distance(&xyz(1.5, 1.0, 1.0)), -0.5));
        let subtract = boolean(Operation::Subtract);
        assert_eq!(subtract.exact(), Exact::INSIDE);
        assert!(close(subtract.signed_distance(&xyz(0.25, 1.0, 1.0)), -0.25));
        assert!(close(subtract.signed_distance(&xyz(0.75, 1.0, 1.0)), -0.25));
    }

    #[test]
    fn open_faces_leave_the_depth_and_stop_growth_flush() {
        let Outline::Solid { solid, .. } = outline(Shape::Box {
            min: xyz(0.0, 0.0, 0.0),
            max: xyz(4.0, 4.0, 10.0),
            bevels: Vec::new(),
        }) else {
            unreachable!()
        };
        let top = Face::named(&solid, "z_max").unwrap();
        assert!(close(
            solid.depth_without([2.0, 2.0, 9.9], &[]).unwrap(),
            0.1
        ));
        assert_eq!(solid.depth_without([2.0, 2.0, 9.9], &[top]), Some(2.0));
        assert!(!solid.behind([2.0, 2.0, 10.1], &[top]));
        assert!(solid.behind([5.0, 2.0, 9.0], &[top]));
        assert_eq!(
            Face::named(&solid, "start"),
            Err(vec!["x_min", "x_max", "y_min", "y_max", "z_min", "z_max"])
        );
    }

    fn square(x: [Real; 2], y: [Real; 2]) -> Shape<Real> {
        Shape::Polygon {
            points: [[x[0], y[0]], [x[1], y[0]], [x[1], y[1]], [x[0], y[1]]]
                .map(|[a, b]| crate::data::object::Vertex::from(Point::new(Some(a), Some(b), None)))
                .to_vec(),
            holes: Vec::new(),
        }
    }

    #[test]
    fn extrusions_measure_their_profile_and_slope() {
        let straight = outline(Shape::Extrusion {
            axis: Axis::Z,
            from: 0.0,
            to: 1.0,
            profile: Box::new(square([0.0, 4.0], [0.0, 2.0])),
            taper: None,
        });
        assert_eq!(straight.exact(), Exact::BOTH);
        assert!(close(straight.signed_distance(&xyz(2.0, 1.0, 3.0)), 2.0));
        assert!(close(straight.signed_distance(&xyz(2.0, 1.0, 0.75)), -0.25));
        // Sides that lean in by 45°: a frustum, exact inside only.
        let tapered = |degrees: Real| {
            outline(Shape::Extrusion {
                axis: Axis::Z,
                from: 0.0,
                to: 1.0,
                profile: Box::new(square([-2.0, 2.0], [-2.0, 2.0])),
                taper: Some(degrees.to_radians()),
            })
        };
        let inward = tapered(45.0);
        assert_eq!(inward.exact(), Exact::INSIDE);
        assert!(close(
            inward.signed_distance(&xyz(1.2, 0.0, 0.5)),
            -0.3 / 2f64.sqrt()
        ));
        for p in [[0.5, 0.2, 0.3], [1.3, -1.1, 0.6], [0.0, 1.4, 0.1]] {
            let d = -inward.signed_distance(&xyz(p[0], p[1], p[2]));
            assert!((d - brute(&inward, p, 1.0)).abs() < 0.06, "{p:?}: {d}");
        }
        // Leaning out, a convex profile measures exactly outside too.
        let outward = tapered(-30.0);
        assert_eq!(outward.exact(), Exact::BOTH);
        for p in [
            [3.0, 0.5, 0.5],
            [2.5, 2.5, 1.5],
            [0.3, 0.0, -0.4],
            [2.2, 0.0, 0.9],
        ] {
            let d = outward.signed_distance(&xyz(p[0], p[1], p[2])).abs();
            assert!((d - brute(&outward, p, 1.5)).abs() < 0.08, "{p:?}: {d}");
        }
    }

    #[test]
    fn a_revolve_measures_in_its_meridian_without_the_axis() {
        // A rectangle from the axis turned whole: a cylinder of radius 2.
        let turned = outline(Shape::Revolve {
            axis: Axis::Z,
            origin: None,
            profile: Box::new(Shape::Box {
                min: Point::xz(0.0, 0.0),
                max: Point::xz(2.0, 3.0),
                bevels: Vec::new(),
            }),
            start_angle: None,
            end_angle: None,
        });
        assert_eq!(turned.exact(), Exact::BOTH);
        assert!(close(turned.signed_distance(&xyz(0.1, 0.0, 1.5)), -1.5));
        assert!(close(turned.signed_distance(&xyz(0.0, 3.0, 1.5)), 1.0));
    }

    #[test]
    fn plane_profiles_measure_their_boundary() {
        let plane = |shape| Outline::new(&shape, Dimension::Two).unwrap();
        let ellipse = plane(Shape::Ellipse {
            center: Point::xz(0.0, 0.0),
            radii: crate::data::object::Radii { x: 3.0, z: 1.0 },
        });
        assert_eq!(ellipse.exact(), Exact::BOTH);
        assert!(close(ellipse.signed_distance(&Point::xz(0.0, 3.0)), 2.0));
        assert!(close(ellipse.signed_distance(&Point::xz(0.0, 0.0)), -1.0));
        let rectangle = plane(Shape::Box {
            min: Point::xz(0.0, 0.0),
            max: Point::xz(4.0, 2.0),
            bevels: Vec::new(),
        });
        assert!(close(rectangle.signed_distance(&Point::xz(1.0, 1.0)), -1.0));
        assert!(close(rectangle.signed_distance(&Point::xz(7.0, 6.0)), 5.0));
    }

    #[test]
    fn offsets_and_shells_work_in_one_and_two_dimensions() {
        let interval = Outline::Offset {
            inner: Box::new(Outline::Interval {
                start: 0.0,
                end: 1.0,
            }),
            distance: 0.25,
        };
        let z = |z: Real| Point::new(None, None, Some(z));
        assert!(interval.contains(&z(1.2)) && interval.contains(&z(-0.2)));
        assert!(!interval.contains(&z(1.3)));
        let rectangle = Outline::new(
            &Shape::Box {
                min: Point::xz(0.0, 0.0),
                max: Point::xz(4.0, 2.0),
                bevels: Vec::new(),
            },
            Dimension::Two,
        )
        .unwrap();
        let wall = Outline::Shell {
            inner: Box::new(rectangle.clone()),
            out: 0.0,
            into: 0.5,
            open: Vec::new(),
        };
        assert!(wall.contains(&Point::xz(0.25, 1.0)));
        assert!(!wall.contains(&Point::xz(1.0, 1.0)));
        assert!(!wall.contains(&Point::xz(-0.1, 1.0)));
        let shrunk = Outline::Offset {
            inner: Box::new(rectangle),
            distance: -0.5,
        };
        assert_eq!(shrunk.offset_refusal(), None);
        assert!(shrunk.contains(&Point::xz(0.5, 0.5)));
        assert!(!shrunk.contains(&Point::xz(0.4, 1.0)));
        assert!(!shrunk.is_empty_offset());
    }

    #[test]
    fn a_grown_square_has_one_loop_round_at_its_corners() {
        let square = Outline::new(
            &Shape::Box {
                min: Point::xz(0.0, 0.0),
                max: Point::xz(2.0, 2.0),
                bevels: Vec::new(),
            },
            Dimension::Two,
        )
        .unwrap();
        let grown = Outline::Offset {
            inner: Box::new(square.clone()),
            distance: 0.5,
        };
        let loops = grown.level_loops(0.02);
        assert_eq!(loops.len(), 1);
        let area = |points: &[[Real; 2]]| {
            (0..points.len())
                .map(|k| {
                    let (a, b) = (points[k], points[(k + 1) % points.len()]);
                    a[0] * b[1] - b[0] * a[1]
                })
                .sum::<Real>()
                .abs()
                / 2.0
        };
        let exact = 4.0 + 4.0 * 2.0 * 0.5 + std::f64::consts::PI * 0.25;
        assert!(
            (area(&loops[0]) - exact).abs() < 0.01 * exact,
            "{}",
            area(&loops[0])
        );
        // A wall makes two loops, its outside and its inside.
        let wall = Outline::Shell {
            inner: Box::new(square),
            out: 0.0,
            into: 0.5,
            open: Vec::new(),
        };
        assert_eq!(wall.level_loops(0.02).len(), 2);
    }
}

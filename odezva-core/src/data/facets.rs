//! Solids' surfaces as triangles, for results on conductors' faces
//! (`book/src/design/surface-currents.md`).
//!
//! Each facet keeps, beside its corners, a point on the solid's true
//! surface and the true normal there: on a curved face the triangle's
//! centroid lies inside the solid, by up to the chord's sagitta, which a
//! sample just outside the surface would miss. Its shape operator says
//! how the surface bends there, so that a value read a little off it can
//! be carried back onto it.

use crate::{
    Real,
    data::{
        contours::Piece,
        geometry::Point,
        object::{PathEnds, profile_axes},
        shapes::{Outline, Solid},
        transform::Affine,
    },
};
use std::f64::consts::{PI, TAU};

/// One triangle of a surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Facet {
    pub corners: [[Real; 3]; 3],
    /// A point on the true surface, near the centroid.
    pub at: [Real; 3],
    /// The surface's unit normal at `at`, either way: the side is the
    /// caller's to decide.
    pub normal: [Real; 3],
    /// The shape operator at `at` for `normal`: how the normal turns along
    /// the surface, dn = shape · dp; 1/r across a cylinder of radius r,
    /// negative where the surface bends away from `normal`. Symmetric, and
    /// 0 along the normal and on a flat face.
    pub shape: [[Real; 3]; 3],
}

impl Facet {
    /// The triangle's area.
    pub fn area(&self) -> Real {
        let [a, b, c] = self.corners;
        norm(cross(sub(b, a), sub(c, a))) / 2.0
    }
}

/// A piece of a plane outline's boundary, in (x, z).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Edge {
    pub ends: [[Real; 2]; 2],
    /// A point on the true curve, near the middle.
    pub at: [Real; 2],
    /// The curve's unit normal at `at`, either way: the side is the
    /// caller's to decide.
    pub normal: [Real; 2],
    /// How fast the normal turns along the curve, from the first end to the
    /// second: 1/r on a circle with the normal outward.
    pub curvature: Real,
}

impl Edge {
    pub fn length(&self) -> Real {
        let [a, b] = self.ends;
        (b[0] - a[0]).hypot(b[1] - a[1])
    }
}

/// How far, in steps, a boolean's facets and edges are tested off each
/// side: well inside a cell, far beyond rounding.
const SIDE_STEP: Real = 1e-3;

impl Outline {
    /// Whether a boolean's surface runs through an operand's facet or edge
    /// at `off(0)`, `off(±d)` being the points `d` along its normal: where
    /// the boolean's inside changes across it, and no earlier operand of
    /// `before` has its own surface there, so that faces the operands
    /// share count once.
    fn surface_at(
        &self,
        before: &[&Outline],
        step: Real,
        off: &dyn Fn(Real) -> Point<Real>,
    ) -> bool {
        let d = step * SIDE_STEP;
        let changes = |outline: &Outline| outline.contains(&off(d)) != outline.contains(&off(-d));
        changes(self)
            && !before
                .iter()
                .any(|earlier| earlier.contains(&off(0.0)) && changes(earlier))
    }

    /// A plane outline's boundary as segments about `step` long, where it
    /// is; empty for a solid or an interval.
    pub fn edges(&self, step: Real) -> Vec<Edge> {
        if let Outline::Boolean { .. } = self {
            let leaves = self.leaves();
            let point = |at: [Real; 2]| Point::xz(at[0], at[1]);
            let mut edges = Vec::new();
            for (k, leaf) in leaves.iter().enumerate() {
                edges.extend(leaf.edges(step).into_iter().filter(|edge| {
                    self.surface_at(&leaves[..k], step, &|sign| {
                        point(std::array::from_fn(|i| edge.at[i] + sign * edge.normal[i]))
                    })
                }));
            }
            return edges;
        }
        boundary(self, step)
            .into_iter()
            .map(|segment| Edge {
                ends: [segment.a, segment.b],
                at: segment.mid,
                normal: segment.normal,
                curvature: segment.curvature,
            })
            .filter(|edge| edge.length() > 0.0)
            .collect()
    }

    /// A solid's surface as triangles about `step` across, where it is;
    /// empty for a plane outline.
    pub fn facets(&self, step: Real) -> Vec<Facet> {
        if let Outline::Boolean { .. } = self {
            let leaves = self.leaves();
            let point = |at: [Real; 3]| Point {
                anchor: None,
                x: Some(at[0]),
                y: Some(at[1]),
                z: Some(at[2]),
            };
            let mut facets = Vec::new();
            for (k, leaf) in leaves.iter().enumerate() {
                facets.extend(leaf.facets(step).into_iter().filter(|facet| {
                    self.surface_at(&leaves[..k], step, &|sign| {
                        point(std::array::from_fn(|i| {
                            facet.at[i] + sign * facet.normal[i]
                        }))
                    })
                }));
            }
            return facets;
        }
        let Outline::Solid {
            solid,
            map,
            inverse,
        } = self
        else {
            return Vec::new();
        };
        // The longest a unit of the solid's own becomes.
        let stretch = (0..3)
            .map(|col| norm(std::array::from_fn(|row| map.matrix[row][col])))
            .fold(0.0, Real::max);
        let local = solid.facets(step / stretch.max(Real::MIN_POSITIVE));
        local
            .into_iter()
            .map(|facet| Facet {
                corners: facet.corners.map(|p| map.apply(p)),
                at: map.apply(facet.at),
                normal: normal_through(inverse, facet.normal),
                shape: shape_through(inverse, facet.normal, &facet.shape),
            })
            .filter(|facet| facet.area() > 0.0)
            .collect()
    }
}

/// A normal under a map whose inverse is `inverse`: by the inverse's
/// transpose.
fn normal_through(inverse: &Affine, n: [Real; 3]) -> [Real; 3] {
    let m = &inverse.matrix;
    unit(std::array::from_fn(|i| {
        (0..3).map(|k| m[k][i] * n[k]).sum()
    }))
}

/// A shape operator under a map whose inverse is `inverse` (M): the
/// normal is Mᵀn/|Mᵀn|, so along p' it turns by P Mᵀ S M p' / |Mᵀn|, P
/// taking out the new normal.
fn shape_through(inverse: &Affine, n: [Real; 3], shape: &[[Real; 3]; 3]) -> [[Real; 3]; 3] {
    let m = &inverse.matrix;
    let lifted: [Real; 3] = std::array::from_fn(|i| (0..3).map(|k| m[k][i] * n[k]).sum());
    let length = norm(lifted);
    if length == 0.0 || shape.iter().flatten().all(|&v| v == 0.0) {
        return [[0.0; 3]; 3];
    }
    let normal = lifted.map(|v| v / length);
    // Mᵀ S M.
    let sm: [[Real; 3]; 3] = std::array::from_fn(|i| {
        std::array::from_fn(|j| (0..3).map(|k| shape[i][k] * m[k][j]).sum())
    });
    let msm: [[Real; 3]; 3] =
        std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| m[k][i] * sm[k][j]).sum()));
    let p: [[Real; 3]; 3] = std::array::from_fn(|i| {
        std::array::from_fn(|j| Real::from(i == j) - normal[i] * normal[j])
    });
    let pmp = product(&p, &product(&msm, &p));
    symmetric(std::array::from_fn(|i| pmp[i].map(|v| v / length)))
}

fn product(a: &[[Real; 3]; 3], b: &[[Real; 3]; 3]) -> [[Real; 3]; 3] {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

fn symmetric(a: [[Real; 3]; 3]) -> [[Real; 3]; 3] {
    std::array::from_fn(|i| std::array::from_fn(|j| (a[i][j] + a[j][i]) / 2.0))
}

/// `scale` · s sᵀ.
fn outer(s: [Real; 3], scale: Real) -> [[Real; 3]; 3] {
    std::array::from_fn(|i| std::array::from_fn(|j| scale * s[i] * s[j]))
}

/// How many pieces of about `step` cover `length`, at least `least`.
fn pieces(length: Real, step: Real, least: usize) -> usize {
    ((length / step).ceil() as usize).max(least).min(1 << 16)
}

impl Solid {
    fn facets(&self, step: Real) -> Vec<Facet> {
        let mut out = Vec::new();
        match self {
            Solid::Box { min, max } => {
                for axis in 0..3 {
                    let (b, c) = ((axis + 1) % 3, (axis + 2) % 3);
                    for at in [min[axis], max[axis]] {
                        let mut origin = *min;
                        origin[axis] = at;
                        let mut u = [0.0; 3];
                        u[b] = max[b] - min[b];
                        let mut v = [0.0; 3];
                        v[c] = max[c] - min[c];
                        let mut normal = [0.0; 3];
                        normal[axis] = 1.0;
                        let (nu, nv) = (pieces(u[b], step, 1), pieces(v[c], step, 1));
                        flat_patch(&mut out, origin, u, v, (nu, nv), normal);
                    }
                }
            }
            Solid::Ellipsoid { center, radii } => {
                let reach = radii.iter().copied().fold(0.0, Real::max);
                let rows = pieces(PI * reach, step, 6);
                let columns = pieces(TAU * reach, step, 12);
                let point = |row: usize, column: usize| {
                    let theta = PI * row as Real / rows as Real;
                    let phi = TAU * column as Real / columns as Real;
                    let u = [
                        theta.sin() * phi.cos(),
                        theta.sin() * phi.sin(),
                        theta.cos(),
                    ];
                    std::array::from_fn(|i| center[i] + radii[i] * u[i])
                };
                let project = |q: [Real; 3]| {
                    let u = unit(std::array::from_fn(|i| (q[i] - center[i]) / radii[i]));
                    let at = std::array::from_fn(|i| center[i] + radii[i] * u[i]);
                    (at, unit(std::array::from_fn(|i| u[i] / radii[i])))
                };
                grid_patch(&mut out, rows, columns, point, project);
            }
            Solid::Cylinder {
                start,
                end,
                radius,
                inner,
            } => {
                let d = sub(*end, *start);
                let length = norm(d);
                let e = d.map(|v| v / length);
                let (u, v) = perpendicular(e);
                let around = pieces(TAU * radius, step, 12);
                let along = pieces(length, step, 1);
                let on = |r: Real, t: Real, phi: Real| -> [Real; 3] {
                    std::array::from_fn(|i| {
                        start[i] + t * d[i] + r * (phi.cos() * u[i] + phi.sin() * v[i])
                    })
                };
                for r in [*radius, *inner] {
                    if r <= 0.0 {
                        continue;
                    }
                    let point = |row: usize, column: usize| {
                        on(
                            r,
                            row as Real / along as Real,
                            TAU * column as Real / around as Real,
                        )
                    };
                    let project = |q: [Real; 3]| {
                        let w = sub(q, *start);
                        let t = dot(w, e);
                        let radial = unit(std::array::from_fn(|i| w[i] - t * e[i]));
                        let at = std::array::from_fn(|i| start[i] + t * e[i] + r * radial[i]);
                        (at, radial)
                    };
                    grid_patch(&mut out, along, around, point, project);
                }
                // The caps, as rings from the inner radius out.
                let rings = pieces(radius - inner, step, 1);
                for t in [0.0, 1.0] {
                    let point = |row: usize, column: usize| {
                        let r = inner + (radius - inner) * row as Real / rings as Real;
                        on(r, t, TAU * column as Real / around as Real)
                    };
                    let flat = |q: [Real; 3]| (q, e);
                    grid_patch(&mut out, rings, around, point, flat);
                }
            }
            Solid::Extrusion {
                axis,
                from,
                to,
                profile,
                taper,
            } => {
                let [a, b] = profile_axes(*axis);
                let (w, a, b) = (index(*axis), index(a), index(b));
                let lift = |p: [Real; 2], height: Real| {
                    let mut q = [0.0; 3];
                    q[w] = height;
                    q[a] = p[0];
                    q[b] = p[1];
                    q
                };
                let along = pieces(to - from, step, 1);
                let height = |k: usize| from + (to - from) * k as Real / along as Real;
                for segment in boundary(profile, step) {
                    // Out of the profile, so a taper moves the side against
                    // it.
                    let probe = step * SIDE_STEP;
                    let outward = if profile.contains(&Point::xz(
                        segment.mid[0] + probe * segment.normal[0],
                        segment.mid[1] + probe * segment.normal[1],
                    )) {
                        [-segment.normal[0], -segment.normal[1]]
                    } else {
                        segment.normal
                    };
                    let at = |p: [Real; 2], k: usize| {
                        let d = (height(k) - from) * taper;
                        lift([p[0] - d * outward[0], p[1] - d * outward[1]], height(k))
                    };
                    for k in 0..along {
                        let corners = [
                            at(segment.a, k),
                            at(segment.b, k),
                            at(segment.b, k + 1),
                            at(segment.a, k + 1),
                        ];
                        let mut normal = lift(outward, 0.0);
                        normal[w] = *taper;
                        let normal = unit(normal);
                        let shape = outer(unit(sub(corners[1], corners[0])), segment.curvature);
                        for triangle in [[0, 1, 2], [0, 2, 3]] {
                            let corners = triangle.map(|i| corners[i]);
                            let middle = corners.iter().map(|p| p[w]).sum::<Real>() / 3.0;
                            let d = (middle - from) * taper;
                            let mut at = lift(
                                [
                                    segment.mid[0] - d * outward[0],
                                    segment.mid[1] - d * outward[1],
                                ],
                                0.0,
                            );
                            at[w] = middle;
                            out.push(Facet {
                                corners,
                                at,
                                normal,
                                shape,
                            });
                        }
                    }
                }
                // The caps: squares over the profile's bounds, each triangle
                // kept where its centroid lies in the profile.
                let bounds = profile.bounds();
                let grow = (-(to - from) * taper).max(0.0);
                let (x0, z0) = (
                    bounds.min.x.unwrap_or(0.0) - grow,
                    bounds.min.z.unwrap_or(0.0) - grow,
                );
                let (x1, z1) = (
                    bounds.max.x.unwrap_or(0.0) + grow,
                    bounds.max.z.unwrap_or(0.0) + grow,
                );
                let (nx, nz) = (pieces(x1 - x0, step, 1), pieces(z1 - z0, step, 1));
                let corner = |i: usize, k: usize| {
                    [
                        x0 + (x1 - x0) * i as Real / nx as Real,
                        z0 + (z1 - z0) * k as Real / nz as Real,
                    ]
                };
                let normal = lift([0.0, 0.0], 1.0);
                for i in 0..nx {
                    for k in 0..nz {
                        let square = [
                            corner(i, k),
                            corner(i + 1, k),
                            corner(i + 1, k + 1),
                            corner(i, k + 1),
                        ];
                        for triangle in [[0, 1, 2], [0, 2, 3]] {
                            let flat = triangle.map(|i| square[i]);
                            let centroid = [
                                (flat[0][0] + flat[1][0] + flat[2][0]) / 3.0,
                                (flat[0][1] + flat[1][1] + flat[2][1]) / 3.0,
                            ];
                            for cap in [*from, *to] {
                                if !profile.contains_at(centroid, (cap - from) * taper) {
                                    continue;
                                }
                                out.push(Facet {
                                    corners: flat.map(|p| lift(p, cap)),
                                    at: lift(centroid, cap),
                                    normal,
                                    shape: [[0.0; 3]; 3],
                                });
                            }
                        }
                    }
                }
            }
        }
        out
    }
}

fn index(axis: crate::data::geometry::Axis) -> usize {
    use crate::data::geometry::Axis;
    match axis {
        Axis::X => 0,
        Axis::Y => 1,
        Axis::Z => 2,
    }
}

/// A flat parallelogram from `origin` over `u` and `v`, in `nu` × `nv`
/// pieces.
fn flat_patch(
    out: &mut Vec<Facet>,
    origin: [Real; 3],
    u: [Real; 3],
    v: [Real; 3],
    (nu, nv): (usize, usize),
    normal: [Real; 3],
) {
    let point = |i: usize, j: usize| -> [Real; 3] {
        let (s, t) = (i as Real / nu as Real, j as Real / nv as Real);
        std::array::from_fn(|k| origin[k] + s * u[k] + t * v[k])
    };
    grid_patch(out, nu, nv, point, |q| (q, normal));
}

/// Triangles over a grid of `rows` × `columns` quads whose corners `point`
/// gives, each facet's point and normal from `project` of its centroid,
/// and its shape operator from how `project`'s normal turns beside it.
/// Triangles with no area, as at a pole, are left out.
fn grid_patch(
    out: &mut Vec<Facet>,
    rows: usize,
    columns: usize,
    point: impl Fn(usize, usize) -> [Real; 3],
    project: impl Fn([Real; 3]) -> ([Real; 3], [Real; 3]),
) {
    for i in 0..rows {
        for j in 0..columns {
            let quad = [
                point(i, j),
                point(i + 1, j),
                point(i + 1, j + 1),
                point(i, j + 1),
            ];
            for triangle in [[0, 1, 2], [0, 2, 3]] {
                let corners = triangle.map(|k| quad[k]);
                let facet_area = norm(cross(
                    sub(corners[1], corners[0]),
                    sub(corners[2], corners[0]),
                ));
                let size = norm(sub(quad[2], quad[0])).max(norm(sub(quad[3], quad[1])));
                if facet_area <= 1e-12 * size * size {
                    continue;
                }
                let centroid =
                    std::array::from_fn(|k| (corners[0][k] + corners[1][k] + corners[2][k]) / 3.0);
                let (at, normal) = project(centroid);
                let step = 1e-4 * size;
                let (u, v) = perpendicular(normal);
                let mut shape = [[0.0; 3]; 3];
                for t in [u, v] {
                    let (_, turned) = project(std::array::from_fn(|k| at[k] + step * t[k]));
                    for i in 0..3 {
                        for j in 0..3 {
                            shape[i][j] += (turned[i] - normal[i]) / step * t[j];
                        }
                    }
                }
                out.push(Facet {
                    corners,
                    at,
                    normal,
                    shape: symmetric(shape),
                });
            }
        }
    }
}

/// A piece of a profile's boundary, in its (x, z): its ends, a point on the
/// true curve between them and the curve's normal there, either way.
#[derive(Debug, Clone, Copy)]
struct Segment {
    a: [Real; 2],
    b: [Real; 2],
    mid: [Real; 2],
    normal: [Real; 2],
    /// How fast the normal turns along the curve, towards b: 1/r on a
    /// circle with the normal outward.
    curvature: Real,
}

/// A straight edge from `a` to `b` in pieces of about `step`.
fn straight(out: &mut Vec<Segment>, a: [Real; 2], b: [Real; 2], step: Real) {
    let length = (b[0] - a[0]).hypot(b[1] - a[1]);
    if length == 0.0 {
        return;
    }
    let normal = [(b[1] - a[1]) / length, -(b[0] - a[0]) / length];
    let n = pieces(length, step, 1);
    let at = |k: Real| {
        let t = k / n as Real;
        [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]
    };
    for k in 0..n {
        out.push(Segment {
            a: at(k as Real),
            b: at(k as Real + 1.0),
            mid: at(k as Real + 0.5),
            normal,
            curvature: 0.0,
        });
    }
}

/// The curve `center + axes·(r cos t, r sin t)` from `start` over `sweep`,
/// in pieces of about `step`.
fn arc(
    out: &mut Vec<Segment>,
    center: [Real; 2],
    axes: &[[Real; 2]; 2],
    r: Real,
    (start, sweep): (Real, Real),
    step: Real,
) {
    let reach = r
        * axes
            .iter()
            .flat_map(|row| row.iter())
            .map(|v| v.abs())
            .fold(0.0, Real::max)
        * 2.0;
    let n = pieces(sweep.abs() * reach, step, 16);
    let at = |t: Real| {
        let (c, s) = (r * t.cos(), r * t.sin());
        [
            center[0] + axes[0][0] * c + axes[0][1] * s,
            center[1] + axes[1][0] * c + axes[1][1] * s,
        ]
    };
    // The normal at t: the tangent along the sweep, turned a quarter.
    let normal = |t: Real| {
        let (dc, ds) = (-r * t.sin(), r * t.cos());
        let tangent = [
            sweep.signum() * (axes[0][0] * dc + axes[0][1] * ds),
            sweep.signum() * (axes[1][0] * dc + axes[1][1] * ds),
        ];
        let length = tangent[0].hypot(tangent[1]).max(Real::MIN_POSITIVE);
        [tangent[1] / length, -tangent[0] / length]
    };
    for k in 0..n {
        let t = |k: Real| start + sweep * k / n as Real;
        let middle = t(k as Real + 0.5);
        let (a, b) = (at(t(k as Real)), at(t(k as Real + 1.0)));
        let chord = [b[0] - a[0], b[1] - a[1]];
        let length = chord[0].hypot(chord[1]);
        let (na, nb) = (normal(t(k as Real)), normal(t(k as Real + 1.0)));
        let curvature = if length > 0.0 {
            ((nb[0] - na[0]) * chord[0] + (nb[1] - na[1]) * chord[1]) / (length * length)
        } else {
            0.0
        };
        out.push(Segment {
            a,
            b,
            mid: at(middle),
            normal: normal(middle),
            curvature,
        });
    }
}

/// A plane outline's boundary in pieces of about `step`.
fn boundary(profile: &Outline, step: Real) -> Vec<Segment> {
    let mut out = Vec::new();
    match profile {
        Outline::Polygon(points) => {
            for (i, &a) in points.iter().enumerate() {
                straight(&mut out, a, points[(i + 1) % points.len()], step);
            }
        }
        Outline::Ellipse { center, axes } => arc(&mut out, *center, axes, 1.0, (0.0, TAU), step),
        Outline::Ring {
            center,
            axes,
            inner,
            outer,
            sector,
        } => {
            let point = |r: Real, t: Real| {
                let (c, s) = (r * t.cos(), r * t.sin());
                [
                    center[0] + axes[0][0] * c + axes[0][1] * s,
                    center[1] + axes[1][0] * c + axes[1][1] * s,
                ]
            };
            match sector {
                None => {
                    arc(&mut out, *center, axes, *outer, (0.0, TAU), step);
                    if *inner > 0.0 {
                        arc(&mut out, *center, axes, *inner, (0.0, TAU), step);
                    }
                }
                Some((start, sweep)) => {
                    arc(&mut out, *center, axes, *outer, (*start, *sweep), step);
                    let end = start + sweep;
                    straight(&mut out, point(*outer, end), point(*inner, end), step);
                    if *inner > 0.0 {
                        arc(&mut out, *center, axes, *inner, (end, -sweep), step);
                    }
                    straight(&mut out, point(*inner, *start), point(*outer, *start), step);
                }
            }
        }
        Outline::Contour {
            center,
            axes,
            loops,
        } => {
            for piece in loops.iter().flatten() {
                piece_boundary(&mut out, center, axes, piece, 0.0, step);
            }
        }
        Outline::Trace {
            center,
            axes,
            pieces,
            half,
            ends,
        } => {
            // Every curve the edge may follow, kept where the trace's
            // inside changes across it: each side of each piece, circles
            // about its bends and round ends, flat ends straight across.
            let mut candidates = Vec::new();
            for piece in pieces {
                for side in [-half, *half] {
                    piece_boundary(&mut candidates, center, axes, piece, side, step);
                }
            }
            let last = pieces.len() - 1;
            let mut joints: Vec<[Real; 2]> = pieces.iter().skip(1).map(|p| p.start()).collect();
            let place = |q: [Real; 2]| {
                [
                    center[0] + axes[0][0] * q[0] + axes[0][1] * q[1],
                    center[1] + axes[1][0] * q[0] + axes[1][1] * q[1],
                ]
            };
            match ends {
                PathEnds::Round => joints.extend([pieces[0].start(), pieces[last].end()]),
                PathEnds::Flat => {
                    for (point, piece) in [
                        (pieces[0].start(), &pieces[0]),
                        (pieces[last].end(), &pieces[last]),
                    ] {
                        let tangent = piece_tangent(piece, point);
                        let across = [-tangent[1] * half, tangent[0] * half];
                        straight(
                            &mut candidates,
                            place([point[0] - across[0], point[1] - across[1]]),
                            place([point[0] + across[0], point[1] + across[1]]),
                            step,
                        );
                    }
                }
            }
            for joint in joints {
                arc(&mut candidates, place(joint), axes, *half, (0.0, TAU), step);
            }
            let probe = step * SIDE_STEP;
            out.extend(candidates.into_iter().filter(|segment| {
                let off = |sign: Real| {
                    Point::xz(
                        segment.mid[0] + sign * probe * segment.normal[0],
                        segment.mid[1] + sign * probe * segment.normal[1],
                    )
                };
                profile.contains(&off(1.0)) != profile.contains(&off(-1.0))
            }));
        }
        Outline::Interval { .. } | Outline::Solid { .. } | Outline::Boolean { .. } => {}
    }
    out
}

/// A piece's unit direction at its point `at`, along it.
fn piece_tangent(piece: &Piece, at: [Real; 2]) -> [Real; 2] {
    match *piece {
        Piece::Line { a, b } => {
            let d = [b[0] - a[0], b[1] - a[1]];
            let length = d[0].hypot(d[1]).max(Real::MIN_POSITIVE);
            [d[0] / length, d[1] / length]
        }
        Piece::Arc { center, sweep, .. } => {
            let r = [at[0] - center[0], at[1] - center[1]];
            let length = r[0].hypot(r[1]).max(Real::MIN_POSITIVE);
            let s = sweep.signum();
            [-s * r[1] / length, s * r[0] / length]
        }
    }
}

/// A piece at `center + axes·q`, moved `side` to its left (a line) or out
/// from its center (an arc), in segments of about `step`.
fn piece_boundary(
    out: &mut Vec<Segment>,
    center: &[Real; 2],
    axes: &[[Real; 2]; 2],
    piece: &Piece,
    side: Real,
    step: Real,
) {
    let place = |q: [Real; 2]| {
        [
            center[0] + axes[0][0] * q[0] + axes[0][1] * q[1],
            center[1] + axes[1][0] * q[0] + axes[1][1] * q[1],
        ]
    };
    match *piece {
        Piece::Line { a, b } => {
            let t = piece_tangent(piece, a);
            let left = [-t[1] * side, t[0] * side];
            straight(
                out,
                place([a[0] + left[0], a[1] + left[1]]),
                place([b[0] + left[0], b[1] + left[1]]),
                step,
            );
        }
        Piece::Arc {
            center: c,
            radius,
            start,
            sweep,
        } => {
            let r = radius + side;
            if r > 0.0 {
                arc(out, place(c), axes, r, (start, sweep), step);
            }
        }
    }
}

fn sub(a: [Real; 3], b: [Real; 3]) -> [Real; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn dot(a: [Real; 3], b: [Real; 3]) -> Real {
    (0..3).map(|i| a[i] * b[i]).sum()
}

fn cross(a: [Real; 3], b: [Real; 3]) -> [Real; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(a: [Real; 3]) -> Real {
    dot(a, a).sqrt()
}

fn unit(a: [Real; 3]) -> [Real; 3] {
    let length = norm(a);
    if length > 0.0 {
        a.map(|v| v / length)
    } else {
        a
    }
}

/// Two unit vectors at right angles to `e` and to each other.
fn perpendicular(e: [Real; 3]) -> ([Real; 3], [Real; 3]) {
    let helper = if e[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = unit(cross(e, helper));
    (u, cross(e, u))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{
        domain::Dimension,
        geometry::{Axis, Point},
        object::Shape,
    };

    fn solid(shape: Shape<Real>) -> Outline {
        Outline::new(&shape, Dimension::Three).unwrap()
    }

    fn p(x: Real, y: Real, z: Real) -> Point<Real> {
        Point {
            anchor: None,
            x: Some(x),
            y: Some(y),
            z: Some(z),
        }
    }

    fn area(facets: &[Facet]) -> Real {
        facets.iter().map(Facet::area).sum()
    }

    #[test]
    fn a_box_is_covered_once() {
        let facets = solid(Shape::Box {
            min: p(0.0, 0.0, 0.0),
            max: p(1.0, 2.0, 3.0),
        })
        .facets(0.25);
        assert!((area(&facets) - 2.0 * (2.0 + 3.0 + 6.0)).abs() < 1e-9);
        assert!(facets.iter().all(|f| (norm(f.normal) - 1.0).abs() < 1e-12));
    }

    #[test]
    fn a_sphere_keeps_its_points_on_the_surface() {
        let facets = solid(Shape::Sphere {
            center: p(1.0, 0.0, 0.0),
            radius: 2.0,
        })
        .facets(0.1);
        let sphere = 4.0 * PI * 4.0;
        assert!((area(&facets) - sphere).abs() < 0.01 * sphere);
        for facet in &facets {
            let r = norm(sub(facet.at, [1.0, 0.0, 0.0]));
            assert!((r - 2.0).abs() < 1e-9);
            // The normal is radial.
            let radial = unit(sub(facet.at, [1.0, 0.0, 0.0]));
            assert!(dot(radial, facet.normal).abs() > 1.0 - 1e-9);
        }
    }

    #[test]
    fn a_tube_has_two_mantles_and_two_rings() {
        let (r, inner, length) = (1.0, 0.5, 3.0);
        let facets = solid(Shape::Cylinder {
            start: p(0.0, 0.0, 0.0),
            end: p(0.0, length, 0.0),
            radius: r,
            inner_radius: Some(inner),
        })
        .facets(0.05);
        let expected = TAU * (r + inner) * length + 2.0 * PI * (r * r - inner * inner);
        assert!((area(&facets) - expected).abs() < 0.01 * expected);
        // The mantles bend by 1/r across, not along the axis (y).
        for facet in &facets {
            let across: Real = facet.shape[0][0] + facet.shape[2][2];
            let radius = facet.at[0].hypot(facet.at[2]);
            if facet.normal[1].abs() > 0.5 {
                assert!(across.abs() < 1e-9, "a cap bends by {across}");
            } else {
                assert!(
                    (across - 1.0 / radius).abs() < 1e-3 / radius,
                    "{across} at r {radius}"
                );
                assert!(facet.shape[1][1].abs() < 1e-6);
            }
        }
    }

    #[test]
    fn a_circles_edges_lie_on_it_and_bend_by_its_radius() {
        let outline = Outline::new(
            &Shape::Circle {
                center: Point::xz(1.0, 2.0),
                radius: 3.0,
            },
            Dimension::Two,
        )
        .unwrap();
        let edges = outline.edges(0.1);
        let length: Real = edges.iter().map(Edge::length).sum();
        assert!((length - TAU * 3.0).abs() < 0.01 * TAU * 3.0);
        for edge in &edges {
            let r = (edge.at[0] - 1.0).hypot(edge.at[1] - 2.0);
            assert!((r - 3.0).abs() < 1e-9);
            // Outward, and bending by 1/r that way.
            let radial = [(edge.at[0] - 1.0) / r, (edge.at[1] - 2.0) / r];
            let dot = radial[0] * edge.normal[0] + radial[1] * edge.normal[1];
            assert!((dot - 1.0).abs() < 1e-9);
            assert!(
                (edge.curvature - 1.0 / 3.0).abs() < 1e-3,
                "{}",
                edge.curvature
            );
        }
    }

    #[test]
    fn a_rectangles_edges_are_straight() {
        let outline = Outline::new(
            &Shape::Box {
                min: Point::xz(0.0, 0.0),
                max: Point::xz(2.0, 1.0),
            },
            Dimension::Two,
        )
        .unwrap();
        let edges = outline.edges(0.25);
        let length: Real = edges.iter().map(Edge::length).sum();
        assert!((length - 6.0).abs() < 1e-12);
        assert!(edges.iter().all(|edge| edge.curvature == 0.0));
    }

    #[test]
    fn a_stretched_sphere_bends_as_its_ellipsoid() {
        use crate::data::transform::{Scale, Transform};
        // A unit sphere stretched to radii 2, 1, 1: at (2, 0, 0) the
        // ellipse x²/4 + y² = 1 bends by a/b² = 2.
        let outline = solid(Shape::Sphere {
            center: p(0.0, 0.0, 0.0),
            radius: 1.0,
        })
        .transformed(&Affine::of(&Transform {
            scale: Some(Scale {
                x: Some(2.0),
                y: None,
                z: None,
            }),
            ..Default::default()
        }));
        let facets = outline.facets(0.02);
        let tip = facets
            .iter()
            .max_by(|a, b| a.at[0].total_cmp(&b.at[0]))
            .unwrap();
        assert!((tip.shape[1][1] - 2.0).abs() < 0.05, "{:?}", tip.shape);
        assert!((tip.shape[2][2] - 2.0).abs() < 0.05, "{:?}", tip.shape);
    }

    #[test]
    fn an_extruded_ring_bends_by_its_radii() {
        let facets = solid(Shape::Extrusion {
            axis: Axis::Y,
            from: 0.0,
            to: 1.0,
            profile: Box::new(Shape::Ring {
                center: p(0.0, 0.0, 0.0),
                inner_radius: 1.0,
                outer_radius: 2.0,
                start_angle: None,
                end_angle: None,
            }),
            taper: None,
        })
        .facets(0.05);
        for facet in facets.iter().filter(|f| f.normal[1].abs() < 0.5) {
            let radius = facet.at[0].hypot(facet.at[2]);
            let across = facet.shape[0][0] + facet.shape[2][2];
            // The normal as the segment gives it turns towards b: outward
            // on the outer edge, and on the inner either way.
            assert!(
                (across.abs() - 1.0 / radius).abs() < 1e-2 / radius,
                "{across} at r {radius}"
            );
        }
    }

    #[test]
    fn a_turned_box_turns_its_normals() {
        use crate::data::transform::Transform;
        let outline = solid(Shape::Box {
            min: p(0.0, 0.0, 0.0),
            max: p(1.0, 1.0, 1.0),
        })
        .transformed(&Affine::of(&Transform {
            rotate: Some(PI / 4.0),
            axis: Some(Axis::Z),
            ..Default::default()
        }));
        let facets = outline.facets(0.5);
        assert!((area(&facets) - 6.0).abs() < 1e-9);
        // The +x face's normal points along (1, 1, 0)/√2.
        assert!(facets.iter().any(|f| {
            (f.normal[0] - f.normal[1]).abs() < 1e-9 && (f.normal[0].abs() - 0.5f64.sqrt()) < 1e-9
        }));
    }

    #[test]
    fn a_booleans_surface_is_its_operands_where_its_inside_changes() {
        use crate::data::node::Operation;

        let cube = |x0: Real, x1: Real| {
            solid(Shape::Box {
                min: p(x0, 0.0, 0.0),
                max: p(x1, 2.0, 2.0),
            })
        };
        // A 2 mm cube less its upper half along x: a 1 × 2 × 2 box, whose
        // faces come from both operands.
        let half = Outline::Boolean {
            operation: Operation::Subtract,
            operands: vec![cube(0.0, 2.0), cube(1.0, 3.0)],
        };
        assert!(half.contains(&p(0.5, 1.0, 1.0)));
        assert!(!half.contains(&p(1.5, 1.0, 1.0)));
        // It keeps the face where the cut was, as a 1 mm box would.
        assert!(half.contains(&p(1.0, 1.0, 1.0)));
        // But no face of no thickness: a slot cut through leaves none
        // where its sides lay on the cube's, nor do touching cubes meet.
        let slot = Outline::Boolean {
            operation: Operation::Subtract,
            operands: vec![
                cube(0.0, 2.0),
                solid(Shape::Box {
                    min: p(0.5, 0.0, 0.0),
                    max: p(1.5, 2.0, 2.0),
                }),
            ],
        };
        assert!(!slot.contains(&p(1.0, 0.0, 1.0)));
        assert!(slot.contains(&p(0.5, 0.0, 1.0)));
        let touching = Outline::Boolean {
            operation: Operation::Intersect,
            operands: vec![cube(0.0, 1.0), cube(1.0, 2.0)],
        };
        assert!(!touching.contains(&p(1.0, 1.0, 1.0)));
        let bounds = half.bounds();
        assert_eq!((bounds.min.x, bounds.max.x), (Some(0.0), Some(2.0)));
        let area: Real = half.facets(0.25).iter().map(Facet::area).sum();
        assert!((area - 16.0).abs() < 1e-9, "area {area}");
        // Their union and intersection likewise.
        let union = Outline::Boolean {
            operation: Operation::Union,
            operands: vec![cube(0.0, 2.0), cube(1.0, 3.0)],
        };
        let area: Real = union.facets(0.25).iter().map(Facet::area).sum();
        assert!((area - 2.0 * (6.0 + 6.0 + 4.0)).abs() < 1e-9, "area {area}");
        let both = Outline::Boolean {
            operation: Operation::Intersect,
            operands: vec![cube(0.0, 2.0), cube(1.0, 3.0)],
        };
        let area: Real = both.facets(0.25).iter().map(Facet::area).sum();
        assert!((area - 16.0).abs() < 1e-9, "area {area}");
    }
}

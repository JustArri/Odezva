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
        shapes::{EdgeBevel, Outline, Solid, beveled_box},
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
        if let Outline::Offset { .. } | Outline::Shell { .. } = self {
            return self.level_facets(step);
        }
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
        if let Outline::Beveled { inner, cuts } = self {
            // The boolean's facets the bevels leave, and the bevels'.
            let point = |at: [Real; 3]| Point::new(Some(at[0]), Some(at[1]), Some(at[2]));
            let d = step * SIDE_STEP;
            // A facet is kept where the beveled solid is on one side of it
            // only; one the bevel's edge crosses is cut there, so the face
            // ends on the bevel instead of in whole triangles, with holes
            // between them and the bevel.
            let mut facets: Vec<Facet> = Vec::new();
            for facet in inner.facets(step) {
                let keeps = |at: [Real; 3]| {
                    let off = |sign: Real| {
                        point(std::array::from_fn(|i| at[i] + sign * d * facet.normal[i]))
                    };
                    self.contains(&off(-1.0)) != self.contains(&off(1.0))
                };
                facets.extend(clip_facet(&facet, &keeps));
            }
            for cut in cuts {
                facets.extend(cut.facets(inner, step));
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

/// The part of `facet` where `keeps` holds, as up to two facets: whole
/// when every corner keeps, none when none does (its middle neither), and
/// otherwise cut where `keeps` turns along its sides, found by bisection.
/// A piece's `at` is its centroid moved as the whole facet's is off its
/// centroid, to stay near the true surface.
fn clip_facet(facet: &Facet, keeps: &dyn Fn([Real; 3]) -> bool) -> Vec<Facet> {
    let c = facet.corners;
    let kept = c.map(keeps);
    match kept.iter().filter(|&&k| k).count() {
        3 => return vec![*facet],
        0 => {
            let middle = std::array::from_fn(|i| (c[0][i] + c[1][i] + c[2][i]) / 3.0);
            return if keeps(middle) {
                vec![*facet]
            } else {
                Vec::new()
            };
        }
        _ => {}
    }
    let lerp = |a: [Real; 3], b: [Real; 3], t: Real| -> [Real; 3] {
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
    };
    // Where `keeps` turns from a's value between a and b.
    let crossing = |a: [Real; 3], b: [Real; 3]| -> [Real; 3] {
        let start = keeps(a);
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..24 {
            let mid = 0.5 * (low + high);
            if keeps(lerp(a, b, mid)) == start {
                low = mid;
            } else {
                high = mid;
            }
        }
        lerp(a, b, 0.5 * (low + high))
    };
    // The polygon of the kept part, corners in the facet's order.
    let mut polygon: Vec<[Real; 3]> = Vec::with_capacity(4);
    for i in 0..3 {
        let j = (i + 1) % 3;
        if kept[i] {
            polygon.push(c[i]);
        }
        if kept[i] != kept[j] {
            polygon.push(crossing(c[i], c[j]));
        }
    }
    let centroid = |p: &[[Real; 3]; 3]| -> [Real; 3] {
        std::array::from_fn(|i| (p[0][i] + p[1][i] + p[2][i]) / 3.0)
    };
    let sag: [Real; 3] = {
        let whole = centroid(&c);
        std::array::from_fn(|i| facet.at[i] - whole[i])
    };
    (1..polygon.len().saturating_sub(1))
        .map(|k| {
            let corners = [polygon[0], polygon[k], polygon[k + 1]];
            let middle = centroid(&corners);
            Facet {
                corners,
                at: std::array::from_fn(|i| middle[i] + sag[i]),
                ..*facet
            }
        })
        .filter(|piece| piece.area() > 0.0)
        .collect()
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
            // Its own triangles, whatever the step.
            Solid::Mesh(mesh) => out = mesh.0.facets(),
            Solid::Tube(tube) => out = tube_facets(tube, step),
            Solid::Loft(loft) => out = loft_facets(loft, step),
            Solid::Box { min, max, bevels } if bevels.iter().any(Option::is_some) => {
                beveled_box_facets(&mut out, min, max, bevels, step);
            }
            Solid::Box { min, max, .. } => {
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
            Solid::Cylinder { start, end, radius } => {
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
                {
                    let r = *radius;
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
                // The caps, as rings from the axis out.
                let rings = pieces(*radius, step, 1);
                for t in [0.0, 1.0] {
                    let point = |row: usize, column: usize| {
                        let r = radius * row as Real / rings as Real;
                        on(r, t, TAU * column as Real / around as Real)
                    };
                    let flat = |q: [Real; 3]| (q, e);
                    grid_patch(&mut out, rings, around, point, flat);
                }
            }
            Solid::Cone { start, end, radii } => {
                let d = sub(*end, *start);
                let length = norm(d);
                let e = d.map(|v| v / length);
                let (u, v) = perpendicular(e);
                let reach = radii[0].max(radii[1]);
                let around = pieces(TAU * reach, step, 12);
                let along = pieces(length.hypot(radii[1] - radii[0]), step, 1);
                let on = |r: Real, t: Real, phi: Real| -> [Real; 3] {
                    std::array::from_fn(|i| {
                        start[i] + t * d[i] + r * (phi.cos() * u[i] + phi.sin() * v[i])
                    })
                };
                {
                    let (pair, out_side) = (*radii, 1.0);
                    let radius_at = |t: Real| pair[0] + (pair[1] - pair[0]) * t;
                    let slope = (pair[1] - pair[0]) / length;
                    let point = |row: usize, column: usize| {
                        let t = row as Real / along as Real;
                        on(radius_at(t), t, TAU * column as Real / around as Real)
                    };
                    let project = |q: [Real; 3]| {
                        let w = sub(q, *start);
                        let t = (dot(w, e) / length).clamp(0.0, 1.0);
                        let radial = unit(std::array::from_fn(|i| w[i] - t * length * e[i]));
                        let at =
                            std::array::from_fn(|i| start[i] + t * d[i] + radius_at(t) * radial[i]);
                        let normal = unit(std::array::from_fn(|i| {
                            out_side * (radial[i] - slope * e[i])
                        }));
                        (at, normal)
                    };
                    grid_patch(&mut out, along, around, point, project);
                }
                // The caps, as disks at each end.
                for (k, t) in [(0, 0.0), (1, 1.0)] {
                    let outer = radii[k];
                    if outer <= 0.0 {
                        continue;
                    }
                    let rings = pieces(outer, step, 1);
                    let point = |row: usize, column: usize| {
                        let r = outer * row as Real / rings as Real;
                        on(r, t, TAU * column as Real / around as Real)
                    };
                    let flat = |q: [Real; 3]| (q, e);
                    grid_patch(&mut out, rings, around, point, flat);
                }
            }
            Solid::Torus {
                center,
                axis,
                radius,
                tube,
            } => {
                let [a, b] = profile_axes(*axis);
                let (a, b, w) = (index(a), index(b), index(*axis));
                let rows = pieces(TAU * tube, step, 8);
                let columns = pieces(TAU * (radius + tube), step, 12);
                let point = |row: usize, column: usize| {
                    let theta = TAU * row as Real / rows as Real;
                    let phi = TAU * column as Real / columns as Real;
                    let rho = radius + tube * theta.cos();
                    let mut q = *center;
                    q[a] += rho * phi.cos();
                    q[b] += rho * phi.sin();
                    q[w] += tube * theta.sin();
                    q
                };
                let project = |q: [Real; 3]| {
                    let phi = (q[b] - center[b]).atan2(q[a] - center[a]);
                    let mut core = *center;
                    core[a] += radius * phi.cos();
                    core[b] += radius * phi.sin();
                    let normal = unit(sub(q, core));
                    (std::array::from_fn(|i| core[i] + tube * normal[i]), normal)
                };
                grid_patch(&mut out, rows, columns, point, project);
            }
            Solid::Revolve {
                axis,
                origin,
                profile,
                sector,
            } => {
                let [a, b] = profile_axes(*axis);
                let (a, b, w) = (index(a), index(b), index(*axis));
                let (start, sweep) = sector.unwrap_or((0.0, TAU));
                let radial = |phi: Real| {
                    let mut r = [0.0; 3];
                    r[a] = phi.cos();
                    r[b] = phi.sin();
                    r
                };
                let mut along_axis = [0.0; 3];
                along_axis[w] = 1.0;
                // (x, z) of the profile at angle phi: x the distance out.
                let place = |p: [Real; 2], phi: Real| -> [Real; 3] {
                    let rho = p[0] - origin[a];
                    let r = radial(phi);
                    let mut q = std::array::from_fn(|i| origin[i] + rho * r[i]);
                    q[w] = p[1];
                    q
                };
                let reach = profile.bounds().max.x.unwrap_or(0.0) - origin[a];
                let around = pieces(sweep * reach, step, (12.0 * sweep / TAU).ceil() as usize);
                for segment in boundary(profile, step) {
                    let rho = segment.mid[0] - origin[a];
                    for column in 0..around {
                        let phi = |c: usize| start + sweep * c as Real / around as Real;
                        let quad = [
                            place(segment.a, phi(column)),
                            place(segment.b, phi(column)),
                            place(segment.b, phi(column + 1)),
                            place(segment.a, phi(column + 1)),
                        ];
                        let size = norm(sub(quad[2], quad[0])).max(norm(sub(quad[3], quad[1])));
                        for triangle in [[0, 1, 2], [0, 2, 3]] {
                            let corners = triangle.map(|k| quad[k]);
                            let area = norm(cross(
                                sub(corners[1], corners[0]),
                                sub(corners[2], corners[0]),
                            ));
                            if area <= 1e-12 * size * size {
                                continue;
                            }
                            let centroid: [Real; 3] = std::array::from_fn(|k| {
                                (corners[0][k] + corners[1][k] + corners[2][k]) / 3.0
                            });
                            let mid_phi = (centroid[b] - origin[b]).atan2(centroid[a] - origin[a]);
                            let r = radial(mid_phi);
                            let normal: [Real; 3] = std::array::from_fn(|i| {
                                segment.normal[0] * r[i] + segment.normal[1] * along_axis[i]
                            });
                            let tangent = unit(std::array::from_fn(|i| {
                                (segment.b[0] - segment.a[0]) * r[i]
                                    + (segment.b[1] - segment.a[1]) * along_axis[i]
                            }));
                            let mut turning = [0.0; 3];
                            turning[a] = -mid_phi.sin();
                            turning[b] = mid_phi.cos();
                            let around_curvature = if rho > 0.0 {
                                segment.normal[0] / rho
                            } else {
                                0.0
                            };
                            let along_shape = outer(tangent, segment.curvature);
                            let around_shape = outer(turning, around_curvature);
                            out.push(Facet {
                                corners,
                                at: place(segment.mid, mid_phi),
                                normal,
                                shape: std::array::from_fn(|i| {
                                    std::array::from_fn(|j| along_shape[i][j] + around_shape[i][j])
                                }),
                            });
                        }
                    }
                }
                // A sector's two flat ends: the profile, turned.
                if sector.is_some() {
                    for phi in [start, start + sweep] {
                        let mut normal = [0.0; 3];
                        normal[a] = -phi.sin();
                        normal[b] = phi.cos();
                        profile_cap(
                            &mut out,
                            profile,
                            step,
                            0.0,
                            |q| profile.contains(&Point::xz(q[0], q[1])),
                            |q| place(q, phi),
                            normal,
                        );
                    }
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
                // The caps, where the sides have moved at each end.
                let grow = (-(to - from) * taper).max(0.0);
                let normal = lift([0.0, 0.0], 1.0);
                for cap in [*from, *to] {
                    profile_cap(
                        &mut out,
                        profile,
                        step,
                        grow,
                        |q| profile.contains_at(q, (cap - from) * taper),
                        |q| lift(q, cap),
                        normal,
                    );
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

/// A loft's sides as strips between rows of points that match piece for
/// piece at every height, each piece in as many parts at every height; its
/// end sections as caps, turned as the twist turns them.
fn loft_facets(loft: &crate::data::shapes::loft::LoftSolid, step: Real) -> Vec<Facet> {
    use crate::data::shapes::loft::{piece_at, piece_length};

    let mut out = Vec::new();
    let last = loft.heights.len() - 1;
    let sections: Vec<_> = (0..=last).map(|k| loft.section(k)).collect();
    // Parts per piece: enough for its longest.
    let parts: Vec<Vec<usize>> = sections[0]
        .iter()
        .enumerate()
        .map(|(l, pieces)| {
            (0..pieces.len())
                .map(|j| {
                    let longest = sections
                        .iter()
                        .map(|loops| piece_length(&loops[l][j]))
                        .fold(0.0, Real::max);
                    pieces_of(longest, step)
                })
                .collect()
        })
        .collect();
    let row = |height: Real| -> Vec<Vec<[Real; 3]>> {
        let loops = loft.loops_at(height).expect("between its ends");
        let turn = loft.turn(height);
        loops
            .iter()
            .zip(&parts)
            .map(|(pieces, parts)| {
                let mut points = Vec::new();
                for (piece, &n) in pieces.iter().zip(parts) {
                    for i in 0..n {
                        let q = piece_at(piece, i as Real / n as Real);
                        points.push(loft.lift(loft.turned(q, turn), height));
                    }
                }
                points
            })
            .collect()
    };
    for pair in loft.heights.windows(2) {
        let along = pieces(pair[1] - pair[0], step, 1);
        let height = |i: usize| pair[0] + (pair[1] - pair[0]) * i as Real / along as Real;
        let mut below = row(height(0));
        for i in 1..=along {
            let above = row(height(i));
            for (low, high) in below.iter().zip(&above) {
                let n = low.len();
                for k in 0..n {
                    let quad = [low[k], low[(k + 1) % n], high[(k + 1) % n], high[k]];
                    for triangle in [[0, 1, 2], [0, 2, 3]] {
                        let corners = triangle.map(|i| quad[i]);
                        let normal =
                            cross(sub(corners[1], corners[0]), sub(corners[2], corners[0]));
                        if norm(normal) == 0.0 {
                            continue;
                        }
                        let at = std::array::from_fn(|axis| {
                            corners.iter().map(|p| p[axis]).sum::<Real>() / 3.0
                        });
                        out.push(Facet {
                            corners,
                            at,
                            normal: unit(normal),
                            shape: [[0.0; 3]; 3],
                        });
                    }
                }
            }
            below = above;
        }
    }
    for (k, sign) in [(0, -1.0), (last, 1.0)] {
        let height = loft.heights[k];
        let (sin, cos) = loft.turn(height).sin_cos();
        let o = loft.origin;
        // The section turned about the origin: o + R·(q − o).
        let cap = Outline::Contour {
            center: [
                o[0] - (cos * o[0] - sin * o[1]),
                o[1] - (sin * o[0] + cos * o[1]),
            ],
            axes: [[cos, -sin], [sin, cos]],
            loops: sections[k].clone().into(),
        };
        let mut normal = [0.0; 3];
        normal[loft.axis.index()] = sign;
        profile_cap(
            &mut out,
            &cap,
            step,
            0.0,
            |q| cap.contains(&Point::xz(q[0], q[1])),
            |q| loft.lift(q, height),
            normal,
        );
    }
    out
}

/// Parts for a piece of `length`: about `step` long, four at least, so
/// that an arc that a straight edge turns into keeps its shape.
fn pieces_of(length: Real, step: Real) -> usize {
    pieces(length, step, 4)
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
                out.push(Facet {
                    corners,
                    at,
                    normal,
                    shape: numeric_shape(&project, at, normal, size),
                });
            }
        }
    }
}

/// A tube's surface: around each piece of its line, a sphere at each
/// bend and round end, a disk at each flat end. A facet is kept where it is
/// the tube's surface, with the tube on one side of it only, and a
/// sphere's where it lies past both pieces it joins, so that no part of
/// the surface is taken twice.
fn tube_facets(tube: &crate::data::shapes::tube::TubeSolid, step: Real) -> Vec<Facet> {
    use crate::data::shapes::tube::Piece3;
    let (line, r) = (&tube.line, tube.radius);
    let around = pieces(TAU * r, step, 8);
    let d = step * SIDE_STEP;
    // On the surface nearest `q`, and the normal out there.
    let project = |q: [Real; 3]| {
        let (k, s, _) = line.nearest(q);
        let core = line.pieces[k].at(s);
        let normal = unit(sub(q, core));
        (std::array::from_fn(|i| core[i] + r * normal[i]), normal)
    };
    let mut out = Vec::new();
    let mut keep = |patch: Vec<Facet>, own: &dyn Fn([Real; 3]) -> bool| {
        for facet in patch {
            let keeps = |at: [Real; 3]| {
                let off = |sign: Real| std::array::from_fn(|i| at[i] + sign * d * facet.normal[i]);
                own(at) && tube.contains(off(-1.0)) != tube.contains(off(1.0))
            };
            out.extend(clip_facet(&facet, &keeps));
        }
    };
    let circle = |center: [Real; 3], e1: [Real; 3], e2: [Real; 3], radius: Real, phi: Real| {
        std::array::from_fn(|i| center[i] + radius * (phi.cos() * e1[i] + phi.sin() * e2[i]))
    };
    for piece in &line.pieces {
        let along = pieces(piece.length(), step, 1);
        let mut patch = Vec::new();
        // A frame across the piece that turns with it, never flips.
        let fixed = perpendicular(piece.tangent(0.0));
        let frame = |s: Real| match piece {
            Piece3::Segment { .. } => fixed,
            Piece3::Arc { u, v, sweep, .. } => {
                let t = s * sweep;
                (
                    std::array::from_fn(|i| t.cos() * u[i] + t.sin() * v[i]),
                    cross(*u, *v),
                )
            }
        };
        let point = |row: usize, column: usize| {
            let s = column as Real / along as Real;
            let (e1, e2) = frame(s);
            circle(piece.at(s), e1, e2, r, TAU * row as Real / around as Real)
        };
        grid_patch(&mut patch, around, along, point, project);
        keep(patch, &|_| true);
    }
    // A sphere about `center`.
    let sphere = |center: [Real; 3]| {
        let rows = pieces(PI * r, step, 4);
        let mut patch = Vec::new();
        let point = |row: usize, column: usize| {
            let theta = PI * row as Real / rows as Real;
            let phi = TAU * column as Real / around as Real;
            let ring = circle([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 1.0, phi);
            std::array::from_fn(|i| {
                center[i] + r * (theta.sin() * ring[i] + if i == 2 { theta.cos() } else { 0.0 })
            })
        };
        grid_patch(&mut patch, rows, around, point, project);
        patch
    };
    let n = line.pieces.len();
    let joints = if line.closed { n } else { n - 1 };
    for k in 0..joints {
        let (before, after) = (&line.pieces[k], &line.pieces[(k + 1) % n]);
        let (t_in, t_out) = (before.tangent(1.0), after.tangent(0.0));
        if dot(t_in, t_out) >= 1.0 - 1e-12 {
            continue;
        }
        let v = before.at(1.0);
        keep(sphere(v), &|q| {
            dot(sub(q, v), t_in) > 0.0 && dot(sub(q, v), t_out) < 0.0
        });
    }
    if !line.closed {
        for (point, out_dir) in line.ends() {
            if tube.flat {
                let (e1, e2) = perpendicular(out_dir);
                let rings = pieces(r, step, 1);
                let mut patch = Vec::new();
                let disk = |row: usize, column: usize| {
                    let rho = r * row as Real / rings as Real;
                    circle(point, e1, e2, rho, TAU * column as Real / around as Real)
                };
                let flat = |q: [Real; 3]| {
                    let h = dot(sub(q, point), out_dir);
                    (std::array::from_fn(|i| q[i] - h * out_dir[i]), out_dir)
                };
                grid_patch(&mut patch, rings, around, disk, flat);
                keep(patch, &|_| true);
            } else {
                keep(sphere(point), &|q| dot(sub(q, point), out_dir) > 0.0);
            }
        }
    }
    out
}

/// A beveled box's surface: from each face's side, a grid over the face
/// carried in along its normal to the surface, each triangle kept on the
/// side its normal faces most, so that rounds and cuts between two faces
/// are covered once.
fn beveled_box_facets(
    out: &mut Vec<Facet>,
    min: &[Real; 3],
    max: &[Real; 3],
    bevels: &[Option<EdgeBevel>; 12],
    step: Real,
) {
    let size = (0..3).map(|i| max[i] - min[i]).fold(0.0, Real::max);
    let field = |p: [Real; 3]| beveled_box(min, max, bevels, p);
    for k in 0..3 {
        let (a, b) = ((k + 1) % 3, (k + 2) % 3);
        for side in 0..2 {
            let face = if side == 0 { min[k] } else { max[k] };
            let middle = (min[k] + max[k]) / 2.0;
            // Where the line through (u, v) along k meets the surface on
            // this side, if it does.
            let hit = |u: Real, v: Real| -> Option<[Real; 3]> {
                let mut q = [0.0; 3];
                q[a] = u;
                q[b] = v;
                let at = |t: Real| {
                    let mut p = q;
                    p[k] = t;
                    p
                };
                // One tolerance for both, so that a line lying in a cut's
                // plane reaches the face rather than stopping halfway.
                let tolerance = 1e-12 * size;
                if field(at(middle)).0 > tolerance {
                    return None;
                }
                let (mut inside, mut outside) = (middle, face);
                for _ in 0..60 {
                    let mid = (inside + outside) / 2.0;
                    if field(at(mid)).0 <= tolerance {
                        inside = mid;
                    } else {
                        outside = mid;
                    }
                }
                Some(at((inside + outside) / 2.0))
            };
            let project = |q: [Real; 3]| {
                let at = hit(q[a].clamp(min[a], max[a]), q[b].clamp(min[b], max[b])).unwrap_or(q);
                (at, field(at).1)
            };
            let (nu, nv) = (
                pieces(max[a] - min[a], step, 2),
                pieces(max[b] - min[b], step, 2),
            );
            // Whether this side takes a surface point: its normal faces k
            // most, ties going to the lowest axis.
            let takes = |normal: [Real; 3]| {
                let facing = normal[k] * if side == 0 { -1.0 } else { 1.0 };
                facing > 0.0
                    && (0..3).filter(|&j| j != k).all(|j| {
                        if j < k {
                            facing > normal[j].abs() + 1e-9
                        } else {
                            facing >= normal[j].abs() - 1e-9
                        }
                    })
            };
            let uv = |i: usize, j: usize| {
                [
                    min[a] + (max[a] - min[a]) * i as Real / nu as Real,
                    min[b] + (max[b] - min[b]) * j as Real / nv as Real,
                ]
            };
            for i in 0..nu {
                for j in 0..nv {
                    let quad = [uv(i, j), uv(i + 1, j), uv(i + 1, j + 1), uv(i, j + 1)];
                    for triangle in [[0, 1, 2], [0, 2, 3]] {
                        let corners = triangle.map(|t| quad[t]);
                        split_and_keep(out, &hit, &project, &takes, corners, 3, size);
                    }
                }
            }
        }
    }
}

/// The triangle over `corners` in a face's (u, v), carried to the surface
/// by `hit`: kept when `takes` the normal at its centroid, split in four
/// while its corners disagree, `depth` times at most, so a side's edge
/// follows where faces meet.
fn split_and_keep(
    out: &mut Vec<Facet>,
    hit: &impl Fn(Real, Real) -> Option<[Real; 3]>,
    project: &impl Fn([Real; 3]) -> ([Real; 3], [Real; 3]),
    takes: &impl Fn([Real; 3]) -> bool,
    corners: [[Real; 2]; 3],
    depth: usize,
    size: Real,
) {
    let on = corners.map(|[u, v]| hit(u, v));
    let taken: Vec<Option<bool>> = on
        .iter()
        .map(|point| point.map(|q| takes(project(q).1)))
        .collect();
    let agree = taken.iter().all(|t| *t == Some(true)) || taken.iter().all(|t| *t == Some(false));
    if !agree && depth > 0 {
        let mid = |p: [Real; 2], q: [Real; 2]| [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0];
        let [p, q, r] = corners;
        let (pq, qr, rp) = (mid(p, q), mid(q, r), mid(r, p));
        for part in [[p, pq, rp], [pq, q, qr], [rp, qr, r], [pq, qr, rp]] {
            split_and_keep(out, hit, project, takes, part, depth - 1, size);
        }
        return;
    }
    let [Some(p), Some(q), Some(r)] = on else {
        return;
    };
    let corners = [p, q, r];
    let area = norm(cross(sub(q, p), sub(r, p)));
    let span = norm(sub(q, p)).max(norm(sub(r, p)));
    if area <= 1e-12 * span * span {
        return;
    }
    let centroid = std::array::from_fn(|t| (p[t] + q[t] + r[t]) / 3.0);
    let (at, normal) = project(centroid);
    if !takes(normal) {
        return;
    }
    out.push(Facet {
        corners,
        at,
        normal,
        shape: numeric_shape(project, at, normal, span.min(size)),
    });
}

/// The shape operator at `at`, from how `project`'s normal turns a little
/// along the surface, on a patch about `size` across.
fn numeric_shape(
    project: &impl Fn([Real; 3]) -> ([Real; 3], [Real; 3]),
    at: [Real; 3],
    normal: [Real; 3],
    size: Real,
) -> [[Real; 3]; 3] {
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
    symmetric(shape)
}

/// A plane profile's area as flat facets: squares over its bounds, each
/// triangle kept where its centroid lies in it (`inside`), `lift` placing
/// its (x, z) in space.
fn profile_cap(
    out: &mut Vec<Facet>,
    profile: &Outline,
    step: Real,
    grow: Real,
    inside: impl Fn([Real; 2]) -> bool,
    lift: impl Fn([Real; 2]) -> [Real; 3],
    normal: [Real; 3],
) {
    let bounds = profile.bounds();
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
                if !inside(centroid) {
                    continue;
                }
                out.push(Facet {
                    corners: flat.map(&lift),
                    at: lift(centroid),
                    normal,
                    shape: [[0.0; 3]; 3],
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
        Outline::Interval { .. }
        | Outline::Solid { .. }
        | Outline::Boolean { .. }
        | Outline::Beveled { .. }
        | Outline::Offset { .. }
        | Outline::Shell { .. } => {}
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
        object::{Bevel, Shape},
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

    fn bevel(edges: &str, fillet: Option<Real>, chamfer: Option<Real>) -> Bevel<Real> {
        Bevel {
            edges: vec![edges.into()],
            fillet,
            chamfer,
        }
    }

    /// Facets' points lie on the surface, with the field's normal.
    fn on_surface(outline: &Outline, facets: &[Facet]) {
        let Outline::Solid {
            solid: Solid::Box { min, max, bevels },
            ..
        } = outline
        else {
            return;
        };
        for facet in facets {
            let (value, normal) = beveled_box(min, max, bevels, facet.at);
            assert!(value.abs() < 1e-9, "{facet:?}");
            assert!(dot(normal, facet.normal) > 1.0 - 1e-9);
        }
    }

    #[test]
    fn a_rounded_box_has_flat_faces_quarter_rods_and_ball_corners() {
        let (a, b, c, r) = (4.0, 3.0, 2.0, 0.5);
        let outline = solid(Shape::Box {
            min: p(0.0, 0.0, 0.0),
            max: p(a, b, c),
            bevels: vec![bevel("all", Some(r), None)],
        });
        let facets = outline.facets(0.02);
        on_surface(&outline, &facets);
        let (a, b, c) = (a - 2.0 * r, b - 2.0 * r, c - 2.0 * r);
        let exact = 2.0 * (a * b + b * c + c * a) + TAU * r * (a + b + c) + 4.0 * PI * r * r;
        assert!(
            (area(&facets) - exact).abs() < 0.01 * exact,
            "{}",
            area(&facets)
        );
    }

    #[test]
    fn a_chamfered_box_has_strips_and_triangle_corners() {
        let (a, b, c, k) = (4.0, 3.0, 2.0, 0.5);
        let outline = solid(Shape::Box {
            min: p(0.0, 0.0, 0.0),
            max: p(a, b, c),
            bevels: vec![bevel("all", None, Some(k))],
        });
        let facets = outline.facets(0.02);
        on_surface(&outline, &facets);
        let (a, b, c) = (a - 2.0 * k, b - 2.0 * k, c - 2.0 * k);
        // The three cuts at a corner meet in a point: each strip ends in
        // a wedge reaching k/2 further, a quarter k² √2 in area.
        let exact = 2.0 * (a * b + b * c + c * a)
            + 4.0 * Real::sqrt(2.0) * k * (a + b + c)
            + 6.0 * Real::sqrt(2.0) * k * k;
        assert!(
            (area(&facets) - exact).abs() < 0.01 * exact,
            "{}",
            area(&facets)
        );
    }

    #[test]
    fn a_cone_has_a_slanted_mantle_and_two_caps() {
        let (r0, r1, h) = (2.0, 1.0, 3.0);
        let facets = solid(Shape::Cone {
            start: p(0.0, 0.0, 0.0),
            end: p(0.0, h, 0.0),
            radius: r0,
            end_radius: r1,
        })
        .facets(0.05);
        let slant = h.hypot(r0 - r1);
        let exact = PI * (r0 + r1) * slant + PI * (r0 * r0 + r1 * r1);
        assert!((area(&facets) - exact).abs() < 0.01 * exact);
        // The mantle's normals lean back along the axis by the slope.
        let side = facets
            .iter()
            .find(|f| f.at[1] > 0.1 && f.at[1] < h - 0.1)
            .unwrap();
        let lean = (r0 - r1) / slant;
        assert!((side.normal[1].abs() - lean).abs() < 1e-6, "{side:?}");
    }

    #[test]
    fn a_torus_is_its_tube_around_its_circle() {
        let (big, small) = (3.0, 1.0);
        let facets = solid(Shape::Torus {
            center: p(0.0, 0.0, 0.0),
            axis: Axis::Z,
            radius: big,
            tube_radius: small,
        })
        .facets(0.05);
        let exact = 4.0 * PI * PI * big * small;
        assert!((area(&facets) - exact).abs() < 0.01 * exact);
        for facet in &facets {
            let rho = facet.at[0].hypot(facet.at[1]);
            assert!(((rho - big).hypot(facet.at[2]) - small).abs() < 1e-9);
        }
    }

    #[test]
    fn a_revolved_rectangle_is_a_tube_and_its_sector_has_ends() {
        let tube = |angles: Option<(Real, Real)>| {
            solid(Shape::Revolve {
                axis: Axis::Y,
                origin: None,
                profile: Box::new(Shape::Box {
                    min: Point {
                        anchor: None,
                        x: Some(1.0),
                        y: Some(0.0),
                        z: None,
                    },
                    max: Point {
                        anchor: None,
                        x: Some(2.0),
                        y: Some(3.0),
                        z: None,
                    },
                    bevels: Vec::new(),
                }),
                start_angle: angles.map(|a| a.0),
                end_angle: angles.map(|a| a.1),
            })
        };
        let whole = area(&tube(None).facets(0.05));
        let exact = TAU * 3.0 * (1.0 + 2.0) + 2.0 * PI * (4.0 - 1.0);
        assert!((whole - exact).abs() < 0.01 * exact, "{whole}");
        let quarter = area(&tube(Some((0.0, PI / 2.0))).facets(0.05));
        let exact = exact / 4.0 + 2.0 * 3.0;
        assert!((quarter - exact).abs() < 0.01 * exact, "{quarter}");
    }

    #[test]
    fn a_box_is_covered_once() {
        let facets = solid(Shape::Box {
            min: p(0.0, 0.0, 0.0),
            max: p(1.0, 2.0, 3.0),
            bevels: Vec::new(),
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
    fn a_loft_is_closed_and_faces_out() {
        use crate::data::object::LoftSection;
        let circle = |at: Real, radius: Real| LoftSection {
            at,
            profile: Shape::Circle {
                center: Point::new(Some(0.0), Some(0.0), None),
                radius,
            },
        };
        let loft = |twist: Option<Real>| {
            solid(Shape::Loft {
                axis: Axis::Z,
                sections: vec![circle(0.0, 1.0), circle(1.0, 2.0)],
                twist,
                origin: Some(Point::new(Some(0.5), Some(0.0), None)),
            })
        };
        for twist in [None, Some(1.0)] {
            let facets = loft(twist).facets(0.02);
            // A frustum: its side and its two ends, and what it holds,
            // which a twist about a line off its axis leans but keeps.
            if twist.is_none() {
                let expected = PI * 3.0 * Real::sqrt(2.0) + PI + 4.0 * PI;
                let got = area(&facets);
                assert!(
                    (got - expected).abs() < 0.01 * expected,
                    "{got} vs {expected}"
                );
            }
            let volume: Real = facets
                .iter()
                .map(|facet| {
                    facet.area() * (0..3).map(|i| facet.at[i] * facet.normal[i]).sum::<Real>() / 3.0
                })
                .sum();
            let expected = PI / 3.0 * 7.0;
            assert!(
                (volume - expected).abs() < 0.01 * expected,
                "{volume} vs {expected}"
            );
        }
    }

    #[test]
    fn a_bent_tube_is_taken_once_around_its_line() {
        use crate::data::object::{PathEnds, Vertex};
        let (r, f) = (0.5, 2.0);
        let mut corner = Vertex::from(p(10.0, 0.0, 0.0));
        corner.fillet = Some(f);
        let tube = |ends: PathEnds, corner: Vertex<Real>| {
            solid(Shape::Tube {
                points: vec![
                    Vertex::from(p(0.0, 0.0, 0.0)),
                    corner,
                    Vertex::from(p(10.0, 10.0, 0.0)),
                ],
                radius: r,
                ends,
            })
        };
        // A torus's quarter, of tube r about a circle of radius f, has the
        // area of a cylinder as long as the circle's quarter.
        let length = 2.0 * (10.0 - f) + PI * f / 2.0;
        let flat = area(&tube(PathEnds::Flat, corner.clone()).facets(0.05));
        let expected = TAU * r * length + 2.0 * PI * r * r;
        assert!(
            (flat - expected).abs() < 0.01 * expected,
            "{flat} vs {expected}"
        );
        // Round ends add a sphere, as two halves.
        let round = area(&tube(PathEnds::Round, corner).facets(0.05));
        let expected = TAU * r * length + 4.0 * PI * r * r;
        assert!(
            (round - expected).abs() < 0.01 * expected,
            "{round} vs {expected}"
        );
        // A sharp corner: its outer side a quarter of a sphere's ring,
        // its inner side two cylinders meeting, nothing taken twice.
        let sharp = area(&tube(PathEnds::Flat, Vertex::from(p(10.0, 0.0, 0.0))).facets(0.05));
        let legs = TAU * r * 20.0 + 2.0 * PI * r * r;
        assert!(
            sharp > legs - 4.0 * r * r && sharp < legs + PI * r * r,
            "{sharp}"
        );
    }

    #[test]
    fn a_rod_has_a_mantle_and_two_disks() {
        let (r, length) = (1.0, 3.0);
        let facets = solid(Shape::Cylinder {
            start: p(0.0, 0.0, 0.0),
            end: p(0.0, length, 0.0),
            radius: r,
        })
        .facets(0.05);
        let expected = TAU * r * length + 2.0 * PI * r * r;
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
                bevels: Vec::new(),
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
            bevels: Vec::new(),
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
                bevels: Vec::new(),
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
                    bevels: Vec::new(),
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

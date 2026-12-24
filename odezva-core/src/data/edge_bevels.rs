//! Bevels of the edges a boolean makes, where a face of one operand meets
//! a face of another: computed in the point test, with no geometry
//! kernel.
//!
//! An edge is named by its two faces, `plate.z_max` and `via.side`: each
//! an operand's path from the boolean and one of its shape's faces. Flat
//! faces meet at any angle; a cylinder's side meets a flat face across
//! its axis. Near the edge, each face gives a signed distance s, negative
//! on the boolean's side; a fillet of radius r takes away (or, in a
//! hollow corner, adds) what lies past the ball rolled between them, a
//! chamfer what lies past the plane through the points `size` from the
//! edge along each face.

use crate::{
    Real,
    data::{
        facets::Facet,
        field::{FieldSet, FieldSpec},
        geometry::Point,
        object::{CHAMFER, FILLET, Shape},
        shapes::Outline,
        transform::Affine,
    },
};
use serde::{Deserialize, Serialize};

/// A bevel of a boolean's edge: a `fillet` (a radius) or a `chamfer` (how
/// far from the edge along both faces), one of the two.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BooleanBevel<F> {
    /// The two faces that meet at the edge, each an operand's path from
    /// the boolean and a face: `plate.z_max`, `group/via.side`.
    pub between: [String; 2],
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub fillet: Option<F>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub chamfer: Option<F>,
}

fn none<F>() -> Option<F> {
    None
}

impl<F> FieldSet<F> for BooleanBevel<F> {
    type With<G> = BooleanBevel<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        let mut fields = Vec::new();
        if let Some(fillet) = &self.fillet {
            fields.push(("fillet".to_owned(), &FILLET, fillet));
        }
        if let Some(chamfer) = &self.chamfer {
            fields.push(("chamfer".to_owned(), &CHAMFER, chamfer));
        }
        fields
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> BooleanBevel<G> {
        BooleanBevel {
            between: self.between,
            fillet: self.fillet.map(|value| f(&FILLET, value)),
            chamfer: self.chamfer.map(|value| f(&CHAMFER, value)),
        }
    }
}

impl<F> BooleanBevel<F> {
    /// Checks that it is one of a fillet and a chamfer, between two faces
    /// that each name an operand and a face.
    pub fn check(&self) -> Result<(), String> {
        if self.fillet.is_some() == self.chamfer.is_some() {
            return Err("a bevel is a fillet or a chamfer, one of the two".into());
        }
        for face in &self.between {
            if split_face(face).is_none() {
                return Err(format!(
                    "'{face}' names no face: give an operand and its face, as plate.z_max"
                ));
            }
        }
        if self.between[0].trim() == self.between[1].trim() {
            return Err("a bevel joins two faces, not one".into());
        }
        Ok(())
    }
}

/// A surface the server makes for drawing, in the project's length unit:
/// a beveled boolean's, an offset's or a shell's, or a boolean's with one
/// in it; and the node's issues.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SurfaceView {
    /// 3D: x, y, z in turn.
    pub vertices: Vec<f32>,
    /// 3D: three vertex indices each.
    pub triangles: Vec<u32>,
    /// 2D: the boundary's closed loops, x and z in turn; what is inside an
    /// odd number of them is filled.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loops: Vec<Vec<f32>>,
    pub issues: Vec<String>,
}

/// The most triangles a view gives; past it, they grow.
const MAX_VIEW_FACETS: usize = 300_000;

/// The surfaces of a node's copies as triangles about `step` across, or in
/// 2D their boundaries as loops.
pub fn view(outlines: &[Outline], step: Real, unit: Real, issues: Vec<String>) -> SurfaceView {
    let plane = outlines
        .first()
        .is_some_and(|outline| outline.bounds().min.y.is_none());
    if plane {
        return SurfaceView {
            vertices: Vec::new(),
            triangles: Vec::new(),
            loops: outlines
                .iter()
                .flat_map(|outline| outline.level_loops(step))
                .map(|points| {
                    points
                        .into_iter()
                        .flat_map(|[x, z]| [(x / unit) as f32, (z / unit) as f32])
                        .collect()
                })
                .collect(),
            issues,
        };
    }
    let all = |step: Real| -> Vec<Facet> {
        outlines
            .iter()
            .flat_map(|outline| outline.facets(step))
            .collect()
    };
    let mut step = step;
    let mut facets = all(step);
    while facets.len() > MAX_VIEW_FACETS {
        step *= 1.5;
        facets = all(step);
    }
    let mut vertices = Vec::with_capacity(facets.len() * 9);
    for facet in &facets {
        for corner in facet.corners {
            vertices.extend(corner.map(|v| (v / unit) as f32));
        }
    }
    SurfaceView {
        vertices,
        triangles: (0..facets.len() as u32 * 3).collect(),
        loops: Vec::new(),
        issues,
    }
}

/// An operand's path and its face, split at the last dot.
pub fn split_face(name: &str) -> Option<(&str, &str)> {
    let (operand, face) = name.trim().rsplit_once('.')?;
    (!operand.is_empty() && !face.is_empty()).then_some((operand, face))
}

/// The faces a shape names for bevels: flat ones and a cylinder's sides.
pub fn face_names(shape: &Shape<Real>) -> Vec<&'static str> {
    match shape {
        Shape::Box { .. } => vec!["x_min", "x_max", "y_min", "y_max", "z_min", "z_max"],
        Shape::Cylinder { inner_radius, .. } => {
            let mut names = vec!["side", "start", "end"];
            if inner_radius.is_some_and(|r| r > 0.0) {
                names.push("inner");
            }
            names
        }
        Shape::Cone { .. } | Shape::Extrusion { .. } => vec!["start", "end"],
        _ => Vec::new(),
    }
}

/// A face where it is, as the surface it lies on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Surface {
    /// `normal` out of the shape.
    Plane { point: [Real; 3], normal: [Real; 3] },
    /// The side of a cylinder about the line through `point` along `axis`
    /// (unit); `outward` when the shape lies inside it, not around it.
    Cylinder {
        point: [Real; 3],
        axis: [Real; 3],
        radius: Real,
        outward: bool,
    },
}

impl Surface {
    /// How far `p` lies out of the shape across it, and that distance's
    /// gradient, unit.
    fn distance(&self, p: [Real; 3]) -> (Real, [Real; 3]) {
        match *self {
            Surface::Plane { point, normal } => (dot(sub(p, point), normal), normal),
            Surface::Cylinder {
                point,
                axis,
                radius,
                outward,
            } => {
                let w = sub(p, point);
                let radial = sub(w, scale(axis, dot(w, axis)));
                let rho = norm(radial);
                let unit = if rho > 0.0 {
                    scale(radial, 1.0 / rho)
                } else {
                    perpendicular(axis)
                };
                if outward {
                    (rho - radius, unit)
                } else {
                    (radius - rho, scale(unit, -1.0))
                }
            }
        }
    }

    fn mapped(&self, map: &Affine) -> Surface {
        match *self {
            Surface::Plane { point, normal } => Surface::Plane {
                point: map.apply(point),
                normal: map_normal(map, normal),
            },
            Surface::Cylinder {
                point,
                axis,
                radius,
                outward,
            } => Surface::Cylinder {
                point: map.apply(point),
                axis: unit(matrix_apply(&map.matrix, axis)),
                radius: radius * similarity(map).unwrap_or(1.0),
                outward,
            },
        }
    }
}

/// Face `face` of `shape` moved by `map`.
pub fn face_surface(shape: &Shape<Real>, face: &str, map: &Affine) -> Result<Surface, String> {
    let point = |p: &Point<Real>| [p.x.unwrap_or(0.0), p.y.unwrap_or(0.0), p.z.unwrap_or(0.0)];
    let along = |axis: usize, sign: Real| {
        let mut n = [0.0; 3];
        n[axis] = sign;
        n
    };
    let unknown = || {
        let names = face_names(shape);
        if names.is_empty() {
            format!("its shape names no faces for bevels, so has no '{face}'")
        } else {
            format!(
                "its shape has no face '{face}': it has {}",
                names.join(", ")
            )
        }
    };
    let local = match shape {
        Shape::Box { min, max, .. } => {
            let (min, max) = (point(min), point(max));
            let (axis, side) = face.split_once('_').ok_or_else(unknown)?;
            let axis = ["x", "y", "z"]
                .iter()
                .position(|a| *a == axis)
                .ok_or_else(unknown)?;
            match side {
                "min" => Surface::Plane {
                    point: min,
                    normal: along(axis, -1.0),
                },
                "max" => Surface::Plane {
                    point: max,
                    normal: along(axis, 1.0),
                },
                _ => return Err(unknown()),
            }
        }
        Shape::Cylinder {
            start,
            end,
            radius,
            inner_radius,
        }
        | Shape::Cone {
            start,
            end,
            radius,
            inner_radius,
            ..
        } => {
            let (a, b) = (point(start), point(end));
            let axis = unit(sub(b, a));
            let cylinder = matches!(shape, Shape::Cylinder { .. });
            match face {
                "start" => Surface::Plane {
                    point: a,
                    normal: scale(axis, -1.0),
                },
                "end" => Surface::Plane {
                    point: b,
                    normal: axis,
                },
                "side" if cylinder => Surface::Cylinder {
                    point: a,
                    axis,
                    radius: *radius,
                    outward: true,
                },
                "inner" if cylinder && inner_radius.is_some_and(|r| r > 0.0) => Surface::Cylinder {
                    point: a,
                    axis,
                    radius: inner_radius.unwrap_or(0.0),
                    outward: false,
                },
                "side" | "inner" => {
                    return Err(format!(
                        "a cone's '{face}' is curved two ways; bevels take a cylinder's sides \
                         and flat faces"
                    ));
                }
                _ => return Err(unknown()),
            }
        }
        Shape::Extrusion { axis, from, to, .. } => {
            let w = match axis {
                crate::data::geometry::Axis::X => 0,
                crate::data::geometry::Axis::Y => 1,
                crate::data::geometry::Axis::Z => 2,
            };
            let mut at = [0.0; 3];
            match face {
                "start" | "end" => {
                    let (value, sign) = if face == "start" {
                        (from.min(*to), -1.0)
                    } else {
                        (from.max(*to), 1.0)
                    };
                    at[w] = value;
                    Surface::Plane {
                        point: at,
                        normal: along(w, sign),
                    }
                }
                _ => return Err(unknown()),
            }
        }
        _ => return Err(unknown()),
    };
    if matches!(local, Surface::Cylinder { .. }) && similarity(map).is_none() {
        return Err(format!(
            "its transform stretches its '{face}' out of round, which a bevel cannot follow"
        ));
    }
    Ok(local.mapped(map))
}

/// Where an edge runs.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Line {
    Straight {
        point: [Real; 3],
        direction: [Real; 3],
    },
    Circle {
        center: [Real; 3],
        axis: [Real; 3],
        radius: Real,
    },
}

/// One bevel where it is: the faces' surfaces, which way each faces the
/// boolean, and the cut's size.
#[derive(Debug, Clone, PartialEq)]
pub struct EdgeCut {
    surfaces: [Surface; 2],
    line: Line,
    /// Per face, the sign that makes its distance negative on the
    /// boolean's side in a convex corner, on the empty side in a hollow
    /// one.
    signs: [Real; 2],
    /// Whether the boolean fills one quadrant of the edge (convex,
    /// beveled by taking away) or three (hollow, by adding).
    convex: bool,
    fillet: bool,
    size: Real,
    /// How far apart the probes that read the corner are.
    hair: Real,
    /// The span of a straight edge's line worth looking along.
    span: (Real, Real),
}

impl EdgeCut {
    /// The bevel of `size` (a fillet's radius or a chamfer's setback)
    /// where faces `a` and `b` meet as an edge of `inner`.
    pub fn new(
        inner: &Outline,
        a: Surface,
        b: Surface,
        fillet: bool,
        size: Real,
    ) -> Result<Self, String> {
        let bounds = inner.bounds();
        let corner = |p: &Point<Real>| [p.x.unwrap_or(0.0), p.y.unwrap_or(0.0), p.z.unwrap_or(0.0)];
        let (low, high) = (corner(&bounds.min), corner(&bounds.max));
        let diagonal = norm(sub(high, low)).max(Real::MIN_POSITIVE);
        let line = match (a, b) {
            (
                Surface::Plane {
                    point: o1,
                    normal: n1,
                },
                Surface::Plane {
                    point: o2,
                    normal: n2,
                },
            ) => {
                let direction = cross(n1, n2);
                let length = norm(direction);
                if length < 1e-9 {
                    return Err("the faces are parallel: they meet in no edge".into());
                }
                // The point of both planes nearest the origin's line.
                let (h1, h2) = (dot(o1, n1), dot(o2, n2));
                let point = scale(
                    add(
                        scale(cross(n2, direction), h1),
                        scale(cross(direction, n1), h2),
                    ),
                    1.0 / (length * length),
                );
                Line::Straight {
                    point,
                    direction: scale(direction, 1.0 / length),
                }
            }
            (
                Surface::Plane {
                    point: o,
                    normal: n,
                },
                Surface::Cylinder {
                    point,
                    axis,
                    radius,
                    ..
                },
            )
            | (
                Surface::Cylinder {
                    point,
                    axis,
                    radius,
                    ..
                },
                Surface::Plane {
                    point: o,
                    normal: n,
                },
            ) => {
                let across = dot(axis, n);
                if across.abs() < 1.0 - 1e-9 {
                    return Err(
                        "a cylinder's side meets a flat face at a bevel only across its axis"
                            .into(),
                    );
                }
                let t = dot(sub(o, point), n) / across;
                Line::Circle {
                    center: add(point, scale(axis, t)),
                    axis,
                    radius,
                }
            }
            _ => {
                return Err("two curved faces: a bevel needs one of them flat".into());
            }
        };
        let span = match line {
            Line::Straight { point, direction } => {
                let ts = (0..8).map(|c: usize| {
                    let p = std::array::from_fn(|i| if c >> i & 1 == 1 { high[i] } else { low[i] });
                    dot(sub(p, point), direction)
                });
                ts.fold((Real::INFINITY, Real::NEG_INFINITY), |(lo, hi), t| {
                    (lo.min(t), hi.max(t))
                })
            }
            Line::Circle { .. } => (0.0, std::f64::consts::TAU),
        };
        let mut cut = EdgeCut {
            surfaces: [a, b],
            line,
            signs: [1.0, 1.0],
            convex: true,
            fillet,
            size,
            hair: 1e-7 * diagonal,
            span,
        };
        let found = (0..=720)
            .map(|k| cut.station(span.0 + (span.1 - span.0) * k as Real / 720.0))
            .find_map(|e| cut.corner(inner, e));
        let Some((convex, signs)) = found else {
            return Err("the faces meet in no edge of the boolean".into());
        };
        cut.convex = convex;
        cut.signs = signs;
        Ok(cut)
    }

    /// The point of the edge at `t`: a length along a straight one, an
    /// angle around a circle.
    fn station(&self, t: Real) -> [Real; 3] {
        match self.line {
            Line::Straight { point, direction } => add(point, scale(direction, t)),
            Line::Circle {
                center,
                axis,
                radius,
            } => {
                let u = perpendicular(axis);
                let v = cross(axis, u);
                add(
                    center,
                    add(scale(u, radius * t.cos()), scale(v, radius * t.sin())),
                )
            }
        }
    }

    /// The edge's point nearest `p`.
    fn foot(&self, p: [Real; 3]) -> [Real; 3] {
        match self.line {
            Line::Straight { point, direction } => {
                add(point, scale(direction, dot(sub(p, point), direction)))
            }
            Line::Circle {
                center,
                axis,
                radius,
            } => {
                let w = sub(p, center);
                let radial = sub(w, scale(axis, dot(w, axis)));
                let rho = norm(radial);
                let unit = if rho > 0.0 {
                    scale(radial, 1.0 / rho)
                } else {
                    perpendicular(axis)
                };
                add(center, scale(unit, radius))
            }
        }
    }

    /// The edge's tangent at its point `e`.
    fn tangent(&self, e: [Real; 3]) -> [Real; 3] {
        match self.line {
            Line::Straight { direction, .. } => direction,
            Line::Circle { center, axis, .. } => unit(cross(axis, sub(e, center))),
        }
    }

    /// The faces' raw distances' gradients at `e`.
    fn gradients(&self, e: [Real; 3]) -> [[Real; 3]; 2] {
        self.surfaces.map(|surface| surface.distance(e).1)
    }

    /// What `inner` makes of the corner at the edge's point `e`: convex
    /// (one quadrant filled) or hollow (three), with the signs that turn
    /// each face's distance as [`EdgeCut::signs`] has it; `None` where the
    /// faces make no edge of it there.
    fn corner(&self, inner: &Outline, e: [Real; 3]) -> Option<(bool, [Real; 2])> {
        let [g1, g2] = self.gradients(e);
        let c = dot(g1, g2);
        if 1.0 - c.abs() < 1e-9 {
            return None;
        }
        // Each a direction along one face, off the other.
        let u1 = unit(sub(g1, scale(g2, c)));
        let u2 = unit(sub(g2, scale(g1, c)));
        let at = |s1: Real, s2: Real| {
            let p = add(e, add(scale(u1, s1 * self.hair), scale(u2, s2 * self.hair)));
            inner.contains(&Point::new(Some(p[0]), Some(p[1]), Some(p[2])))
        };
        let quadrants = [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)];
        let filled: Vec<bool> = quadrants.iter().map(|&(s1, s2)| at(s1, s2)).collect();
        match filled.iter().filter(|&&f| f).count() {
            1 => {
                let k = filled.iter().position(|&f| f)?;
                let (s1, s2) = quadrants[k];
                Some((true, [-s1, -s2]))
            }
            3 => {
                let k = filled.iter().position(|&f| !f)?;
                let (s1, s2) = quadrants[k];
                Some((false, [s1, s2]))
            }
            _ => None,
        }
    }

    /// Whether the bevel turns `p` over: takes it from the boolean, which
    /// holds it (`inside`), at a convex edge, or adds it at a hollow one.
    pub fn flips(&self, inner: &Outline, p: [Real; 3], inside: bool) -> bool {
        if inside != self.convex {
            return false;
        }
        let [(d1, _), (d2, _)] = self.surfaces.map(|surface| surface.distance(p));
        // Negative towards the filled quadrant of a convex edge, the
        // empty one of a hollow one; the bevel acts on that quadrant.
        let flip = if self.convex { 1.0 } else { -1.0 };
        let (u1, u2) = (flip * self.signs[0] * d1, flip * self.signs[1] * d2);
        if u1 > 0.0 || u2 > 0.0 {
            return false;
        }
        let e = self.foot(p);
        let [g1, g2] = self.gradients(e);
        let c = self.signs[0] * self.signs[1] * dot(g1, g2);
        let sine = (1.0 - c * c).max(0.0).sqrt();
        let r = self.size;
        let past = if self.fillet {
            let (x1, x2) = (u1 + r, u2 + r);
            let a = (x1 - c * x2) / (1.0 - c * c);
            let b = (x2 - c * x1) / (1.0 - c * c);
            a > 0.0 && b > 0.0 && a * a + b * b + 2.0 * a * b * c > r * r
        } else {
            u1 + u2 > -r * sine
        };
        past && self.corner(inner, e) == Some((self.convex, self.signs))
    }

    /// The bevel's surface as facets about `step` across, where the edge
    /// is one of `inner`'s.
    pub fn facets(&self, inner: &Outline, step: Real) -> Vec<Facet> {
        let length = match self.line {
            Line::Straight { .. } => self.span.1 - self.span.0,
            Line::Circle { radius, .. } => std::f64::consts::TAU * radius,
        };
        let stations = ((length / step).ceil() as usize).clamp(1, 1 << 14);
        let across = if self.fillet {
            ((self.size * std::f64::consts::FRAC_PI_2 / step).ceil() as usize).clamp(2, 64)
        } else {
            1
        };
        // The bevel's points across at an edge point: from its first
        // face to its second.
        let row = |e: [Real; 3]| -> Option<Row> {
            self.corner(inner, e)
                .filter(|&found| found == (self.convex, self.signs))?;
            let [g1, g2] = self.gradients(e);
            // Out of the filled quadrant, or into the empty one.
            let flip = if self.convex { 1.0 } else { -1.0 };
            let (h1, h2) = (
                scale(g1, flip * self.signs[0]),
                scale(g2, flip * self.signs[1]),
            );
            let c = dot(h1, h2);
            let out = if self.convex { 1.0 } else { -1.0 };
            Some(if self.fillet {
                let center = sub(e, scale(add(h1, h2), self.size / (1.0 + c)));
                let angle = c.clamp(-1.0, 1.0).acos();
                (0..=across)
                    .map(|k| {
                        let t = k as Real / across as Real;
                        let direction = slerp(h1, h2, angle, t);
                        (
                            add(center, scale(direction, self.size)),
                            scale(direction, out),
                        )
                    })
                    .collect()
            } else {
                let sine = (1.0 - c * c).max(0.0).sqrt();
                let w1 = scale(sub(h2, scale(h1, c)), -1.0 / sine);
                let w2 = scale(sub(h1, scale(h2, c)), -1.0 / sine);
                let normal = scale(unit(add(h1, h2)), out);
                vec![
                    (add(e, scale(w1, self.size)), normal),
                    (add(e, scale(w2, self.size)), normal),
                ]
            })
        };
        let mut out = Vec::new();
        let rows: Vec<Option<(Row, [Real; 3])>> = (0..=stations)
            .map(|k| {
                let t = self.span.0 + (self.span.1 - self.span.0) * k as Real / stations as Real;
                let e = self.station(t);
                row(e).map(|points| (points, self.tangent(e)))
            })
            .collect();
        for pair in rows.windows(2) {
            let (Some((a, tangent)), Some((b, _))) = (&pair[0], &pair[1]) else {
                continue;
            };
            for k in 0..a.len() - 1 {
                for corners in [[a[k], b[k], b[k + 1]], [a[k], b[k + 1], a[k + 1]]] {
                    let points = corners.map(|(p, _)| p);
                    let area = norm(cross(sub(points[1], points[0]), sub(points[2], points[0])));
                    if area <= 0.0 {
                        continue;
                    }
                    let at =
                        std::array::from_fn(|i| (points[0][i] + points[1][i] + points[2][i]) / 3.0);
                    let normal = unit(add(add(corners[0].1, corners[1].1), corners[2].1));
                    let shape = if self.fillet {
                        let curvature = if self.convex { 1.0 } else { -1.0 } / self.size;
                        std::array::from_fn(|i| {
                            std::array::from_fn(|j| {
                                curvature
                                    * (Real::from(i == j)
                                        - normal[i] * normal[j]
                                        - tangent[i] * tangent[j])
                            })
                        })
                    } else {
                        [[0.0; 3]; 3]
                    };
                    out.push(Facet {
                        corners: points,
                        at,
                        normal,
                        shape,
                    });
                }
            }
        }
        out
    }

    /// The cut moved by `map`, a similarity.
    pub fn mapped(&self, map: &Affine) -> EdgeCut {
        let factor = similarity(map).unwrap_or(1.0);
        let surfaces = self.surfaces.map(|surface| surface.mapped(map));
        let line = match self.line {
            Line::Straight { point, direction } => Line::Straight {
                point: map.apply(point),
                direction: unit(matrix_apply(&map.matrix, direction)),
            },
            Line::Circle {
                center,
                axis,
                radius,
            } => Line::Circle {
                center: map.apply(center),
                axis: unit(matrix_apply(&map.matrix, axis)),
                radius: radius * factor,
            },
        };
        let span = match self.line {
            Line::Straight { point, direction } => {
                let origin = map.apply(point);
                let along = |t: Real| {
                    let Line::Straight { direction: d, .. } = line else {
                        unreachable!("straight");
                    };
                    dot(sub(map.apply(add(point, scale(direction, t))), origin), d)
                };
                let (a, b) = (along(self.span.0), along(self.span.1));
                (a.min(b), a.max(b))
            }
            Line::Circle { .. } => self.span,
        };
        EdgeCut {
            surfaces,
            line,
            size: self.size * factor,
            hair: self.hair * factor,
            span,
            ..self.clone()
        }
    }
}

/// A bevel's points across it at a point of its edge, with their normals.
type Row = Vec<([Real; 3], [Real; 3])>;

/// The map's scale when it is a similarity: turns, mirrors and one scale
/// for all axes.
fn similarity(map: &Affine) -> Option<Real> {
    let m = &map.matrix;
    let columns: [[Real; 3]; 3] = std::array::from_fn(|j| std::array::from_fn(|i| m[i][j]));
    let size = norm(columns[0]);
    let fits = (0..3).all(|i| {
        (0..3).all(|j| {
            let expected = if i == j { size * size } else { 0.0 };
            (dot(columns[i], columns[j]) - expected).abs() <= 1e-9 * size * size
        })
    });
    (fits && size > 0.0).then_some(size)
}

fn map_normal(map: &Affine, n: [Real; 3]) -> [Real; 3] {
    match map.inverse() {
        Some(inverse) => {
            let m = &inverse.matrix;
            unit(std::array::from_fn(|i| {
                (0..3).map(|k| m[k][i] * n[k]).sum()
            }))
        }
        None => n,
    }
}

fn matrix_apply(m: &[[Real; 3]; 3], p: [Real; 3]) -> [Real; 3] {
    std::array::from_fn(|row| (0..3).map(|col| m[row][col] * p[col]).sum())
}

/// Between unit vectors `a` and `b`, `angle` apart, at `t` of the way.
fn slerp(a: [Real; 3], b: [Real; 3], angle: Real, t: Real) -> [Real; 3] {
    if angle.abs() < 1e-12 {
        return a;
    }
    let s = angle.sin();
    unit(add(
        scale(a, ((1.0 - t) * angle).sin() / s),
        scale(b, (t * angle).sin() / s),
    ))
}

fn perpendicular(axis: [Real; 3]) -> [Real; 3] {
    let other = if axis[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    unit(cross(axis, other))
}

fn add(a: [Real; 3], b: [Real; 3]) -> [Real; 3] {
    std::array::from_fn(|i| a[i] + b[i])
}

fn sub(a: [Real; 3], b: [Real; 3]) -> [Real; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn scale(a: [Real; 3], s: Real) -> [Real; 3] {
    a.map(|v| v * s)
}

fn dot(a: [Real; 3], b: [Real; 3]) -> Real {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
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
        scale(a, 1.0 / length)
    } else {
        a
    }
}

#[cfg(test)]
mod tests;

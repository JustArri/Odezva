//! Anchors: points the geometry gives. A shape names its own features (a
//! face's center, an edge's middle, a corner), so a name stays put when the
//! shape's fields change; a point anchored to one moves with the node's
//! transforms (see `book/src/project/geometry.md`, "Anchors").

use crate::{
    Real,
    data::{
        domain::Dimension,
        field::FieldSet,
        geometry::{Axis, Point, Region},
        node::{NodeId, NodeRef, some_or_null},
        object::{Shape, Vertex, profile_axes},
        shapes::Outline,
        stretches::{Layout, layout, repeated},
        transform::Affine,
    },
};
use serde::{Deserialize, Serialize};

/// The separator between the faces that meet at an edge or corner:
/// `x_max·z_max`.
pub const MEET: char = '·';

/// Where an element, excitation or output sits in the geometry tree.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placing {
    /// The node it belongs to, by id or path (stored by id): its points
    /// are in that node's frame, and it goes where the node goes, out of
    /// the model with it and deleted with its contents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<NodeRef>,
    /// Whether it spans the gap between the two flat faces its `position`
    /// and `end` anchor, from the middle of where they overlap on one to
    /// the other, rather than between those points.
    #[serde(default, skip_serializing_if = "is_false")]
    pub gap: bool,
    /// Whether it is in the model; a disabled one is left out, as a
    /// disabled node is, while its settings stay.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
    /// Free strings to find and switch it by, as a node's; a node's tags
    /// reach what sits in it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

impl Default for Placing {
    fn default() -> Self {
        Self {
            parent: None,
            gap: false,
            enabled: true,
            tags: Vec::new(),
        }
    }
}

fn yes() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_false(value: &bool) -> bool {
    !value
}

impl Placing {
    pub fn parent(&self) -> Option<NodeId> {
        match self.parent {
            Some(NodeRef::Id(id)) => Some(id),
            _ => None,
        }
    }

    /// Whether anything ties it to the geometry: a parent or a gap.
    pub fn is_placed(&self) -> bool {
        self.parent.is_some() || self.gap
    }
}

/// Changes to a [`Placing`]; absent fields are kept.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacingPatch {
    /// A node moves it into that node, `null` to the top.
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(nullable))]
    pub parent: Option<Option<NodeRef>>,
    pub gap: Option<bool>,
    pub enabled: Option<bool>,
    pub tags: Option<Vec<String>>,
}

impl PlacingPatch {
    pub fn is_empty(&self) -> bool {
        self.parent.is_none() && self.gap.is_none() && self.enabled.is_none() && self.tags.is_none()
    }

    /// `placing` with the patch applied.
    pub fn applied(&self, placing: &Placing) -> Placing {
        Placing {
            parent: match &self.parent {
                Some(parent) => parent.clone(),
                None => placing.parent.clone(),
            },
            gap: self.gap.unwrap_or(placing.gap),
            enabled: self.enabled.unwrap_or(placing.enabled),
            tags: self.tags.clone().unwrap_or_else(|| placing.tags.clone()),
        }
    }
}

/// A point or box an element, excitation or output gives, with its field
/// path and the axes it has once placed.
pub enum Spot<'a, F> {
    Point {
        path: String,
        point: &'a mut Point<F>,
        axes: Vec<Axis>,
    },
    Region {
        path: String,
        region: &'a mut Region<F>,
        axes: Vec<Axis>,
    },
}

impl<F> Spot<'_, F> {
    pub fn path(&self) -> &str {
        match self {
            Spot::Point { path, .. } | Spot::Region { path, .. } => path,
        }
    }

    /// Its points: one, or a box's two corners, each with its path.
    pub fn points(&mut self) -> Vec<(String, &mut Point<F>)> {
        match self {
            Spot::Point { path, point, .. } => vec![(path.clone(), &mut **point)],
            Spot::Region { path, region, .. } => {
                let Region { min, max } = &mut **region;
                vec![(format!("{path}.min"), min), (format!("{path}.max"), max)]
            }
        }
    }
}

/// A named point of a shape, in its own coordinates (meters in the model).
#[derive(Debug, Clone, PartialEq)]
pub struct Feature {
    pub name: String,
    pub point: [Real; 3],
    /// The direction out of it, its frame's w, a unit vector in the same
    /// coordinates; `None` where the node's z serves.
    pub normal: Option<[Real; 3]>,
    /// The flat face it is the center of, for gaps.
    pub face: Option<Flat>,
}

impl Feature {
    /// A feature with no direction of its own.
    pub fn at(name: impl Into<String>, point: [Real; 3]) -> Self {
        Feature {
            name: name.into(),
            point,
            normal: None,
            face: None,
        }
    }
}

/// A flat face: its corners in order around it, a segment's two ends in
/// 2D.
#[derive(Debug, Clone, PartialEq)]
pub struct Flat {
    pub corners: Vec<[Real; 3]>,
}

impl Flat {
    /// The face moved by `map`.
    pub fn mapped(&self, map: &Affine) -> Flat {
        Flat {
            corners: self.corners.iter().map(|&c| map.apply(c)).collect(),
        }
    }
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

fn middle(a: [Real; 3], b: [Real; 3]) -> [Real; 3] {
    std::array::from_fn(|i| (a[i] + b[i]) / 2.0)
}

fn mean(points: &[[Real; 3]]) -> [Real; 3] {
    let n = points.len().max(1) as Real;
    std::array::from_fn(|i| points.iter().map(|p| p[i]).sum::<Real>() / n)
}

/// The middle of the box around `points`.
fn bounds_middle(points: &[[Real; 3]]) -> [Real; 3] {
    std::array::from_fn(|i| {
        let low = points.iter().map(|p| p[i]).fold(Real::INFINITY, Real::min);
        let high = points
            .iter()
            .map(|p| p[i])
            .fold(Real::NEG_INFINITY, Real::max);
        (low + high) / 2.0
    })
}

fn face_name(axis: Axis, high: bool) -> String {
    format!("{}_{}", axis.name(), if high { "max" } else { "min" })
}

/// The features of an axis-aligned box over `axes`: its center, its faces,
/// and where two or three of them meet.
fn box_features(min: [Real; 3], max: [Real; 3], axes: &[Axis]) -> Vec<Feature> {
    let mut features = vec![Feature::at("center", middle(min, max))];
    // Every choice of min, max or neither per axis, but not all neither.
    let choices = 3usize.pow(axes.len() as u32);
    let mut found = Vec::new();
    for choice in 1..choices {
        let mut point = middle(min, max);
        let mut names = Vec::new();
        let mut fixed = Vec::new();
        let mut out = [0.0; 3];
        let mut rest = choice;
        for &axis in axes {
            let pick = rest % 3;
            rest /= 3;
            if pick == 0 {
                continue;
            }
            let high = pick == 2;
            let i = index(axis);
            point[i] = if high { max[i] } else { min[i] };
            out[i] = if high { 1.0 } else { -1.0 };
            names.push(face_name(axis, high));
            fixed.push(axis);
        }
        let face = (fixed.len() == 1 && axes.len() > 1).then(|| {
            let free: Vec<Axis> = axes.iter().copied().filter(|a| *a != fixed[0]).collect();
            let corner = |picks: &[bool]| {
                let mut c = point;
                for (axis, &high) in free.iter().zip(picks) {
                    let i = index(*axis);
                    c[i] = if high { max[i] } else { min[i] };
                }
                c
            };
            Flat {
                corners: match free.len() {
                    1 => vec![corner(&[false]), corner(&[true])],
                    _ => vec![
                        corner(&[false, false]),
                        corner(&[true, false]),
                        corner(&[true, true]),
                        corner(&[false, true]),
                    ],
                },
            }
        });
        found.push((
            names.len(),
            names.join(&MEET.to_string()),
            point,
            unit(out),
            face,
        ));
    }
    found.sort_by_key(|(count, ..)| *count);
    features.extend(
        found
            .into_iter()
            .map(|(_, name, point, normal, face)| Feature {
                name,
                point,
                normal,
                face,
            }),
    );
    features
}

/// The corners of a plane profile in its own two coordinates, if it has
/// straight sides: a polygon's points, a box's four corners.
fn profile_corners(profile: &Shape<Real>, [u, v]: [Axis; 2]) -> Option<Vec<[Real; 2]>> {
    let (u, v) = (index(u), index(v));
    match profile {
        Shape::Polygon { points, .. } => Some(
            points
                .iter()
                .map(|p| {
                    let p = [p.x, p.y, p.z].map(|c| c.unwrap_or(0.0));
                    [p[u], p[v]]
                })
                .collect(),
        ),
        Shape::Box { min, max, .. } => {
            let (a, b) = (xyz(min), xyz(max));
            Some(vec![[a[u], a[v]], [b[u], a[v]], [b[u], b[v]], [a[u], b[v]]])
        }
        _ => None,
    }
}

/// The unit normals out of a loop's sides, side k from corner k to k + 1.
fn outward_normals(corners: &[[Real; 2]]) -> Vec<[Real; 2]> {
    let n = corners.len();
    let area: Real = (0..n)
        .map(|k| {
            let (a, b) = (corners[k], corners[(k + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    let sign = if area >= 0.0 { 1.0 } else { -1.0 };
    (0..n)
        .map(|k| {
            let (a, b) = (corners[k], corners[(k + 1) % n]);
            let d = [b[0] - a[0], b[1] - a[1]];
            let length = d[0].hypot(d[1]).max(Real::MIN_POSITIVE);
            [sign * d[1] / length, -sign * d[0] / length]
        })
        .collect()
}

/// A polygon loop's corners and sides, their names after `prefix`: a
/// straight side is a flat face, an arc's middle is on the arc. Normals
/// point out of the solid: into the loop for a `hole`.
fn loop_features(points: &[Vertex<Real>], prefix: &str, hole: bool) -> Vec<Feature> {
    let corners: Vec<[Real; 3]> = points.iter().map(|v| xyz(&v.at().cloned())).collect();
    let n = corners.len();
    // An arc's middle runs along its chord, so the chord's normal is the
    // arc's there too.
    let sign = if hole { -1.0 } else { 1.0 };
    let normals: Vec<[Real; 3]> =
        outward_normals(&corners.iter().map(|c| [c[0], c[2]]).collect::<Vec<_>>())
            .into_iter()
            .map(|[x, z]| [sign * x, 0.0, sign * z])
            .collect();
    let mut features = Vec::new();
    for (k, &corner) in corners.iter().enumerate() {
        let next_index = (k + 1) % n;
        let next = corners[next_index];
        features.push(Feature {
            name: format!("{prefix}corner {k}"),
            point: corner,
            normal: unit(add(normals[(k + n - 1) % n], normals[k])),
            face: None,
        });
        let (point, face) = match &points[next_index].through {
            None => (
                middle(corner, next),
                Some(Flat {
                    corners: vec![corner, next],
                }),
            ),
            Some(through) => {
                let m = xyz(through);
                let on = crate::data::contours::arc_middle(
                    [corner[0], corner[2]],
                    [m[0], m[2]],
                    [next[0], next[2]],
                )
                .unwrap_or([m[0], m[2]]);
                ([on[0], 0.0, on[1]], None)
            }
        };
        features.push(Feature {
            name: format!("{prefix}side {k}"),
            point,
            normal: Some(normals[k]),
            face,
        });
    }
    features
}

/// A plane shape's center in its own two coordinates.
fn profile_center(profile: &Shape<Real>, plane: [Axis; 2]) -> [Real; 2] {
    match profile {
        Shape::Circle { center, .. }
        | Shape::Ellipse { center, .. }
        | Shape::Ring { center, .. } => {
            let c = xyz(center);
            [c[index(plane[0])], c[index(plane[1])]]
        }
        other => {
            let corners: Vec<[Real; 3]> = profile_corners(other, plane)
                .unwrap_or_default()
                .into_iter()
                .map(|[u, v]| [u, 0.0, v])
                .collect();
            let m = bounds_middle(&corners);
            [m[0], m[2]]
        }
    }
}

/// The named features of `shape`, in its own coordinates, in the axes of
/// `dimension`.
pub fn features(shape: &Shape<Real>, dimension: Dimension) -> Vec<Feature> {
    let center = |point: [Real; 3]| Feature::at("center", point);
    match shape {
        Shape::Box { min, max, .. } => box_features(xyz(min), xyz(max), dimension.axes()),
        Shape::Polygon { points, holes } => {
            let corners: Vec<[Real; 3]> = points.iter().map(|v| xyz(&v.at().cloned())).collect();
            let mut features = vec![center(bounds_middle(&corners))];
            features.extend(loop_features(points, "", false));
            for (h, hole) in holes.iter().enumerate() {
                features.extend(loop_features(hole, &format!("hole {h}{MEET}"), true));
            }
            features
        }
        Shape::Path { points, .. } => {
            let line: Vec<[Real; 3]> = points.iter().map(|v| xyz(&v.at().cloned())).collect();
            let last = line.len() - 1;
            let mut features = vec![
                center(bounds_middle(&line)),
                Feature {
                    normal: line.get(1).and_then(|&next| unit(sub(line[0], next))),
                    ..Feature::at("start", line[0])
                },
                Feature {
                    normal: last
                        .checked_sub(1)
                        .and_then(|before| unit(sub(line[last], line[before]))),
                    ..Feature::at("end", line[last])
                },
            ];
            for (k, &corner) in line.iter().enumerate() {
                features.push(Feature::at(format!("corner {k}"), corner));
            }
            features
        }
        Shape::Tube { points, .. } => {
            let corners: Vec<[Real; 3]> = points.iter().map(|v| xyz(&v.at().cloned())).collect();
            let mut features = vec![center(bounds_middle(&corners))];
            // As a wire's, so that what fed a wire feeds the tube.
            if let Ok(line) = crate::data::shapes::tube::tube_line(points) {
                let [(a, out_a), (b, out_b)] = line.ends();
                let (m, along) = line.middle();
                features.extend([
                    Feature {
                        normal: Some(out_a),
                        ..Feature::at("start", a)
                    },
                    Feature {
                        normal: Some(out_b),
                        ..Feature::at("end", b)
                    },
                    Feature {
                        normal: Some(along),
                        ..Feature::at("middle", m)
                    },
                ]);
            }
            features
        }
        Shape::Circle { center: c, .. }
        | Shape::Ellipse { center: c, .. }
        | Shape::Ring { center: c, .. }
        | Shape::Sphere { center: c, .. }
        | Shape::Ellipsoid { center: c, .. } => vec![center(xyz(c))],
        Shape::Torus { center: c, .. } => vec![center(xyz(c))],
        Shape::Loft {
            axis,
            sections,
            twist,
            origin,
        } => {
            let mut features = Vec::new();
            if let Ok(outline) = Outline::new(shape, Dimension::Three) {
                let bounds = outline.bounds();
                features.push(center(middle(xyz(&bounds.min), xyz(&bounds.max))));
            }
            // The first and the last profile's centers, the last turned
            // by the twist about the origin's line.
            let plane = profile_axes(*axis);
            let o = origin.as_ref().map_or([0.0; 2], |o| {
                plane.map(|a| o.get(a).copied().unwrap_or(0.0))
            });
            let lifted = |section: &crate::data::object::LoftSection<Real>, turn: Real| {
                let c = profile_center(&section.profile, plane);
                let (sin, cos) = turn.sin_cos();
                let d = [c[0] - o[0], c[1] - o[1]];
                let mut p = [0.0; 3];
                p[index(plane[0])] = o[0] + cos * d[0] - sin * d[1];
                p[index(plane[1])] = o[1] + sin * d[0] + cos * d[1];
                p[index(*axis)] = section.at;
                p
            };
            let along = |sign: Real| {
                let mut n = [0.0; 3];
                n[index(*axis)] = sign;
                n
            };
            if let (Some(first), Some(last)) = (sections.first(), sections.last()) {
                features.push(Feature {
                    normal: Some(along(-1.0)),
                    ..Feature::at("start", lifted(first, 0.0))
                });
                features.push(Feature {
                    normal: Some(along(1.0)),
                    ..Feature::at("end", lifted(last, twist.unwrap_or(0.0)))
                });
            }
            features
        }
        Shape::Revolve { origin, .. } => {
            let mut features = Vec::new();
            if let Ok(outline) = Outline::new(shape, Dimension::Three) {
                let bounds = outline.bounds();
                features.push(center(middle(xyz(&bounds.min), xyz(&bounds.max))));
            }
            features.push(Feature::at("origin", origin.as_ref().map_or([0.0; 3], xyz)));
            features
        }
        Shape::Cylinder { start, end, .. } | Shape::Cone { start, end, .. } => {
            let (a, b) = (xyz(start), xyz(end));
            vec![
                center(middle(a, b)),
                Feature {
                    normal: unit(sub(a, b)),
                    ..Feature::at("start", a)
                },
                Feature {
                    normal: unit(sub(b, a)),
                    ..Feature::at("end", b)
                },
            ]
        }
        Shape::Extrusion {
            axis,
            from,
            to,
            profile,
            taper,
        } => {
            // How far the sides have moved in at each end.
            let inset = |w: Real| (w - from) * taper.map_or(0.0, Real::tan);
            let [pa, pb] = profile_axes(*axis);
            let lift = |[u, v]: [Real; 2], w: Real| {
                let mut p = [0.0; 3];
                p[index(pa)] = u;
                p[index(pb)] = v;
                p[index(*axis)] = w;
                p
            };
            let mid = (from + to) / 2.0;
            let c = profile_center(profile, [pa, pb]);
            let corners = profile_corners(profile, [pa, pb]);
            // A corner where the sides have moved in by `d`.
            let moved = |corners: &[[Real; 2]], k: usize, d: Real| -> [Real; 2] {
                let n = corners.len();
                let p = corners[k];
                if d == 0.0 {
                    return p;
                }
                let normals = outward_normals(corners);
                let (a, b) = (normals[(k + n - 1) % n], normals[k]);
                let scale = 1.0 + a[0] * b[0] + a[1] * b[1];
                let miter = [(a[0] + b[0]) / scale, (a[1] + b[1]) / scale];
                [p[0] - d * miter[0], p[1] - d * miter[1]]
            };
            let cap = |w: Real| {
                corners.as_ref().map(|corners| Flat {
                    corners: (0..corners.len())
                        .map(|k| lift(moved(corners, k, inset(w)), w))
                        .collect(),
                })
            };
            // Out of the caps: back along the axis at `from`, on at `to`.
            let along = lift([0.0, 0.0], if to >= from { 1.0 } else { -1.0 });
            let back = along.map(|v| -v);
            let mut features = vec![
                center(lift(c, mid)),
                Feature {
                    name: "start".into(),
                    point: lift(c, *from),
                    normal: Some(back),
                    face: cap(*from),
                },
                Feature {
                    name: "end".into(),
                    point: lift(c, *to),
                    normal: Some(along),
                    face: cap(*to),
                },
            ];
            if let Some(corners) = &corners {
                let n = corners.len();
                let outward = outward_normals(corners);
                // A side's normal, tilted by the taper, out of the solid.
                let side_face = |k: usize| {
                    let next = (k + 1) % n;
                    let p = |w: Real| moved(corners, k, inset(w));
                    let q = |w: Real| moved(corners, next, inset(w));
                    Flat {
                        corners: vec![
                            lift(p(*from), *from),
                            lift(q(*from), *from),
                            lift(q(*to), *to),
                            lift(p(*to), *to),
                        ],
                    }
                };
                let side_normal = |k: usize| {
                    let hint = lift(outward[k], 0.0);
                    plane(&side_face(k)).map(|plane| {
                        if dot(plane.normal, hint) < 0.0 {
                            plane.normal.map(|v| -v)
                        } else {
                            plane.normal
                        }
                    })
                };
                let sides: Vec<[Real; 3]> = (0..n)
                    .map(|k| side_normal(k).unwrap_or_else(|| lift(outward[k], 0.0)))
                    .collect();
                for k in 0..n {
                    let next = (k + 1) % n;
                    let p = |w: Real| moved(corners, k, inset(w));
                    let q = |w: Real| moved(corners, next, inset(w));
                    let side = |w: Real| {
                        let (p, q) = (p(w), q(w));
                        [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0]
                    };
                    let before = sides[(k + n - 1) % n];
                    let mut add = |name: String, point, normal, face| {
                        features.push(Feature {
                            name,
                            point,
                            normal,
                            face,
                        })
                    };
                    add(
                        format!("side {k}"),
                        lift(side(mid), mid),
                        Some(sides[k]),
                        Some(side_face(k)),
                    );
                    add(
                        format!("corner {k}"),
                        lift(p(mid), mid),
                        unit(add_all(&[before, sides[k]])),
                        None,
                    );
                    for (end, w, cap) in [("start", *from, back), ("end", *to, along)] {
                        add(
                            format!("{end}{MEET}side {k}"),
                            lift(side(w), w),
                            unit(add_all(&[cap, sides[k]])),
                            None,
                        );
                        add(
                            format!("{end}{MEET}corner {k}"),
                            lift(p(w), w),
                            unit(add_all(&[cap, before, sides[k]])),
                            None,
                        );
                    }
                }
            }
            features
        }
    }
}

/// Whether `name` is a bounds anchor, which every node has: `center`, or
/// faces of the box around it joined by `·`, in any order.
pub fn is_bounds_name(name: &str, dimension: Dimension) -> bool {
    bounds_feature([0.0; 3], [0.0; 3], dimension, name).is_some()
}

/// The bounds anchors of the box from `low` to `high`.
pub fn bounds_features(low: [Real; 3], high: [Real; 3], dimension: Dimension) -> Vec<Feature> {
    box_features(low, high, dimension.axes())
}

/// Bounds anchor `name` of the box from `low` to `high`.
pub fn bounds_feature(
    low: [Real; 3],
    high: [Real; 3],
    dimension: Dimension,
    name: &str,
) -> Option<Feature> {
    let wanted = normalized(name);
    box_features(low, high, dimension.axes())
        .into_iter()
        .find(|feature| normalized(&feature.name) == wanted)
}

/// The feature of `shape` named `name`; the faces of an edge or corner may
/// come in any order.
pub fn feature(
    shape: &Shape<Real>,
    dimension: Dimension,
    name: &str,
    layout: Option<&Layout>,
) -> Option<Feature> {
    let wanted = normalized(name);
    named_features(shape, dimension, layout)
        .into_iter()
        .find(|feature| normalized(&feature.name) == wanted)
}

/// [`features`] of a shape whose stretches were sampled as `layout` says,
/// named by its list entries.
pub fn named_features(
    shape: &Shape<Real>,
    dimension: Dimension,
    layout: Option<&Layout>,
) -> Vec<Feature> {
    let features = features(shape, dimension);
    match layout {
        Some(layout) => crate::data::stretches::renumbered(features, layout),
        None => features,
    }
}

fn normalized(name: &str) -> Vec<String> {
    let mut parts: Vec<String> = name
        .split(MEET)
        .map(|part| part.trim().to_owned())
        .collect();
    parts.sort();
    parts
}

/// A wire's named points, in its own frame: `start`, `end`, `middle`
/// (halfway along its path, which runs along x, then y, then z from each
/// point to the next, or `straight`) and `points[k]`, entry k of its path
/// as stored, whose sample counts are `counts`: a stretch's first point,
/// and `points[k] end` its last.
pub fn wire_features(points: &[[Real; 3]], straight: bool, counts: &[usize]) -> Vec<Feature> {
    let feature = |name: String, point: [Real; 3], normal| Feature {
        name,
        point,
        normal,
        face: None,
    };
    // Each run with the point it starts from.
    let mut runs = Vec::new();
    for (p, pair) in points.windows(2).enumerate() {
        if straight {
            let length = (0..3)
                .map(|axis| (pair[1][axis] - pair[0][axis]).powi(2))
                .sum::<Real>()
                .sqrt();
            runs.push((p, pair[0], pair[1], length));
            continue;
        }
        let mut at = pair[0];
        for axis in 0..3 {
            let mut next = at;
            next[axis] = pair[1][axis];
            runs.push((p, at, next, (next[axis] - at[axis]).abs()));
            at = next;
        }
    }
    let direction = |&(_, from, to, length): &(usize, [Real; 3], [Real; 3], Real)| {
        (length > 0.0).then(|| unit(sub(to, from))).flatten()
    };
    // Along the wire at point `p`: its first run on, or its last run in.
    let along = |p: usize| {
        runs.iter()
            .filter(|run| run.0 == p)
            .find_map(direction)
            .or_else(|| {
                runs.iter()
                    .rev()
                    .filter(|run| run.0 < p)
                    .find_map(direction)
            })
    };
    let total: Real = runs.iter().map(|run| run.3).sum();
    let mut left = total / 2.0;
    let mut middle = (points.first().copied().unwrap_or_default(), None);
    for run in &runs {
        let &(_, from, to, length) = run;
        if length > 0.0 && left <= length {
            let t = left / length;
            middle = (
                std::array::from_fn(|i| from[i] + t * (to[i] - from[i])),
                direction(run),
            );
            break;
        }
        left -= length;
        middle = (to, direction(run).or(middle.1));
    }
    let last = points.len().saturating_sub(1);
    let mut features = vec![
        feature(
            "start".into(),
            points.first().copied().unwrap_or_default(),
            runs.iter().find_map(direction).map(|d| d.map(|v| -v)),
        ),
        feature(
            "end".into(),
            points.last().copied().unwrap_or_default(),
            runs.iter().rev().find_map(direction),
        ),
        feature("middle".into(), middle.0, middle.1),
    ];
    let mut start = 0;
    for (k, &count) in counts.iter().enumerate() {
        let Some(&first) = points.get(start) else {
            break;
        };
        features.push(feature(format!("points[{k}]"), first, along(start)));
        if count > 1
            && let Some(&end) = points.get(start + count - 1)
        {
            features.push(feature(
                format!("points[{k}] end"),
                end,
                along((start + count - 1).min(last)),
            ));
        }
        start += count;
    }
    features
}

/// Whether `name` names a point of a wire whose path's entries stand for
/// `counts` points; the error lists the names it has.
pub fn check_wire_name(counts: &[usize], name: &str) -> Result<(), String> {
    let total = counts.iter().sum();
    if wire_features(&vec![[0.0; 3]; total], false, counts)
        .iter()
        .any(|feature| feature.name == name.trim())
    {
        return Ok(());
    }
    let ends = if counts.iter().any(|&count| count > 1) {
        ", and `points[k] end` at the last point of stretch k"
    } else {
        ""
    };
    Err(format!(
        "a wire has no '{name}'; it has start, end, middle and points[0] to points[{}]{ends}",
        counts.len().saturating_sub(1)
    ))
}

/// Whether `name` could name a feature of a shape of this kind, whatever
/// its values; the error lists the names it has.
pub fn check_name<F: Clone>(
    shape: &Shape<F>,
    dimension: Dimension,
    name: &str,
) -> Result<(), String> {
    let layout = layout(shape);
    let zeros = repeated(shape.clone().map(&mut |_, _| 0.0));
    if feature(&zeros, dimension, name, layout.as_ref()).is_some() {
        return Ok(());
    }
    let names: Vec<String> = named_features(&zeros, dimension, layout.as_ref())
        .into_iter()
        .map(|feature| feature.name)
        .take(12)
        .collect();
    Err(format!(
        "a {} has no '{name}'; it has {}{}",
        shape.kind().name(),
        names.join(", "),
        if names.len() == 12 { ", …" } else { "" }
    ))
}

/// Whether `matrix` keeps every axis on an axis, as turns by multiples of
/// 90°, mirrors and scales do; `axes` are the axes that count.
pub fn keeps_axes(matrix: &[[Real; 3]; 3], axes: &[Axis]) -> bool {
    let scale = matrix
        .iter()
        .flatten()
        .fold(0.0, |high: Real, value| high.max(value.abs()));
    let small = |value: Real| value.abs() <= 1e-9 * scale;
    axes.iter().all(|&row| {
        axes.iter()
            .filter(|&&col| !small(matrix[index(row)][index(col)]))
            .count()
            == 1
    })
}

/// Whether `matrix` keeps `axis` to itself among `axes`: nothing along it
/// turns into another axis, nor the other way, so a face across it stays
/// across it.
pub fn keeps_axis(matrix: &[[Real; 3]; 3], axis: Axis, axes: &[Axis]) -> bool {
    let scale = matrix
        .iter()
        .flatten()
        .fold(0.0, |high: Real, value| high.max(value.abs()));
    let small = |value: Real| value.abs() <= 1e-9 * scale;
    let n = index(axis);
    axes.iter().filter(|&&other| other != axis).all(|&other| {
        let t = index(other);
        small(matrix[n][t]) && small(matrix[t][n])
    })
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

fn add(a: [Real; 3], b: [Real; 3]) -> [Real; 3] {
    std::array::from_fn(|i| a[i] + b[i])
}

fn add_all(vectors: &[[Real; 3]]) -> [Real; 3] {
    vectors.iter().fold([0.0; 3], |sum, &v| add(sum, v))
}

fn unit(a: [Real; 3]) -> Option<[Real; 3]> {
    let length = dot(a, a).sqrt();
    (length > 0.0 && length.is_finite()).then(|| a.map(|v| v / length))
}

/// A face's plane: a point on it, its tangents and its normal.
struct Plane {
    origin: [Real; 3],
    tangents: Vec<[Real; 3]>,
    normal: [Real; 3],
}

fn plane(face: &Flat) -> Option<Plane> {
    let origin = *face.corners.first()?;
    let u = unit(sub(*face.corners.get(1)?, origin))?;
    if face.corners.len() == 2 {
        // A side in the x–z plane: its normal lies in the plane too.
        return Some(Plane {
            origin,
            tangents: vec![u],
            normal: unit([u[2], 0.0, -u[0]])?,
        });
    }
    let normal = face.corners[2..]
        .iter()
        .find_map(|&c| unit(cross(u, sub(c, origin))))?;
    Some(Plane {
        origin,
        tangents: vec![u, cross(normal, u)],
        normal,
    })
}

/// An edge's two ends, in SI coordinates.
pub type Ends = ([Real; 3], [Real; 3]);

/// The ends of an edge across the gap between two flat faces that face
/// each other: the middle of where they overlap, on each face.
pub fn gap(first: &Flat, second: &Flat) -> Result<Ends, String> {
    let (Some(a), Some(b)) = (plane(first), plane(second)) else {
        return Err("a face has no area".into());
    };
    if dot(a.normal, b.normal).abs() < 1.0 - 1e-9 {
        return Err("the faces are not parallel".into());
    }
    let distance = dot(sub(b.origin, a.origin), a.normal);
    let size = first
        .corners
        .iter()
        .chain(&second.corners)
        .flatten()
        .fold(0.0, |high: Real, v| high.max(v.abs()));
    if distance.abs() <= 1e-9 * size.max(Real::MIN_POSITIVE) {
        return Err("the faces lie in one plane: there is no gap between them".into());
    }
    let mut middle = a.origin;
    for &t in &a.tangents {
        let range = |face: &Flat| {
            face.corners
                .iter()
                .map(|&c| dot(sub(c, a.origin), t))
                .fold((Real::INFINITY, Real::NEG_INFINITY), |(low, high), v| {
                    (low.min(v), high.max(v))
                })
        };
        let ((a0, a1), (b0, b1)) = (range(first), range(second));
        let (low, high) = (a0.max(b0), a1.min(b1));
        if low > high {
            return Err("the faces do not face each other: they do not overlap".into());
        }
        middle = std::array::from_fn(|i| middle[i] + t[i] * (low + high) / 2.0);
    }
    let end = std::array::from_fn(|i| middle[i] + a.normal[i] * distance);
    Ok((middle, end))
}

/// The axes u, v and w of a frame whose w is `normal` (the node's z when
/// `None`), right-handed: in 2D, u is x turned as z turns into w; else u
/// is x laid across w, or y when w runs along x.
pub fn frame_axes(normal: Option<[Real; 3]>, dimension: Dimension) -> [[Real; 3]; 3] {
    let w = normal.unwrap_or([0.0, 0.0, 1.0]);
    let u = match dimension {
        Dimension::Two => unit([w[2], 0.0, -w[0]]),
        _ => {
            let across = |a: [Real; 3]| {
                let d = dot(a, w);
                std::array::from_fn(|i| a[i] - d * w[i])
            };
            let x = across([1.0, 0.0, 0.0]);
            if dot(x, x) > 1e-12 {
                unit(x)
            } else {
                unit(across([0.0, 1.0, 0.0]))
            }
        }
    }
    .unwrap_or([1.0, 0.0, 0.0]);
    [u, cross(w, u), w]
}

/// The point at `offset` from `origin` along the frame's `axes`, then
/// mapped by `map`: offsets x, y and z run along u, v and w.
pub fn place(
    map: &Affine,
    origin: [Real; 3],
    axes: &[[Real; 3]; 3],
    offset: [Real; 3],
) -> [Real; 3] {
    map.apply(std::array::from_fn(|i| {
        origin[i] + (0..3).map(|a| axes[a][i] * offset[a]).sum::<Real>()
    }))
}

/// A direction out of a surface, moved by `map`: by the inverse transpose
/// of its matrix, as normals move, then made unit again.
pub fn mapped_normal(map: &Affine, normal: [Real; 3]) -> Option<[Real; 3]> {
    let inverse = map.inverse()?.matrix;
    unit(std::array::from_fn(|i| {
        (0..3).map(|j| inverse[j][i] * normal[j]).sum::<Real>()
    }))
}

/// The centroid of a face, for messages and tests.
pub fn face_center(face: &Flat) -> [Real; 3] {
    mean(&face.corners)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: Real, y: Option<Real>, z: Real) -> Point<Real> {
        Point::new(Some(x), y, Some(z))
    }

    #[test]
    fn a_straight_wires_middle_lies_halfway_along_its_pieces() {
        let points = [[0.0, 0.0, 0.0], [3.0, 4.0, 0.0], [3.0, 4.0, 10.0]];
        let middle = |straight| {
            wire_features(&points, straight, &[1; 3])
                .into_iter()
                .find(|f| f.name == "middle")
                .map(|f| f.point)
        };
        // 15 long straight, 17 along the axes.
        assert_eq!(middle(true), Some([3.0, 4.0, 2.5]));
        assert_eq!(middle(false), Some([3.0, 4.0, 1.5]));
    }

    #[test]
    fn a_wire_keeps_its_meaning_without_the_flag() {
        let kind: crate::data::node::NodeKind<String> = serde_json::from_str(
            r#"{"kind":"wire","material":1,"radius":"0.5","path":[{"x":"0","y":"0","z":"0"},{"x":"1","y":"1","z":"1"}]}"#,
        )
        .unwrap();
        let crate::data::node::NodeKind::Wire { straight, .. } = &kind else {
            panic!("a wire");
        };
        assert!(!straight);
        assert!(!serde_json::to_string(&kind).unwrap().contains("straight"));
    }

    #[test]
    fn a_box_names_its_faces_edges_and_corners_in_any_order() {
        let shape = Shape::Box {
            min: Point::new(Some(0.0), Some(0.0), Some(0.0)),
            max: Point::new(Some(2.0), Some(4.0), Some(6.0)),
            bevels: Vec::new(),
        };
        let at = |name| feature(&shape, Dimension::Three, name, None).map(|f| f.point);
        assert_eq!(at("center"), Some([1.0, 2.0, 3.0]));
        assert_eq!(at("x_max"), Some([2.0, 2.0, 3.0]));
        assert_eq!(at("x_max·z_min"), Some([2.0, 2.0, 0.0]));
        assert_eq!(at("z_min·x_max"), Some([2.0, 2.0, 0.0]));
        assert_eq!(at("x_min·y_max·z_max"), Some([0.0, 4.0, 6.0]));
        assert_eq!(at("x_max·x_min"), None);
        let face = feature(&shape, Dimension::Three, "y_min", None)
            .unwrap()
            .face
            .unwrap();
        assert_eq!(face.corners.len(), 4);
        assert_eq!(face_center(&face), [1.0, 0.0, 3.0]);
        assert_eq!(features(&shape, Dimension::Three).len(), 1 + 6 + 12 + 8);

        let rectangle = Shape::Box {
            min: p(0.0, None, 0.0),
            max: p(2.0, None, 6.0),
            bevels: Vec::new(),
        };
        let names: Vec<_> = features(&rectangle, Dimension::Two)
            .into_iter()
            .map(|f| f.name)
            .collect();
        assert_eq!(names.len(), 1 + 4 + 4);
        assert!(!names.iter().any(|name| name.contains('y')));
        assert!(check_name(&rectangle, Dimension::Two, "y_max").is_err());
    }

    #[test]
    fn polygons_and_extrusions_name_sides_and_corners_by_index() {
        let triangle = Shape::polygon(vec![
            p(0.0, None, 0.0),
            p(4.0, None, 0.0),
            p(0.0, None, 2.0),
        ]);
        let at =
            |shape: &Shape<Real>, name| feature(shape, Dimension::Two, name, None).unwrap().point;
        assert_eq!(at(&triangle, "corner 1"), [4.0, 0.0, 0.0]);
        assert_eq!(at(&triangle, "side 1"), [2.0, 0.0, 1.0]);
        assert!(check_name(&triangle, Dimension::Two, "side 3").is_err());

        let prism = Shape::Extrusion {
            axis: Axis::Y,
            from: 1.0,
            to: 3.0,
            profile: Box::new(triangle),
            taper: None,
        };
        let at3 = |name| feature(&prism, Dimension::Three, name, None).unwrap().point;
        assert_eq!(at3("start"), [2.0, 1.0, 1.0]);
        assert_eq!(at3("side 0"), [2.0, 2.0, 0.0]);
        assert_eq!(at3("end·corner 1"), [4.0, 3.0, 0.0]);
    }

    #[test]
    fn a_gap_runs_between_the_middle_of_where_two_faces_overlap() {
        // Two plates, one above the other, overlapping from x = 2 to 4.
        let lower = Flat {
            corners: vec![[0.0, 0.0, 1.0], [4.0, 0.0, 1.0]],
        };
        let upper = Flat {
            corners: vec![[6.0, 0.0, 3.0], [2.0, 0.0, 3.0]],
        };
        assert_eq!(gap(&lower, &upper), Ok(([3.0, 0.0, 1.0], [3.0, 0.0, 3.0])));
        assert_eq!(gap(&upper, &lower), Ok(([3.0, 0.0, 3.0], [3.0, 0.0, 1.0])));

        let apart = Flat {
            corners: vec![[5.0, 0.0, 3.0], [6.0, 0.0, 3.0]],
        };
        assert!(gap(&lower, &apart).unwrap_err().contains("overlap"));
        let across = Flat {
            corners: vec![[5.0, 0.0, 0.0], [5.0, 0.0, 3.0]],
        };
        assert!(gap(&lower, &across).unwrap_err().contains("parallel"));

        // Rectangles in 3D.
        let floor = Flat {
            corners: vec![
                [0.0, 0.0, 0.0],
                [2.0, 0.0, 0.0],
                [2.0, 2.0, 0.0],
                [0.0, 2.0, 0.0],
            ],
        };
        let roof = Flat {
            corners: vec![
                [1.0, 1.0, 5.0],
                [3.0, 1.0, 5.0],
                [3.0, 3.0, 5.0],
                [1.0, 3.0, 5.0],
            ],
        };
        assert_eq!(gap(&floor, &roof), Ok(([1.5, 1.5, 0.0], [1.5, 1.5, 5.0])));
    }

    #[test]
    fn only_turns_by_right_angles_keep_axes() {
        let quarter = [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]];
        let mirror = [[-2.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let (s, c) = (0.5, 0.75f64.sqrt());
        let tilted = [[c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c]];
        let xz = [Axis::X, Axis::Z];
        assert!(keeps_axes(&quarter, &xz));
        assert!(keeps_axes(&mirror, &Axis::ALL));
        assert!(!keeps_axes(&tilted, &xz));
        assert!(keeps_axes(&tilted, &[Axis::Y]));
        assert!(keeps_axis(&tilted, Axis::Y, &Axis::ALL));
        assert!(!keeps_axis(&tilted, Axis::X, &Axis::ALL));
        assert!(keeps_axis(&quarter, Axis::Y, &Axis::ALL));
    }
}

//! Stretches: point-list entries whose coordinates are formulas in `$u`,
//! sampled into points when the model is built. Anchor features keep
//! counting list entries, so adding samples never moves an anchor.

use crate::{
    data::{
        anchors::Feature,
        field::{ExprField, ExprInfo, FieldSet, field_values_at},
        node::NodeKind,
        object::{Shape, Stretch, Vertex},
    },
    expressions::{
        CopyIndex, Real,
        engine::{Engine, ExpressionValue},
    },
};

/// `values`, a shape's values for one copy, with each stretch of `stored`,
/// the same shape as stored, replaced by its samples.
pub fn sampled(
    stored: &Shape<ExprField>,
    values: Shape<ExpressionValue>,
    engine: &Engine,
    length: Real,
    copy: CopyIndex,
) -> Shape<ExpressionValue> {
    let list = |stored: &[Vertex<ExprField>], values: Vec<Vertex<ExpressionValue>>| {
        sampled_list(stored, values, engine, length, copy)
    };
    match (stored, values) {
        (
            Shape::Polygon {
                points: stored_points,
                holes: stored_holes,
            },
            Shape::Polygon { points, holes },
        ) => Shape::Polygon {
            points: list(stored_points, points),
            holes: stored_holes
                .iter()
                .zip(holes)
                .map(|(stored, values)| list(stored, values))
                .collect(),
        },
        (
            Shape::Path {
                points: stored_points,
                ..
            },
            Shape::Path {
                points,
                width,
                ends,
            },
        ) => Shape::Path {
            points: list(stored_points, points),
            width,
            ends,
        },
        (
            Shape::Tube {
                points: stored_points,
                ..
            },
            Shape::Tube {
                points,
                radius,
                ends,
            },
        ) => Shape::Tube {
            points: list(stored_points, points),
            radius,
            ends,
        },
        (_, values) => values,
    }
}

/// [`sampled`] for the points a node kind holds: an object's shape, a
/// sheet's profile, a wire's path.
pub fn sampled_kind(
    stored: &NodeKind<ExprField>,
    values: NodeKind<ExpressionValue>,
    engine: &Engine,
    length: Real,
    copy: CopyIndex,
) -> NodeKind<ExpressionValue> {
    match (stored, values) {
        (NodeKind::Object { shape: stored, .. }, NodeKind::Object { shape, material }) => {
            NodeKind::Object {
                shape: sampled(stored, shape, engine, length, copy),
                material,
            }
        }
        (
            NodeKind::Sheet {
                profile: stored, ..
            },
            NodeKind::Sheet {
                axis,
                at,
                material,
                profile,
                thickness,
            },
        ) => NodeKind::Sheet {
            axis,
            at,
            material,
            profile: sampled(stored, profile, engine, length, copy),
            thickness,
        },
        (
            NodeKind::Wire { path: stored, .. },
            NodeKind::Wire {
                material,
                path,
                radius,
                straight,
            },
        ) => NodeKind::Wire {
            material,
            path: sampled_list(stored, path, engine, length, copy),
            radius,
            straight,
        },
        (_, values) => values,
    }
}

fn sampled_list(
    stored: &[Vertex<ExprField>],
    values: Vec<Vertex<ExpressionValue>>,
    engine: &Engine,
    length: Real,
    copy: CopyIndex,
) -> Vec<Vertex<ExpressionValue>> {
    if stored.iter().all(|vertex| vertex.u.is_none()) {
        return values;
    }
    let mut points = Vec::new();
    for (stored, value) in stored.iter().zip(values) {
        let (Some(stretch), Some(range)) = (&stored.u, &value.u) else {
            points.push(value);
            continue;
        };
        // A range without a value keeps the entry, whose field reports it.
        let bound = |given: &Option<ExpressionValue>, absent: Real| match given {
            None => Some(absent),
            Some(ExpressionValue::Value { value }) => Some(*value),
            Some(_) => None,
        };
        let (Some(from), Some(to)) = (bound(&range.from, 0.0), bound(&range.to, 1.0)) else {
            points.push(value);
            continue;
        };
        let segments = stretch.segments();
        let at = |field: &Option<ExprField>, u: Real| {
            field.map(|field| {
                engine
                    .value_at_u(field.expression_id(), copy, u)
                    .expect("field expression disappeared")
                    .scaled(length)
            })
        };
        for step in 0..=segments {
            let u = from + (to - from) * Real::from(step) / Real::from(segments);
            points.push(Vertex {
                x: at(&stored.x, u),
                y: at(&stored.y, u),
                z: at(&stored.z, u),
                through: None,
                fillet: None,
                chamfer: None,
                u: None,
            });
        }
    }
    points
}

/// The shape or profile of a node kind with its stretches sampled, in
/// project units, values only (no expressions), for clients to draw; `None`
/// without stretches.
pub fn sampled_info(
    kind: &NodeKind<ExprField>,
    engine: &Engine,
    copy: CopyIndex,
) -> Option<Shape<ExprInfo>> {
    let stored = match kind {
        NodeKind::Object { shape, .. } => shape,
        NodeKind::Sheet { profile, .. } => profile,
        _ => return None,
    };
    layout(stored)?;
    let values = field_values_at(stored, engine, |_| 1.0, copy);
    let shape = sampled(stored, values, engine, 1.0, copy);
    Some(shape.map(&mut |_, value| ExprInfo {
        expression: String::new(),
        value,
    }))
}

/// A wire's path with its stretches sampled, as [`sampled_info`] gives a
/// shape's; `None` for other nodes and paths without stretches.
pub fn sampled_path_info(
    kind: &NodeKind<ExprField>,
    engine: &Engine,
    copy: CopyIndex,
) -> Option<Vec<Vertex<ExprInfo>>> {
    let NodeKind::Wire { path, .. } = kind else {
        return None;
    };
    if path.iter().all(|vertex| vertex.u.is_none()) {
        return None;
    }
    let NodeKind::Wire { path: values, .. } = sampled_kind(
        kind,
        field_values_at(kind, engine, |_| 1.0, copy),
        engine,
        1.0,
        copy,
    ) else {
        unreachable!("a wire");
    };
    Some(
        values
            .into_iter()
            .map(|vertex| {
                vertex.map(&mut |_, value| ExprInfo {
                    expression: String::new(),
                    value,
                })
            })
            .collect(),
    )
}

/// `shape` with each stretch as many copies of its entry, without its
/// range, as it has samples: the shape's points where its values do not
/// matter, as in checking a feature's name.
pub fn repeated(shape: Shape<Real>) -> Shape<Real> {
    let list = |points: Vec<Vertex<Real>>| -> Vec<Vertex<Real>> {
        points
            .into_iter()
            .flat_map(|vertex| {
                let count = vertex.u.as_ref().map_or(1, samples);
                std::iter::repeat_n(Vertex { u: None, ..vertex }, count)
            })
            .collect()
    };
    match shape {
        Shape::Polygon { points, holes } => Shape::Polygon {
            points: list(points),
            holes: holes.into_iter().map(list).collect(),
        },
        Shape::Path {
            points,
            width,
            ends,
        } => Shape::Path {
            points: list(points),
            width,
            ends,
        },
        Shape::Tube {
            points,
            radius,
            ends,
        } => Shape::Tube {
            points: list(points),
            radius,
            ends,
        },
        other => other,
    }
}

/// How many points each entry of a polygon's outline and holes, or of a
/// path, stands for: 1, or a stretch's samples. `None` without stretches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub outline: Vec<usize>,
    pub holes: Vec<Vec<usize>>,
}

/// The [`Layout`] of a shape as stored.
pub fn layout<F>(shape: &Shape<F>) -> Option<Layout> {
    let has = |points: &[Vertex<F>]| points.iter().any(|vertex| vertex.u.is_some());
    match shape {
        Shape::Polygon { points, holes } if has(points) || holes.iter().any(|h| has(h)) => {
            Some(Layout {
                outline: counts(points),
                holes: holes.iter().map(|hole| counts(hole)).collect(),
            })
        }
        Shape::Path { points, .. } | Shape::Tube { points, .. } if has(points) => Some(Layout {
            outline: counts(points),
            holes: Vec::new(),
        }),
        _ => None,
    }
}

/// How many points each entry of `points` stands for.
pub fn counts<F>(points: &[Vertex<F>]) -> Vec<usize> {
    points.iter().map(Vertex::samples).collect()
}

fn samples<F>(stretch: &Stretch<F>) -> usize {
    stretch.segments() as usize + 1
}

/// `features` of a sampled shape, named by list entries: a corner is an
/// entry's first point, a stretch adds `corner k end` at its last, a side
/// runs from an entry's last point to the next entry; the corners and
/// sides inside a stretch go.
pub fn renumbered(features: Vec<Feature>, layout: &Layout) -> Vec<Feature> {
    features
        .into_iter()
        .filter_map(|feature| {
            let name = renamed(&feature.name, layout)?;
            Some(Feature { name, ..feature })
        })
        .collect()
}

fn renamed(name: &str, layout: &Layout) -> Option<String> {
    let mut tokens: Vec<String> = name.split('·').map(str::to_owned).collect();
    let hole = tokens.iter().find_map(|token| {
        token
            .strip_prefix("hole ")
            .and_then(|h| h.parse::<usize>().ok())
    });
    let counts = match hole {
        Some(h) => layout.holes.get(h)?,
        None => &layout.outline,
    };
    for token in tokens.iter_mut() {
        let (kind, index) = match token.split_once(' ') {
            Some((kind @ ("corner" | "side"), index)) => (kind, index.parse::<usize>().ok()?),
            _ => continue,
        };
        let (entry, place, count) = locate(counts, index)?;
        *token = match (kind, place) {
            ("corner", 0) => format!("corner {entry}"),
            ("corner", place) if place + 1 == count => format!("corner {entry} end"),
            ("side", place) if place + 1 == count => format!("side {entry}"),
            _ => return None,
        };
    }
    Some(tokens.join("·"))
}

/// The entry sample `index` belongs to, its place in it and the entry's
/// count.
fn locate(counts: &[usize], index: usize) -> Option<(usize, usize, usize)> {
    let mut start = 0;
    for (entry, &count) in counts.iter().enumerate() {
        if index < start + count {
            return Some((entry, index - start, count));
        }
        start += count;
    }
    None
}

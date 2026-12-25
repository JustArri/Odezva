//! Plane outlines made of straight and circular pieces: polygons whose
//! edges may be arcs and whose corners may be rounded or cut, their holes,
//! and traces of a width along such lines
//! ([design](../../../book/src/design/geometry-tree.md#shapes)).
//!
//! Everything here is in a shape's own (x, z), before its transform.

use crate::{
    Real,
    data::object::{PathEnds, Vertex},
};
use std::{
    f64::consts::{PI, TAU},
    fmt,
    ops::Deref,
    sync::{Arc, OnceLock},
};

/// A piece of a loop or a line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Piece {
    Line {
        a: [Real; 2],
        b: [Real; 2],
    },
    /// The points `center + radius·(cos t, sin t)` for t from `start` over
    /// `sweep`, counterclockwise when positive; below a full turn.
    Arc {
        center: [Real; 2],
        radius: Real,
        start: Real,
        sweep: Real,
    },
}

fn sub(a: [Real; 2], b: [Real; 2]) -> [Real; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn length(a: [Real; 2]) -> Real {
    a[0].hypot(a[1])
}

fn at_angle(center: [Real; 2], radius: Real, t: Real) -> [Real; 2] {
    [center[0] + radius * t.cos(), center[1] + radius * t.sin()]
}

impl Piece {
    pub fn start(&self) -> [Real; 2] {
        match *self {
            Piece::Line { a, .. } => a,
            Piece::Arc {
                center,
                radius,
                start,
                ..
            } => at_angle(center, radius, start),
        }
    }

    pub fn end(&self) -> [Real; 2] {
        match *self {
            Piece::Line { b, .. } => b,
            Piece::Arc {
                center,
                radius,
                start,
                sweep,
            } => at_angle(center, radius, start + sweep),
        }
    }

    /// The point halfway along it.
    pub fn middle(&self) -> [Real; 2] {
        match *self {
            Piece::Line { a, b } => [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0],
            Piece::Arc {
                center,
                radius,
                start,
                sweep,
            } => at_angle(center, radius, start + sweep / 2.0),
        }
    }

    /// Whether the angle `t` lies on the arc, from its start along its
    /// sweep.
    fn holds_angle(start: Real, sweep: Real, t: Real) -> bool {
        let along = if sweep >= 0.0 {
            (t - start).rem_euclid(TAU)
        } else {
            (start - t).rem_euclid(TAU)
        };
        along <= sweep.abs() + 1e-12
    }

    /// The nearest point of the piece to `q`, and where along it that is:
    /// -1 before its start, 1 past its end, 0 between.
    fn nearest(&self, q: [Real; 2]) -> ([Real; 2], i8) {
        match *self {
            Piece::Line { a, b } => {
                let d = sub(b, a);
                let dd = d[0] * d[0] + d[1] * d[1];
                let t = if dd > 0.0 {
                    ((q[0] - a[0]) * d[0] + (q[1] - a[1]) * d[1]) / dd
                } else {
                    0.0
                };
                if t < 0.0 {
                    (a, -1)
                } else if t > 1.0 {
                    (b, 1)
                } else {
                    ([a[0] + t * d[0], a[1] + t * d[1]], 0)
                }
            }
            Piece::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                let w = sub(q, center);
                let t = w[1].atan2(w[0]);
                if length(w) > 0.0 && Self::holds_angle(start, sweep, t) {
                    return (at_angle(center, radius, t), 0);
                }
                let (first, last) = (self.start(), self.end());
                if length(sub(q, first)) <= length(sub(q, last)) {
                    (first, -1)
                } else {
                    (last, 1)
                }
            }
        }
    }

    /// The distance from `q` to the piece.
    pub fn distance(&self, q: [Real; 2]) -> Real {
        length(sub(q, self.nearest(q).0))
    }

    /// The first and last points [`Self::cross`] takes, bit for bit.
    fn crossing_ends(&self) -> [[Real; 2]; 2] {
        match *self {
            Piece::Line { a, b } => [a, b],
            Piece::Arc {
                center,
                radius,
                start,
                sweep,
            } => [
                at_angle(center, radius, start + sweep * 0.0),
                at_angle(center, radius, start + sweep * 1.0),
            ],
        }
    }

    /// Flips `inside` for each crossing of the ray from `q` towards +x,
    /// each point of the piece taken with the half-open rule on z so that
    /// joints count once.
    fn cross(&self, q: [Real; 2], inside: &mut bool) {
        let mut line = |a: [Real; 2], b: [Real; 2]| {
            if (a[1] > q[1]) != (b[1] > q[1]) {
                let x = a[0] + (q[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
                if q[0] < x {
                    *inside = !*inside;
                }
            }
        };
        match *self {
            Piece::Line { a, b } => line(a, b),
            Piece::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                // Split where z turns, at the top and bottom, so each part
                // is monotone in z and crosses the ray at most once.
                let mut cuts = [0.0, 1.0, 1.0, 1.0];
                let mut count = 2;
                for turn in [PI / 2.0, 3.0 * PI / 2.0] {
                    let along = if sweep >= 0.0 {
                        (turn - start).rem_euclid(TAU)
                    } else {
                        (start - turn).rem_euclid(TAU)
                    };
                    if along > 0.0 && along < sweep.abs() {
                        cuts[count] = along / sweep.abs();
                        count += 1;
                    }
                }
                let cuts = &mut cuts[..count];
                cuts.sort_by(Real::total_cmp);
                for pair in cuts.windows(2) {
                    let (t0, t1) = (start + sweep * pair[0], start + sweep * pair[1]);
                    let (a, b) = (at_angle(center, radius, t0), at_angle(center, radius, t1));
                    if (a[1] > q[1]) != (b[1] > q[1]) {
                        // The crossing on this monotone part: its x from the
                        // circle, on the part's side of the center.
                        let dz = (q[1] - center[1]).clamp(-radius, radius);
                        let dx = (radius * radius - dz * dz).max(0.0).sqrt();
                        let middle = at_angle(center, radius, (t0 + t1) / 2.0);
                        let x = if middle[0] >= center[0] {
                            center[0] + dx
                        } else {
                            center[0] - dx
                        };
                        if q[0] < x {
                            *inside = !*inside;
                        }
                    }
                }
            }
        }
    }

    /// Points along it, at least `least` pieces for an arc, for checks and
    /// drawing.
    pub fn polyline(&self, least: usize) -> Vec<[Real; 2]> {
        match *self {
            Piece::Line { a, b } => vec![a, b],
            Piece::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                let n = least.max((sweep.abs() / TAU * 64.0).ceil() as usize);
                (0..=n)
                    .map(|k| at_angle(center, radius, start + sweep * k as Real / n as Real))
                    .collect()
            }
        }
    }

    /// The points where the piece reaches furthest along the direction
    /// `row` (a row of a transform), for bounds: its ends, and an arc's
    /// extremes on it.
    pub fn extremes(&self, row: [Real; 2]) -> Vec<[Real; 2]> {
        let mut points = vec![self.start(), self.end()];
        if let Piece::Arc {
            center,
            radius,
            start,
            sweep,
        } = *self
        {
            let peak = row[1].atan2(row[0]);
            for t in [peak, peak + PI] {
                if Self::holds_angle(start, sweep, t) {
                    points.push(at_angle(center, radius, t));
                }
            }
        }
        points
    }
}

/// Whether the loops hold `q`: even–odd over all of them.
pub fn loops_contain(loops: &[Vec<Piece>], q: [Real; 2], tolerance: Real) -> bool {
    let mut inside = false;
    for piece in loops.iter().flatten() {
        if piece.distance(q) <= tolerance {
            return true;
        }
        piece.cross(q, &mut inside);
    }
    inside
}

/// A contour's loops, with an index over their pieces built on first use,
/// so that a point test on a large outline, such as a pour cut around
/// many vias, reads only the pieces near the point's row.
#[derive(Clone)]
pub struct Loops {
    loops: Vec<Vec<Piece>>,
    index: Arc<OnceLock<Rows>>,
}

impl From<Vec<Vec<Piece>>> for Loops {
    fn from(loops: Vec<Vec<Piece>>) -> Self {
        Loops {
            loops,
            index: Arc::default(),
        }
    }
}

impl Deref for Loops {
    type Target = Vec<Vec<Piece>>;

    fn deref(&self) -> &Self::Target {
        &self.loops
    }
}

impl PartialEq for Loops {
    fn eq(&self, other: &Self) -> bool {
        self.loops == other.loops
    }
}

impl fmt::Debug for Loops {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.loops.fmt(f)
    }
}

/// The pieces of loops in rows across z, for point tests: each row lists
/// the pieces whose box, grown a little, reaches into it.
///
/// The ray of a point crosses a loop wholly right of it once for each time
/// the loop's points go from one side of the point's z to the other, so
/// such a loop flips the point's inside only by its ends that no other end
/// matches: a closed loop, none.
struct Rows {
    tolerance: Real,
    low: Real,
    height: Real,
    rows: Vec<Row>,
}

#[derive(Clone, Default)]
struct Row {
    /// Pieces with their boxes and the left of their loop's box, in the
    /// order of that.
    pieces: Vec<(Piece, [Real; 4], Real)>,
    /// The left of each loop's box whose ends do not all match, with the z
    /// of the ends that do not.
    loose: Vec<(Real, Vec<Real>)>,
}

impl Rows {
    fn new(loops: &[Vec<Piece>]) -> Self {
        // The largest coordinate of the pieces' ends, for tolerances.
        let size = loops
            .iter()
            .flatten()
            .flat_map(|piece| [piece.start(), piece.end()])
            .flat_map(|p| p.map(Real::abs))
            .fold(Real::MIN_POSITIVE, Real::max);
        let tolerance = 1e-12 * size;
        // Wide enough that a point farther from a piece's box is farther
        // than `tolerance` from the piece, and left of all its crossings,
        // whatever the rounding.
        let pad = 2.0 * tolerance + 1e-9 * size;
        let boxed = |piece: &Piece| {
            let mut b = [
                Real::INFINITY,
                Real::INFINITY,
                Real::NEG_INFINITY,
                Real::NEG_INFINITY,
            ];
            for p in piece
                .extremes([1.0, 0.0])
                .into_iter()
                .chain(piece.extremes([0.0, 1.0]))
            {
                b = [
                    b[0].min(p[0]),
                    b[1].min(p[1]),
                    b[2].max(p[0]),
                    b[3].max(p[1]),
                ];
            }
            [b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad]
        };
        let boxes: Vec<Vec<[Real; 4]>> = loops
            .iter()
            .map(|pieces| pieces.iter().map(boxed).collect())
            .collect();
        let all = boxes.iter().flatten();
        let low = all.clone().map(|b| b[1]).fold(Real::INFINITY, Real::min);
        let high = all
            .clone()
            .map(|b| b[3])
            .fold(Real::NEG_INFINITY, Real::max);
        let count = all.count();
        if count == 0 {
            return Rows {
                tolerance,
                low,
                height: 1.0,
                rows: Vec::new(),
            };
        }
        let count = count.min(4096);
        let height = ((high - low) / count as Real).max(Real::MIN_POSITIVE);
        let rows_of = |b: &[Real; 4]| {
            Self::row(low, height, count, b[1])..=Self::row(low, height, count, b[3])
        };
        let mut rows = vec![Row::default(); count];
        for (pieces, boxes) in loops.iter().zip(&boxes) {
            let left = boxes.iter().map(|b| b[0]).fold(Real::INFINITY, Real::min);
            for (piece, b) in pieces.iter().zip(boxes) {
                for row in &mut rows[rows_of(b)] {
                    row.pieces.push((*piece, *b, left));
                }
            }
            let mut ends: Vec<Real> = pieces
                .iter()
                .flat_map(|piece| piece.crossing_ends().map(|p| p[1]))
                .collect();
            ends.sort_by(Real::total_cmp);
            let mut unmatched = Vec::new();
            for z in ends {
                if unmatched
                    .last()
                    .is_some_and(|&last: &Real| last.to_bits() == z.to_bits())
                {
                    unmatched.pop();
                } else {
                    unmatched.push(z);
                }
            }
            if !unmatched.is_empty() {
                let b = [
                    left,
                    boxes.iter().map(|b| b[1]).fold(Real::INFINITY, Real::min),
                    Real::INFINITY,
                    boxes
                        .iter()
                        .map(|b| b[3])
                        .fold(Real::NEG_INFINITY, Real::max),
                ];
                for row in &mut rows[rows_of(&b)] {
                    row.loose.push((left, unmatched.clone()));
                }
            }
        }
        for row in &mut rows {
            row.pieces.sort_by(|a, b| a.2.total_cmp(&b.2));
        }
        Rows {
            tolerance,
            low,
            height,
            rows,
        }
    }

    /// The row z falls in; monotone in z, so a box's rows hold every z in it.
    fn row(low: Real, height: Real, count: usize, z: Real) -> usize {
        (((z - low) / height).max(0.0) as usize).min(count - 1)
    }
}

impl Loops {
    /// Whether the loops hold `q`, their pieces included: even–odd over
    /// all of them, as [`loops_contain`] with a tolerance of 1e-12 of
    /// their largest coordinate answers.
    pub fn contains(&self, q: [Real; 2]) -> bool {
        let index = self.index.get_or_init(|| Rows::new(&self.loops));
        if index.rows.is_empty() {
            return false;
        }
        let row = &index.rows[Rows::row(index.low, index.height, index.rows.len(), q[1])];
        // The loops wholly right of `q` flip it by their loose ends only.
        let near = row.pieces.partition_point(|&(_, _, left)| left <= q[0]);
        let mut inside = false;
        for (piece, b, _) in &row.pieces[..near] {
            // A piece's crossings lie in its box, and so do points within
            // the tolerance of it; one wholly left of `q` or above or below
            // it is neither.
            if q[0] > b[2] || q[1] < b[1] || q[1] > b[3] {
                continue;
            }
            if q[0] >= b[0] && piece.distance(q) <= index.tolerance {
                return true;
            }
            piece.cross(q, &mut inside);
        }
        for (left, ends) in &row.loose {
            if *left > q[0] {
                for z in ends {
                    if *z > q[1] {
                        inside = !inside;
                    }
                }
            }
        }
        inside
    }
}

/// The distance from `q` to the nearest piece.
pub fn distance(pieces: &[Piece], q: [Real; 2]) -> Real {
    pieces
        .iter()
        .map(|piece| piece.distance(q))
        .fold(Real::INFINITY, Real::min)
}

/// The arc from `a` through `m` to `b`.
pub(crate) fn arc_through(a: [Real; 2], m: [Real; 2], b: [Real; 2]) -> Option<Piece> {
    let (ax, ay) = (a[0], a[1]);
    let (bx, by) = (m[0], m[1]);
    let (cx, cy) = (b[0], b[1]);
    let d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    let scale = [a, m, b]
        .iter()
        .flat_map(|p| p.map(Real::abs))
        .fold(Real::MIN_POSITIVE, Real::max);
    let span = length(sub(b, a)).max(length(sub(m, a)));
    if d.abs() <= 1e-9 * span * span.max(1e-12 * scale) {
        return None;
    }
    let (a2, b2, c2) = (ax * ax + ay * ay, bx * bx + by * by, cx * cx + cy * cy);
    let center = [
        (a2 * (by - cy) + b2 * (cy - ay) + c2 * (ay - by)) / d,
        (a2 * (cx - bx) + b2 * (ax - cx) + c2 * (bx - ax)) / d,
    ];
    let radius = length(sub(a, center));
    let angle = |p: [Real; 2]| (p[1] - center[1]).atan2(p[0] - center[0]);
    let (ta, tm, tb) = (angle(a), angle(m), angle(b));
    let ccw = (tb - ta).rem_euclid(TAU);
    let sweep = if (tm - ta).rem_euclid(TAU) < ccw {
        ccw
    } else {
        ccw - TAU
    };
    Some(Piece::Arc {
        center,
        radius,
        start: ta,
        sweep,
    })
}

/// The middle of the arc from `a` through `m` to `b`.
pub fn arc_middle(a: [Real; 2], m: [Real; 2], b: [Real; 2]) -> Option<[Real; 2]> {
    arc_through(a, m, b).map(|arc| arc.middle())
}

fn xz(vertex: &Vertex<Real>) -> [Real; 2] {
    [vertex.x.unwrap_or(0.0), vertex.z.unwrap_or(0.0)]
}

/// The edges from each point to the next, an arc where the next carries
/// `through`; for a loop the last joins the first. `what` names the
/// points in errors ("points").
fn edges(points: &[Vertex<Real>], closed: bool, what: &str) -> Result<Vec<Piece>, String> {
    let n = points.len();
    let count = if closed { n } else { n - 1 };
    (0..count)
        .map(|k| {
            let next = (k + 1) % n;
            let (a, b) = (xz(&points[k]), xz(&points[next]));
            if length(sub(b, a)) == 0.0 {
                return Err(format!("{what}[{k}] and {what}[{next}] are the same point"));
            }
            match &points[next].through {
                None => Ok(Piece::Line { a, b }),
                Some(through) => {
                    let m = [through.x.unwrap_or(0.0), through.z.unwrap_or(0.0)];
                    arc_through(a, m, b).ok_or_else(|| {
                        format!(
                            "{what}[{next}].through lies on the line from {what}[{k}]: \
                             no arc passes there"
                        )
                    })
                }
            }
        })
        .collect()
}

/// A closed loop of pieces from a polygon's points: its arcs, and its
/// corners rounded or cut.
pub fn polygon_loop(points: &[Vertex<Real>], what: &str) -> Result<Vec<Piece>, String> {
    let n = points.len();
    let edges = edges(points, true, what)?;
    // Per corner k, between edge k − 1 (into it) and edge k (out of it):
    // how far each edge is cut back, and what takes its place.
    let mut cut = vec![0.0; n];
    let mut bevels: Vec<Option<Piece>> = vec![None; n];
    for k in 0..n {
        let vertex = &points[k];
        let (size, round) = match (vertex.fillet, vertex.chamfer) {
            (Some(radius), _) => (radius, true),
            (None, Some(length)) => (length, false),
            (None, None) => continue,
        };
        let bevel = if round { "fillet" } else { "chamfer" };
        let (Piece::Line { a: before, .. }, Piece::Line { b: after, .. }) =
            (edges[(k + n - 1) % n], edges[k])
        else {
            return Err(format!(
                "{what}[{k}].{bevel} needs straight edges on both sides of its corner"
            ));
        };
        let p = xz(vertex);
        let u_in = sub(p, before).map(|v| v / length(sub(p, before)));
        let u_out = sub(after, p).map(|v| v / length(sub(after, p)));
        let cos = -(u_in[0] * u_out[0] + u_in[1] * u_out[1]);
        let theta = cos.clamp(-1.0, 1.0).acos();
        if theta >= PI - 1e-9 {
            // No corner: the edges run straight on.
            continue;
        }
        let back = if round {
            size / (theta / 2.0).tan()
        } else {
            size
        };
        cut[k] = back;
        let q1 = [p[0] - u_in[0] * back, p[1] - u_in[1] * back];
        let q2 = [p[0] + u_out[0] * back, p[1] + u_out[1] * back];
        bevels[k] = Some(if round {
            let bisector = sub(u_out, u_in);
            let reach = length(bisector);
            let reach = if reach > 0.0 { reach } else { 1.0 };
            let along = size / (theta / 2.0).sin();
            let center = [
                p[0] + bisector[0] / reach * along,
                p[1] + bisector[1] / reach * along,
            ];
            let angle = |q: [Real; 2]| (q[1] - center[1]).atan2(q[0] - center[0]);
            let start = angle(q1);
            let sweep = (angle(q2) - start + PI).rem_euclid(TAU) - PI;
            Piece::Arc {
                center,
                radius: size,
                start,
                sweep,
            }
        } else {
            Piece::Line { a: q1, b: q2 }
        });
    }
    let mut pieces = Vec::with_capacity(2 * n);
    for k in 0..n {
        let next = (k + 1) % n;
        if let Piece::Line { a, b } = edges[k] {
            let span = length(sub(b, a));
            if cut[k] + cut[next] > span * (1.0 + 1e-9) {
                return Err(format!(
                    "the bevels at {what}[{k}] and {what}[{next}] need more than the {} \
                     edge between them",
                    crate::data::units::length_text(span)
                ));
            }
            let u = sub(b, a).map(|v| v / span);
            let start = [a[0] + u[0] * cut[k], a[1] + u[1] * cut[k]];
            let end = [b[0] - u[0] * cut[next], b[1] - u[1] * cut[next]];
            if length(sub(end, start)) > 1e-12 * span {
                pieces.push(Piece::Line { a: start, b: end });
            }
        } else {
            pieces.push(edges[k]);
        }
        if let Some(bevel) = bevels[next] {
            pieces.push(bevel);
        }
    }
    Ok(pieces)
}

/// The points around a loop, arcs in pieces, for checks.
fn ring(pieces: &[Piece]) -> Vec<[Real; 2]> {
    pieces
        .iter()
        .flat_map(|piece| {
            let mut points = piece.polyline(8);
            points.pop();
            points
        })
        .collect()
}

fn orientation(a: [Real; 2], b: [Real; 2], c: [Real; 2]) -> Real {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn segments_cross(a: [Real; 2], b: [Real; 2], c: [Real; 2], d: [Real; 2]) -> bool {
    let (d1, d2) = (orientation(c, d, a), orientation(c, d, b));
    let (d3, d4) = (orientation(a, b, c), orientation(a, b, d));
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

fn twice_area(points: &[[Real; 2]]) -> Real {
    (0..points.len())
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % points.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

/// A polygon's loops, outline first: checked to be simple, to have area,
/// and the holes inside it and apart.
pub fn polygon_loops(
    points: &[Vertex<Real>],
    holes: &[Vec<Vertex<Real>>],
) -> Result<Vec<Vec<Piece>>, String> {
    let mut loops = vec![polygon_loop(points, "points")?];
    for (h, hole) in holes.iter().enumerate() {
        loops.push(polygon_loop(hole, &format!("holes[{h}]"))?);
    }
    let rings: Vec<_> = loops.iter().map(|pieces| ring(pieces)).collect();
    let name = |k: usize| {
        if k == 0 {
            "the polygon".to_owned()
        } else {
            format!("holes[{}]", k - 1)
        }
    };
    for (k, points) in rings.iter().enumerate() {
        let scale = points
            .iter()
            .flat_map(|p| p.map(Real::abs))
            .fold(Real::MIN_POSITIVE, Real::max);
        if twice_area(points).abs() <= 1e-12 * scale * scale {
            return Err(format!("{} has no area", name(k)));
        }
    }
    // No two edges, of one loop or of two, cross.
    let segments: Vec<(usize, [Real; 2], [Real; 2])> = rings
        .iter()
        .enumerate()
        .flat_map(|(k, points)| {
            (0..points.len()).map(move |i| (k, points[i], points[(i + 1) % points.len()]))
        })
        .collect();
    for (i, &(k, a, b)) in segments.iter().enumerate() {
        for &(l, c, d) in &segments[i + 1..] {
            if segments_cross(a, b, c, d) {
                return Err(if k == l {
                    format!("{}'s edges cross", name(k))
                } else {
                    format!("{} and {} cross", name(k), name(l))
                });
            }
        }
    }
    for (k, ring) in rings.iter().enumerate().skip(1) {
        if !loops_contain(&loops[..1], ring[0], 0.0) {
            return Err(format!("{} lies outside the polygon", name(k)));
        }
        for l in 1..loops.len() {
            if l != k && loops_contain(&loops[l..=l], ring[0], 0.0) {
                return Err(format!("{} lies inside {}", name(k), name(l)));
            }
        }
    }
    Ok(loops)
}

/// A path's centerline.
pub fn path_line(points: &[Vertex<Real>]) -> Result<Vec<Piece>, String> {
    edges(points, false, "points")
}

/// Whether the trace along `pieces`, `half` wide either side, holds `q`.
pub fn trace_contains(pieces: &[Piece], half: Real, ends: PathEnds, q: [Real; 2]) -> bool {
    let last = pieces.len() - 1;
    pieces.iter().enumerate().any(|(k, piece)| {
        let (nearest, side) = piece.nearest(q);
        // A flat end cuts square: nothing past the first or last point.
        if ends == PathEnds::Flat && ((k == 0 && side < 0) || (k == last && side > 0)) {
            return false;
        }
        length(sub(q, nearest)) <= half * (1.0 + 1e-12)
    })
}

#[cfg(test)]
mod tests {
    use crate::{
        Real,
        data::{
            domain::Dimension,
            geometry::{Axis, Point},
            object::{PathEnds, Shape, Vertex},
            shapes::{Outline, ShapeError},
        },
    };

    fn v(x: Real, z: Real) -> Vertex<Real> {
        Vertex::from(Point::xz(x, z))
    }

    fn has(outline: &Outline, x: Real, z: Real) -> bool {
        outline.contains(&Point::xz(x, z))
    }

    fn plane(shape: Shape<Real>) -> Result<Outline, ShapeError> {
        Outline::new(&shape, Dimension::Two)
    }

    fn polygon(points: Vec<Vertex<Real>>, holes: Vec<Vec<Vertex<Real>>>) -> Shape<Real> {
        Shape::Polygon { points, holes }
    }

    #[test]
    fn an_arc_edge_bulges_through_its_point() {
        // A half disk of radius 1: the edge from (1, 0) to (−1, 0) through
        // (0, 1).
        let mut top = v(-1.0, 0.0);
        top.through = Some(Point::xz(0.0, 1.0));
        let half = plane(polygon(vec![v(0.0, 0.0), v(1.0, 0.0), top], Vec::new())).unwrap();
        assert!(has(&half, 0.0, 0.99));
        assert!(has(&half, 0.7, 0.7));
        assert!(!has(&half, 0.72, 0.72));
        assert!(!has(&half, 0.0, -0.01));
        let bounds = half.bounds();
        assert!((bounds.max.z.unwrap() - 1.0).abs() < 1e-12);
        // The arc's top is a mesh corner only at its ends.
        assert!(half.corners().contains(&[1.0, 0.0]));
    }

    #[test]
    fn corners_round_and_cut_within_their_edges() {
        let square = |corner: Vertex<Real>| {
            polygon(
                vec![v(0.0, 0.0), v(2.0, 0.0), corner, v(0.0, 2.0)],
                Vec::new(),
            )
        };
        let mut rounded = v(2.0, 2.0);
        rounded.fillet = Some(1.0);
        let rounded = plane(square(rounded)).unwrap();
        // The corner's arc is about (1, 1), radius 1.
        assert!(!has(&rounded, 1.95, 1.95));
        assert!(has(&rounded, 1.7, 1.7));
        assert!(has(&rounded, 2.0, 1.0));
        let mut cut = v(2.0, 2.0);
        cut.chamfer = Some(1.0);
        let cut = plane(square(cut)).unwrap();
        assert!(has(&cut, 1.5, 1.5));
        assert!(!has(&cut, 1.6, 1.6));
        // Too big for the edge it shares with its neighbor.
        let mut big = v(2.0, 2.0);
        big.fillet = Some(5.0);
        assert!(matches!(
            plane(square(big)),
            Err(ShapeError::Invalid(message)) if message.contains("need more than")
        ));
    }

    #[test]
    fn holes_are_left_out_and_must_lie_inside() {
        let outer = vec![v(0.0, 0.0), v(4.0, 0.0), v(4.0, 4.0), v(0.0, 4.0)];
        let hole = vec![v(1.0, 1.0), v(3.0, 1.0), v(3.0, 3.0), v(1.0, 3.0)];
        let framed = plane(polygon(outer.clone(), vec![hole])).unwrap();
        assert!(has(&framed, 0.5, 2.0));
        assert!(!has(&framed, 2.0, 2.0));
        // The hole's edge belongs to the frame.
        assert!(has(&framed, 1.0, 2.0));
        let outside = vec![v(5.0, 5.0), v(6.0, 5.0), v(6.0, 6.0)];
        assert!(matches!(
            plane(polygon(outer, vec![outside])),
            Err(ShapeError::Invalid(message)) if message.contains("outside")
        ));
    }

    #[test]
    fn a_path_is_a_line_of_its_width() {
        let path = |ends| Shape::Path {
            points: vec![v(0.0, 0.0), v(4.0, 0.0), v(4.0, 4.0)],
            width: 1.0,
            ends,
        };
        let round = plane(path(PathEnds::Round)).unwrap();
        assert!(has(&round, 2.0, 0.49));
        assert!(!has(&round, 2.0, 0.51));
        // Its bend is round, and so are its ends.
        assert!(has(&round, 4.3, -0.3));
        assert!(!has(&round, 4.45, -0.45));
        assert!(has(&round, -0.4, 0.0));
        let flat = plane(path(PathEnds::Flat)).unwrap();
        assert!(!has(&flat, -0.1, 0.0));
        assert!(has(&flat, 0.0, 0.4));
        assert!(!has(&flat, 4.0, 4.1));
        let bounds = round.bounds();
        assert_eq!(bounds.min.x, Some(-0.5));
        assert_eq!(bounds.max.z, Some(4.5));
        // Its edges lie half its width from the line, all around.
        for edge in round.edges(0.1) {
            let at = edge.at;
            let to_line = [
                ((at[0] - 2.0).abs() <= 2.0).then(|| at[1].abs()),
                ((at[1] - 2.0).abs() <= 2.0).then(|| (at[0] - 4.0).abs()),
                Some(at[0].hypot(at[1])),
                Some((at[0] - 4.0).hypot(at[1])),
                Some((at[0] - 4.0).hypot(at[1] - 4.0)),
            ]
            .into_iter()
            .flatten()
            .fold(Real::INFINITY, Real::min);
            assert!((to_line - 0.5).abs() < 1e-3, "{at:?}");
        }
    }

    #[test]
    fn a_taper_leans_an_extrusions_sides() {
        let prism = |taper: Real| {
            Outline::new(
                &Shape::Extrusion {
                    axis: Axis::Y,
                    from: 0.0,
                    to: 1.0,
                    profile: Box::new(Shape::rectangle_values((0.0, 0.0), (4.0, 2.0))),
                    taper: Some(taper.to_radians()),
                },
                Dimension::Three,
            )
            .unwrap()
        };
        let at = |x, y, z| Point {
            anchor: None,
            x: Some(x),
            y: Some(y),
            z: Some(z),
        };
        // 45°: in by 0.5 at half height.
        let narrowing = prism(45.0);
        assert!(narrowing.contains(&at(0.1, 0.0, 1.0)));
        assert!(!narrowing.contains(&at(0.4, 0.5, 1.0)));
        assert!(narrowing.contains(&at(0.6, 0.5, 1.0)));
        // Outward, the far end is larger, and so are the bounds.
        let widening = prism(-45.0);
        assert!(widening.contains(&at(-0.9, 1.0, 1.0)));
        assert!(!widening.contains(&at(-0.9, 0.0, 1.0)));
        assert!((widening.bounds().min.x.unwrap() + 1.0).abs() < 1e-12);
        // Its slanted sides lean.
        let side = narrowing
            .facets(0.25)
            .into_iter()
            .find(|f| f.at[0] < 0.6 && f.at[1] > 0.0 && f.at[1] < 1.0)
            .unwrap();
        assert!(
            (side.normal[1].abs() - (0.5 as Real).sqrt()).abs() < 1e-9,
            "{side:?}"
        );

        // Not 90° or more, and not on an ellipse that is no circle.
        let refused = |profile: Shape<Real>, taper: Real| {
            Outline::new(
                &Shape::Extrusion {
                    axis: Axis::Y,
                    from: 0.0,
                    to: 1.0,
                    profile: Box::new(profile),
                    taper: Some(taper.to_radians()),
                },
                Dimension::Three,
            )
            .is_err()
        };
        assert!(refused(
            Shape::rectangle_values((0.0, 0.0), (4.0, 2.0)),
            90.0
        ));
        assert!(refused(
            Shape::rectangle_values((0.0, 0.0), (4.0, 2.0)),
            -95.0
        ));
        let ellipse = |rz: Real| Shape::Ellipse {
            center: Point::xz(0.0, 0.0),
            radii: crate::data::object::Radii { x: 2.0, z: rz },
        };
        assert!(refused(ellipse(1.0), 10.0));
        assert!(!refused(ellipse(2.0), 10.0));
    }

    #[test]
    fn a_pour_cut_around_a_via_fence_is_tested_quickly_and_alike() {
        use super::{Loops, loops_contain};
        // A pour cut around two rows of 150 round vias, each hole two
        // arcs: the per-point test reads only the pieces near the point's
        // row, and answers as the test over all pieces does.
        let mut holes = Vec::new();
        for row in [3.0, 7.0] {
            for k in 0..150 {
                let x = 0.5 + k as Real * 0.2;
                let r = 0.06;
                let mut bottom = v(x - r, row);
                bottom.through = Some(Point::xz(x, row - r));
                let mut top = v(x + r, row);
                top.through = Some(Point::xz(x, row + r));
                holes.push(vec![top, bottom]);
            }
        }
        let outer = vec![v(0.0, 0.0), v(31.0, 0.0), v(31.0, 10.0), v(0.0, 10.0)];
        let Ok(Outline::Contour { loops, .. }) = plane(polygon(outer, holes)) else {
            panic!("a pour with holes is a contour");
        };
        assert_eq!(loops.iter().flatten().count(), 604);
        let plain: Vec<Vec<super::Piece>> = loops.to_vec();
        let size = plain
            .iter()
            .flatten()
            .flat_map(|piece| [piece.start(), piece.end()])
            .flat_map(|p| p.map(Real::abs))
            .fold(Real::MIN_POSITIVE, Real::max);
        let indexed = Loops::from(plain.clone());
        // Points along the rows, on hole edges and ends, on the outline
        // and outside it.
        let mut points = Vec::new();
        for i in 0..=1240 {
            let x = -0.5 + i as Real * 0.025;
            for z in [
                -0.1, 0.0, 2.94, 2.97, 3.0, 3.03, 3.06, 5.0, 6.95, 7.0, 7.06, 10.0, 10.2,
            ] {
                points.push([x, z]);
            }
        }
        for hole in plain.iter().skip(1).take(20) {
            for piece in hole {
                points.push(piece.start());
                points.push(piece.middle());
            }
        }
        let time = |f: &dyn Fn([Real; 2]) -> bool| {
            let started = std::time::Instant::now();
            let answers: Vec<bool> = points.iter().map(|&q| f(q)).collect();
            (answers, started.elapsed())
        };
        let (expected, slow) = time(&|q| loops_contain(&plain, q, 1e-12 * size));
        let (answers, fast) = time(&|q| indexed.contains(q));
        assert_eq!(answers, expected);
        assert!(answers.iter().any(|&inside| inside) && answers.iter().any(|&inside| !inside));
        assert!(
            fast * 20 < slow,
            "the indexed test took {fast:?}, the plain one {slow:?}"
        );
    }
}

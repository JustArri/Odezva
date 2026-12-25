//! A tube's line in 3D, straight and circular pieces, and what the tube's
//! solid measures from it: the points within its radius of the line.

use crate::{Real, data::object::Vertex};
use std::f64::consts::{PI, TAU};

/// A piece of a tube's line, in the solid's own coordinates.
#[derive(Debug, Clone, PartialEq)]
pub enum Piece3 {
    Segment {
        a: [Real; 3],
        b: [Real; 3],
    },
    /// `center + radius·(cos t·u + sin t·v)` for t from 0 to `sweep`,
    /// which lies between 0 and a whole turn; `u` and `v` are unit and
    /// square to each other.
    Arc {
        center: [Real; 3],
        u: [Real; 3],
        v: [Real; 3],
        radius: Real,
        sweep: Real,
    },
}

/// A tube's line: its pieces in order, each starting where the last ends,
/// and whether the last ends on the first.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub pieces: Vec<Piece3>,
    pub closed: bool,
}

pub(crate) fn sub(a: [Real; 3], b: [Real; 3]) -> [Real; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

pub(crate) fn dot(a: [Real; 3], b: [Real; 3]) -> Real {
    (0..3).map(|i| a[i] * b[i]).sum()
}

pub(crate) fn cross(a: [Real; 3], b: [Real; 3]) -> [Real; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn norm(a: [Real; 3]) -> Real {
    dot(a, a).sqrt()
}

fn scaled(a: [Real; 3], s: Real) -> [Real; 3] {
    a.map(|v| v * s)
}

fn add(a: [Real; 3], b: [Real; 3]) -> [Real; 3] {
    std::array::from_fn(|i| a[i] + b[i])
}

fn unit(a: [Real; 3]) -> Option<[Real; 3]> {
    let n = norm(a);
    (n > 0.0).then(|| scaled(a, 1.0 / n))
}

impl Piece3 {
    /// Its point a fraction `s` along it.
    pub fn at(&self, s: Real) -> [Real; 3] {
        match self {
            Piece3::Segment { a, b } => std::array::from_fn(|i| a[i] + s * (b[i] - a[i])),
            Piece3::Arc {
                center,
                u,
                v,
                radius,
                sweep,
            } => {
                let t = s * sweep;
                std::array::from_fn(|i| center[i] + radius * (t.cos() * u[i] + t.sin() * v[i]))
            }
        }
    }

    /// The unit direction along it at the fraction `s`.
    pub fn tangent(&self, s: Real) -> [Real; 3] {
        match self {
            Piece3::Segment { a, b } => unit(sub(*b, *a)).unwrap_or([0.0, 0.0, 1.0]),
            Piece3::Arc { u, v, sweep, .. } => {
                let t = s * sweep;
                std::array::from_fn(|i| -t.sin() * u[i] + t.cos() * v[i])
            }
        }
    }

    pub fn length(&self) -> Real {
        match self {
            Piece3::Segment { a, b } => norm(sub(*b, *a)),
            Piece3::Arc { radius, sweep, .. } => radius * sweep,
        }
    }

    /// The fraction along it of its point nearest `p`: exactly 0 or 1 at
    /// its ends.
    pub fn nearest(&self, p: [Real; 3]) -> Real {
        match self {
            Piece3::Segment { a, b } => {
                let d = sub(*b, *a);
                let dd = dot(d, d);
                if dd == 0.0 {
                    return 0.0;
                }
                (dot(sub(p, *a), d) / dd).clamp(0.0, 1.0)
            }
            Piece3::Arc {
                center,
                u,
                v,
                sweep,
                ..
            } => {
                let q = sub(p, *center);
                let (x, y) = (dot(q, *u), dot(q, *v));
                if x == 0.0 && y == 0.0 {
                    return 0.0;
                }
                let theta = y.atan2(x).rem_euclid(TAU);
                if theta <= *sweep {
                    return theta / sweep;
                }
                // Off the arc, the distance grows away from the circle's
                // nearest point both ways, so an end is nearest.
                let first = norm(sub(p, self.at(0.0)));
                let last = norm(sub(p, self.at(1.0)));
                if first <= last { 0.0 } else { 1.0 }
            }
        }
    }

    /// The least and greatest of its points along each axis.
    pub fn bounds(&self) -> ([Real; 3], [Real; 3]) {
        let (a, b) = (self.at(0.0), self.at(1.0));
        let mut low: [Real; 3] = std::array::from_fn(|i| a[i].min(b[i]));
        let mut high: [Real; 3] = std::array::from_fn(|i| a[i].max(b[i]));
        if let Piece3::Arc {
            center,
            u,
            v,
            radius,
            sweep,
        } = self
        {
            for i in 0..3 {
                // Along axis i the arc peaks at t* and dips at t* + π.
                let peak = v[i].atan2(u[i]);
                let reach = radius * u[i].hypot(v[i]);
                for (t, value) in [(peak, center[i] + reach), (peak + PI, center[i] - reach)] {
                    if t.rem_euclid(TAU) <= *sweep {
                        low[i] = low[i].min(value);
                        high[i] = high[i].max(value);
                    }
                }
            }
        }
        (low, high)
    }
}

/// The arc from `a` through `m` to `b`, or `None` when they lie on a line.
fn arc_through(a: [Real; 3], m: [Real; 3], b: [Real; 3]) -> Option<Piece3> {
    let (e1, e2) = (sub(m, a), sub(b, a));
    let n = cross(e1, e2);
    let nn = dot(n, n);
    let span = norm(e1).max(norm(e2));
    if nn.sqrt() <= 1e-9 * span * span {
        return None;
    }
    let offset = scaled(
        add(
            scaled(cross(e2, n), dot(e1, e1)),
            scaled(cross(n, e1), dot(e2, e2)),
        ),
        1.0 / (2.0 * nn),
    );
    let center = add(a, offset);
    let radius = norm(sub(a, center));
    let u = unit(sub(a, center))?;
    // From a towards m is counterclockwise about n.
    let v = cross(unit(n)?, u);
    let q = sub(b, center);
    let sweep = dot(q, v).atan2(dot(q, u)).rem_euclid(TAU);
    Some(Piece3::Arc {
        center,
        u,
        v,
        radius,
        sweep,
    })
}

/// A straight edge that fillets may shorten at either end.
struct Edge {
    piece: Piece3,
    trim: [Real; 2],
}

/// The line through `points`, sampled already: straight edges, arcs where
/// a point gives `through`, and each corner with a fillet rounded by an
/// arc of that radius. A line whose last point is its first closes.
pub fn tube_line(points: &[Vertex<Real>]) -> Result<Line, String> {
    let at = |v: &Vertex<Real>| [v.x.unwrap_or(0.0), v.y.unwrap_or(0.0), v.z.unwrap_or(0.0)];
    let corners: Vec<[Real; 3]> = points.iter().map(at).collect();
    let scale = corners
        .iter()
        .flat_map(|p| p.map(Real::abs))
        .fold(Real::MIN_POSITIVE, Real::max);
    let same = |a: [Real; 3], b: [Real; 3]| norm(sub(a, b)) <= 1e-12 * scale;
    if corners.len() < 2 {
        return Err(format!(
            "a tube needs at least 2 points, not {}",
            corners.len()
        ));
    }
    let n = corners.len();
    let closed = n >= 3 && same(corners[0], corners[n - 1]);
    let mut edges: Vec<Edge> = Vec::new();
    for k in 1..n {
        let (a, b) = (corners[k - 1], corners[k]);
        let piece = match &points[k].through {
            Some(m) => {
                let m = [m.x.unwrap_or(0.0), m.y.unwrap_or(0.0), m.z.unwrap_or(0.0)];
                arc_through(a, m, b)
                    .ok_or_else(|| format!("points[{k}]: its arc's three points lie on a line"))?
            }
            None => {
                if same(a, b) {
                    return Err(format!(
                        "points[{}] and points[{k}] are the same point",
                        k - 1
                    ));
                }
                Piece3::Segment { a, b }
            }
        };
        edges.push(Edge {
            piece,
            trim: [0.0, 0.0],
        });
    }
    // Each fillet: the corner it rounds, between edges `before` and `after`.
    let mut arcs: Vec<(usize, Piece3)> = Vec::new();
    for (k, point) in points.iter().enumerate() {
        let Some(fillet) = point.fillet else {
            continue;
        };
        let (before, after) = match (k, closed) {
            (0, true) => (edges.len() - 1, 0),
            (k, _) if k > 0 && k < n - 1 => (k - 1, k),
            _ if closed => {
                return Err(format!(
                    "points[{k}].fillet: a ring's closing corner takes its fillet on its first point"
                ));
            }
            _ => {
                return Err(format!(
                    "points[{k}].fillet: an end of the line has no corner to round"
                ));
            }
        };
        let (Piece3::Segment { a: a1, b: corner }, Piece3::Segment { b: b2, .. }) =
            (edges[before].piece.clone(), edges[after].piece.clone())
        else {
            return Err(format!(
                "points[{k}].fillet: both edges at the corner must be straight"
            ));
        };
        let (Some(d1), Some(d2)) = (unit(sub(corner, a1)), unit(sub(b2, corner))) else {
            continue;
        };
        let turn = dot(d1, d2).clamp(-1.0, 1.0).acos();
        if turn <= 1e-9 {
            continue;
        }
        if turn >= PI - 1e-9 {
            return Err(format!(
                "points[{k}].fillet: the line turns back on itself there"
            ));
        }
        let reach = fillet * (turn / 2.0).tan();
        edges[before].trim[1] = reach;
        edges[after].trim[0] = reach;
        let inward = unit(sub(d2, d1)).ok_or("a corner with no turn")?;
        let center = add(corner, scaled(inward, fillet / (turn / 2.0).cos()));
        let from = sub(corner, scaled(d1, reach));
        let to = add(corner, scaled(d2, reach));
        let u = unit(sub(from, center)).ok_or("a fillet of no size")?;
        let q = sub(to, center);
        let v = unit(sub(q, scaled(u, dot(q, u)))).ok_or("a fillet of no turn")?;
        arcs.push((
            k,
            Piece3::Arc {
                center,
                u,
                v,
                radius: fillet,
                sweep: turn,
            },
        ));
    }
    let mut pieces = Vec::new();
    for (e, edge) in edges.iter().enumerate() {
        let piece = match &edge.piece {
            Piece3::Segment { a, b } => {
                let length = norm(sub(*b, *a));
                if edge.trim[0] + edge.trim[1] > length * (1.0 + 1e-9) {
                    return Err(format!(
                        "the fillets at points[{e}] and points[{}] don't fit along the edge \
                         between them, {} long",
                        (e + 1) % n.max(1),
                        crate::data::units::length_text(length)
                    ));
                }
                let d = scaled(sub(*b, *a), 1.0 / length);
                let (a, b) = (
                    add(*a, scaled(d, edge.trim[0])),
                    sub(*b, scaled(d, edge.trim[1])),
                );
                (norm(sub(b, a)) > 1e-12 * scale).then_some(Piece3::Segment { a, b })
            }
            arc => Some(arc.clone()),
        };
        pieces.extend(piece);
        // The fillet at the corner this edge ends on; a closed line's
        // last edge ends on its first point.
        let corner = if closed && e + 1 == n - 1 { 0 } else { e + 1 };
        if let Some((_, arc)) = arcs.iter().find(|(k, _)| *k == corner) {
            pieces.push(arc.clone());
        }
    }
    Ok(Line { pieces, closed })
}

impl Line {
    /// The nearest point's piece and fraction along it.
    pub fn nearest(&self, p: [Real; 3]) -> (usize, Real, Real) {
        let mut best = (0, 0.0, Real::INFINITY);
        for (k, piece) in self.pieces.iter().enumerate() {
            let s = piece.nearest(p);
            let d = norm(sub(p, piece.at(s)));
            if d < best.2 {
                best = (k, s, d);
            }
        }
        best
    }

    /// The line's first point and the direction out of the tube there,
    /// back along the line; its last point and the direction on along it.
    pub fn ends(&self) -> [([Real; 3], [Real; 3]); 2] {
        let first = &self.pieces[0];
        let last = &self.pieces[self.pieces.len() - 1];
        [
            (first.at(0.0), scaled(first.tangent(0.0), -1.0)),
            (last.at(1.0), last.tangent(1.0)),
        ]
    }

    pub fn length(&self) -> Real {
        self.pieces.iter().map(Piece3::length).sum()
    }

    /// The point halfway along the line by length, and the direction there.
    pub fn middle(&self) -> ([Real; 3], [Real; 3]) {
        let mut left = self.length() / 2.0;
        for piece in &self.pieces {
            let length = piece.length();
            if left <= length && length > 0.0 {
                let s = left / length;
                return (piece.at(s), piece.tangent(s));
            }
            left -= length;
        }
        let last = &self.pieces[self.pieces.len() - 1];
        (last.at(1.0), last.tangent(1.0))
    }

    /// The least and greatest points of the line along each axis.
    pub fn bounds(&self) -> ([Real; 3], [Real; 3]) {
        let mut low = [Real::INFINITY; 3];
        let mut high = [Real::NEG_INFINITY; 3];
        for piece in &self.pieces {
            let (a, b) = piece.bounds();
            for i in 0..3 {
                low[i] = low[i].min(a[i]);
                high[i] = high[i].max(b[i]);
            }
        }
        (low, high)
    }

    /// Whether two parts of the line that are no neighbors come within
    /// `2·radius` of each other, so that the tube overlaps itself: by
    /// samples at most a quarter radius apart, binned by distance.
    pub fn crosses_itself(&self, radius: Real) -> bool {
        let length = self.length();
        if radius <= 0.0 || length <= 0.0 {
            return false;
        }
        let spacing = (radius / 4.0).max(length / 200_000.0);
        let mut samples: Vec<([Real; 3], Real)> = Vec::new();
        let mut walked = 0.0;
        for piece in &self.pieces {
            let pl = piece.length();
            let count = ((pl / spacing).ceil() as usize).max(1);
            for j in 0..count {
                let s = j as Real / count as Real;
                samples.push((piece.at(s), walked + s * pl));
            }
            walked += pl;
        }
        let last = &self.pieces[self.pieces.len() - 1];
        samples.push((last.at(1.0), walked));
        // Neighbors along a bend of the tube's own radius stay 2·radius
        // apart until half a turn along it.
        let apart = PI * radius;
        let along = |a: Real, b: Real| {
            let d = (a - b).abs();
            if self.closed { d.min(length - d) } else { d }
        };
        let cell = 2.0 * radius;
        let key = |p: [Real; 3]| p.map(|v| (v / cell).floor() as i64);
        let mut bins: std::collections::HashMap<[i64; 3], Vec<usize>> =
            std::collections::HashMap::new();
        for (index, (p, _)) in samples.iter().enumerate() {
            bins.entry(key(*p)).or_default().push(index);
        }
        let limit = 2.0 * radius * (1.0 - 1e-9);
        for (index, &(p, s)) in samples.iter().enumerate() {
            let k = key(p);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let Some(bin) = bins.get(&[k[0] + dx, k[1] + dy, k[2] + dz]) else {
                            continue;
                        };
                        for &other in bin {
                            if other <= index {
                                continue;
                            }
                            let (q, t) = samples[other];
                            if along(s, t) > apart && norm(sub(p, q)) < limit {
                                return true;
                            }
                        }
                    }
                }
            }
        }
        false
    }
}

/// What a tube measures: its line, its radius and whether its two ends are
/// cut flat across the line.
#[derive(Debug, Clone, PartialEq)]
pub struct TubeSolid {
    pub line: Line,
    pub radius: Real,
    pub flat: bool,
}

impl TubeSolid {
    /// Whether the piece `k` leaves `p` out past a flat end it carries:
    /// where `p`'s nearest point on it is that end and `p` lies beyond its
    /// plane. The end's point and outward direction too.
    fn past_end(&self, k: usize, s: Real, p: [Real; 3]) -> Option<([Real; 3], [Real; 3])> {
        if !self.flat || self.line.closed {
            return None;
        }
        let last = self.line.pieces.len() - 1;
        let [start, end] = self.line.ends();
        [(k == 0 && s == 0.0, start), (k == last && s == 1.0, end)]
            .into_iter()
            .find(|(at_end, (point, out))| *at_end && dot(sub(p, *point), *out) > 0.0)
            .map(|(_, end)| end)
    }

    pub fn contains(&self, p: [Real; 3]) -> bool {
        let reach = self.radius * (1.0 + 1e-12);
        self.line.pieces.iter().enumerate().any(|(k, piece)| {
            let s = piece.nearest(p);
            self.past_end(k, s, p).is_none() && norm(sub(p, piece.at(s))) <= reach
        })
    }

    /// How far `p` lies outside: exact, as the least over its pieces, each
    /// a rod round at its ends or cut flat.
    pub fn outside_distance(&self, p: [Real; 3]) -> Real {
        self.line
            .pieces
            .iter()
            .enumerate()
            .map(|(k, piece)| {
                let s = piece.nearest(p);
                match self.past_end(k, s, p) {
                    Some((point, out)) => disk_distance(p, point, out, self.radius),
                    None => (norm(sub(p, piece.at(s))) - self.radius).max(0.0),
                }
            })
            .fold(Real::INFINITY, Real::min)
    }

    /// How deep `p` lies inside, by radius: the radius less its distance
    /// from the line, and no deeper than its distance from a flat end that
    /// isn't `open`.
    pub fn depth(&self, p: [Real; 3], open: [bool; 2]) -> Real {
        let (_, _, d) = self.line.nearest(p);
        let mut depth = self.radius - d;
        if self.flat && !self.line.closed {
            for ((point, out), open) in self.line.ends().into_iter().zip(open) {
                if !open {
                    depth = depth.min(disk_distance(p, point, out, self.radius));
                }
            }
        }
        depth.max(0.0)
    }

    /// Whether `p` lies on the tube's side of the flat ends `open` names.
    pub fn behind(&self, p: [Real; 3], open: [bool; 2]) -> bool {
        if !self.flat || self.line.closed {
            return true;
        }
        let last = self.line.pieces.len() - 1;
        let [start, end] = self.line.ends();
        [(0, 0.0, start, open[0]), (last, 1.0, end, open[1])]
            .into_iter()
            .all(|(k, at_end, (point, out), open)| {
                !open || self.line.pieces[k].nearest(p) != at_end || dot(sub(p, point), out) <= 0.0
            })
    }

    pub fn bounds(&self) -> ([Real; 3], [Real; 3]) {
        let (low, high) = self.line.bounds();
        (low.map(|v| v - self.radius), high.map(|v| v + self.radius))
    }
}

/// How far `p` lies from the disk of `radius` about `center` across
/// `normal`.
fn disk_distance(p: [Real; 3], center: [Real; 3], normal: [Real; 3], radius: Real) -> Real {
    let q = sub(p, center);
    let h = dot(q, normal);
    let rho = norm(sub(q, scaled(normal, h)));
    h.hypot((rho - radius).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::geometry::Point;

    fn v(x: Real, y: Real, z: Real) -> Vertex<Real> {
        Vertex::from(Point::new(Some(x), Some(y), Some(z)))
    }

    fn close(a: Real, b: Real) -> bool {
        (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
    }

    #[test]
    fn fillets_round_corners_with_arcs_that_meet_the_edges() {
        let mut corner = v(10.0, 0.0, 0.0);
        corner.fillet = Some(2.0);
        let line = tube_line(&[v(0.0, 0.0, 0.0), corner, v(10.0, 10.0, 0.0)]).unwrap();
        assert_eq!(line.pieces.len(), 3);
        let arc = &line.pieces[1];
        for (s, expected) in [(0.0, [8.0, 0.0, 0.0]), (1.0, [10.0, 2.0, 0.0])] {
            let at = arc.at(s);
            assert!((0..3).all(|i| close(at[i], expected[i])), "{at:?}");
        }
        assert!(close(arc.length(), PI));
        assert!(close(line.length(), 8.0 + 8.0 + PI));
        // The edges end where the arc starts and ends.
        assert_eq!(line.pieces[0].at(1.0), [8.0, 0.0, 0.0]);
        let mut tight = v(10.0, 0.0, 0.0);
        tight.fillet = Some(20.0);
        assert!(tube_line(&[v(0.0, 0.0, 0.0), tight, v(10.0, 10.0, 0.0)]).is_err());
    }

    #[test]
    fn arcs_through_a_point_and_their_bounds() {
        let mut end = v(0.0, 0.0, 2.0);
        end.through = Some(Point::new(Some(1.0), Some(0.0), Some(1.0)));
        let line = tube_line(&[v(0.0, 0.0, 0.0), end]).unwrap();
        let Piece3::Arc { radius, sweep, .. } = &line.pieces[0] else {
            panic!("an arc");
        };
        assert!(close(*radius, 1.0) && close(*sweep, PI));
        let (low, high) = line.bounds();
        assert!(close(high[0], 1.0) && close(low[0], 0.0));
        assert!(close(high[2], 2.0));
        // Its nearest point to one beyond the bulge lies at the middle.
        let s = line.pieces[0].nearest([3.0, 0.0, 1.0]);
        assert!(close(s, 0.5));
    }

    #[test]
    fn flat_ends_cut_square_and_measure_to_the_disk() {
        let tube = TubeSolid {
            line: tube_line(&[v(0.0, 0.0, 0.0), v(0.0, 0.0, 10.0)]).unwrap(),
            radius: 1.0,
            flat: true,
        };
        assert!(tube.contains([0.5, 0.0, 0.0]));
        assert!(!tube.contains([0.0, 0.0, -0.5]));
        assert!(close(tube.outside_distance([0.0, 0.0, -0.5]), 0.5));
        assert!(close(
            tube.outside_distance([2.0, 0.0, -1.0]),
            2.0_f64.sqrt()
        ));
        assert!(close(tube.outside_distance([3.0, 0.0, 5.0]), 2.0));
        assert!(close(tube.depth([0.0, 0.0, 0.25], [false, false]), 0.25));
        assert!(close(tube.depth([0.0, 0.0, 0.25], [true, false]), 1.0));
        let round = TubeSolid {
            flat: false,
            ..tube
        };
        assert!(round.contains([0.0, 0.0, -0.5]));
        assert!(close(round.outside_distance([0.0, 0.0, -1.5]), 0.5));
    }

    #[test]
    fn a_helix_with_turns_closer_than_its_girth_crosses_itself() {
        let helix = |pitch: Real| {
            let points: Vec<Vertex<Real>> = (0..=200)
                .map(|k| {
                    let t = k as Real / 200.0 * 4.0 * TAU;
                    v(5.0 * t.cos(), 5.0 * t.sin(), pitch * t / TAU)
                })
                .collect();
            tube_line(&points).unwrap()
        };
        assert!(!helix(3.0).crosses_itself(1.0));
        assert!(helix(1.5).crosses_itself(1.0));
        // A square loop of rods, closed: its corners are neighbors.
        let square = tube_line(&[
            v(0.0, 0.0, 0.0),
            v(10.0, 0.0, 0.0),
            v(10.0, 10.0, 0.0),
            v(0.0, 10.0, 0.0),
            v(0.0, 0.0, 0.0),
        ])
        .unwrap();
        assert!(square.closed);
        assert!(!square.crosses_itself(1.0));
        assert!(square.crosses_itself(6.0));
    }
}

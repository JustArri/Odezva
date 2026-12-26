//! Thin wires at any angle, off the mesh lines
//! ([design](../../../book/src/design/fdtd-3d.md)).
//!
//! A straight wire is a line of its own beside the grid (Holland and
//! Simpson, 1981; at any angle, Guiffaut, Reineix and Pecqueux, 2012):
//! currents I on segments about a cell long, charges Q at the nodes
//! between them, along the wire's true path. The grid holds the wire's
//! charge spread over its nodes by quadratic B-splines, and each segment's
//! current is put on the E edges so that the grid's charge stays the
//! wire's, step by step (Esirkepov's deposition, 2001): a share κ of I on
//! each edge. The segment sees the voltage Σ κ ℓ E along those edges, the
//! transpose, so the field and the wire exchange energy and no more:
//!
//! L' ∂I/∂t = ⟨E·t⟩ − ∂(q/C')/∂s,  ∂q/∂t = −∂I/∂s,
//!
//! with q = Q/ℓ the charge per length. The grid carries the wire as one of
//! the radius R0 its splines spread it over; L' = μ ln(R0/a)/2π and
//! C' = 2π ε/ln(R0/a) hold the field between R0 and the wire's radius a.
//! R0 comes from the square lattice's Green function over the splines
//! across each component's axis, at the segment's middle.
//!
//! A port's or element's end on the wire is a joint: the wire's node
//! there holds no charge, its segments carrying theirs from the splines
//! to the end's grid node, where the device's path takes it on.
//!
//! A wire of lossy metal adds its surface impedance per length, Zs/2πa,
//! fitted as the walls' is, to L' ∂I/∂t: a series of R jω/(jω + p)
//! terms, each a resistance beside an inductance, stepped with the
//! current by the trapezoidal rule. It holds where the skin depth is well
//! under the wire's radius.
//!
//! A current spread with the same splines along the path, but not so that
//! it conserves charge, left spurious charge along a slanted wire, where
//! the components' lattices are staggered apart: it rang 1 % off,
//! differently at each angle.

use super::{
    fields::Fields,
    medium::{MU_0, Materials, Wire},
    space::{Component, Lattice, Space},
    walls::SURFACE_BAND,
};
use crate::data::material::lossy_metal;
use odezva_fdtd::grid::{End, Line};

/// The least ln(R0/a): a wire thicker than this is too thick for its cells.
const LEAST_LOG: f64 = 0.5;

/// How close two points are to be one, relative to the cell.
const SAME: f64 = 1e-6;

/// The square lattice's G(0) − G(r) far out is (ln r + γ + 3/2 ln 2)/2π,
/// γ Euler's constant: this sum, which makes a single node's R0 0.1985
/// of a cell.
pub(super) const LATTICE_LOG: f64 = 1.616_936_435_741_450_8;

/// The square lattice's G(0) − G(m, n) for the five-point Laplacian, by
/// |m| ≥ |n| up to 2.
fn lattice_green(m: usize, n: usize) -> f64 {
    use std::f64::consts::PI;
    let (m, n) = (m.max(n), m.min(n));
    match (m, n) {
        (0, 0) => 0.0,
        (1, 0) => 0.25,
        (1, 1) => 1.0 / PI,
        (2, 0) => 1.0 - 2.0 / PI,
        (2, 1) => 2.0 / PI - 0.25,
        (2, 2) => 4.0 / (3.0 * PI),
        _ => unreachable!("weights reach two points at most"),
    }
}

/// A point of a lattice along one axis: its p and its position.
fn lattice_point(line: &Line, lattice: Lattice, k: usize) -> f64 {
    match lattice {
        Lattice::Node => line.nodes[k],
        Lattice::Cell => line.center(k),
    }
}

/// The quadratic B-spline's weights at `x` along `line`'s `lattice`: up to
/// three (p, weight), the nearest point's and its neighbors', each p as
/// the lattice numbers them, and the nearest point's spacing.
fn spline(line: &Line, lattice: Lattice, x: f64) -> (Vec<(usize, f64)>, f64) {
    let count = match lattice {
        Lattice::Node => line.len(),
        Lattice::Cell => line.len() - 1,
    };
    let at = |k: usize| lattice_point(line, lattice, k);
    let k = (0..count)
        .min_by(|&a, &b| (at(a) - x).abs().total_cmp(&(at(b) - x).abs()))
        .expect("a lattice point");
    let spacing = match (k.checked_sub(1), (k + 1 < count).then_some(k + 1)) {
        (Some(low), Some(high)) => (at(high) - at(low)) / 2.0,
        (Some(low), None) => at(k) - at(low),
        (None, Some(high)) => at(high) - at(k),
        (None, None) => 1.0,
    };
    let u = ((x - at(k)) / spacing).clamp(-0.5, 0.5);
    let weights = [
        0.5 * (0.5 - u).powi(2),
        0.75 - u * u,
        0.5 * (0.5 + u).powi(2),
    ];
    let points = [k.checked_sub(1), Some(k), (k + 1 < count).then_some(k + 1)]
        .into_iter()
        .zip(weights)
        .filter_map(|(k, w)| Some((k? + 1, w)))
        .collect();
    (points, spacing)
}

/// The quadratic B-spline's weights at `x` over `line`'s nodes, as
/// (node, weight), nodes past the line's ends included at their mirror
/// images' places.
fn node_spline(line: &Line, x: f64) -> Vec<(isize, f64)> {
    let n = line.len() as isize;
    let at = |k: isize| -> f64 {
        if k < 0 {
            2.0 * line.nodes[0] - line.nodes[(-k) as usize]
        } else if k >= n {
            2.0 * line.nodes[(n - 1) as usize] - line.nodes[(2 * (n - 1) - k) as usize]
        } else {
            line.nodes[k as usize]
        }
    };
    let k = (0..n)
        .min_by(|&a, &b| (at(a) - x).abs().total_cmp(&(at(b) - x).abs()))
        .expect("a node");
    let spacing = (at(k + 1) - at(k - 1)) / 2.0;
    let u = ((x - at(k)) / spacing).clamp(-0.5, 0.5);
    vec![
        (k - 1, 0.5 * (0.5 - u).powi(2)),
        (k, 0.75 - u * u),
        (k + 1, 0.5 * (0.5 + u).powi(2)),
    ]
}

/// Where a value past `line`'s end lands: its image across an electric
/// face, with the image's sign, or nowhere. `cell` for an edge along the
/// line (from node i to i + 1), which keeps its sign; a node's changes it.
fn fold(line: &Line, i: isize, cell: bool) -> Option<(usize, f64)> {
    let last = line.len() as isize - 1;
    let count = if cell { last } else { last + 1 };
    if (0..count).contains(&i) {
        return Some((i as usize, 1.0));
    }
    let (side, image) = if i < 0 {
        (0, if cell { -i - 1 } else { -i })
    } else {
        (1, if cell { 2 * last - i - 1 } else { 2 * last - i })
    };
    (line.ends[side] == End::Electric && (0..count).contains(&image))
        .then_some((image as usize, if cell { 1.0 } else { -1.0 }))
}

/// Adds to `shares` the E edges' currents (per ampere) that carry a unit
/// charge from `from` to `to`, so that the change of each node's charge,
/// as quadratic B-splines spread it, is what its edges take away. Past an
/// electric face the charge's image carries it on (a current across the
/// face keeps its sign, one along it changes it).
fn deposit(
    space: &Space,
    from: [f64; 3],
    to: [f64; 3],
    shares: &mut std::collections::HashMap<(usize, usize), f64>,
) {
    let shape = |point: [f64; 3]| std::array::from_fn(|k| node_spline(&space.lines[k], point[k]));
    transfer(space, &shape(from), &shape(to), shares);
}

/// The grid node (0-based, per axis) at `point`, if it lies on one.
fn grid_node(space: &Space, point: [f64; 3]) -> Option<[usize; 3]> {
    let mut node = [0; 3];
    for (k, line) in space.lines.iter().enumerate() {
        let (weights, h) = spline(line, Lattice::Node, point[k]);
        let nearest = weights.iter().map(|&(p, _)| p - 1).min_by(|&a, &b| {
            (line.nodes[a] - point[k])
                .abs()
                .total_cmp(&(line.nodes[b] - point[k]).abs())
        })?;
        if (line.nodes[nearest] - point[k]).abs() > SAME * h {
            return None;
        }
        node[k] = nearest;
    }
    Some(node)
}

/// A node's own shape: all of a charge on grid node `node` (0-based).
fn point_shape(node: [usize; 3]) -> [Vec<(isize, f64)>; 3] {
    node.map(|k| vec![(k as isize, 1.0)])
}

/// Adds to `shares` the E edges' currents (per ampere) that carry a unit
/// charge spread as `from` (per axis, (node, weight) that sum to one) to
/// spread as `to` (Esirkepov's decomposition, which holds for any shapes
/// that are products of one per axis).
fn transfer(
    space: &Space,
    from: &[Vec<(isize, f64)>; 3],
    to: &[Vec<(isize, f64)>; 3],
    shares: &mut std::collections::HashMap<(usize, usize), f64>,
) {
    // Per axis: the first node both shapes cover, and each over them.
    let shapes: [(isize, Vec<f64>, Vec<f64>); 3] = std::array::from_fn(|k| {
        let (w0, w1) = (&from[k], &to[k]);
        let lo = w0
            .iter()
            .chain(w1.iter())
            .map(|w| w.0)
            .min()
            .expect("weights");
        let hi = w0
            .iter()
            .chain(w1.iter())
            .map(|w| w.0)
            .max()
            .expect("weights");
        let spread = |w: &[(isize, f64)]| {
            let mut out = vec![0.0; (hi - lo + 1) as usize];
            for &(p, weight) in w {
                out[(p - lo) as usize] += weight;
            }
            out
        };
        (lo, spread(w0), spread(w1))
    });
    for c in 0..3 {
        let (u, v) = ((c + 1) % 3, (c + 2) % 3);
        let (lc, s0c, s1c) = &shapes[c];
        let (lu, s0u, s1u) = &shapes[u];
        let (lv, s0v, s1v) = &shapes[v];
        for j in 0..s0u.len() {
            let Some((qu, su)) = fold(&space.lines[u], lu + j as isize, false) else {
                continue;
            };
            for k in 0..s0v.len() {
                let Some((qv, sv)) = fold(&space.lines[v], lv + k as isize, false) else {
                    continue;
                };
                let across = (s0u[j] * s0v[k] + s1u[j] * s1v[k]) / 3.0
                    + (s0u[j] * s1v[k] + s1u[j] * s0v[k]) / 6.0;
                if across == 0.0 {
                    continue;
                }
                let mut running = 0.0;
                for i in 0..s0c.len().saturating_sub(1) {
                    running -= (s1c[i] - s0c[i]) * across;
                    if running == 0.0 {
                        continue;
                    }
                    let Some((qc, sc)) = fold(&space.lines[c], lc + i as isize, true) else {
                        continue;
                    };
                    let mut p = [0; 3];
                    p[c] = qc + 1;
                    p[u] = qu + 1;
                    p[v] = qv + 1;
                    *shares.entry((c, space.layout.at(p))).or_default() += sc * su * sv * running;
                }
            }
        }
    }
}

/// One segment of a wire: its nodes, length, inductance per length and
/// the E edges it sees.
#[derive(Debug, Clone)]
pub(super) struct Segment {
    pub from: usize,
    pub to: usize,
    /// m.
    pub length: f64,
    /// L', H/m.
    pub inductance: f64,
    /// (component, index, κ ℓ / Δs, κ / A): ⟨E·t⟩ = Σ κ ℓ E / Δs, and the
    /// edge's current density per ampere, A its dual area.
    pub taps: Vec<(Component, usize, f64, f64)>,
    /// A lossy metal's impedance per length, its terms; none for PEC.
    pub terms: Vec<Term>,
    /// Its material's index.
    pub material: usize,
}

/// One term of a wire's impedance per length, R jω / (jω + p), stepped by
/// the trapezoidal rule.
#[derive(Debug, Clone, Copy)]
pub(super) struct Term {
    /// R / (1 + p dt/2), Ω/m.
    pub resistance: f64,
    /// The inductor current's own share from one step to the next.
    pub alpha: f64,
    /// What the step's two currents add to it.
    pub beta: f64,
}

/// A node between segments, or a wire's end.
#[derive(Debug, Clone)]
pub(super) struct Node {
    /// Half the length of the segments it joins, m.
    pub dual: f64,
    /// C', F/m.
    pub capacitance: f64,
    /// On a conductor, or joined to a device's grid node: its charge
    /// flows off, at no potential of its own.
    pub grounded: bool,
}

/// The straight wires of a grid.
#[derive(Debug, Clone, Default)]
pub(super) struct Oblique {
    pub segments: Vec<Segment>,
    pub nodes: Vec<Node>,
}

/// The wires' currents (A, half a step after E) and charges (C); per
/// segment its impedance's inductor currents, and for the energy balance
/// its current at the step's middle (E's time) and the impedance's
/// voltage per length it met, V/m.
#[derive(Debug, Clone, Default)]
pub(super) struct WireState {
    pub current: Vec<f64>,
    pub charge: Vec<f64>,
    pub inductor: Vec<Vec<f64>>,
    pub middle: Vec<f64>,
    pub field: Vec<f64>,
}

/// A wire's path as pieces: (start, unit tangent, length).
fn pieces(points: &[[f64; 3]]) -> Vec<([f64; 3], [f64; 3], f64)> {
    points
        .windows(2)
        .filter_map(|pair| {
            let d: [f64; 3] = std::array::from_fn(|a| pair[1][a] - pair[0][a]);
            let length = d.iter().map(|v| v * v).sum::<f64>().sqrt();
            (length > 0.0).then(|| (pair[0], d.map(|v| v / length), length))
        })
        .collect()
}

/// Where straight wires and wires along the axes join: a wire along the
/// axes' end on a straight wire's path, or a straight wire's end on a run
/// of one along the axes. The mesher puts nodes there, the wire along the
/// axes takes it as joined rather than free, and the straight wire joins
/// it at its grid node, as it does a device's end.
pub(super) fn junctions(materials: &Materials) -> Vec<[f64; 3]> {
    let near =
        |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() <= 1e-9 * (1.0 + a[k].abs()));
    let on_run = |&(axis, from, to): &(usize, [f64; 3], [f64; 3]), at: [f64; 3]| {
        let (lo, hi) = (from[axis].min(to[axis]), from[axis].max(to[axis]));
        (0..3).all(|b| {
            let tolerance = 1e-9 * (1.0 + at[b].abs());
            if b == axis {
                at[b] >= lo - tolerance && at[b] <= hi + tolerance
            } else {
                (at[b] - from[b]).abs() <= tolerance
            }
        })
    };
    let mut found: Vec<[f64; 3]> = Vec::new();
    for wire in materials.wires.iter().filter(|w| w.straight) {
        let path = pieces(&wire.points);
        let scale = wire
            .points
            .iter()
            .flatten()
            .fold(1.0f64, |m, v| m.max(v.abs()));
        let ends = [wire.points.first(), wire.points.last()];
        for other in materials.wires.iter().filter(|w| !w.straight) {
            let (Some(first), Some(last)) = (other.runs.first(), other.runs.last()) else {
                continue;
            };
            for at in [first.1, last.2] {
                if arc_of(&path, at, 1e-9 * scale).is_some() {
                    found.push(at);
                }
            }
            for &at in ends.iter().flatten() {
                if other.runs.iter().any(|run| on_run(run, *at)) {
                    found.push(*at);
                }
            }
        }
    }
    let mut unique: Vec<[f64; 3]> = Vec::new();
    for point in found {
        if !unique.iter().any(|&p| near(p, point)) {
            unique.push(point);
        }
    }
    unique
}

/// The point at arc length `s` along `pieces`.
fn point_at(pieces: &[([f64; 3], [f64; 3], f64)], mut s: f64) -> [f64; 3] {
    for &(start, t, length) in pieces {
        if s <= length {
            return std::array::from_fn(|a| start[a] + s * t[a]);
        }
        s -= length;
    }
    let &(start, t, length) = pieces.last().expect("a piece");
    std::array::from_fn(|a| start[a] + length * t[a])
}

/// The arc length along `pieces` where `point` lies on them, if it does.
fn arc_of(pieces: &[([f64; 3], [f64; 3], f64)], point: [f64; 3], tolerance: f64) -> Option<f64> {
    let mut before = 0.0;
    for &(start, t, length) in pieces {
        let d: [f64; 3] = std::array::from_fn(|a| point[a] - start[a]);
        let along = (0..3).map(|a| d[a] * t[a]).sum::<f64>().clamp(0.0, length);
        let off = (0..3)
            .map(|a| (d[a] - along * t[a]).powi(2))
            .sum::<f64>()
            .sqrt();
        if off <= tolerance {
            return Some(before + along);
        }
        before += length;
    }
    None
}

impl Oblique {
    /// The straight wires of `materials` on `space`'s grid. `devices` are
    /// the elements' and ports' ends: a wire through one joins the device
    /// at its grid node, and leaves a stretch between both a device's
    /// ends to the device; it joins a wire along the axes at its
    /// `junctions` alike.
    pub fn new(
        space: &Space,
        materials: &Materials,
        devices: &[([f64; 3], [f64; 3])],
        junctions: &[[f64; 3]],
        max_frequency: f64,
    ) -> Result<Self, String> {
        let mut joints: Vec<[f64; 3]> = devices.iter().flat_map(|&(a, b)| [a, b]).collect();
        joints.extend(junctions);
        let straight: Vec<&Wire> = materials.wires.iter().filter(|w| w.straight).collect();
        let mut oblique = Self::default();
        if straight.is_empty() {
            return Ok(oblique);
        }
        let cell = |point: [f64; 3]| -> [f64; 3] {
            std::array::from_fn(|a| spline(&space.lines[a], Lattice::Node, point[a]).1)
        };
        let close = |a: [f64; 3], b: [f64; 3]| {
            let h = cell(a);
            (0..3).all(|k| (a[k] - b[k]).abs() <= SAME * h[k])
        };
        let paths: Vec<_> = straight.iter().map(|wire| pieces(&wire.points)).collect();
        for (wire, path) in straight.iter().zip(&paths) {
            if path.is_empty() {
                return Err(format!("straight wire '{}' has no length", wire.name));
            }
            let h = cell(wire.points[0])
                .into_iter()
                .fold(f64::INFINITY, f64::min);
            for &joint in &joints {
                if arc_of(path, joint, SAME * h).is_some() && grid_node(space, joint).is_none() {
                    return Err(format!(
                        "a port or element ends on straight wire '{}' off the mesh lines",
                        wire.name
                    ));
                }
            }
        }
        // Where each wire must have a node: its ends and where others end
        // on it.
        let mut ends: Vec<[f64; 3]> = joints.clone();
        for wire in &straight {
            ends.extend([wire.points[0], *wire.points.last().expect("points")]);
        }
        let joint_at = |point: [f64; 3]| -> Option<[usize; 3]> {
            joints
                .iter()
                .any(|&joint| close(joint, point))
                .then(|| grid_node(space, point))
                .flatten()
        };
        // The grid's nodes for wire points, merged where wires meet.
        let mut points: Vec<[f64; 3]> = Vec::new();
        let mut node_of = |point: [f64; 3], nodes: &mut Vec<Node>| -> usize {
            if let Some(k) = points.iter().position(|&p| close(p, point)) {
                return k;
            }
            points.push(point);
            nodes.push(Node {
                dual: 0.0,
                capacitance: 0.0,
                grounded: false,
            });
            points.len() - 1
        };
        // Per node: the sum of its segments' C' and their count.
        let mut capacitances: Vec<(f64, f64)> = Vec::new();
        for (wire, path) in straight.iter().zip(&paths) {
            let total: f64 = path.iter().map(|piece| piece.2).sum();
            let mut pinned: Vec<f64> = vec![0.0, total];
            for &end in &ends {
                let h = cell(end).into_iter().fold(f64::INFINITY, f64::min);
                if let Some(s) = arc_of(path, end, SAME * h) {
                    pinned.push(s);
                }
            }
            pinned.sort_by(f64::total_cmp);
            pinned.dedup_by(|a, b| (*a - *b).abs() <= SAME * total);
            // The stretches devices take: between both their ends.
            let h = cell(wire.points[0])
                .into_iter()
                .fold(f64::INFINITY, f64::min);
            let taken: Vec<(f64, f64)> = devices
                .iter()
                .filter_map(|&(a, b)| {
                    let (sa, sb) = (arc_of(path, a, SAME * h)?, arc_of(path, b, SAME * h)?);
                    Some((sa.min(sb), sa.max(sb)))
                })
                .collect();
            for span in pinned.windows(2) {
                let (s0, s1) = (span[0], span[1]);
                let tolerance = SAME * total;
                if taken
                    .iter()
                    .any(|&(lo, hi)| s0 >= lo - tolerance && s1 <= hi + tolerance)
                {
                    continue;
                }
                // Segments about a cell long along the path where it starts.
                let middle = point_at(path, (s0 + s1) / 2.0);
                let h = cell(middle);
                let along = {
                    let t = path_tangent(path, (s0 + s1) / 2.0);
                    1.0 / (0..3).map(|a| (t[a] / h[a]).powi(2)).sum::<f64>().sqrt()
                };
                let count = ((s1 - s0) / along).round().max(1.0) as usize;
                let step = (s1 - s0) / count as f64;
                for k in 0..count {
                    let (a, b) = (s0 + k as f64 * step, s0 + (k + 1) as f64 * step);
                    let (pa, pb) = (point_at(path, a), point_at(path, b));
                    let from = node_of(pa, &mut oblique.nodes);
                    let to = node_of(pb, &mut oblique.nodes);
                    let joints = [joint_at(pa), joint_at(pb)];
                    let segment = segment(
                        space,
                        materials,
                        wire,
                        path,
                        (a, b),
                        (from, to),
                        joints,
                        max_frequency,
                    )?;
                    capacitances.resize(oblique.nodes.len(), (0.0, 0.0));
                    let c = segment.1;
                    for node in [from, to] {
                        oblique.nodes[node].dual += step / 2.0;
                        capacitances[node].0 += c;
                        capacitances[node].1 += 1.0;
                    }
                    oblique.segments.push(segment.0);
                }
            }
        }
        for (node, (sum, count)) in oblique.nodes.iter_mut().zip(capacitances) {
            node.capacitance = sum / count;
        }
        // A free end on a conductor, or on an electric face, is grounded.
        let mut degree = vec![0usize; oblique.nodes.len()];
        for segment in &oblique.segments {
            degree[segment.from] += 1;
            degree[segment.to] += 1;
        }
        for (k, &point) in points.iter().enumerate() {
            if joint_at(point).is_some() {
                oblique.nodes[k].grounded = true;
                continue;
            }
            if degree[k] != 1 {
                continue;
            }
            let h = cell(point);
            let on_face = (0..3).any(|a| {
                let line = &space.lines[a];
                [(line.first, 0), (line.last, 1)]
                    .into_iter()
                    .any(|(node, side)| {
                        line.ends[side] == End::Electric
                            && (line.nodes[node] - point[a]).abs() <= SAME * h[a]
                    })
            });
            let conductor = |at: [f64; 3]| materials.values[materials.at(at)][0].pec;
            oblique.nodes[k].grounded = on_face || conductor(point);
        }
        Ok(oblique)
    }

    pub fn state(&self) -> WireState {
        let count = self.segments.len();
        WireState {
            current: vec![0.0; count],
            charge: vec![0.0; self.nodes.len()],
            inductor: self
                .segments
                .iter()
                .map(|segment| vec![0.0; segment.terms.len()])
                .collect(),
            middle: vec![0.0; count],
            field: vec![0.0; count],
        }
    }

    /// A node's potential over the field's at R0, V.
    fn potential(&self, state: &WireState, k: usize) -> f64 {
        let node = &self.nodes[k];
        if node.grounded {
            return 0.0;
        }
        state.charge[k] / (node.capacitance * node.dual)
    }

    /// Steps the currents half a step past E, from E and the charges.
    pub fn step_current(&self, dt: f64, fields: &Fields, state: &mut WireState) {
        for (s, segment) in self.segments.iter().enumerate() {
            let e: f64 = segment
                .taps
                .iter()
                .map(|&(component, index, w, _)| w * fields.at(component, index))
                .sum();
            let drop = self.potential(state, segment.to) - self.potential(state, segment.from);
            let push = e - drop / segment.length;
            if segment.terms.is_empty() {
                state.current[s] += dt / segment.inductance * push;
                continue;
            }
            // L' ∂I/∂t + Σ R (I_mid − I_L) = push, I_L the inductors' at
            // the step's middle, implicit in the step's new current.
            let inductors = &mut state.inductor[s];
            let resistance: f64 = segment.terms.iter().map(|term| term.resistance).sum();
            let memory: f64 = segment
                .terms
                .iter()
                .zip(inductors.iter())
                .map(|(term, current)| term.resistance * current)
                .sum();
            let g = resistance * dt / (2.0 * segment.inductance);
            let before = state.current[s];
            let after =
                ((1.0 - g) * before + dt / segment.inductance * (push + memory)) / (1.0 + g);
            state.current[s] = after;
            state.middle[s] = (before + after) / 2.0;
            state.field[s] = resistance * state.middle[s] - memory;
            for (term, current) in segment.terms.iter().zip(inductors.iter_mut()) {
                *current = term.alpha * *current + term.beta * (before + after);
            }
        }
    }

    /// Gives the currents to E, as E's update takes a current density, and
    /// steps the charges with E.
    pub fn inject(&self, space: &Space, dt: f64, fields: &mut Fields, state: &mut WireState) {
        for (s, segment) in self.segments.iter().enumerate() {
            let current = state.current[s];
            for &(component, index, _, density) in &segment.taps {
                let b = space.entry(component, index).b;
                if b != 0.0 {
                    fields.add_at(component, index, -b * density * current);
                }
            }
            state.charge[segment.from] -= dt * current;
            state.charge[segment.to] += dt * current;
        }
    }

    /// The energy the wires hold, J.
    pub fn energy(&self, state: &WireState) -> f64 {
        let magnetic: f64 = self
            .segments
            .iter()
            .zip(&state.current)
            .map(|(segment, i)| 0.5 * segment.inductance * segment.length * i * i)
            .sum();
        let electric: f64 = (0..self.nodes.len())
            .filter(|&k| !self.nodes[k].grounded)
            .map(|k| 0.5 * state.charge[k] * self.potential(state, k))
            .sum();
        magnetic + electric
    }
}

/// The path's tangent at arc length `s`.
fn path_tangent(pieces: &[([f64; 3], [f64; 3], f64)], mut s: f64) -> [f64; 3] {
    for &(_, t, length) in pieces {
        if s <= length {
            return t;
        }
        s -= length;
    }
    pieces.last().expect("a piece").1
}

/// The segment of `path` from arc length `a` to `b`, between nodes `from`
/// and `to`, and its C' (F/m); a lossy metal's impedance fitted up to
/// `max_frequency` (Hz).
#[allow(clippy::too_many_arguments)]
fn segment(
    space: &Space,
    materials: &Materials,
    wire: &Wire,
    path: &[([f64; 3], [f64; 3], f64)],
    (a, b): (f64, f64),
    (from, to): (usize, usize),
    joints: [Option<[usize; 3]>; 2],
    max_frequency: f64,
) -> Result<(Segment, f64), String> {
    let length = b - a;
    // The share κ of the segment's current on each E edge, deposited so
    // that the grid's charge is the wire's (Esirkepov, 2001): moving a
    // unit of charge along the path, step by step, from one quadratic
    // B-spline at the nodes to the next. Steps of at most half a cell
    // along each axis keep each one's shapes overlapping.
    let mut shares: std::collections::HashMap<(usize, usize), f64> = Default::default();
    let mut before = 0.0;
    for &(start, t, piece) in path {
        let (low, high) = ((a - before).max(0.0), (b - before).min(piece));
        before += piece;
        if high <= low {
            continue;
        }
        let at = |s: f64| -> [f64; 3] { std::array::from_fn(|k| start[k] + s * t[k]) };
        let middle = at((low + high) / 2.0);
        let steps = (0..3)
            .map(|k| {
                let h = spline(&space.lines[k], Lattice::Node, middle[k]).1;
                ((high - low) * t[k].abs() / (0.5 * h)).ceil() as usize
            })
            .max()
            .unwrap_or(1)
            .max(1);
        for n in 0..steps {
            let s0 = low + (high - low) * n as f64 / steps as f64;
            let s1 = low + (high - low) * (n + 1) as f64 / steps as f64;
            deposit(space, at(s0), at(s1), &mut shares);
        }
    }
    // A joint's charge is the grid node's: the current gathers it there
    // from the spline, or spreads it from there.
    let spline_at = |point: [f64; 3]| -> [Vec<(isize, f64)>; 3] {
        std::array::from_fn(|k| node_spline(&space.lines[k], point[k]))
    };
    if let Some(node) = joints[0] {
        transfer(
            space,
            &point_shape(node),
            &spline_at(point_at(path, a)),
            &mut shares,
        );
    }
    if let Some(node) = joints[1] {
        transfer(
            space,
            &spline_at(point_at(path, b)),
            &point_shape(node),
            &mut shares,
        );
    }
    let mut taps: Vec<_> = shares
        .into_iter()
        .filter(|&(_, share)| share != 0.0)
        .map(|((c, index), share)| {
            let component = Component::along(true, c);
            let p = space.layout.point(index);
            let edge = space.length[c][Lattice::Cell.index()][p[c]];
            let area: f64 = (0..3)
                .filter(|&o| o != c)
                .map(|o| space.length[o][Lattice::Node.index()][p[o]])
                .product();
            (component, index, share * edge / length, share / area)
        })
        .collect();
    taps.sort_by_key(|&(component, index, ..)| (component.index(), index));
    // ln R0: each component's across its axis, at the middle, weighted by
    // the tangent's share along it.
    let middle = point_at(path, (a + b) / 2.0);
    let chord: [f64; 3] = {
        let (p, q) = (point_at(path, a), point_at(path, b));
        let d: [f64; 3] = std::array::from_fn(|k| q[k] - p[k]);
        let n = d.iter().map(|v| v * v).sum::<f64>().sqrt();
        d.map(|v| v / n)
    };
    let mut log_r0 = 0.0;
    for (c, along) in chord.into_iter().enumerate() {
        let share = along * along;
        if share == 0.0 {
            continue;
        }
        let (u, v) = ((c + 1) % 3, (c + 2) % 3);
        let (wu, hu) = spline(&space.lines[u], Lattice::Node, middle[u]);
        let (wv, hv) = spline(&space.lines[v], Lattice::Node, middle[v]);
        let mut sum = 0.0;
        for &(pu, au) in &wu {
            for &(pv, av) in &wv {
                for &(qu, bu) in &wu {
                    for &(qv, bv) in &wv {
                        sum += au * av * bu * bv * lattice_green(pu.abs_diff(qu), pv.abs_diff(qv));
                    }
                }
            }
        }
        log_r0 += share * ((hu * hv).sqrt().ln() + 2.0 * std::f64::consts::PI * sum - LATTICE_LOG);
    }
    let log = log_r0 - wire.radius.ln();
    if log < LEAST_LOG {
        return Err(format!(
            "straight wire '{}' of radius {} m is as thick as its cells: refine the mesh, or \
             make it a tube",
            wire.name, wire.radius
        ));
    }
    let medium = &materials.media[materials.at(middle)];
    let two_pi = 2.0 * std::f64::consts::PI;
    // The surface's impedance over the wire's girth, as the walls fit it:
    // each admittance branch L, R = p L gives R' jω/(jω + p), R' = μ/(σ L).
    let terms = match materials.axes[0].list[wire.material].metal {
        Some((sigma, mu_r)) => {
            lossy_metal::fit(sigma, mu_r, SURFACE_BAND * max_frequency, max_frequency)
                .into_iter()
                .map(|branch| {
                    let pole = branch.resistance / branch.inductance;
                    let resistance =
                        mu_r * MU_0 / (sigma * branch.inductance) / (two_pi * wire.radius);
                    let half = pole * space.dt / 2.0;
                    Term {
                        resistance: resistance / (1.0 + half),
                        alpha: (1.0 - half) / (1.0 + half),
                        beta: half / (1.0 + half),
                    }
                })
                .collect()
        }
        None => Vec::new(),
    };
    Ok((
        Segment {
            from,
            to,
            length,
            inductance: medium.mu * log / two_pi,
            taps,
            terms,
            material: wire.material,
        },
        two_pi * medium.eps / log,
    ))
}

//! Conductors' surfaces for surface current and charge monitors
//! ([design](../../../book/src/design/surface-currents.md)): in 2D, the
//! pieces of the outlines where a conductor lies on one side and not the
//! other, each taken once, with its normal out of the conductor.

use super::{grid::Line, medium::Materials};
use crate::data::{
    facets::Edge,
    geometry::{Point, Region},
};

/// The most pieces one object gives; past it, they grow.
const MAX_EDGES: usize = 200_000;

/// How far either side of a piece its sides are read, as a share of its
/// step: well inside a sheet of a tenth of a cell.
const NUDGE: f64 = 1e-3;

/// A piece of a conductor's surface.
#[derive(Debug, Clone, Copy)]
pub(super) struct ConductorEdge {
    pub edge: Edge,
    /// Out of the conductor, (x, z).
    pub normal: [f64; 2],
    /// How fast that normal turns along the surface, 1/m: 1/r round a
    /// round conductor.
    pub curvature: f64,
    /// The conductor's material index.
    pub material: usize,
}

/// Every conductor's surface inside `region`, pieces about the cells long.
pub(super) fn conductor_edges(
    materials: &Materials,
    [x, z]: [&Line; 2],
    region: Option<&Region<f64>>,
) -> Vec<ConductorEdge> {
    let conductor = |material: usize| materials.material(material).pec;
    let objects = &materials.objects;
    let conductors: Vec<[f64; 4]> = objects
        .iter()
        .filter(|(_, _, material)| conductor(*material))
        .map(|(_, bounds, _)| *bounds)
        .collect();
    let touches = |a: &[f64; 4], b: &[f64; 4]| (0..2).all(|i| a[i] <= b[i + 2] && a[i + 2] >= b[i]);
    let inside = |at: [f64; 2]| {
        region.is_none_or(|region| {
            let lows = [region.min.x, region.min.z];
            let highs = [region.max.x, region.max.z];
            (0..2).all(|i| {
                lows[i].is_none_or(|low| at[i] >= low) && highs[i].is_none_or(|high| at[i] <= high)
            })
        })
    };
    let contains = |object: usize, at: [f64; 2]| {
        let (outline, b, _) = &objects[object];
        (0..2).all(|i| at[i] >= b[i] && at[i] <= b[i + 2])
            && outline.contains(&Point::xz(at[0], at[1]))
    };
    // A side on the grid's own boundary, as a plate across a periodic
    // cell, is no surface.
    let lines = [x, z];
    let within = |at: [f64; 2]| {
        (0..2).all(|i| {
            let line = lines[i];
            at[i] > line.nodes[line.first] && at[i] < line.nodes[line.last]
        })
    };
    // The object in front at a point, as `Materials::at` resolves them.
    let front = |at: [f64; 2]| (0..objects.len()).rev().find(|&k| contains(k, at));

    let mut out = Vec::new();
    for (k, (outline, bounds, material)) in objects.iter().enumerate() {
        // Only a conductor's sides, or those a conductor may border.
        if !conductor(*material) && !conductors.iter().any(|c| touches(c, bounds)) {
            continue;
        }
        let mut step = cell_across(lines, bounds);
        let mut edges = outline.edges(step);
        while edges.len() > MAX_EDGES {
            step *= 1.5;
            edges = outline.edges(step);
        }
        let nudge = NUDGE * step;
        for edge in edges {
            if !inside(edge.at) {
                continue;
            }
            let side = |sign: f64| -> [f64; 2] {
                std::array::from_fn(|i| edge.at[i] + sign * nudge * edge.normal[i])
            };
            if !within(side(1.0)) || !within(side(-1.0)) {
                continue;
            }
            let at = |p: [f64; 2]| materials.at(p[0], p[1]);
            let (plus, minus) = (at(side(1.0)), at(side(-1.0)));
            if conductor(plus) == conductor(minus) {
                continue;
            }
            // Out of the conductor.
            let (sign, metal) = match conductor(plus) {
                true => (-1.0, plus),
                false => (1.0, minus),
            };
            let outward = side(sign);
            let behind = side(-sign);
            let passes = |object: usize| contains(object, outward) != contains(object, behind);
            let kept = match front(behind) {
                // The conductor's own side.
                Some(winner) if winner == k => true,
                // The conductor has a side of its own here.
                Some(winner) if passes(winner) => false,
                // Another object's side bounds the conductor: the last
                // object with a side here takes it, once.
                _ => (k + 1..objects.len()).all(|later| !passes(later)),
            };
            if kept {
                out.push(ConductorEdge {
                    edge,
                    normal: edge.normal.map(|v| sign * v),
                    curvature: sign * edge.curvature,
                    material: metal,
                });
            }
        }
    }
    out
}

/// The mean cell across an object's box: per axis the mean spacing of the
/// lines inside it (the cell around it when none are), the smaller of the
/// two.
fn cell_across(lines: [&Line; 2], bounds: &[f64; 4]) -> f64 {
    (0..2)
        .map(|axis| {
            let line = lines[axis];
            let nodes = &line.nodes[line.first..=line.last];
            let (low, high) = (bounds[axis], bounds[axis + 2]);
            let within: Vec<f64> = nodes
                .iter()
                .copied()
                .filter(|&x| x >= low && x <= high)
                .collect();
            if within.len() >= 2 {
                (within[within.len() - 1] - within[0]) / (within.len() - 1) as f64
            } else {
                cell_at(line, (low + high) / 2.0)
            }
        })
        .fold(f64::INFINITY, f64::min)
}

/// The size of the cell holding `x` along a line, the nearest at its ends.
pub(super) fn cell_at(line: &Line, x: f64) -> f64 {
    let nodes = &line.nodes[line.first..=line.last];
    if nodes.len() < 2 {
        return f64::INFINITY;
    }
    let i = nodes
        .partition_point(|&node| node <= x)
        .clamp(1, nodes.len() - 1);
    nodes[i] - nodes[i - 1]
}

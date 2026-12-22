//! Conductors' surfaces for surface current and charge monitors
//! ([design](../../../book/src/design/surface-currents.md)): the solids'
//! facets where a conductor lies on one side and not the other, each
//! surface taken once, with its normal out of the conductor.

use super::medium::Materials;
use crate::data::{
    facets::Facet,
    geometry::{Point, Region},
};
use odezva_fdtd::grid::Line;

/// The most facets one object gives; past it, they grow.
const MAX_FACETS: usize = 400_000;

/// How far either side of a facet its sides are read, as a share of its
/// step: well inside a sheet of a tenth of a cell.
const NUDGE: f64 = 1e-3;

/// A facet of a conductor's surface.
#[derive(Debug, Clone, Copy)]
pub(super) struct ConductorFacet {
    pub facet: Facet,
    /// Out of the conductor.
    pub normal: [f64; 3],
    /// The facet's shape operator for that normal.
    pub shape: [[f64; 3]; 3],
    /// The conductor's material index.
    pub material: usize,
}

/// Every conductor's surface inside `region`, facets about the cells
/// across.
pub(super) fn conductor_facets(
    materials: &Materials,
    lines: &[Line; 3],
    region: Option<&Region<f64>>,
) -> Vec<ConductorFacet> {
    let conductor = |material: usize| materials.values[material][0].pec;
    let objects = &materials.objects;
    let conductors: Vec<[f64; 6]> = objects
        .iter()
        .filter(|(_, _, material)| conductor(*material))
        .map(|(_, bounds, _)| *bounds)
        .collect();
    let touches = |a: &[f64; 6], b: &[f64; 6]| (0..3).all(|i| a[i] <= b[i + 3] && a[i + 3] >= b[i]);
    let inside = |at: [f64; 3]| {
        region.is_none_or(|region| {
            let bound = |value: Option<f64>| value;
            let lows = [region.min.x, region.min.y, region.min.z].map(bound);
            let highs = [region.max.x, region.max.y, region.max.z].map(bound);
            (0..3).all(|i| {
                lows[i].is_none_or(|low| at[i] >= low) && highs[i].is_none_or(|high| at[i] <= high)
            })
        })
    };
    let contains = |object: usize, at: [f64; 3]| {
        let (outline, b, _) = &objects[object];
        (0..3).all(|i| at[i] >= b[i] && at[i] <= b[i + 3])
            && outline.contains(&Point {
                anchor: None,
                x: Some(at[0]),
                y: Some(at[1]),
                z: Some(at[2]),
            })
    };
    // A face on the grid's own boundary, as a plate across a periodic
    // cell, is no surface.
    let within = |at: [f64; 3]| {
        (0..3).all(|i| {
            let line = &lines[i];
            at[i] > line.nodes[line.first] && at[i] < line.nodes[line.last]
        })
    };
    // The object in front at a point, as `Materials::at` resolves them.
    let front = |at: [f64; 3]| (0..objects.len()).rev().find(|&k| contains(k, at));

    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (k, (outline, bounds, material)) in objects.iter().enumerate() {
        // Only a conductor's faces, or those a conductor may border.
        if !conductor(*material) && !conductors.iter().any(|c| touches(c, bounds)) {
            continue;
        }
        let mut step = cell_across(lines, bounds);
        let mut facets = outline.facets(step);
        while facets.len() > MAX_FACETS {
            step *= 1.5;
            facets = outline.facets(step);
        }
        let nudge = NUDGE * step;
        // An opaque sheet has no inside: each of its faces carries the
        // current on its own side, unless a later sheet covers the spot.
        let flat = (0..3).find(|&i| bounds[i] == bounds[i + 3]);
        for facet in facets {
            if !inside(facet.at) {
                continue;
            }
            if let Some(axis) = flat {
                if !conductor(*material) {
                    break;
                }
                let covered = (k + 1..objects.len()).any(|later| {
                    let b = &objects[later].1;
                    b[axis] == b[axis + 3] && contains(later, facet.at)
                });
                if facet.normal[axis].abs() < 0.5 || covered {
                    continue;
                }
                for sign in [1.0, -1.0] {
                    let mut normal = [0.0; 3];
                    normal[axis] = sign;
                    let beside: [f64; 3] = std::array::from_fn(|i| facet.at[i] + nudge * normal[i]);
                    let key = (facet.at.map(f64::to_bits), sign > 0.0);
                    if within(beside) && !conductor(materials.at(beside)) && seen.insert(key) {
                        out.push(ConductorFacet {
                            facet,
                            normal,
                            shape: [[0.0; 3]; 3],
                            material: *material,
                        });
                    }
                }
                continue;
            }
            let side = |sign: f64| -> [f64; 3] {
                std::array::from_fn(|i| facet.at[i] + sign * nudge * facet.normal[i])
            };
            if !within(side(1.0)) || !within(side(-1.0)) {
                continue;
            }
            let (plus, minus) = (materials.at(side(1.0)), materials.at(side(-1.0)));
            if conductor(plus) == conductor(minus) {
                continue;
            }
            // Out of the conductor.
            let (sign, metal) = match conductor(plus) {
                true => (-1.0, plus),
                false => (1.0, minus),
            };
            let normal = facet.normal.map(|v| sign * v);
            let shape = facet.shape.map(|row| row.map(|v| sign * v));
            let outward = side(sign);
            let behind = side(-sign);
            let passes = |object: usize| contains(object, outward) != contains(object, behind);
            let winner = front(behind);
            let kept = match winner {
                // The conductor's own face.
                Some(winner) if winner == k => true,
                // The conductor has a face of its own here.
                Some(winner) if passes(winner) => false,
                // Another object's face bounds the conductor: the last
                // object with a face here takes it, once.
                _ => (k + 1..objects.len()).all(|later| !passes(later)),
            };
            if kept {
                out.push(ConductorFacet {
                    facet,
                    normal,
                    shape,
                    material: metal,
                });
            }
        }
    }
    out
}

/// The mean cell across an object's box: per axis the mean spacing of the
/// lines inside it (the cell around it when none are), the smallest of
/// the three.
fn cell_across(lines: &[Line; 3], bounds: &[f64; 6]) -> f64 {
    (0..3)
        .map(|axis| {
            let nodes = &lines[axis].nodes[lines[axis].first..=lines[axis].last];
            let (low, high) = (bounds[axis], bounds[axis + 3]);
            let within: Vec<f64> = nodes
                .iter()
                .copied()
                .filter(|&x| x >= low && x <= high)
                .collect();
            if within.len() >= 2 {
                (within[within.len() - 1] - within[0]) / (within.len() - 1) as f64
            } else {
                cell_at(&lines[axis], (low + high) / 2.0)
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

//! What the recording asks of the 1D FDTD: where its values are, and what
//! they are at a step.
//!
//! A run is one or two scalar pairs, each along an axis p, so values are
//! expanded to Cartesian components here: E along p, H along ẑ × p.

use super::{
    Polarization, Port, RunAxis,
    elements::{self, Elements},
    general::Point,
    grid::{End, Grid},
    medium::Materials,
};
use crate::{
    data::{domain::Face, material::MaterialId},
    jobs::results::{Array, Grid as ResultGrid},
    recording::{Exit, ExitKind, Fields, Frame, Loss, Lossy, Mesh, Placement, ReferencePlane},
};
use std::ops::{Add, Mul};

/// How one value is taken from a staggered array.
#[derive(Debug, Clone, Copy)]
pub(super) enum Stencil {
    Zero,
    One(usize),
    Two(usize, f64, usize, f64),
}

impl Stencil {
    /// Linear interpolation over sorted `points` at `z`, clamped to the ends.
    fn locate(points: &[f64], z: f64) -> Self {
        let last = points.len() - 1;
        if z <= points[0] {
            return Stencil::One(0);
        }
        if z >= points[last] {
            return Stencil::One(last);
        }
        let i = points.partition_point(|&point| point <= z) - 1;
        let weight = (z - points[i]) / (points[i + 1] - points[i]);
        match weight {
            0.0 => Stencil::One(i),
            _ => Stencil::Two(i, 1.0 - weight, i + 1, weight),
        }
    }

    /// H at node `i`, between the adjacent cell centers; zero on a magnetic
    /// wall.
    fn node_h(grid: &Grid, i: usize) -> Self {
        let cells = grid.h.len();
        let periodic = grid.low == End::Periodic;
        let left = match i {
            0 if periodic => Some(cells - 1),
            0 => None,
            _ => Some(i - 1),
        };
        let right = match i {
            _ if i < cells => Some(i),
            _ if periodic => Some(0),
            _ => None,
        };
        match (left, right) {
            (Some(l), Some(r)) => {
                let (hl, hr) = (grid.h[l], grid.h[r]);
                Stencil::Two(l, hr / (hl + hr), r, hl / (hl + hr))
            }
            (Some(only), None) if grid.high != End::Magnetic => Stencil::One(only),
            (None, Some(only)) if grid.low != End::Magnetic => Stencil::One(only),
            _ => Stencil::Zero,
        }
    }

    /// The value of `value`, a function of the node or cell index.
    pub(super) fn with(self, value: impl Fn(usize) -> f64) -> f64 {
        match self {
            Stencil::Zero => 0.0,
            Stencil::One(i) => value(i),
            Stencil::Two(a, wa, b, wb) => value(a) * wa + value(b) * wb,
        }
    }

    pub(super) fn at<T: Copy + Default + Add<Output = T> + Mul<f64, Output = T>>(
        self,
        values: &[T],
    ) -> T {
        match self {
            Stencil::Zero => T::default(),
            Stencil::One(i) => values[i],
            Stencil::Two(a, wa, b, wb) => values[a] * wa + values[b] * wb,
        }
    }
}

pub(super) struct TapPoint {
    pub e: Stencil,
    pub h: Stencil,
}

/// Where a wave leaves: the node it is taken at, and what it is projected
/// on: a port's polarization, or for a face one of the run's axes.
pub(super) struct ExitPoint {
    pub node: usize,
    pub along: Along,
    pub eta: f64,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Along {
    Polarization(Polarization),
    Axis(usize),
}

/// A lossy scalar: E at a node, H at a cell, or a lumped element by its
/// index.
#[derive(Debug, Clone, Copy)]
pub(super) enum LossPoint {
    Node(usize),
    Cell(usize),
    Element(usize),
}

pub(super) struct FdtdMesh<'a> {
    grid: &'a Grid,
    /// As E along each axis sees them.
    materials: [&'a Materials; 2],
    ports: &'a [Port],
    elements: &'a Elements,
    pub taps: Vec<Vec<TapPoint>>,
    pub exits: Vec<ExitPoint>,
    /// Each lossy scalar, with the axis it is on.
    pub lossy: Vec<(usize, LossPoint)>,
    /// How many axes runs may have: 2 when a run drives along two.
    axes: usize,
}

impl<'a> FdtdMesh<'a> {
    pub fn new(
        grid: &'a Grid,
        materials: [&'a Materials; 2],
        ports: &'a [Port],
        elements: &'a Elements,
        axes: usize,
    ) -> Self {
        let mut exits: Vec<ExitPoint> = ports
            .iter()
            .map(|port| ExitPoint {
                node: port.node,
                along: Along::Polarization(port.polarization),
                eta: port.eta,
            })
            .collect();
        for (open, node, cell) in [
            (grid.first > 0, grid.first, grid.first),
            (grid.last + 1 < grid.nodes(), grid.last, grid.last - 1),
        ] {
            if !open {
                continue;
            }
            let here: Vec<&Port> = ports.iter().filter(|port| port.node == node).collect();
            match here.first() {
                // Power leaves along both axes; each is an exit.
                None => {
                    for axis in 0..axes {
                        exits.push(ExitPoint {
                            node,
                            along: Along::Axis(axis),
                            eta: grid.cells[cell].eta(),
                        });
                    }
                }
                // With two axes, what a port's modes do not take leaves
                // through its face too.
                Some(port) if axes == 2 => {
                    let along = port.polarization;
                    let spanned = here
                        .iter()
                        .any(|other| other.polarization.along(along).abs() < 1.0 - 1e-9);
                    if !spanned {
                        exits.push(ExitPoint {
                            node,
                            along: Along::Polarization(along.turned(std::f64::consts::FRAC_PI_2)),
                            eta: port.eta,
                        });
                    }
                }
                Some(_) => {}
            }
        }
        Self {
            grid,
            materials,
            ports,
            elements,
            taps: Vec::new(),
            exits,
            lossy: Vec::new(),
            axes,
        }
    }

    /// The model id of each material, by index.
    fn material_ids(&self) -> Vec<MaterialId> {
        let mut ids = vec![MaterialId(0); self.materials[0].list.len()];
        for (&id, &index) in &self.materials[0].ids {
            ids[index] = id;
        }
        ids
    }
}

impl Mesh for FdtdMesh<'_> {
    fn tap(&mut self, placement: &Placement) -> Result<ResultGrid<Array>, String> {
        let grid = self.grid;
        let (points, positions) = match placement {
            Placement::Point(point) => {
                let z = point.z.unwrap_or_default();
                let centers: Vec<f64> = (0..grid.h.len()).map(|j| grid.center(j)).collect();
                let point = TapPoint {
                    e: Stencil::locate(&grid.x, z),
                    h: Stencil::locate(&centers, z),
                };
                (vec![point], vec![z])
            }
            Placement::Surface(_) => {
                return Err("1D has no conductors' surfaces to record".into());
            }
            Placement::Region(region) => {
                let nodes = monitor_nodes(
                    grid,
                    region
                        .as_ref()
                        .and_then(|region| Some((region.min.z?, region.max.z?))),
                );
                let points = nodes
                    .clone()
                    .map(|i| TapPoint {
                        e: Stencil::One(i),
                        h: Stencil::node_h(grid, i),
                    })
                    .collect();
                (points, grid.x[nodes].to_vec())
            }
        };
        self.taps.push(points);
        Ok(ResultGrid::z(Array::real("m", positions)))
    }

    fn exits(&self) -> Vec<Exit> {
        let faces = [(self.grid.first, Face::ZMin), (self.grid.last, Face::ZMax)];
        self.exits
            .iter()
            .enumerate()
            .map(|(index, exit)| Exit {
                kind: match self.ports.get(index) {
                    Some(port) => ExitKind::Port {
                        terminal: port.terminal,
                        reference_impedance: port.reference_impedance,
                        reference: ReferencePlane::Delay(port.reference_delay),
                    },
                    None => ExitKind::Face(
                        faces
                            .iter()
                            .find(|(node, _)| *node == exit.node)
                            .map_or(Face::ZMin, |(_, face)| *face),
                    ),
                },
                eta: exit.eta,
                basis: Vec::new(),
                phased: None,
                scales: Vec::new(),
                cutoff: 0.0,
                line: None,
            })
            .collect()
    }

    fn lossy(&mut self) -> Vec<Lossy> {
        let grid = self.grid;
        let ids = self.material_ids();
        let periodic = grid.low == End::Periodic;
        let mut lossy = Vec::new();
        // Each axis's materials say where it loses.
        for axis in 0..self.axes {
            let list = &self.materials[axis].list;
            // Nodes, with the half of each interior cell beside them.
            for i in grid.first..=grid.last {
                if grid.node_pec[i] || (periodic && i == grid.last) {
                    continue;
                }
                let left = match i {
                    _ if i > grid.first => Some(i - 1),
                    0 if periodic => Some(grid.h.len() - 1),
                    _ => None,
                };
                let right = (i < grid.last).then_some(i);
                let sides: Vec<usize> = left.into_iter().chain(right).collect();
                let volume: f64 = sides.iter().map(|&j| grid.h[j] / 2.0).sum();
                let (mut conduction, mut dispersive) = (false, false);
                let mut shares = Vec::new();
                for &j in &sides {
                    let material = &list[grid.cells[j].material];
                    let (current, polarized) = material.electric_losses();
                    if current || polarized {
                        shares.push((ids[grid.cells[j].material], grid.h[j]));
                    }
                    conduction |= current;
                    dispersive |= polarized;
                }
                if shares.is_empty() {
                    continue;
                }
                normalize(&mut shares);
                self.lossy.push((axis, LossPoint::Node(i)));
                lossy.push(Lossy {
                    magnetic: false,
                    volume,
                    shares,
                    conduction,
                    dispersive,
                    element: None,
                    booked: false,
                });
            }
            for j in grid.first..grid.last {
                let material = &list[grid.cells[j].material];
                let (conduction, dispersive) = material.magnetic_losses();
                if conduction || dispersive {
                    self.lossy.push((axis, LossPoint::Cell(j)));
                    lossy.push(Lossy {
                        magnetic: true,
                        volume: grid.h[j],
                        shares: vec![(ids[grid.cells[j].material], 1.0)],
                        conduction,
                        dispersive,
                        element: None,
                        booked: false,
                    });
                }
            }
        }
        // A sheet: per unit area, its voltage E and its current.
        // A lossy metal's surface is its material's.
        for (k, element) in self.elements.list.iter().enumerate() {
            let (shares, element) = match element.owner {
                elements::Owner::Element(id) => (Vec::new(), Some(id)),
                elements::Owner::Surface(id) => (vec![(id, 1.0)], None),
                _ => continue,
            };
            for axis in 0..self.axes {
                self.lossy.push((axis, LossPoint::Element(k)));
                lossy.push(Lossy {
                    magnetic: false,
                    volume: 1.0,
                    shares: shares.clone(),
                    conduction: true,
                    dispersive: false,
                    element,
                    booked: true,
                });
            }
        }
        lossy
    }
}

/// Shares that sum to 1.
fn normalize(shares: &mut Vec<(MaterialId, f64)>) {
    // Two sides of one material are one share.
    let mut merged: Vec<(MaterialId, f64)> = Vec::new();
    for &(id, weight) in shares.iter() {
        match merged.iter_mut().find(|(known, _)| *known == id) {
            Some((_, total)) => *total += weight,
            None => merged.push((id, weight)),
        }
    }
    let total: f64 = merged.iter().map(|(_, weight)| weight).sum();
    for (_, weight) in &mut merged {
        *weight /= total;
    }
    *shares = merged;
}

/// The nodes a monitor records: those of the domain within `z` (m), or the
/// node nearest when none is.
fn monitor_nodes(grid: &Grid, z: Option<(f64, f64)>) -> std::ops::RangeInclusive<usize> {
    let all = grid.first..=grid.last;
    let Some((min, max)) = z else {
        return all;
    };
    // Coordinates that differ by rounding alone count as equal.
    let slack = 1e-9 * (grid.x[grid.last] - grid.x[grid.first]);
    let inside: Vec<usize> = all
        .clone()
        .filter(|&i| grid.x[i] >= min - slack && grid.x[i] <= max + slack)
        .collect();
    match (inside.first(), inside.last()) {
        (Some(&first), Some(&last)) => first..=last,
        _ => {
            let middle = (min + max) / 2.0;
            let nearest = all
                .min_by(|&a, &b| {
                    (grid.x[a] - middle)
                        .abs()
                        .total_cmp(&(grid.x[b] - middle).abs())
                })
                .expect("a domain has nodes");
            nearest..=nearest
        }
    }
}

/// What an ideal source drives.
#[derive(Debug, Clone, Copy)]
pub(super) enum Driven {
    /// A sheet, among the elements.
    Sheet(usize),
    /// A current density, among the problem's.
    Density(usize),
}

/// What a run's views share.
pub(super) struct Viewer<'a> {
    pub mesh: &'a FdtdMesh<'a>,
    /// Per drive: the node its incident wave enters at, and its E there
    /// for a drive value of 1; 0 for an ideal source.
    pub incident: Vec<(usize, f64)>,
    /// Per drive: what an ideal source drives.
    pub driven: Vec<Option<Driven>>,
    /// The general point of each lossy scalar, if it has one.
    pub general_points: Vec<Option<usize>>,
}

impl Viewer<'_> {
    /// The fields of `axes` now, for the drives' values `drives`.
    pub fn view<'v>(&'v self, axes: &'v [RunAxis<'v>], drives: &[f64]) -> View<'v> {
        View {
            mesh: self.mesh,
            axes,
            incident: axes
                .iter()
                .map(|axis| {
                    self.incident
                        .iter()
                        .zip(drives)
                        .zip(&axis.shares)
                        .map(|((&(node, amplitude), &value), &share)| {
                            (node, amplitude * value * share)
                        })
                        .collect()
                })
                .collect(),
            driven: &self.driven,
            general_points: &self.general_points,
        }
    }
}

/// The fields of a run at one step, after the E update: E at t, H at
/// t − dt/2 with the incident wave added in the scattered-field cell.
pub(super) struct View<'a> {
    pub mesh: &'a FdtdMesh<'a>,
    pub axes: &'a [RunAxis<'a>],
    /// Per axis, per drive: the node its incident wave enters at, and its
    /// E there now along the axis.
    pub incident: Vec<Vec<(usize, f64)>>,
    /// Per drive: what an ideal source drives.
    pub driven: &'a [Option<Driven>],
    /// The general point of each lossy scalar, if it has one.
    pub general_points: &'a [Option<usize>],
}

impl Fields<f64> for View<'_> {
    fn sample(&self, tap: usize, frame: &mut Frame<f64>) {
        for index in 0..self.mesh.taps[tap].len() {
            frame.e[index] = [0.0; 3];
            frame.h[index] = [0.0; 3];
            frame.d[index] = [0.0; 3];
            frame.p[index] = [0.0; 3];
            frame.b[index] = [0.0; 3];
            frame.m[index] = [0.0; 3];
        }
        for axis in self.axes {
            let (general, grid) = (&axis.general, axis.grid);
            let Polarization { cos, sin } = axis.polarization;
            let d = |i: usize| {
                general
                    .node(i)
                    .map_or(grid.node_eps[i] * axis.e[i], Point::flux)
            };
            let p = |i: usize| general.node(i).map_or(0.0, Point::polarization);
            let b = |j: usize| {
                general
                    .cell(j)
                    .map_or(grid.cells[j].mu * axis.h[j], Point::flux)
            };
            let m = |j: usize| general.cell(j).map_or(0.0, Point::polarization);
            let add_electric = |sum: &mut [f64; 3], value: f64| {
                sum[0] += value * cos;
                sum[1] += value * sin;
            };
            let add_magnetic = |sum: &mut [f64; 3], value: f64| {
                sum[0] -= value * sin;
                sum[1] += value * cos;
            };
            for (index, point) in self.mesh.taps[tap].iter().enumerate() {
                add_electric(&mut frame.e[index], point.e.at(&axis.e));
                add_magnetic(&mut frame.h[index], point.h.at(&axis.h));
                add_electric(&mut frame.d[index], point.e.with(d));
                add_electric(&mut frame.p[index], point.e.with(p));
                add_magnetic(&mut frame.b[index], point.h.with(b));
                add_magnetic(&mut frame.m[index], point.h.with(m));
            }
        }
        // Conductivities are the first axis's: with anisotropic materials
        // that is x.
        let axis = &self.axes[0];
        let sigma_m = |j: usize| {
            axis.general
                .cell(j)
                .map_or(axis.grid.cells[j].sigma_m, Point::conductivity)
        };
        for (index, point) in self.mesh.taps[tap].iter().enumerate() {
            frame.sigma[index] = point.e.at(&axis.sigma);
            frame.sigma_m[index] = point.h.with(sigma_m);
        }
    }

    fn waves(&self, outgoing: &mut [f64]) {
        for (wave, exit) in outgoing.iter_mut().zip(&self.mesh.exits) {
            *wave = 0.0;
            for (index, axis) in self.axes.iter().enumerate() {
                let along = match exit.along {
                    Along::Polarization(polarization) => polarization.along(axis.polarization),
                    Along::Axis(own) if own == index => 1.0,
                    Along::Axis(_) => continue,
                };
                let own: f64 = self.incident[index]
                    .iter()
                    .filter(|(node, _)| *node == exit.node)
                    .map(|(_, value)| value)
                    .sum();
                *wave += along * (axis.e[exit.node] - own) / exit.eta.sqrt();
            }
        }
    }

    fn source(&self, drive: usize) -> Option<(f64, f64)> {
        let sheet = match (*self.driven.get(drive)?)? {
            Driven::Sheet(sheet) => sheet,
            // The mean E against K, weighted by |K|, and Σ|K|: their
            // product is −Σ E·K, the power it delivers.
            Driven::Density(index) => {
                let density = &self.axes[0].densities.list[index];
                if density.total == 0.0 {
                    return Some((0.0, 0.0));
                }
                let work: f64 = self
                    .axes
                    .iter()
                    .map(|axis| {
                        let share = axis.shares[drive];
                        density
                            .nodes
                            .iter()
                            .map(|&(i, k)| axis.e[i] * share * k)
                            .sum::<f64>()
                    })
                    .sum();
                return Some((
                    -work / density.total,
                    density.total * self.axes[0].currents[drive],
                ));
            }
        };
        let axis = self
            .axes
            .iter()
            .find(|axis| axis.lumped.acts(sheet))
            .unwrap_or(&self.axes[0]);
        Some(
            axis.lumped
                .delivered(sheet, &elements::gather(&axis.lumped, &axis.e)),
        )
    }

    fn losses(&self, losses: &mut [Loss<f64>]) {
        for ((loss, &(index, point)), general) in losses
            .iter_mut()
            .zip(&self.mesh.lossy)
            .zip(self.general_points)
        {
            // An axis the run does not drive has no field.
            let Some(axis) = self.axes.get(index) else {
                *loss = Loss {
                    field: 0.0,
                    current: 0.0,
                    polarization: 0.0,
                };
                continue;
            };
            *loss = match point {
                LossPoint::Node(i) => Loss {
                    field: axis.e[i],
                    current: axis.sigma[i] * axis.e[i],
                    polarization: general.map_or(0.0, |k| axis.general.nodes[k].polarization()),
                },
                LossPoint::Element(k) => {
                    let (field, current) = axis.lumped.loss(k);
                    Loss {
                        field,
                        current,
                        polarization: 0.0,
                    }
                }
                LossPoint::Cell(j) => {
                    let (sigma_m, polarization) = match general {
                        Some(k) => {
                            let point = &axis.general.cells[*k];
                            (point.conductivity(), point.polarization())
                        }
                        None => (axis.grid.cells[j].sigma_m, 0.0),
                    };
                    Loss {
                        field: axis.h[j],
                        current: sigma_m * axis.h[j],
                        polarization,
                    }
                }
            };
        }
    }
}

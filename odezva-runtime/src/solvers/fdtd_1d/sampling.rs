//! What the recording asks of the 1D FDTD: where its values are, and what
//! they are at a step.
//!
//! The run is one scalar pair along its polarization p, so values are
//! expanded to Cartesian components here: E along p, H along ẑ × p.

use super::{
    Polarization, Port,
    elements::{self, Elements},
    general::{General, Point},
    grid::{End, Grid},
    medium::Materials,
};
use crate::{
    data::{domain::Face, material::MaterialId},
    jobs::results::{Array, Grid as ResultGrid},
    recording::{Exit, ExitKind, Fields, Frame, Loss, Lossy, Mesh, Placement},
};
use std::ops::{Add, Mul};

/// How one value is taken from a staggered array.
#[derive(Debug, Clone, Copy)]
enum Stencil {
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
    fn with(self, value: impl Fn(usize) -> f64) -> f64 {
        match self {
            Stencil::Zero => 0.0,
            Stencil::One(i) => value(i),
            Stencil::Two(a, wa, b, wb) => value(a) * wa + value(b) * wb,
        }
    }

    fn at<T: Copy + Default + Add<Output = T> + Mul<f64, Output = T>>(self, values: &[T]) -> T {
        match self {
            Stencil::Zero => T::default(),
            Stencil::One(i) => values[i],
            Stencil::Two(a, wa, b, wb) => values[a] * wa + values[b] * wb,
        }
    }
}

struct TapPoint {
    e: Stencil,
    h: Stencil,
}

/// Where a wave leaves: the node it is taken at, and the polarization it
/// is projected on (`None`: the run's own).
struct ExitPoint {
    node: usize,
    polarization: Option<Polarization>,
    eta: f64,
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
    materials: &'a Materials,
    ports: &'a [Port],
    elements: &'a Elements,
    taps: Vec<Vec<TapPoint>>,
    exits: Vec<ExitPoint>,
    pub lossy: Vec<LossPoint>,
}

impl<'a> FdtdMesh<'a> {
    pub fn new(
        grid: &'a Grid,
        materials: &'a Materials,
        ports: &'a [Port],
        elements: &'a Elements,
    ) -> Self {
        let mut exits: Vec<ExitPoint> = ports
            .iter()
            .map(|port| ExitPoint {
                node: port.node,
                polarization: Some(port.polarization),
                eta: port.eta,
            })
            .collect();
        for (open, node, cell) in [
            (grid.first > 0, grid.first, grid.first),
            (grid.last + 1 < grid.nodes(), grid.last, grid.last - 1),
        ] {
            if open && !ports.iter().any(|port| port.node == node) {
                exits.push(ExitPoint {
                    node,
                    polarization: None,
                    eta: grid.cells[cell].eta(),
                });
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
        }
    }

    /// The model id of each material, by index.
    fn material_ids(&self) -> Vec<MaterialId> {
        let mut ids = vec![MaterialId(0); self.materials.list.len()];
        for (&id, &index) in &self.materials.ids {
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
                        reference_delay: port.reference_delay,
                    },
                    None => ExitKind::Face(
                        faces
                            .iter()
                            .find(|(node, _)| *node == exit.node)
                            .map_or(Face::ZMin, |(_, face)| *face),
                    ),
                },
                eta: exit.eta,
            })
            .collect()
    }

    fn lossy(&mut self) -> Vec<Lossy> {
        let grid = self.grid;
        let ids = self.material_ids();
        let list = &self.materials.list;
        let periodic = grid.low == End::Periodic;
        let mut lossy = Vec::new();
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
            self.lossy.push(LossPoint::Node(i));
            lossy.push(Lossy {
                magnetic: false,
                volume,
                shares,
                conduction,
                dispersive,
                element: None,
            });
        }
        for j in grid.first..grid.last {
            let material = &list[grid.cells[j].material];
            let (conduction, dispersive) = material.magnetic_losses();
            if conduction || dispersive {
                self.lossy.push(LossPoint::Cell(j));
                lossy.push(Lossy {
                    magnetic: true,
                    volume: grid.h[j],
                    shares: vec![(ids[grid.cells[j].material], 1.0)],
                    conduction,
                    dispersive,
                    element: None,
                });
            }
        }
        // A sheet: per unit area, its voltage E and its current.
        for (k, element) in self.elements.list.iter().enumerate() {
            let elements::Owner::Element(id) = element.owner else {
                continue;
            };
            self.lossy.push(LossPoint::Element(k));
            lossy.push(Lossy {
                magnetic: false,
                volume: 1.0,
                shares: Vec::new(),
                conduction: true,
                dispersive: false,
                element: Some(id),
            });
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

/// What a run's views share.
pub(super) struct Viewer<'a> {
    pub mesh: &'a FdtdMesh<'a>,
    pub polarization: Polarization,
    /// Per drive: the node its incident wave enters at, and its E there
    /// for a drive value of 1; 0 for an ideal source.
    pub incident: Vec<(usize, f64)>,
    /// Per drive: its ideal source's sheet, among the elements.
    pub driven: Vec<Option<usize>>,
    /// The general point of each lossy scalar, if it has one.
    pub general_points: Vec<Option<usize>>,
}

impl Viewer<'_> {
    /// The fields now, for the drives' values `drives`.
    pub fn view<'v>(
        &'v self,
        e: &'v [f64],
        h: &'v [f64],
        sigma: &'v [f64],
        general: &'v General,
        lumped: &'v elements::Run<'v>,
        drives: &[f64],
    ) -> View<'v> {
        View {
            mesh: self.mesh,
            e,
            h,
            sigma,
            lumped,
            polarization: self.polarization,
            incident: self
                .incident
                .iter()
                .zip(drives)
                .map(|(&(node, amplitude), &value)| (node, amplitude * value))
                .collect(),
            driven: &self.driven,
            general,
            general_points: &self.general_points,
        }
    }
}

/// The fields of a run at one step, after the E update: E at t, H at
/// t − dt/2 with the incident wave added in the scattered-field cell.
pub(super) struct View<'a> {
    pub mesh: &'a FdtdMesh<'a>,
    pub e: &'a [f64],
    pub h: &'a [f64],
    /// Each node's conductivity, without the PML's.
    pub sigma: &'a [f64],
    pub lumped: &'a elements::Run<'a>,
    pub polarization: Polarization,
    /// Per drive: the node its incident wave enters at, and its E there
    /// now.
    pub incident: Vec<(usize, f64)>,
    /// Per drive: its ideal source's sheet, among the elements.
    pub driven: &'a [Option<usize>],
    pub general: &'a General,
    /// The general point of each lossy scalar, if it has one.
    pub general_points: &'a [Option<usize>],
}

impl Fields<f64> for View<'_> {
    fn sample(&self, tap: usize, frame: &mut Frame<f64>) {
        let Polarization { cos, sin } = self.polarization;
        let (grid, general) = (self.mesh.grid, self.general);
        let d = |i: usize| {
            general
                .node(i)
                .map_or(grid.node_eps[i] * self.e[i], Point::flux)
        };
        let p = |i: usize| general.node(i).map_or(0.0, Point::polarization);
        let b = |j: usize| {
            general
                .cell(j)
                .map_or(grid.cells[j].mu * self.h[j], Point::flux)
        };
        let m = |j: usize| general.cell(j).map_or(0.0, Point::polarization);
        let sigma_m = |j: usize| {
            general
                .cell(j)
                .map_or(grid.cells[j].sigma_m, Point::conductivity)
        };
        let electric = |value: f64| [value * cos, value * sin, 0.0];
        let magnetic = |value: f64| [-value * sin, value * cos, 0.0];
        for (index, point) in self.mesh.taps[tap].iter().enumerate() {
            frame.e[index] = electric(point.e.at(self.e));
            frame.h[index] = magnetic(point.h.at(self.h));
            frame.d[index] = electric(point.e.with(d));
            frame.p[index] = electric(point.e.with(p));
            frame.b[index] = magnetic(point.h.with(b));
            frame.m[index] = magnetic(point.h.with(m));
            frame.sigma[index] = point.e.at(self.sigma);
            frame.sigma_m[index] = point.h.with(sigma_m);
        }
    }

    fn waves(&self, outgoing: &mut [f64]) {
        for (wave, exit) in outgoing.iter_mut().zip(&self.mesh.exits) {
            let along = exit
                .polarization
                .map_or(1.0, |polarization| polarization.along(self.polarization));
            let own: f64 = self
                .incident
                .iter()
                .filter(|(node, _)| *node == exit.node)
                .map(|(_, value)| value)
                .sum();
            *wave = along * (self.e[exit.node] - own) / exit.eta.sqrt();
        }
    }

    fn source(&self, drive: usize) -> Option<(f64, f64)> {
        let sheet = (*self.driven.get(drive)?)?;
        Some(self.lumped.delivered(sheet, self.e))
    }

    fn losses(&self, losses: &mut [Loss<f64>]) {
        let grid = self.mesh.grid;
        for ((loss, point), general) in losses
            .iter_mut()
            .zip(&self.mesh.lossy)
            .zip(self.general_points)
        {
            *loss = match *point {
                LossPoint::Node(i) => Loss {
                    field: self.e[i],
                    current: self.sigma[i] * self.e[i],
                    polarization: general.map_or(0.0, |k| self.general.nodes[k].polarization()),
                },
                LossPoint::Element(k) => {
                    let (field, current) = self.lumped.loss(k);
                    Loss {
                        field,
                        current,
                        polarization: 0.0,
                    }
                }
                LossPoint::Cell(j) => {
                    let (sigma_m, polarization) = match general {
                        Some(k) => {
                            let point = &self.general.cells[*k];
                            (point.conductivity(), point.polarization())
                        }
                        None => (grid.cells[j].sigma_m, 0.0),
                    };
                    Loss {
                        field: self.h[j],
                        current: sigma_m * self.h[j],
                        polarization,
                    }
                }
            };
        }
    }
}

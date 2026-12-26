//! Waveguide ports: modes of the grid's own plane across a face, launched
//! through a total-field/scattered-field plane and measured by overlap
//! with their profiles.
//!
//! A port's plane is the node plane three cells inside its face, over its
//! region or the face; its modes come from [`modes`] on that plane. A
//! driven mode enters through a TF/SF plane two cells inside the face,
//! where the plane waves' box has its face: the profile times a 1D wave
//! whose wavenumber is the mode's at the mode frequency. Every mode is
//! measured on its plane: E_t on it and H_t on the two cell planes beside
//! it, against the mode's shape at a few frequencies across the band,
//! whose transforms the recording interpolates, and per frequency the
//! factors that make them unit power.

use super::{
    fields::Fields,
    modes::{Closure, Operator, PlaneMode, Section},
    source::crossings,
    space::{Component, Lattice, Space, position, span},
    tilt::{CrossFields, Tilt, cross},
};
use crate::{
    data::{
        domain::Face,
        excitation::{ExcitationKind, LineDirection, Mode, ModeVoltage, PortRegion, Terminal},
        geometry::{Axis, Point, Region},
        model::Model,
    },
    expressions::engine::ExpressionValue,
    jobs::results::{Array, ArrayData, DiagnosticResult},
    recording::LineImpedance,
};
use odezva_fdtd::{grid::End, plane::Aux};
use std::{collections::HashMap, f64::consts::PI};

/// Cells from the face to the TF/SF plane: the plane waves' box face.
const LAUNCH_CELLS: usize = 2;
/// Cells from the face to the measuring plane.
const MEASURE_CELLS: usize = 3;
/// Cells from the face a port takes for itself, past its measuring plane.
const PORT_CELLS: usize = MEASURE_CELLS + 2;
/// The auxiliary grid's Courant number when the mode's phase velocity is
/// too fast for one cell per normal cell.
const AUX_COURANT: f64 = 0.95;
/// Modes this close in κ², relative to the plane's largest ω̃²εμ, are one
/// degenerate set.
const DEGENERATE: f64 = 1e-6;
/// Modes solved past the highest a port lists, to follow one across the
/// band and to see what else propagates.
const EXTRA_MODES: usize = 3;
/// The largest share of a mode's power in the outer tenth of the plane
/// beside a wall of the port's own.
const EDGE_SHARE: f64 = 0.01;
/// How far a mode may stray from its image, relative to its largest
/// value, and still mirror: the mode solver's own accuracy.
const MIRROR_TOLERANCE: f64 = 1e-6;
/// Nodes a region's edge may move out to meet a conductor's wall.
const SNAP_NODES: usize = 3;
pub(super) const MU_0: f64 = 1.256_637_062_12e-6;

/// A port's plane across the grid.
#[derive(Debug, Clone)]
pub(super) struct PortPlane {
    pub name: String,
    pub face: Face,
    /// The normal axis, then the tangents u and v: (u, v, n) right-handed.
    axes: [usize; 3],
    /// +1 on a min face, whose inward normal is +n; −1 on a max face.
    side: f64,
    /// Per tangent, the node index where the plane starts.
    first: [usize; 2],
    /// Normal node indices of the TF/SF plane and of the measuring plane.
    launch: usize,
    plane: usize,
    /// The normal cell at the measuring plane, m.
    delta: f64,
    /// From the face to the measuring plane, m.
    pub depth: f64,
    /// The face's position along the normal, m.
    face_position: f64,
    /// m, positive outward.
    reference_plane: f64,
    /// Per tangent and end: a wall of the port's own, where the structure
    /// goes on.
    own: [[bool; 2]; 2],
    section: Section,
    /// Per section point of E_u and E_v: the open share of its edge, by
    /// which the grid's E gives the mode solver's.
    share: [Vec<f64>; 2],
    operator: Operator,
    /// The face's own nodes and cells along its tangents over the port: the
    /// section's, unless the port is tilted.
    face_nodes: [usize; 2],
    face_cells: [usize; 2],
    /// For a line crossing the face at a slant: its frame, and the section
    /// is its cross-section's.
    tilt: Option<Tilt>,
}

/// A mode's shape at one frequency: u with Σ W u² = 1, and K u.
#[derive(Debug, Clone)]
pub(super) struct Profile {
    pub frequency: f64,
    pub kappa2: f64,
    pub beta: f64,
    kappa: f64,
    /// cos(βΔn/2): H's mean of two planes against H on the plane.
    cosine: f64,
    /// ω̃, rad/s.
    omega: f64,
    u: Vec<f64>,
    ku: Vec<f64>,
    /// uᵀ W K u.
    q: f64,
}

/// What picks a port's mode at the mode frequency.
#[derive(Debug, Clone, Copy)]
enum Pick {
    /// From 1, by falling effective index.
    Number(usize),
    /// The combination of mode 1's degenerate set whose E points most
    /// along the angle, rad, from u towards v; where none has a mean E, as
    /// TEM modes in a closed box, the one its voltage path sees most.
    Angle(f64),
}

/// A listed mode of a port: a terminal.
#[derive(Debug, Clone)]
pub(super) struct PortMode {
    pub terminal: Terminal,
    pub plane: usize,
    /// What the GUI and messages call it: "mode 2" or "the TEM mode at 45°".
    pub label: String,
    /// Hz; 0 for none.
    pub cutoff: f64,
    /// At the mode frequency: what it is launched with.
    pub launch: Profile,
    /// At the basis frequencies, ascending.
    pub basis: Vec<Profile>,
    /// (Hz, rad) at each of the plan's frequencies: β(f) times the way
    /// from the measuring plane to the reference plane.
    pub phases: Vec<(f64, f64)>,
    /// Per plan frequency, what the basis overlaps of the mode's shape are
    /// multiplied by on E and on H; 0 below cutoff.
    pub scales: Vec<(f64, f64)>,
    /// The field-weighted wave impedance at the mode frequency, Ω.
    pub eta: f64,
    /// Its line impedance, from its voltage path, current loop or both.
    pub line_impedance: Option<LineImpedance>,
    /// The reference impedance its port gives, Ω.
    pub reference: Option<f64>,
    /// Whether its port's line is tilted: its waves' phase runs across the
    /// face.
    pub tilted: bool,
    measure: Measure,
}

impl PortMode {
    /// The impedance its S-parameters are referred to, at the mode
    /// frequency: the port's, else its line's, else its own wave
    /// impedance, as for a mode of unit power.
    pub fn reference_impedance(&self) -> f64 {
        self.reference
            .or(self.line_impedance.as_ref().map(|line| line.at_mode))
            .unwrap_or(self.eta)
    }
}

/// A mode's line integrals on its port's plane, per unknown they read
/// with its weight.
#[derive(Debug, Clone, Default)]
pub(super) struct Integrals {
    /// V = A Σ u w: E along the path's edges, w their signed lengths.
    voltage: Option<Vec<(usize, f64)>>,
    /// I = B Σ (K u) w: H along the loop's dual edges, w their signed
    /// lengths, counted into the domain.
    current: Option<Vec<(usize, f64)>>,
}

impl Integrals {
    fn is_empty(&self) -> bool {
        self.voltage.is_none() && self.current.is_none()
    }

    /// V and I of a profile of unit power, and its line impedance: V² from
    /// a path alone, 1/I² from a loop alone, V/I from both.
    fn of(&self, profile: &Profile) -> (Option<f64>, Option<f64>, f64) {
        // e = A u and h = B K u carry 1 W: A² q / (ω̃κ) = 1.
        let a = (profile.omega * profile.kappa / profile.q).sqrt();
        let b = a / (profile.omega * profile.kappa);
        let sum = |weights: &Vec<(usize, f64)>, values: &[f64]| -> f64 {
            weights.iter().map(|&(k, w)| values[k] * w).sum()
        };
        let v = self.voltage.as_ref().map(|w| a * sum(w, &profile.u));
        let i = self.current.as_ref().map(|w| b * sum(w, &profile.ku));
        let z = match (v, i) {
            (Some(v), Some(i)) => v / i,
            (Some(v), None) => v * v,
            (None, Some(i)) => 1.0 / (i * i),
            (None, None) => f64::NAN,
        };
        (v, i, z)
    }
}

/// Where a mode is measured and with what weights.
#[derive(Debug, Clone, Default)]
struct Measure {
    /// The tangential E it reads on the plane and H on the cell planes
    /// either side: their indices in the fields' array.
    e: Vec<usize>,
    h: Vec<usize>,
    /// Per basis profile, then the launch's last: per part, the weights on
    /// E and on H. A straight port's one part; a tilted port's real and
    /// imaginary parts of a, then of b, and of b alone at the launch.
    weights: Vec<Vec<(Vec<f64>, Vec<f64>)>>,
}

/// Everything the ports of a model need.
#[derive(Debug, Clone, Default)]
pub(super) struct Ports {
    pub planes: Vec<PortPlane>,
    pub modes: Vec<PortMode>,
    pub warnings: Vec<String>,
}

/// What building the ports takes.
pub(super) struct PortSettings<'a> {
    pub mode_frequency: f64,
    pub samples: usize,
    /// The band, Hz.
    pub band: (f64, f64),
    /// The plan's frequencies, Hz.
    pub frequencies: &'a [f64],
}

fn constant(value: &ExpressionValue, what: &str) -> Result<f64, String> {
    value
        .constant()
        .ok_or_else(|| format!("{what} must be a constant"))
}

/// The grid's own frequency, ω̃², rad²/s², at `frequency` for step `dt`.
fn grid_omega2(frequency: f64, dt: f64) -> f64 {
    let omega = (2.0 / dt) * (PI * frequency * dt).sin();
    omega * omega
}

/// The frequency of a grid frequency ω̃², Hz.
fn frequency_of(omega2: f64, dt: f64) -> f64 {
    let s = (omega2.max(0.0).sqrt() * dt / 2.0).min(1.0);
    s.asin() * 2.0 / dt / (2.0 * PI)
}

/// β from the grid's κ² over cells `delta` along the normal; `None` below
/// cutoff or past the grid's limit.
fn beta(kappa2: f64, delta: f64) -> Option<f64> {
    if kappa2 <= 0.0 {
        return None;
    }
    let s = kappa2.sqrt() * delta / 2.0;
    (s < 1.0).then(|| 2.0 / delta * s.asin())
}

/// `count` Chebyshev nodes over [low, high], from low; the middle alone
/// for one.
fn chebyshev(low: f64, high: f64, count: usize) -> Vec<f64> {
    if count <= 1 || high <= low {
        return vec![0.5 * (low + high)];
    }
    (0..count)
        .map(|k| {
            let x = -((2 * k + 1) as f64 * PI / (2 * count) as f64).cos();
            0.5 * (low + high) + 0.5 * (high - low) * x
        })
        .collect()
}

/// Lagrange's interpolation of (x, y) at `x`.
fn lagrange(points: &[(f64, f64)], x: f64) -> f64 {
    points
        .iter()
        .enumerate()
        .map(|(k, &(xk, yk))| {
            yk * points
                .iter()
                .enumerate()
                .filter(|&(m, _)| m != k)
                .map(|(_, &(xm, _))| (x - xm) / (xk - xm))
                .product::<f64>()
        })
        .sum()
}

impl PortPlane {
    /// Whether the point at `p` of a lattice lies across the port: inside
    /// its rectangle along both tangents, its border included.
    pub fn holds(&self, p: [usize; 3], lattice: [Lattice; 3]) -> bool {
        (0..2).all(|t| {
            let axis = self.axes[t + 1];
            let count = match lattice[axis] {
                Lattice::Node => self.face_nodes[t],
                Lattice::Cell => self.face_cells[t],
            };
            let i = p[axis] - 1;
            self.first[t] <= i && i < self.first[t] + count
        })
    }

    fn new(
        space: &Space,
        name: &str,
        face: Face,
        region: Option<[(f64, f64); 2]>,
        reference_plane: f64,
        direction: Option<[f64; 3]>,
    ) -> Result<Self, String> {
        let n = face.axis() as usize;
        let axes = [n, (n + 1) % 3, (n + 2) % 3];
        let normal = &space.lines[n];
        let min = face.is_min();
        let side = if min { 1.0 } else { -1.0 };
        if normal.ends[usize::from(!min)] != End::Open {
            return Err(format!(
                "port '{name}' is on the {} face, which must be open",
                face.name()
            ));
        }
        if normal.last - normal.first < 2 * PORT_CELLS + 2 {
            return Err(format!(
                "port '{name}': the domain is too thin across its face for a port"
            ));
        }
        let at = |cells: usize| {
            if min {
                normal.first + cells
            } else {
                normal.last - cells
            }
        };
        let (launch, plane) = (at(LAUNCH_CELLS), at(MEASURE_CELLS));
        let face_position = normal.nodes[at(0)];
        let delta = 0.5 * (normal.h[plane - 1] + normal.h[plane]);
        let depth = (normal.nodes[plane] - face_position).abs();
        let mut first = [0; 2];
        let mut nodes = [0; 2];
        let mut cells = [0; 2];
        let mut closure = [[Closure::Electric; 2]; 2];
        let mut own = [[false; 2]; 2];
        for t in 0..2 {
            let line = &space.lines[axes[1 + t]];
            let nearest = |position: f64| {
                (line.first..=line.last)
                    .min_by(|&a, &b| {
                        (line.nodes[a] - position)
                            .abs()
                            .total_cmp(&(line.nodes[b] - position).abs())
                    })
                    .unwrap_or(line.first)
            };
            match region.map(|region| region[t]) {
                None if line.periodic() => {
                    first[t] = 0;
                    nodes[t] = line.len() - 1;
                    cells[t] = nodes[t];
                    closure[t] = [Closure::Periodic; 2];
                }
                stretch => {
                    let (low, high) = match stretch {
                        Some((start, end)) => (nearest(start), nearest(end)),
                        None => (line.first, line.last),
                    };
                    if high < low + 2 {
                        return Err(format!("port '{name}' spans fewer than two cells"));
                    }
                    first[t] = low;
                    nodes[t] = high - low + 1;
                    cells[t] = high - low;
                    for (end, node) in [(0, low), (1, high)] {
                        let grid = if node == [line.first, line.last][end] {
                            Some(line.ends[end])
                        } else {
                            None
                        };
                        closure[t][end] = match grid {
                            Some(End::Magnetic) if stretch.is_none() => Closure::Magnetic,
                            Some(End::Electric) => Closure::Electric,
                            _ => {
                                own[t][end] = true;
                                Closure::Electric
                            }
                        };
                    }
                }
            }
        }
        // A region's edge that the grid's conductors hold, or one up to
        // `SNAP_NODES` nodes out of it, is the structure's wall: the region
        // takes that line, as the grid's guide is often a node wider than
        // the region drawn on its inner surface.
        let held = |component: Component, p: [usize; 3]| {
            let index = space.layout.at(p);
            (space.entry(component, index).b == 0.0 && space.walls.at(component, index).is_none())
                || space.walls.closed(component, index)
        };
        for t in 0..2 {
            let other = 1 - t;
            let line = &space.lines[axes[1 + t]];
            let along = Component::along(true, axes[1 + other]);
            let line_held = |node: usize, first: &[usize; 2], cells: &[usize; 2]| {
                (0..cells[other]).all(|k| {
                    let mut p = [0; 3];
                    p[axes[0]] = plane + 1;
                    p[axes[1 + t]] = node + 1;
                    p[axes[1 + other]] = first[other] + k + 1;
                    held(along, p)
                })
            };
            for end in [0, 1] {
                if !own[t][end] {
                    continue;
                }
                let edge = if end == 0 {
                    first[t]
                } else {
                    first[t] + nodes[t] - 1
                };
                let found = (0..=SNAP_NODES).find_map(|step| {
                    let node = if end == 0 {
                        edge.checked_sub(step)?
                    } else {
                        edge + step
                    };
                    ((line.first..=line.last).contains(&node) && line_held(node, &first, &cells))
                        .then_some(step)
                });
                if let Some(step) = found {
                    if end == 0 {
                        first[t] -= step;
                    }
                    nodes[t] += step;
                    cells[t] += step;
                    own[t][end] = false;
                }
            }
        }
        let mut port = Self {
            name: name.to_owned(),
            face,
            axes,
            side,
            first,
            launch,
            plane,
            delta,
            depth,
            face_position,
            reference_plane,
            own,
            section: Section::empty(nodes, cells, closure),
            share: Default::default(),
            operator: Operator::default(),
            face_nodes: nodes,
            face_cells: cells,
            tilt: None,
        };
        if let Some(direction) = direction {
            let rect = [0, 1].map(|t| {
                let axis = axes[1 + t];
                let line = &space.lines[axis];
                (
                    axis,
                    line.nodes[first[t]],
                    line.nodes[first[t] + nodes[t] - 1],
                )
            });
            let at = space.lines[n].nodes[plane];
            port.tilt = Tilt::new(space, name, axes, side, rect, at, direction)?;
            if let Some(tilt) = &port.tilt {
                port.delta = tilt.spacing;
            }
        }
        port.check_face(space)?;
        if let Some(tilt) = &port.tilt {
            port.section = tilt.section(space);
            port.share = [0, 1].map(|c| vec![1.0; port.section.eps[c].len()]);
            // Its plane's border lies off the port, where the line is not.
            port.own = [[false; 2]; 2];
        } else {
            (port.section, port.share) = port.build(space);
        }
        port.operator = Operator::new(&port.section);
        if port.operator.len() == 0 {
            return Err(format!("port '{name}' lies wholly in conductors"));
        }
        Ok(port)
    }

    /// A mode's voltage path and current loop on the plane, from points
    /// with the face's tangent axes: the path's ends on the nearest nodes,
    /// along x, then y, then z; the loop's sides on the nearest cell
    /// centers. Also warnings: an end off a conductor, a loop cutting one.
    fn integrals(
        &self,
        space: &Space,
        voltage: Option<&ModeVoltage<ExpressionValue>>,
        current: Option<&Region<ExpressionValue>>,
        what: &str,
    ) -> Result<(Integrals, Vec<String>), String> {
        if self.tilt.is_some() && (voltage.is_some() || current.is_some()) {
            return Err(format!(
                "port '{}': a tilted port's modes take no voltage path or current loop yet",
                self.name
            ));
        }
        let section = &self.section;
        let unknown: HashMap<(usize, usize, usize), usize> = self
            .operator
            .unknowns
            .iter()
            .enumerate()
            .map(|(k, unknown)| ((unknown.component, unknown.a, unknown.b), k))
            .collect();
        let line = |t: usize| &space.lines[self.axes[1 + t]];
        let coordinate = |point: &Point<ExpressionValue>, t: usize| -> Result<f64, String> {
            let axis = Axis::ALL[self.axes[1 + t]];
            point
                .get(axis)
                .ok_or_else(|| format!("port '{}': {what} gives no {}", self.name, axis.name()))
                .and_then(|value| constant(value, "a path or loop"))
        };
        let inside = |t: usize, value: f64| -> Result<(), String> {
            let line = line(t);
            let (low, high) = (
                line.nodes[self.first[t]],
                line.nodes[self.first[t] + section.nodes[t] - 1],
            );
            let slack = 1e-9 * (high - low).abs().max(1e-12);
            if value < low - slack || value > high + slack {
                return Err(format!(
                    "port '{}': {what} leaves the port's plane, from {low:.6} to {high:.6} m                      along {}",
                    self.name,
                    Axis::ALL[self.axes[1 + t]].name()
                ));
            }
            Ok(())
        };
        let mut integrals = Integrals::default();
        let mut warnings = Vec::new();
        if let Some(voltage) = voltage {
            let node = |t: usize, value: f64| -> Result<usize, String> {
                inside(t, value)?;
                let line = line(t);
                Ok((0..section.nodes[t])
                    .min_by(|&a, &b| {
                        (line.nodes[self.first[t] + a] - value)
                            .abs()
                            .total_cmp(&(line.nodes[self.first[t] + b] - value).abs())
                    })
                    .expect("a plane has nodes"))
            };
            let from = [
                node(0, coordinate(&voltage.position, 0)?)?,
                node(1, coordinate(&voltage.position, 1)?)?,
            ];
            let to = [
                node(0, coordinate(&voltage.end, 0)?)?,
                node(1, coordinate(&voltage.end, 1)?)?,
            ];
            if from == to {
                return Err(format!(
                    "port '{}': {what}'s two ends take the same node",
                    self.name
                ));
            }
            // Along x, then y, then z: the tangent of the lower axis first.
            let order = if self.axes[1] < self.axes[2] {
                [0, 1]
            } else {
                [1, 0]
            };
            let mut at = from;
            let mut weights = Vec::new();
            for t in order {
                let sign = if to[t] > at[t] { 1.0 } else { -1.0 };
                for c in at[t].min(to[t])..at[t].max(to[t]) {
                    let (a, b) = if t == 0 { (c, at[1]) } else { (at[0], c) };
                    // A held E is 0: nothing to add.
                    if let Some(&k) = unknown.get(&(t, a, b)) {
                        weights.push((k, sign * section.cell_length[t][c]));
                    }
                }
                at[t] = to[t];
            }
            integrals.voltage = Some(weights);
            // An end is on a conductor where an E edge at it is held, or
            // on an electric edge of the plane.
            let held = |a: usize, b: usize| -> bool {
                let mut edges = Vec::new();
                for c in [a.wrapping_sub(1), a] {
                    if c < section.cells[0] {
                        edges.push((0, c + section.cells[0] * b));
                    }
                }
                for c in [b.wrapping_sub(1), b] {
                    if c < section.cells[1] {
                        edges.push((1, a + section.nodes[0] * c));
                    }
                }
                let edge = edges
                    .iter()
                    .any(|&(component, point)| section.held[component][point]);
                let wall = [(a, 0), (b, 1)].iter().any(|&(index, t)| {
                    (index == 0 && section.closure[t][0] == Closure::Electric)
                        || (index + 1 == section.nodes[t]
                            && section.closure[t][1] == Closure::Electric)
                });
                edge || wall
            };
            for (node, name) in [(from, "start"), (to, "end")] {
                if !held(node[0], node[1]) {
                    warnings.push(format!(
                        "port '{}': {what}'s {name} is not on a conductor, so the voltage \
                         depends on where it stops",
                        self.name
                    ));
                }
            }
        }
        if let Some(region) = current {
            let cell = |t: usize, value: f64| -> Result<usize, String> {
                inside(t, value)?;
                let line = line(t);
                let center = |c: usize| {
                    0.5 * (line.nodes[self.first[t] + c] + line.nodes[self.first[t] + c + 1])
                };
                Ok((0..section.cells[t])
                    .min_by(|&a, &b| {
                        (center(a) - value)
                            .abs()
                            .total_cmp(&(center(b) - value).abs())
                    })
                    .expect("a plane has cells"))
            };
            let (a0, a1) = (
                cell(0, coordinate(&region.min, 0)?)?,
                cell(0, coordinate(&region.max, 0)?)?,
            );
            let (b0, b1) = (
                cell(1, coordinate(&region.min, 1)?)?,
                cell(1, coordinate(&region.max, 1)?)?,
            );
            if a1 <= a0 || b1 <= b0 {
                return Err(format!(
                    "port '{}': {what} is narrower than a cell: its sides take the same cell \
                     centers",
                    self.name
                ));
            }
            // Counterclockwise seen from +n, (u, v, n) right-handed: along
            // u at b0, along v at a1, back along u at b1 and along v at a0.
            // H_u across E_v is −side B (Ku)_v and H_v across E_u is
            // side B (Ku)_u; times side, the current runs into the domain.
            let mut weights = Vec::new();
            let mut cut = false;
            let mut side = |along: usize, cell: usize, (first, last): (usize, usize), sign: f64| {
                let across = 1 - along;
                let h_sign = if along == 0 { -1.0 } else { 1.0 };
                for node in first + 1..=last {
                    let (a, b) = if along == 0 {
                        (node, cell)
                    } else {
                        (cell, node)
                    };
                    match unknown.get(&(across, a, b)) {
                        Some(&k) => {
                            weights.push((k, sign * h_sign * section.node_length[along][node]))
                        }
                        None => cut = true,
                    }
                }
            };
            side(0, b0, (a0, a1), 1.0);
            side(1, a1, (b0, b1), 1.0);
            side(0, b1, (a0, a1), -1.0);
            side(1, a0, (b0, b1), -1.0);
            if cut {
                warnings.push(format!(
                    "port '{}': {what} crosses a conductor, where it reads no H",
                    self.name
                ));
            }
            integrals.current = Some(weights);
        }
        Ok((integrals, warnings))
    }

    /// A tangential component: E (or H) along u (0) or v (1).
    fn tangential(&self, electric: bool, t: usize) -> Component {
        Component::along(electric, self.axes[1 + t])
    }

    /// The grid point of section indices (a along u, b along v) at normal
    /// p `pn`.
    fn grid_p(&self, a: usize, b: usize, pn: usize) -> [usize; 3] {
        let mut p = [0; 3];
        p[self.axes[1]] = self.first[0] + a + 1;
        p[self.axes[2]] = self.first[1] + b + 1;
        p[self.axes[0]] = pn;
        p
    }

    /// The normal p of the measuring plane's nodes, and of the cell planes
    /// before and after it.
    fn node_p(&self) -> usize {
        self.plane + 1
    }

    /// The normal p of the cell plane just inside the measuring plane.
    fn inner_cell_p(&self) -> usize {
        if self.side > 0.0 {
            self.plane + 1
        } else {
            self.plane
        }
    }

    /// The neighbors in the plane the wall at an H point of the plane, at
    /// section indices `at` among `extent`, borrows from: their indices,
    /// the share of their circulation it takes and of their area. A
    /// structure straight along the normal never borrows across it; a
    /// tilted port's may, which the plane leaves out.
    fn borrowing(
        &self,
        walls: &super::walls::Walls,
        h: Component,
        index: usize,
        at: [usize; 2],
        extent: [usize; 2],
    ) -> Vec<([usize; 2], f64, f64)> {
        walls
            .borrowed(h, index)
            .iter()
            .filter(|borrow| borrow.axis != self.axes[0])
            .filter_map(|borrow| {
                let t = usize::from(borrow.axis == self.axes[2]);
                let mut p = at;
                p[t] = p[t]
                    .checked_add_signed(borrow.step)
                    .filter(|&k| k < extent[t])?;
                Some((p, borrow.share, borrow.beta))
            })
            .collect()
    }

    /// The plane's section in the media the conformal walls make (see
    /// [`super::walls`]), and its points' shares.
    fn build(&self, space: &Space) -> (Section, [Vec<f64>; 2]) {
        let section = &self.section;
        let walls = &space.walls;
        let mut share: [Vec<f64>; 2] = Default::default();
        let (nodes, cells, closure) = (section.nodes, section.cells, section.closure);
        let mut built = Section::empty(nodes, cells, closure);
        for t in 0..2 {
            let axis = self.axes[1 + t];
            let node = Lattice::Node.index();
            let cell = Lattice::Cell.index();
            let p = |k: usize| self.first[t] + k + 1;
            built.node_inverse[t] = (0..nodes[t])
                .map(|k| space.inverse[axis][node][p(k)])
                .collect();
            built.node_length[t] = (0..nodes[t])
                .map(|k| space.length[axis][node][p(k)])
                .collect();
            built.cell_inverse[t] = (0..cells[t])
                .map(|k| space.inverse[axis][cell][p(k)])
                .collect();
            built.cell_length[t] = (0..cells[t])
                .map(|k| space.length[axis][cell][p(k)])
                .collect();
        }
        let layout = space.layout;
        let wall = |t: usize, k: usize| {
            closure[t][0] != Closure::Periodic
                && ((k == 0 && closure[t][0] == Closure::Electric)
                    || (k + 1 == nodes[t] && closure[t][1] == Closure::Electric))
        };
        let (node_p, cell_p) = (self.node_p(), self.inner_cell_p());
        // E_u at (cell a, node b), with μ_v across it; E_v at (node a,
        // cell b), with μ_u.
        for c in 0..2 {
            let (nu, nv) = if c == 0 {
                (cells[0], nodes[1])
            } else {
                (nodes[0], cells[1])
            };
            let (e, h) = (self.tangential(true, c), self.tangential(false, 1 - c));
            for b in 0..nv {
                for a in 0..nu {
                    let index = layout.at(self.grid_p(a, b, node_p));
                    let entry = space.entry(e, index);
                    let open = walls.share(e, index);
                    let held = entry.b == 0.0 || open == 0.0 || wall(1 - c, [b, a][c]);
                    built.eps[c].push(if held {
                        entry.value
                    } else {
                        entry.value / open
                    });
                    built.held[c].push(held);
                    share[c].push(open);
                    let index = layout.at(self.grid_p(a, b, cell_p));
                    let borrow = self.borrowing(walls, h, index, [a, b], [nu, nv]);
                    built.mu[c].push(space.entry(h, index).value * walls.open(h, index));
                    built.borrow[c].push(
                        borrow
                            .into_iter()
                            .map(|([a, b], share, beta)| (a + nu * b, share, beta))
                            .collect(),
                    );
                }
            }
        }
        let en = Component::along(true, self.axes[0]);
        for b in 0..nodes[1] {
            for a in 0..nodes[0] {
                let index = layout.at(self.grid_p(a, b, cell_p));
                let entry = space.entry(en, index);
                built
                    .inverse_eps_n
                    .push(if entry.b == 0.0 || wall(0, a) || wall(1, b) {
                        0.0
                    } else {
                        walls.share(en, index) / entry.value
                    });
            }
        }
        let hn = Component::along(false, self.axes[0]);
        for b in 0..cells[1] {
            for a in 0..cells[0] {
                let index = layout.at(self.grid_p(a, b, node_p));
                let borrow = self.borrowing(walls, hn, index, [a, b], cells);
                let mu = space.entry(hn, index).value * walls.open(hn, index);
                built.inverse_mu_n.push(1.0 / mu);
                built.borrow_n.push(
                    borrow
                        .into_iter()
                        .map(|([a, b], share, beta)| (a + cells[0] * b, share, beta))
                        .collect(),
                );
            }
        }
        (built, share)
    }

    /// Between the face and the measuring plane every component sees what
    /// it sees at the plane, nothing conducts there, and nothing takes the
    /// general update.
    fn check_face(&self, space: &Space) -> Result<(), String> {
        let normal = &space.lines[self.axes[0]];
        let layout = space.layout;
        let (lo, hi) = if self.side > 0.0 {
            (normal.first + 1, self.plane + 2)
        } else {
            (self.plane, normal.last + 1)
        };
        for component in Component::ALL {
            let lattice = component.lattice();
            let along = |t: usize| {
                let count = match lattice[self.axes[1 + t]] {
                    Lattice::Node => self.face_nodes[t],
                    Lattice::Cell => self.face_cells[t],
                };
                0..count
            };
            let normal_span = span(lattice[self.axes[0]], normal.len());
            let reference = match lattice[self.axes[0]] {
                Lattice::Node => self.node_p(),
                Lattice::Cell => self.inner_cell_p(),
            };
            let sites: std::collections::HashSet<usize> = space.sites[component.index()]
                .iter()
                .map(|site| site.index)
                .collect();
            for b in along(1) {
                for a in along(0) {
                    let index = |pn: usize| layout.at(self.grid_p(a, b, pn));
                    let at = space.entry(component, index(reference));
                    if at.sigma != 0.0 {
                        return Err(format!(
                            "port '{}' crosses a conducting material, which ports do not \
                             support yet",
                            self.name
                        ));
                    }
                    if sites.contains(&index(reference)) {
                        return Err(format!(
                            "port '{}' crosses a material that varies, is dispersive or is \
                             nonlinear, which ports do not support yet",
                            self.name
                        ));
                    }
                    // Conductors' cuts too, which the walls' media follow, as
                    // the PML does but for an H along its axis.
                    let inside = |pn: usize| {
                        normal.pml_depth(position(normal, lattice[self.axes[0]], pn)) == 0.0
                    };
                    let cut = |index: usize| {
                        if component.electric() {
                            space.walls.share(component, index)
                        } else {
                            space.walls.open(component, index)
                        }
                    };
                    // The medium the update steps, as the port's mode sees
                    // it: an E's ε over its share, an H's μ times its open
                    // area.
                    let medium = |index: usize, value: f64| {
                        if component.electric() {
                            value / cut(index)
                        } else {
                            value * cut(index)
                        }
                    };
                    let reference_medium = medium(index(reference), at.value);
                    // An E the walls close whole is held, as the PML's are.
                    let held = |index: usize, b: f64| {
                        (b == 0.0 && space.walls.at(component, index).is_none())
                            || (component.electric() && space.walls.closed(component, index))
                    };
                    // A tilted line's structure moves across the face as it
                    // goes in.
                    let straight = self.tilt.is_none();
                    for pn in (lo..=hi).filter(|pn| straight && normal_span.contains(pn)) {
                        let entry = space.entry(component, index(pn));
                        let across = component.electric() || component.axis() != self.axes[0];
                        // An H along the normal on the domain's face takes
                        // no area from its neighbors (see `Geometry::faces`),
                        // so its medium is compared as in the PML.
                        let on_face = lattice[self.axes[0]] == Lattice::Node
                            && (pn == normal.first + 1 || pn == normal.last + 1);
                        let (x, y) = if across || (inside(pn) && !on_face) {
                            (medium(index(pn), entry.value), reference_medium)
                        } else {
                            (entry.value, at.value)
                        };
                        let free = !held(index(pn), entry.b);
                        // A held E's coefficients are never used, so only a free
                        // one's must match.
                        if free == held(index(reference), at.b)
                            || (free && (x - y).abs() > 1e-6 * x.abs().max(y.abs()))
                        {
                            return Err(format!(
                                "port '{}': the structure changes between the {} face and \
                                 the port's measuring plane {} cells inside it; it must cross \
                                 the face unchanged that deep",
                                self.name,
                                self.face.name(),
                                MEASURE_CELLS
                            ));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// The plane's `count` modes at `frequency`, largest κ² first.
    fn solve(&self, frequency: f64, dt: f64, count: usize) -> Vec<PlaneMode> {
        let mut modes = self.operator.modes(grid_omega2(frequency, dt), count);
        if let Some(tilt) = &self.tilt {
            for mode in &mut modes {
                if self.tilted_sign(tilt, &mode.u) < 0.0 {
                    for value in &mut mode.u {
                        *value = -*value;
                    }
                }
            }
        }
        modes
    }

    /// A tilted plane's axes turn with the port's side, and its grid is
    /// the port's own, so its modes' signs follow what the field does
    /// rather than where its peak falls: the larger of its means along
    /// the face's tangents positive; for a field with neither, as a
    /// coaxial line's, pointing out from where its power gathers; else its
    /// largest value along a face tangent positive.
    fn tilted_sign(&self, tilt: &Tilt, u: &[f64]) -> f64 {
        let unknowns = &self.operator.unknowns;
        let area = &self.operator.area;
        let place = |k: usize| {
            let unknown = &unknowns[k];
            let (i, j) = (unknown.a as f64, unknown.b as f64);
            if unknown.component == 0 {
                tilt.point(i + 0.5, j)
            } else {
                tilt.point(i, j + 0.5)
            }
        };
        // E along the face's tangents and across the line, weighted.
        let along = |k: usize| {
            let axis = tilt.axis(unknowns[k].component);
            [axis[self.axes[1]], axis[self.axes[2]]].map(|w| w * u[k])
        };
        let size: f64 = (0..u.len()).map(|k| area[k] * u[k].abs()).sum();
        let means = (0..u.len()).fold([0.0; 2], |sum, k| {
            let e = along(k);
            [sum[0] + area[k] * e[0], sum[1] + area[k] * e[1]]
        });
        let mean = if means[0].abs() >= means[1].abs() {
            means[0]
        } else {
            means[1]
        };
        // A staircase leaves a mean of a few % on a field without one.
        if mean.abs() > 0.2 * size {
            return mean;
        }
        let power: f64 = (0..u.len()).map(|k| area[k] * u[k] * u[k]).sum();
        let centroid = (0..u.len()).fold([0.0; 2], |sum, k| {
            let (s, w) = (place(k), area[k] * u[k] * u[k] / power);
            [sum[0] + w * s[0], sum[1] + w * s[1]]
        });
        let outward: f64 = (0..u.len())
            .map(|k| {
                let t = unknowns[k].component;
                area[k] * u[k] * (place(k)[t] - centroid[t])
            })
            .sum();
        let reach = (0..u.len())
            .map(|k| {
                let (s, w) = (place(k), area[k] * u[k] * u[k] / power);
                w * ((s[0] - centroid[0]).powi(2) + (s[1] - centroid[1]).powi(2))
            })
            .sum::<f64>()
            .sqrt();
        if outward.abs() > 0.2 * size * reach {
            return outward;
        }
        (0..u.len())
            .flat_map(along)
            .fold(0.0, |a: f64, b: f64| if b.abs() > a.abs() { b } else { a })
    }

    /// The largest ω̃²εμ of the plane at ω̃².
    fn top(&self, omega2: f64) -> f64 {
        let section = &self.section;
        let mut top: f64 = 0.0;
        for c in 0..2 {
            for (eps, mu) in section.eps[c].iter().zip(&section.mu[c]) {
                top = top.max(eps * mu);
            }
        }
        omega2 * top
    }

    /// The mean of each tangential E of `u`, Σ W E_u and Σ W E_v.
    fn means(&self, u: &[f64]) -> [f64; 2] {
        let mut means = [0.0; 2];
        for ((unknown, &w), &value) in self
            .operator
            .unknowns
            .iter()
            .zip(&self.operator.area)
            .zip(u)
        {
            means[unknown.component] += w * value;
        }
        means
    }

    /// The modes in `modes` degenerate with mode `index`.
    fn set_of(&self, modes: &[PlaneMode], index: usize, omega2: f64) -> Vec<usize> {
        let tolerance = DEGENERATE * self.top(omega2);
        (0..modes.len())
            .filter(|&j| (modes[j].kappa2 - modes[index].kappa2).abs() <= tolerance)
            .collect()
    }

    /// An orthonormal basis (in W) of the modes of `set`.
    fn orthonormal(&self, modes: &[PlaneMode], set: &[usize]) -> Vec<Vec<f64>> {
        let mut basis: Vec<Vec<f64>> = Vec::new();
        for &j in set {
            let mut x = modes[j].u.clone();
            for _ in 0..2 {
                for b in &basis {
                    let d = self.operator.product(&x, b);
                    for (x, b) in x.iter_mut().zip(b) {
                        *x -= d * b;
                    }
                }
            }
            let size = self.operator.product(&x, &x).sqrt();
            if size > 1e-6 {
                basis.push(x.into_iter().map(|x| x / size).collect());
            }
        }
        basis
    }

    /// The combination of `basis` that maximizes `functional`, unit in W;
    /// `None` if it is 0 on all of them.
    fn best(&self, basis: &[Vec<f64>], functional: impl Fn(&[f64]) -> f64) -> Option<Vec<f64>> {
        let weights: Vec<f64> = basis.iter().map(|x| functional(x)).collect();
        let size = weights.iter().map(|w| w * w).sum::<f64>().sqrt();
        let total: f64 = self.operator.area.iter().sum();
        if size <= 1e-9 * total.sqrt() {
            return None;
        }
        let mut y = vec![0.0; basis[0].len()];
        for (x, w) in basis.iter().zip(&weights) {
            for (y, x) in y.iter_mut().zip(x) {
                *y += w / size * x;
            }
        }
        Some(y)
    }

    /// The modes with each degenerate set turned so that its first has its
    /// mean E along u, the next along v, the rest as found.
    fn canonical(&self, modes: Vec<PlaneMode>, omega2: f64) -> Vec<PlaneMode> {
        let mut out: Vec<PlaneMode> = Vec::with_capacity(modes.len());
        let mut k = 0;
        while k < modes.len() {
            let set = self.set_of(&modes, k, omega2);
            let set: Vec<usize> = set.into_iter().filter(|&j| j >= k).collect();
            let size = set.len().max(1);
            if size == 1 {
                out.push(modes[k].clone());
                k += 1;
                continue;
            }
            let mut basis = self.orthonormal(&modes, &set);
            let kappa2 = set.iter().map(|&j| modes[j].kappa2).sum::<f64>() / size as f64;
            for t in 0..2 {
                if basis.is_empty() {
                    break;
                }
                let Some(y) = self.best(&basis, |x| self.means(x)[t]) else {
                    continue;
                };
                // What is left of the set, apart from y.
                let rest: Vec<PlaneMode> = basis
                    .iter()
                    .map(|x| {
                        let d = self.operator.product(x, &y);
                        PlaneMode {
                            kappa2,
                            u: x.iter().zip(&y).map(|(x, y)| x - d * y).collect(),
                        }
                    })
                    .collect();
                out.push(PlaneMode { kappa2, u: y });
                let mut order: Vec<usize> = (0..rest.len()).collect();
                order.sort_by(|&a, &b| {
                    let size = |m: &PlaneMode| self.operator.product(&m.u, &m.u);
                    size(&rest[b]).total_cmp(&size(&rest[a]))
                });
                order.truncate(rest.len() - 1);
                basis = self.orthonormal(&rest, &order);
            }
            out.extend(basis.into_iter().map(|u| PlaneMode { kappa2, u }));
            k += size;
        }
        out
    }

    /// What `pick` takes among `modes` (canonical) at ω̃². In a closed box
    /// every TEM mode's mean E is 0, so a TEM pick in a degenerate set of
    /// them takes the combination its voltage `path` sees most, apart from
    /// the modes the port has `taken` already.
    fn pick(
        &self,
        modes: &[PlaneMode],
        pick: Pick,
        omega2: f64,
        path: Option<&[(usize, f64)]>,
        taken: &[Vec<f64>],
    ) -> Result<Option<PlaneMode>, String> {
        let angle = match pick {
            Pick::Number(number) => return Ok(modes.get(number - 1).cloned()),
            Pick::Angle(angle) => angle,
        };
        let Some(first) = modes.first() else {
            return Ok(None);
        };
        let kappa2 = first.kappa2;
        let set = self.set_of(modes, 0, omega2);
        let basis = self.orthonormal(modes, &set);
        let (c, s) = (angle.cos(), angle.sin());
        if let Some(u) = self.best(&basis, |x| {
            let [mu, mv] = self.means(x);
            c * mu + s * mv
        }) {
            return Ok(Some(PlaneMode { kappa2, u }));
        }
        if basis.len() <= 1 {
            return Ok(Some(first.clone()));
        }
        let what = format!("the TEM mode at {:.0}°", angle.to_degrees());
        let Some(path) = path else {
            return Err(format!(
                "port '{}' {what}: its first {} modes are TEM with no mean E, as in a closed \
                 box, so a polarization cannot pick among them; give the mode a voltage path \
                 from the conductor it drives, or list eigenmodes",
                self.name,
                basis.len()
            ));
        };
        let rest: Vec<PlaneMode> = basis
            .into_iter()
            .map(|mut x| {
                for t in taken {
                    let d = self.operator.product(&x, t);
                    for (x, t) in x.iter_mut().zip(t) {
                        *x -= d * t;
                    }
                }
                PlaneMode { kappa2, u: x }
            })
            .collect();
        let basis = self.orthonormal(&rest, &(0..rest.len()).collect::<Vec<_>>());
        let u = self
            .best(&basis, |x| path.iter().map(|&(k, w)| x[k] * w).sum())
            .ok_or_else(|| {
                format!(
                    "port '{}' {what}: its voltage path sees none of the TEM modes the \
                     port's other modes leave",
                    self.name
                )
            })?;
        Ok(Some(PlaneMode { kappa2, u }))
    }

    /// The mode among `modes` that `reference` became: the combination of
    /// the degenerate set it overlaps most, signed alike.
    fn track(&self, modes: &[PlaneMode], reference: &[f64], omega2: f64) -> Option<PlaneMode> {
        let overlap = |u: &[f64]| self.operator.product(u, reference);
        let index = (0..modes.len()).max_by(|&a, &b| {
            overlap(&modes[a].u)
                .abs()
                .total_cmp(&overlap(&modes[b].u).abs())
        })?;
        let set = self.set_of(modes, index, omega2);
        let basis = self.orthonormal(modes, &set);
        let u = self.best(&basis, overlap)?;
        Some(PlaneMode {
            kappa2: modes[index].kappa2,
            u,
        })
    }

    /// The profile of `mode` at `frequency`, if it propagates there.
    fn profile(&self, mode: &PlaneMode, frequency: f64, dt: f64) -> Option<Profile> {
        let omega2 = grid_omega2(frequency, dt);
        let beta = beta(mode.kappa2, self.delta)?;
        let ku = self.operator.k_times(omega2, &mode.u);
        let q = self.operator.product(&mode.u, &ku);
        (q > 0.0).then(|| Profile {
            frequency,
            kappa2: mode.kappa2,
            beta,
            kappa: mode.kappa2.sqrt(),
            // A tilted port reads its mode at H's own places.
            cosine: if self.tilt.is_some() {
                1.0
            } else {
                (beta * self.delta / 2.0).cos()
            },
            omega: omega2.sqrt(),
            u: mode.u.clone(),
            ku,
            q,
        })
    }

    /// How many of the plane's first `count` modes are guided at
    /// `frequency`: they propagate and keep most of their power away from
    /// the port's own walls, unlike what radiates between them.
    fn guided(&self, frequency: f64, dt: f64, count: usize) -> usize {
        self.solve(frequency, dt, count)
            .iter()
            .filter_map(|mode| self.profile(mode, frequency, dt))
            .filter(|profile| self.edge_share(profile) < 0.1)
            .count()
    }

    /// The share of a profile's power in the outer tenth of the plane's
    /// width beside each wall of the port's own. By width, not by nodes:
    /// a grid graded fine around a line crowds the nodes there, so a tenth
    /// of them may reach the line itself.
    fn edge_share(&self, profile: &Profile) -> f64 {
        let section = &self.section;
        let mut share: f64 = 0.0;
        for t in 0..2 {
            // Each node's and each cell's middle's distance from the
            // plane's first node.
            let mut nodes = vec![0.0; section.cells[t] + 1];
            for (k, length) in section.cell_length[t].iter().enumerate() {
                nodes[k + 1] = nodes[k] + length;
            }
            let width = nodes[section.cells[t]];
            let at = |unknown: &super::modes::Unknown| {
                let k = if t == 0 { unknown.a } else { unknown.b };
                if unknown.component == t {
                    nodes[k] + section.cell_length[t][k] / 2.0
                } else {
                    nodes[k]
                }
            };
            for end in 0..2 {
                if !self.own[t][end] {
                    continue;
                }
                let near = |s: f64| {
                    if end == 0 {
                        s < width / 10.0
                    } else {
                        s > width - width / 10.0
                    }
                };
                let power: f64 = self
                    .operator
                    .unknowns
                    .iter()
                    .enumerate()
                    .filter(|(_, unknown)| near(at(unknown)))
                    .map(|(k, _)| self.operator.area[k] * profile.u[k] * profile.ku[k])
                    .sum();
                share = share.max(power / profile.q);
            }
        }
        share
    }

    /// For a tilted port: the line, where `profile` carries its field,
    /// must stay on the port through the PML's first three quarters, past
    /// which what a cut there reflects comes back too weak to matter.
    fn check_room(&self, space: &Space, profile: &Profile) -> Result<(), String> {
        let Some(tilt) = &self.tilt else {
            return Ok(());
        };
        let line = &space.lines[self.axes[0]];
        let (face, outer) = if self.side > 0.0 {
            (line.nodes[line.first], line.nodes[0])
        } else {
            (line.nodes[line.last], line.nodes[line.len() - 1])
        };
        let depth = 0.75 * (outer - face).abs();
        let peak = profile.u.iter().fold(0.0f64, |a, u| a.max(u.abs()));
        let points = self
            .operator
            .unknowns
            .iter()
            .zip(&profile.u)
            .filter(|(_, u)| u.abs() > 1e-2 * peak)
            .map(|(unknown, _)| {
                let (i, j) = (unknown.a as f64, unknown.b as f64);
                if unknown.component == 0 {
                    tilt.point(i + 0.5, j)
                } else {
                    tilt.point(i, j + 0.5)
                }
            });
        tilt.check_room(&self.name, face, depth, points)
    }

    /// A tilted port's mode fields across its line, of unit power.
    fn cross_fields(&self, tilt: &Tilt, profile: &Profile) -> CrossFields {
        let norm = (profile.omega * profile.kappa / profile.q).sqrt();
        let mut e = [
            vec![0.0; self.section.eps[0].len()],
            vec![0.0; self.section.eps[1].len()],
        ];
        let mut k = e.clone();
        for (i, unknown) in self.operator.unknowns.iter().enumerate() {
            e[unknown.component][unknown.point] = norm * profile.u[i];
            k[unknown.component][unknown.point] = norm * profile.ku[i];
        }
        tilt.cross(&self.section, e, k, profile.omega, profile.kappa)
    }

    /// Whether a point is on the total side of the TF/SF plane.
    pub fn total(&self, component: Component, p: [usize; 3]) -> bool {
        let lattice = component.lattice()[self.axes[0]];
        let doubled = 2 * (p[self.axes[0]] as i64 - 1) + i64::from(lattice == Lattice::Cell);
        let edge = 2 * self.launch as i64;
        if self.side > 0.0 {
            doubled >= edge
        } else {
            doubled <= edge
        }
    }

    /// The section indices of a tangential component's grid point, and
    /// which of E_u (0) and E_v (1) shares its place, if it is on the plane.
    fn place(&self, component: Component, p: [usize; 3]) -> Option<(usize, usize)> {
        let u = component.axis();
        let t = (0..2).find(|&t| self.axes[1 + t] == u)?;
        // E_u and H_v share a place, as do E_v and H_u.
        let c = if component.electric() { t } else { 1 - t };
        let (pu, pv) = (p[self.axes[1]], p[self.axes[2]]);
        let a = pu.checked_sub(self.first[0] + 1)?;
        let b = pv.checked_sub(self.first[1] + 1)?;
        let (nu, nv) = match c {
            0 => (self.section.cells[0], self.section.nodes[1]),
            _ => (self.section.nodes[0], self.section.cells[1]),
        };
        if a >= nu || b >= nv {
            return None;
        }
        let point = match c {
            0 => a + self.section.cells[0] * b,
            _ => a + self.section.nodes[0] * b,
        };
        Some((c, point))
    }
}

impl Ports {
    /// The waveguide ports of `model` on the grid, their modes solved.
    pub fn new(model: &Model, space: &Space, settings: &PortSettings) -> Result<Self, String> {
        let mut ports = Ports::default();
        for excitation in &model.excitations {
            let ExcitationKind::WaveguidePort {
                face,
                region,
                modes: listed,
                reference_impedance,
                reference_plane,
                direction,
            } = &excitation.kind
            else {
                continue;
            };
            let reference = reference_impedance
                .as_ref()
                .map(|value| constant(value, "a reference impedance"))
                .transpose()?;
            let plane = plane_of(
                space,
                &excitation.name,
                *face,
                region,
                reference_plane,
                direction,
            )?;
            let index = ports.planes.len();
            let picks: Vec<(Pick, String)> = listed
                .iter()
                .map(|mode| match mode {
                    Mode::Eigenmode { number, .. } => Ok((
                        Pick::Number((*number).max(1) as usize),
                        format!("mode {number}"),
                    )),
                    Mode::Tem { polarization, .. } => {
                        let angle = constant(&polarization.angle, "a polarization")?;
                        Ok((
                            Pick::Angle(angle),
                            format!("the TEM mode at {:.0}°", angle.to_degrees()),
                        ))
                    }
                })
                .collect::<Result<_, String>>()?;
            let highest = picks
                .iter()
                .map(|(pick, _)| match pick {
                    Pick::Number(number) => *number,
                    Pick::Angle(_) => 1,
                })
                .max()
                .unwrap_or(1);
            let count = highest + EXTRA_MODES;
            let mut modes = PortModes::new(&plane, space.dt, count, settings);
            for (mode, (pick, label)) in picks.into_iter().enumerate() {
                let terminal = excitation.terminal(mode);
                let (voltage, current) = listed[mode].line();
                let what = format!("{label}'s path or loop");
                let (integrals, warnings) = plane.integrals(space, voltage, current, &what)?;
                ports.warnings.extend(warnings);
                let mut built = modes.mode(
                    &plane,
                    index,
                    terminal,
                    pick,
                    label,
                    settings,
                    (&integrals, reference),
                    &mut ports.warnings,
                )?;
                built.place(&plane, space);
                plane.check_room(space, &built.launch)?;
                ports.modes.push(built);
            }
            // Guided modes that carry power in the band but are not listed.
            let top = settings.band.1.max(settings.band.0);
            let carried = plane.guided(top, space.dt, count);
            if carried > highest {
                ports.warnings.push(format!(
                    "port '{}' carries {carried} modes in the band but lists {highest}: power in \
                     the others leaves through it unseen by the S-parameters",
                    excitation.name
                ));
            }
            for mode in ports.modes.iter().filter(|mode| mode.plane == index) {
                let share = mode
                    .basis
                    .iter()
                    .chain(std::iter::once(&mode.launch))
                    .map(|profile| plane.edge_share(profile))
                    .fold(0.0, f64::max);
                if share > EDGE_SHARE {
                    ports.warnings.push(format!(
                        "port '{}' {}: up to {:.0} % of its power lies in the outer tenth of \
                         the port's plane, whose edges are walls where the structure goes on; \
                         widen the port's region or the domain",
                        plane.name,
                        mode.label,
                        100.0 * share
                    ));
                }
            }
            ports.planes.push(plane);
        }
        Ok(ports)
    }
}

/// The cutoff where κ² is 0, from its `samples` over ω̃², ascending, Hz;
/// 0 if none shows. κ² is linear in ω̃² for a guide of one material, so the
/// root lies between the two samples where it turns positive, or below them.
fn cutoff_of(samples: &[(f64, f64)], frequency: f64, dt: f64) -> f64 {
    let line = |(wa, ka): (f64, f64), (wb, kb): (f64, f64)| {
        if kb > ka {
            wa - ka * (wb - wa) / (kb - ka)
        } else {
            0.0
        }
    };
    let root = match samples.iter().position(|&(_, kappa2)| kappa2 > 0.0) {
        Some(0) if samples.len() >= 2 => line(samples[0], samples[1]),
        Some(k) if k > 0 => line(samples[k - 1], samples[k]),
        _ => 0.0,
    };
    let f = frequency_of(root.max(0.0), dt);
    if f > 1e-4 * frequency { f } else { 0.0 }
}

/// A port's plane on the grid, from its face, region and reference plane.
fn plane_of(
    space: &Space,
    name: &str,
    face: Face,
    region: &Option<PortRegion<ExpressionValue>>,
    reference_plane: &Option<ExpressionValue>,
    direction: &Option<LineDirection<ExpressionValue>>,
) -> Result<PortPlane, String> {
    let region = match region {
        Some(PortRegion::Rectangle(rectangle)) => {
            let mut stretches = [(0.0, 0.0); 2];
            for (t, axis) in face.tangents().into_iter().enumerate() {
                let at = |point: &Point<ExpressionValue>| {
                    point
                        .get(axis)
                        .ok_or_else(|| {
                            format!("port '{}' has no region along {}", name, axis.name())
                        })
                        .and_then(|value| constant(value, "a port's region"))
                };
                stretches[t] = (at(&rectangle.min)?, at(&rectangle.max)?);
            }
            Some(stretches)
        }
        Some(PortRegion::Span(_)) => {
            return Err("a 3D port's region is a rectangle of its face".into());
        }
        None => None,
    };
    let plane_distance = match reference_plane {
        Some(value) => constant(value, "a reference plane")?,
        None => 0.0,
    };
    let direction = direction
        .as_ref()
        .map(|direction| -> Result<[f64; 3], String> {
            Ok([
                constant(&direction.x, "a port's direction")?,
                constant(&direction.y, "a port's direction")?,
                constant(&direction.z, "a port's direction")?,
            ])
        })
        .transpose()?;
    PortPlane::new(space, name, face, region, plane_distance, direction)
}

/// A port's modes at the frequencies its terminals need, solved once.
struct PortModes {
    dt: f64,
    /// At the mode frequency, the band's ends: canonical modes.
    launch: Vec<PlaneMode>,
    start: Vec<PlaneMode>,
    end: Vec<PlaneMode>,
    /// Modes solved at basis frequencies.
    solved: Vec<(f64, Vec<PlaneMode>)>,
    count: usize,
    /// The profiles of the port's modes picked so far.
    taken: Vec<Vec<f64>>,
}

impl PortModes {
    fn new(plane: &PortPlane, dt: f64, count: usize, settings: &PortSettings) -> Self {
        let (start, end) = settings.band;
        let canonical = |frequency: f64| {
            plane.canonical(
                plane.solve(frequency, dt, count),
                grid_omega2(frequency, dt),
            )
        };
        Self {
            dt,
            launch: canonical(settings.mode_frequency),
            start: plane.solve(start, dt, count),
            end: plane.solve(end, dt, count),
            solved: Vec::new(),
            count,
            taken: Vec::new(),
        }
    }

    fn at(&mut self, plane: &PortPlane, frequency: f64) -> Vec<PlaneMode> {
        if let Some((_, modes)) = self
            .solved
            .iter()
            .find(|(f, _)| (f - frequency).abs() <= 1e-12 * frequency)
        {
            return modes.clone();
        }
        let modes = plane.solve(frequency, self.dt, self.count);
        self.solved.push((frequency, modes.clone()));
        modes
    }

    /// κ² over ω̃² of the mode of profile `u` and `kappa2` at the mode
    /// frequency: there and at the band's ends, ascending.
    fn samples(
        &self,
        plane: &PortPlane,
        u: &[f64],
        kappa2: f64,
        settings: &PortSettings,
    ) -> Vec<(f64, f64)> {
        let dt = self.dt;
        let (start, end) = settings.band;
        let mut samples = vec![(grid_omega2(settings.mode_frequency, dt), kappa2)];
        for (f, modes) in [(start, &self.start), (end, &self.end)] {
            if let Some(mode) = plane.track(modes, u, grid_omega2(f, dt)) {
                samples.push((grid_omega2(f, dt), mode.kappa2));
            }
        }
        samples.sort_by(|a, b| a.0.total_cmp(&b.0));
        samples.dedup_by(|a, b| (a.0 - b.0).abs() <= 1e-9 * b.0.abs());
        samples
    }

    #[allow(clippy::too_many_arguments)]
    fn mode(
        &mut self,
        plane: &PortPlane,
        index: usize,
        terminal: Terminal,
        pick: Pick,
        label: String,
        settings: &PortSettings,
        (integrals, reference): (&Integrals, Option<f64>),
        warnings: &mut Vec<String>,
    ) -> Result<PortMode, String> {
        let dt = self.dt;
        let (start, end) = settings.band;
        let frequency = settings.mode_frequency;
        let omega0 = grid_omega2(frequency, dt);
        let chosen = plane
            .pick(
                &self.launch,
                pick,
                omega0,
                integrals.voltage.as_deref(),
                &self.taken,
            )?
            .filter(|mode| mode.kappa2 > 0.0)
            .and_then(|mode| plane.profile(&mode, frequency, dt));
        let Some(mut launch) = chosen else {
            let count = self.launch.iter().filter(|mode| mode.kappa2 > 0.0).count();
            return Err(format!(
                "port '{}' has no {label} at the mode frequency, {:.6} GHz: {count} \
                 propagate{} there",
                plane.name,
                frequency / 1e9,
                if count == 1 { "s" } else { "" }
            ));
        };
        // The path fixes the mode's sign, V positive; a loop alone, I.
        if !integrals.is_empty() {
            let (v, i, z) = integrals.of(&launch);
            let sign = v.or(i).unwrap_or_default();
            if sign == 0.0 || !z.is_finite() {
                return Err(format!(
                    "port '{}' {label}: its {} sees nothing of the mode at the mode \
                     frequency; put it across the line's conductors",
                    plane.name,
                    if v.is_some() {
                        "voltage path"
                    } else {
                        "current loop"
                    }
                ));
            }
            if sign < 0.0 {
                launch.flip();
            }
            if let (Some(v), Some(i)) = (v, i) {
                let (vi, pv) = (v / i, v * v);
                if (vi - pv).abs() > 0.05 * vi.abs() {
                    warnings.push(format!(
                        "port '{}' {label}: V/I is {vi:.4} Ω but V²/P {pv:.4} Ω: the mode is \
                         not TEM-like, and its line impedance depends on the definition; V/I \
                         is used",
                        plane.name
                    ));
                }
            }
        }
        self.taken.push(launch.u.clone());
        let mut samples = self.samples(plane, &launch.u, launch.kappa2, settings);
        let cutoff = cutoff_of(&samples, frequency, dt);
        if cutoff > start {
            warnings.push(format!(
                "port '{}' {label} cuts off at {:.4} GHz, inside the band: no power crosses \
                 below it, and a run driven there rings long near it",
                plane.name,
                cutoff / 1e9
            ));
        }
        let low = if cutoff > start {
            cutoff + 0.02 * (end - cutoff).max(0.0)
        } else {
            start
        };
        let nodes = if settings.samples <= 1 || end <= low {
            vec![frequency]
        } else {
            chebyshev(low, end, settings.samples)
        };
        let mut basis = Vec::with_capacity(nodes.len());
        for &node in &nodes {
            let omega2 = grid_omega2(node, dt);
            let profile = plane
                .track(&self.at(plane, node), &launch.u, omega2)
                .and_then(|mode| plane.profile(&mode, node, dt))
                .ok_or_else(|| {
                    format!(
                        "port '{}' {label} does not propagate at {:.6} GHz, inside the band",
                        plane.name,
                        node / 1e9
                    )
                })?;
            samples.push((omega2, profile.kappa2));
            basis.push(profile);
        }
        samples.sort_by(|a, b| a.0.total_cmp(&b.0));
        samples.dedup_by(|a, b| (a.0 - b.0).abs() <= 1e-6 * b.0.abs());
        let q_samples: Vec<(f64, f64)> = basis.iter().map(|p| (p.frequency, p.q)).collect();
        // A tilted port measures in the middle of its plane, and its
        // reference plane lies across the line.
        let way = match &plane.tilt {
            Some(tilt) => plane.reference_plane + plane.depth * tilt.cosine,
            None => plane.reference_plane + plane.depth,
        };
        let mut phases = Vec::with_capacity(settings.frequencies.len());
        let mut scales = Vec::with_capacity(settings.frequencies.len());
        for &f in settings.frequencies {
            let omega2 = grid_omega2(f, dt);
            let kappa2 = lagrange(&samples, omega2);
            let q = lagrange(&q_samples, f);
            let factors = (f > cutoff && q > 0.0)
                .then(|| beta(kappa2, plane.delta))
                .flatten()
                .map(|beta| {
                    let cosine = (beta * plane.delta / 2.0).cos();
                    let (omega, kappa) = (omega2.sqrt(), kappa2.sqrt());
                    (
                        beta,
                        (
                            (cosine / (omega * kappa * q)).sqrt(),
                            (omega * kappa / (cosine * q)).sqrt(),
                        ),
                    )
                });
            phases.push((f, factors.map_or(0.0, |(beta, _)| beta * way)));
            // A tilted port's weights are of unit power already.
            scales.push(match factors {
                Some(_) if plane.tilt.is_some() => (1.0, 1.0),
                Some((_, scales)) => scales,
                None => (0.0, 0.0),
            });
        }
        let eta = launch.omega * launch.kappa / launch.q;
        // Z at the basis frequencies, between them as κ² and q are.
        let line_impedance = (!integrals.is_empty()).then(|| {
            let at = |profile: &Profile| integrals.of(profile).2;
            let mut points: Vec<(f64, f64)> = basis
                .iter()
                .map(|profile| (profile.frequency, at(profile)))
                .filter(|(_, z)| z.is_finite())
                .collect();
            if points.is_empty() {
                points.push((launch.frequency, at(&launch)));
            }
            LineImpedance {
                spectrum: settings
                    .frequencies
                    .iter()
                    .map(|&f| {
                        if f > cutoff {
                            lagrange(&points, f)
                        } else {
                            f64::NAN
                        }
                    })
                    .collect(),
                at_mode: at(&launch),
                follows: reference.is_none(),
            }
        });
        Ok(PortMode {
            terminal,
            plane: index,
            label,
            cutoff,
            launch,
            basis,
            phases,
            scales,
            eta,
            line_impedance,
            reference,
            tilted: plane.tilt.is_some(),
            measure: Measure::default(),
        })
    }
}

impl Profile {
    /// Turns its sign.
    fn flip(&mut self) {
        for value in self.u.iter_mut().chain(&mut self.ku) {
            *value = -*value;
        }
    }
}

impl Measure {
    /// A straight port's weights: per unknown on E, and on H twice, once
    /// per cell plane.
    fn straight(
        plane: &PortPlane,
        basis: &[Profile],
        launch: &Profile,
    ) -> Vec<Vec<(Vec<f64>, Vec<f64>)>> {
        let unknowns = &plane.operator.unknowns;
        let area = &plane.operator.area;
        let side = plane.side;
        // H across E_u is H_v, with the sign of (E × H)·n̂ side; across E_v
        // it is −H_u.
        let sign = |c: usize| if c == 0 { side } else { -side };
        // The grid's E times its edge's share is the mode solver's.
        let shape = |profile: &Profile| {
            let electric: Vec<f64> = unknowns
                .iter()
                .zip(area)
                .zip(&profile.ku)
                .map(|((unknown, w), k)| plane.share[unknown.component][unknown.point] * w * k)
                .collect();
            let magnetic: Vec<f64> = unknowns
                .iter()
                .zip(area)
                .zip(&profile.u)
                .flat_map(|((unknown, w), u)| [0.5 * sign(unknown.component) * w * u; 2])
                .collect();
            (electric, magnetic)
        };
        let mut weights: Vec<Vec<(Vec<f64>, Vec<f64>)>> =
            basis.iter().map(|profile| vec![shape(profile)]).collect();
        // The launch's unit-power weights: N cos/(ω̃κ) on E, N on H.
        let norm = (launch.omega * launch.kappa / (launch.cosine * launch.q)).sqrt();
        let (electric, magnetic) = shape(launch);
        let factor = norm * launch.cosine / (launch.omega * launch.kappa);
        weights.push(vec![(
            electric.into_iter().map(|w| w * factor).collect(),
            magnetic.into_iter().map(|w| w * norm).collect(),
        )]);
        weights
    }

    /// A tilted port's: on the face's tangential E and H over its
    /// rectangle, the mode's fields there with the phase of their way
    /// along the line, against which the reciprocity overlaps give a and b.
    fn tilted(
        plane: &PortPlane,
        tilt: &Tilt,
        space: &Space,
        basis: &[Profile],
        launch: &Profile,
    ) -> Self {
        let size = space.layout.size();
        let axes = plane.axes;
        let mut normal = [0.0; 3];
        normal[axes[0]] = plane.side;
        // Per E and per H: (index, axis, place, area).
        type Point = (usize, usize, [f64; 3], f64);
        let mut points: [Vec<Point>; 2] = Default::default();
        for (list, electric) in points.iter_mut().zip([true, false]) {
            let normals = if electric {
                vec![plane.node_p()]
            } else {
                vec![plane.plane, plane.plane + 1]
            };
            for t in 0..2 {
                let axis = axes[1 + t];
                let component = Component::along(electric, axis);
                let lattice = component.lattice();
                let range = |s: usize| {
                    let count = match lattice[axes[1 + s]] {
                        Lattice::Node => plane.face_nodes[s],
                        Lattice::Cell => plane.face_cells[s],
                    };
                    plane.first[s]..plane.first[s] + count
                };
                for i in range(0) {
                    for j in range(1) {
                        for &pn in &normals {
                            let mut p = [0; 3];
                            p[axes[1]] = i + 1;
                            p[axes[2]] = j + 1;
                            p[axes[0]] = pn;
                            let x: [f64; 3] = std::array::from_fn(|k| {
                                position(&space.lines[k], lattice[k], p[k])
                            });
                            if !tilt.covers(x) {
                                continue;
                            }
                            let area: f64 = [1, 2]
                                .map(|k| {
                                    let line = &space.lines[axes[k]];
                                    match lattice[axes[k]] {
                                        Lattice::Node => line.dual[p[axes[k]] - 1],
                                        Lattice::Cell => line.h[p[axes[k]] - 1],
                                    }
                                })
                                .iter()
                                .product();
                            let share = if electric { 1.0 } else { 0.5 };
                            let index = component.index() * size + space.layout.at(p);
                            list.push((index, axis, x, share * area));
                        }
                    }
                }
            }
        }
        // a = ½ ∫ [E × (h − j h_d) + (e − j e_d) × H]·n̂ e^{jβτ} and
        // b = ½ ∫ [E × (h + j h_d) − (e + j e_d) × H]·n̂ e^{−jβτ}, for the
        // mode's e, h across the line and e_d, h_d along it a quarter
        // period ahead, of unit power.
        let weights_of = |profile: &Profile, both: bool| {
            let fields = plane.cross_fields(tilt, profile);
            let mut parts = vec![(Vec::new(), Vec::new()); if both { 4 } else { 2 }];
            for (electric, list) in [true, false].into_iter().zip(&points) {
                for &(_, axis, x, area) in list {
                    let field = tilt.field(&fields, x);
                    let (c, s) = {
                        let phase = profile.beta * field.tau;
                        (phase.cos(), phase.sin())
                    };
                    let (p, q, sign) = if electric {
                        (cross(field.h, normal), cross(field.hq, normal), 1.0)
                    } else {
                        (cross(normal, field.e), cross(normal, field.eq), -1.0)
                    };
                    let (p, q) = (p[axis] * area, q[axis] * area);
                    let a = (c * p + s * q, s * p - c * q);
                    let b = (sign * (c * p + s * q), sign * (c * q - s * p));
                    let values: Vec<f64> = if both {
                        vec![a.0, a.1, b.0, b.1]
                    } else {
                        vec![b.0, b.1]
                    };
                    for (part, value) in parts.iter_mut().zip(values) {
                        if electric {
                            part.0.push(value);
                        } else {
                            part.1.push(value);
                        }
                    }
                }
            }
            parts
        };
        let mut weights: Vec<_> = basis
            .iter()
            .map(|profile| weights_of(profile, true))
            .collect();
        weights.push(weights_of(launch, false));
        Self {
            e: points[0].iter().map(|point| point.0).collect(),
            h: points[1].iter().map(|point| point.0).collect(),
            weights,
        }
    }
}

impl PortMode {
    /// Whether the mode, at the mode frequency and at every basis
    /// frequency, mirrors itself through the grid plane normal to `axis`
    /// at node `m` (ghosts counted): 1 if its tangential E is even there
    /// (a magnetic wall), −1 if odd (an electric wall), `None` if neither,
    /// if its plane is not cut by the grid plane or if its port is tilted.
    pub fn parity(&self, plane: &PortPlane, axis: usize, m: usize) -> Option<f64> {
        if plane.axes[0] == axis {
            return None;
        }
        let images = mirrored(plane, plane, axis, m)?;
        let profiles = || self.basis.iter().chain([&self.launch]);
        [1.0, -1.0].into_iter().find(|&parity| {
            profiles().all(|profile| matches(&profile.u, &profile.u, &images, parity))
        })
    }

    /// Whether `other`, on `other_plane`, launches this mode's image
    /// through the grid plane normal to `axis` at node `m`: the sign its
    /// launched tangential E takes against this one's mirrored as in the
    /// even part, `None` if it is no image.
    pub fn image(
        &self,
        plane: &PortPlane,
        other: &PortMode,
        other_plane: &PortPlane,
        axis: usize,
        m: usize,
    ) -> Option<f64> {
        let images = mirrored(plane, other_plane, axis, m)?;
        let (a, b) = (&self.launch, &other.launch);
        let same = |x: f64, y: f64| (x - y).abs() <= MIRROR_TOLERANCE * x.abs().max(y.abs());
        if !(same(a.frequency, b.frequency)
            && same(a.kappa2, b.kappa2)
            && same(a.beta, b.beta)
            && same(a.cosine, b.cosine)
            && same(a.q, b.q))
        {
            return None;
        }
        [1.0, -1.0]
            .into_iter()
            .find(|&sign| matches(&a.u, &b.u, &images, sign))
    }

    /// Places the measurement on the grid: E's indices on the plane and
    /// H's on the cell planes either side.
    pub fn place(&mut self, plane: &PortPlane, space: &Space) {
        if let Some(tilt) = &plane.tilt {
            self.measure = Measure::tilted(plane, tilt, space, &self.basis, &self.launch);
            return;
        }
        let size = space.layout.size();
        let node_p = plane.node_p();
        self.measure.e.clear();
        self.measure.h.clear();
        self.measure.weights = Measure::straight(plane, &self.basis, &self.launch);
        for unknown in &plane.operator.unknowns {
            let c = unknown.component;
            let e = plane.tangential(true, c);
            let h = plane.tangential(false, 1 - c);
            let at = |pn: usize| space.layout.at(plane.grid_p(unknown.a, unknown.b, pn));
            self.measure.e.push(e.index() * size + at(node_p));
            self.measure.h.push(h.index() * size + at(plane.plane));
            self.measure.h.push(h.index() * size + at(plane.plane + 1));
        }
    }

    /// The array indices its overlaps read: E's, then H's.
    pub fn measured(&self) -> (&[usize], &[usize]) {
        (&self.measure.e, &self.measure.h)
    }

    /// The overlaps with `values`: (Σ on E, Σ on H) with the weights of
    /// part `part` of basis profile `k`, or the launch's for `k` past the
    /// basis.
    fn overlaps(&self, (e, h): &(Vec<f64>, Vec<f64>), k: usize, part: usize) -> (f64, f64) {
        let (electric, magnetic) = &self.measure.weights[k.min(self.basis.len())][part];
        let dot = |values: &[f64], weights: &[f64]| -> f64 {
            values.iter().zip(weights).map(|(v, w)| v * w).sum()
        };
        (dot(e, electric), dot(h, magnetic))
    }

    /// The array values its overlaps read.
    pub fn reads(&self) -> impl Iterator<Item = usize> + '_ {
        self.measure
            .e
            .iter()
            .copied()
            .chain(self.measure.h.iter().copied())
    }

    /// The outgoing wave now, with the profile at the mode frequency, √W;
    /// a tilted port's in step with the wave in the plane's middle.
    /// From the `values` at [`Self::measured`].
    pub fn outgoing(&self, values: &(Vec<f64>, Vec<f64>)) -> f64 {
        let (e, h) = self.overlaps(values, usize::MAX, 0);
        if self.tilted {
            0.5 * (e + h)
        } else {
            0.5 * (e - h)
        }
    }

    /// A tilted port's outgoing wave a quarter period ahead of the
    /// plane's middle, √W: read a quarter period late, it completes
    /// [`Self::outgoing`]. 0 for a straight port.
    pub fn quadrature(&self, values: &(Vec<f64>, Vec<f64>)) -> f64 {
        if !self.tilted {
            return 0.0;
        }
        let (e, h) = self.overlaps(values, usize::MAX, 1);
        0.5 * (e + h)
    }

    /// Overlaps per basis frequency: one on E and one on H, or a tilted
    /// port's four.
    pub fn parts(&self) -> usize {
        if self.tilted { 4 } else { 1 }
    }

    /// The overlaps at each basis frequency, part by part, into `electric`
    /// and `magnetic`.
    pub fn basis_overlaps(
        &self,
        values: &(Vec<f64>, Vec<f64>),
        electric: &mut [f64],
        magnetic: &mut [f64],
    ) {
        let parts = self.parts();
        for k in 0..self.basis.len() {
            for part in 0..parts {
                let (e, h) = self.overlaps(values, k, part);
                electric[k * parts + part] = e;
                magnetic[k * parts + part] = h;
            }
        }
    }

    pub fn basis_frequencies(&self) -> Vec<f64> {
        self.basis.iter().map(|profile| profile.frequency).collect()
    }
}

/// A mode being launched: its profile on the plane and the 1D wave along
/// the normal.
#[derive(Debug, Clone)]
pub(super) struct PortIncident {
    pub aux: Aux,
    plane: PortPlane,
    /// Per section point of E_u and E_v: E's profile, and the H across it
    /// times the auxiliary grid's impedance.
    e: [Vec<f64>; 2],
    h: [Vec<f64>; 2],
    /// H's corrections, then E's: (target, factor, distance, electric).
    corrections: [Vec<(usize, f64, f64, bool)>; 2],
    /// √W per unit of signal.
    pub scale: f64,
    /// The auxiliary grid's phase velocity, m/s.
    pub speed: f64,
    /// Where along the 1D wave the face's middle is, m.
    pub start: f64,
}

impl PortIncident {
    /// The launch of `mode`, `scale` √W per unit of signal.
    pub fn new(space: &Space, ports: &Ports, mode: &PortMode, scale: f64) -> Self {
        let plane = ports.planes[mode.plane].clone();
        let profile = &mode.launch;
        let dt = space.dt;
        // Spaced as the grid, the 1D wave has κ for a phase velocity ω̃/κ,
        // unless that outruns one cell per step; then it is spaced wider
        // to keep β.
        let mut delta = plane.delta;
        let mut speed = profile.omega / profile.kappa;
        if speed * dt > AUX_COURANT * delta {
            let s = (PI * profile.frequency * dt).sin() / AUX_COURANT;
            delta = 2.0 / profile.beta * s.min(1.0).asin();
            speed = AUX_COURANT * delta / dt;
        }
        let (mu, eps) = (MU_0, 1.0 / (MU_0 * speed * speed));
        let eta = (mu / eps).sqrt();
        if let Some(tilt) = &plane.tilt {
            return Self::tilted(
                space,
                plane.clone(),
                tilt,
                profile,
                (delta, speed, eta),
                scale,
            );
        }
        let aux = Aux::new(
            0.0,
            (MEASURE_CELLS + 1) as f64 * plane.delta,
            delta,
            (eps, mu),
            dt,
        );
        // e = N u; h = side N n̂ × K u/(ω̃κ): H_v across E_u is side N (Ku)_u/(ω̃κ),
        // H_u across E_v is −side N (Ku)_v/(ω̃κ).
        let norm = (profile.omega * profile.kappa / (profile.cosine * profile.q)).sqrt();
        let section = &plane.section;
        let mut e = [
            vec![0.0; section.eps[0].len()],
            vec![0.0; section.eps[1].len()],
        ];
        let mut h = e.clone();
        let across = norm / (profile.omega * profile.kappa) * eta;
        for (k, unknown) in plane.operator.unknowns.iter().enumerate() {
            let c = unknown.component;
            e[c][unknown.point] = norm * profile.u[k] / plane.share[c][unknown.point];
            let sign = if c == 0 { plane.side } else { -plane.side };
            h[c][unknown.point] = sign * across * profile.ku[k];
        }
        let mut incident = Self {
            aux,
            plane,
            e,
            h,
            corrections: [Vec::new(), Vec::new()],
            scale,
            speed,
            start: 0.0,
        };
        let plane = &incident.plane;
        let normal = plane.axes[0];
        let launch = plane.launch as isize;
        let (hs, es) = crossings(
            space,
            |p| (p[normal] as isize - 1 - launch).abs() <= 1,
            |component, p| plane.total(component, p),
        );
        let mut corrections = [Vec::new(), Vec::new()];
        for (list, crossings) in corrections.iter_mut().zip([hs, es]) {
            for crossing in crossings {
                let value = incident.profile(crossing.source, crossing.q);
                if value == 0.0 {
                    continue;
                }
                let at = position(
                    &space.lines[normal],
                    crossing.source.lattice()[normal],
                    crossing.q[normal],
                );
                list.push((
                    crossing.target,
                    crossing.factor * value,
                    plane.side * (at - plane.face_position),
                    crossing.source.electric(),
                ));
            }
        }
        incident.corrections = corrections;
        incident
    }

    /// A tilted port's launch: each crossing's mode field with its way
    /// along the line, and the part a quarter period ahead read a quarter
    /// wavelength further along.
    fn tilted(
        space: &Space,
        plane: PortPlane,
        tilt: &Tilt,
        profile: &Profile,
        (delta, speed, eta): (f64, f64, f64),
        scale: f64,
    ) -> Self {
        let fields = plane.cross_fields(tilt, profile);
        let quarter = PI / (2.0 * profile.beta);
        let normal = plane.axes[0];
        let launch = plane.launch as isize;
        let (hs, es) = crossings(
            space,
            |p| (p[normal] as isize - 1 - launch).abs() <= 1,
            |component, p| plane.total(component, p),
        );
        let mut corrections = [Vec::new(), Vec::new()];
        for (list, crossings) in corrections.iter_mut().zip([hs, es]) {
            for crossing in crossings {
                let component = crossing.source;
                let lattice = component.lattice();
                let x: [f64; 3] =
                    std::array::from_fn(|k| position(&space.lines[k], lattice[k], crossing.q[k]));
                if !tilt.covers(x) {
                    continue;
                }
                let field = tilt.field(&fields, x);
                let axis = component.axis();
                let electric = component.electric();
                let (value, ahead) = if electric {
                    (field.e[axis], field.eq[axis])
                } else {
                    (eta * field.h[axis], eta * field.hq[axis])
                };
                if value != 0.0 {
                    list.push((
                        crossing.target,
                        crossing.factor * value,
                        field.tau,
                        electric,
                    ));
                }
                if ahead != 0.0 {
                    list.push((
                        crossing.target,
                        -crossing.factor * ahead,
                        field.tau + quarter,
                        electric,
                    ));
                }
            }
        }
        let start = -plane.depth * tilt.cosine;
        let (low, high) = corrections
            .iter()
            .flatten()
            .map(|correction| correction.2)
            .fold((start, start), |(low, high), d| (low.min(d), high.max(d)));
        let aux = Aux::new(
            low,
            high,
            delta,
            (MU_0, 1.0 / (MU_0 * speed * speed)),
            space.dt,
        );
        Self {
            aux,
            plane,
            e: Default::default(),
            h: Default::default(),
            corrections,
            scale,
            speed,
            start,
        }
    }

    /// The incident profile of `component` at point p: E's, or H's times
    /// the auxiliary grid's impedance; 0 off the plane's tangential fields.
    fn profile(&self, component: Component, p: [usize; 3]) -> f64 {
        let Some((c, point)) = self.plane.place(component, p) else {
            return 0.0;
        };
        if component.electric() {
            self.e[c][point]
        } else {
            self.h[c][point]
        }
    }

    /// E's corrections, or H's: (target, factor, distance, electric).
    pub fn corrections(&self, electric: bool) -> &[(usize, f64, f64, bool)] {
        &self.corrections[usize::from(electric)]
    }

    /// Adds `share` of H's corrections.
    pub fn apply_h(&self, fields: &mut Fields, share: f64) {
        self.apply(&self.corrections[0], fields, share);
    }

    /// Adds `share` of E's corrections.
    pub fn apply_e(&self, fields: &mut Fields, share: f64) {
        self.apply(&self.corrections[1], fields, share);
    }

    fn apply(&self, list: &[(usize, f64, f64, bool)], fields: &mut Fields, share: f64) {
        let scale = self.scale * share;
        for &(target, factor, distance, electric) in list {
            fields.add(target, factor * scale * self.aux.value(distance, electric));
        }
    }

    /// The launch with its scale times `share`, as a mirror part takes it.
    pub fn shared(&self, share: f64) -> Self {
        Self {
            scale: self.scale * share,
            ..self.clone()
        }
    }
}

/// Per unknown of `plane`, its image through the grid plane normal to
/// `axis` at node `m` (ghosts counted) among `other`'s unknowns, and the
/// sign tangential E takes there in the even part; `None` where one has
/// no image or either port is tilted.
fn mirrored(
    plane: &PortPlane,
    other: &PortPlane,
    axis: usize,
    m: usize,
) -> Option<Vec<(usize, f64)>> {
    if plane.tilt.is_some() || other.tilt.is_some() {
        return None;
    }
    let point = |plane: &PortPlane, unknown: &super::modes::Unknown| {
        plane.grid_p(unknown.a, unknown.b, plane.node_p())
    };
    let at: HashMap<(Component, [usize; 3]), usize> = other
        .operator
        .unknowns
        .iter()
        .enumerate()
        .map(|(k, unknown)| {
            let component = other.tangential(true, unknown.component);
            ((component, point(other, unknown)), k)
        })
        .collect();
    if at.len() != plane.operator.unknowns.len() {
        return None;
    }
    plane
        .operator
        .unknowns
        .iter()
        .map(|unknown| {
            let component = plane.tangential(true, unknown.component);
            let mut p = point(plane, unknown);
            p[axis] = match component.lattice()[axis] {
                Lattice::Node => (2 * m).checked_sub(p[axis])?,
                Lattice::Cell => (2 * m).checked_sub(p[axis] + 1)?,
            };
            let image = *at.get(&(component, p))?;
            Some((image, super::symmetry::Mirror::sign(component, axis, 1.0)))
        })
        .collect()
}

/// Whether `u`'s values, mirrored with `images`' signs and times `sign`,
/// are `v`'s at the images, to the mode solver's accuracy.
fn matches(u: &[f64], v: &[f64], images: &[(usize, f64)], sign: f64) -> bool {
    let largest = u.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    images.iter().zip(u).all(|(&(image, mirror), &x)| {
        (v[image] * mirror * sign - x).abs() <= MIRROR_TOLERANCE * largest
    })
}

/// The diagnostic id of the ports' mode survey.
pub(super) const PORT_MODES: &str = "port_modes";
/// Modes past the highest listed that a survey shows.
const SURVEY_EXTRA: usize = 4;

/// Each waveguide port's first modes at the mode frequency, as a run would
/// solve them: per port `{id}.name` and `{id}.axes` (its tangent axes, as
/// `xy`), the nodes along them `{id}.u` and `{id}.v`, and per mode its
/// `{id}.n_eff` (0 where it does not propagate), `{id}.cutoff` (0 for
/// none) and tangential E on the nodes, `{id}.e_u` and `{id}.e_v`, of unit
/// power, as the mode solver sees it (E times its edge's open share).
pub(super) fn survey(
    model: &Model,
    space: &Space,
    settings: &PortSettings,
) -> Result<DiagnosticResult<Array>, String> {
    let dt = space.dt;
    let frequency = settings.mode_frequency;
    let k0 = 2.0 * PI * frequency / super::medium::C_0;
    let mut result = DiagnosticResult::new(PORT_MODES, "Port modes", None).number(
        "mode_frequency",
        frequency,
        "Hz",
    );
    for excitation in &model.excitations {
        let ExcitationKind::WaveguidePort {
            face,
            region,
            modes: listed,
            reference_plane,
            direction,
            ..
        } = &excitation.kind
        else {
            continue;
        };
        let plane = plane_of(
            space,
            &excitation.name,
            *face,
            region,
            reference_plane,
            direction,
        )?;
        let highest = listed
            .iter()
            .map(|mode| match mode {
                Mode::Eigenmode { number, .. } => (*number).max(1) as usize,
                Mode::Tem { .. } => 1,
            })
            .max()
            .unwrap_or(1);
        let count = highest + SURVEY_EXTRA;
        let modes = PortModes::new(&plane, dt, count, settings);
        let key = excitation.source().to_string();
        // Each listed mode's voltage, current and line impedance, from its
        // path or loop.
        let mut taken = Vec::new();
        for (index, mode) in listed.iter().enumerate() {
            let (voltage, current) = mode.line();
            let pick = match mode {
                Mode::Eigenmode { number, .. } => Pick::Number((*number).max(1) as usize),
                Mode::Tem { polarization, .. } => {
                    Pick::Angle(constant(&polarization.angle, "a polarization")?)
                }
            };
            let what = format!("mode {}'s path or loop", index + 1);
            let (integrals, _) = plane.integrals(space, voltage, current, &what)?;
            let omega0 = grid_omega2(frequency, dt);
            let Some(profile) = plane
                .pick(
                    &modes.launch,
                    pick,
                    omega0,
                    integrals.voltage.as_deref(),
                    &taken,
                )?
                .filter(|mode| mode.kappa2 > 0.0)
                .and_then(|mode| plane.profile(&mode, frequency, dt))
            else {
                continue;
            };
            taken.push(profile.u.clone());
            if voltage.is_none() && current.is_none() {
                continue;
            }
            let (v, i, z) = integrals.of(&profile);
            if let Some(v) = v {
                result = result.number(&format!("{key}.{index}.voltage"), v.abs(), "V");
            }
            if let Some(i) = i {
                let i = if v.map_or(i < 0.0, |v| v < 0.0) {
                    -i
                } else {
                    i
                };
                result = result.number(&format!("{key}.{index}.current"), i, "A");
            }
            result = result.number(&format!("{key}.{index}.line_impedance"), z, "Ω");
        }
        let [nu, nv] = plane.face_nodes;
        let nodes = |t: usize| -> Vec<f64> {
            let axis = plane.axes[1 + t];
            (0..plane.face_nodes[t])
                .map(|k| position(&space.lines[axis], Lattice::Node, plane.first[t] + k + 1))
                .collect()
        };
        let axes: String = [1, 2]
            .map(|t| match plane.axes[t] {
                0 => 'x',
                1 => 'y',
                _ => 'z',
            })
            .iter()
            .collect();
        let (mut n_eff, mut cutoffs) = (Vec::new(), Vec::new());
        let (mut e_u, mut e_v) = (Vec::new(), Vec::new());
        for mode in &modes.launch {
            let profile = (mode.kappa2 > 0.0)
                .then(|| plane.profile(mode, frequency, dt))
                .flatten();
            n_eff.push(profile.as_ref().map_or(0.0, |profile| profile.beta / k0));
            let samples = modes.samples(&plane, &mode.u, mode.kappa2, settings);
            cutoffs.push(cutoff_of(&samples, frequency, dt));
            if let Some(tilt) = &plane.tilt {
                // A tilted port's: E across the line where it meets the
                // measuring plane's nodes.
                let mut field = [vec![0.0; nu * nv], vec![0.0; nu * nv]];
                if let Some(profile) = &profile {
                    let fields = plane.cross_fields(tilt, profile);
                    let (u, v) = (nodes(0), nodes(1));
                    for (i, &x_u) in u.iter().enumerate() {
                        for (j, &x_v) in v.iter().enumerate() {
                            let mut x = [0.0; 3];
                            x[plane.axes[0]] = position(
                                &space.lines[plane.axes[0]],
                                Lattice::Node,
                                plane.node_p(),
                            );
                            x[plane.axes[1]] = x_u;
                            x[plane.axes[2]] = x_v;
                            let e = tilt.field(&fields, x).e;
                            field[0][i * nv + j] = e[plane.axes[1]];
                            field[1][i * nv + j] = e[plane.axes[2]];
                        }
                    }
                }
                e_u.extend(&field[0]);
                e_v.extend(&field[1]);
                continue;
            }
            // Each component on the nodes: the mean of its edges either side.
            let mut field = [vec![0.0; nu * nv], vec![0.0; nu * nv]];
            let mut weight = [vec![0.0; nu * nv], vec![0.0; nu * nv]];
            for (unknown, &value) in plane.operator.unknowns.iter().zip(&mode.u) {
                let (a, b) = (unknown.a, unknown.b);
                let ends = if unknown.component == 0 {
                    [(a, b), ((a + 1) % nu, b)]
                } else {
                    [(a, b), (a, (b + 1) % nv)]
                };
                for (i, j) in ends {
                    field[unknown.component][i * nv + j] += value;
                    weight[unknown.component][i * nv + j] += 1.0;
                }
            }
            for c in 0..2 {
                for (value, weight) in field[c].iter_mut().zip(&weight[c]) {
                    if *weight > 0.0 {
                        *value /= weight;
                    }
                }
            }
            e_u.extend(&field[0]);
            e_v.extend(&field[1]);
        }
        let found = modes.launch.len();
        let numbers = format!("{key}.number");
        let (u, v) = (format!("{key}.u"), format!("{key}.v"));
        result = result
            .text(&format!("{key}.name"), excitation.name.clone())
            .text(&format!("{key}.axes"), axes)
            .array(&u, Array::real("m", nodes(0)), &[])
            .array(&v, Array::real("m", nodes(1)), &[])
            .array(
                &numbers,
                Array::real("", (1..=found).map(|n| n as f64).collect()),
                &[],
            )
            .array(&format!("{key}.n_eff"), Array::real("", n_eff), &[&numbers])
            .array(
                &format!("{key}.cutoff"),
                Array::real("Hz", cutoffs),
                &[&numbers],
            )
            .array(
                &format!("{key}.e_u"),
                Array::new(vec![found, nu, nv], "V/m", ArrayData::Real(e_u)),
                &[&numbers, &u, &v],
            )
            .array(
                &format!("{key}.e_v"),
                Array::new(vec![found, nu, nv], "V/m", ArrayData::Real(e_v)),
                &[&numbers, &u, &v],
            );
    }
    Ok(result)
}

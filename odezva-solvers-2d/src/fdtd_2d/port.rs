//! Waveguide ports: modes launched through a total-field/scattered-field
//! line and measured by overlap with their profiles.
//!
//! A port's line is the grid's row (or column) three cells inside its face,
//! from its region's start to its end or across the extent; its modes come
//! from [`modes`] on that line. A driven mode enters through a TF/SF line
//! two cells inside the face, where the plane waves' box has its edge: the
//! profile times a 1D wave from an auxiliary grid whose wavenumber is the
//! mode's at the mode frequency. Every mode is measured on the line itself:
//! E (on its nodes' row) and H (the mean of the rows of cells on either
//! side, half a step later) overlap with the mode's profiles at a few
//! frequencies across the band, whose transforms the recording interpolates
//! ([`crate::recording::Exit::basis`]).

use super::{
    fields::Fields,
    grid::{End, Line},
    medium::MU_0,
    modes::{self, LineMode, LineProblem},
    source::{Aux, Corrections, Part, Source, Tap},
    space::{Component, Space},
};
use crate::{
    data::{
        domain::Face,
        excitation::{ExcitationKind, ModeVoltage, PortRegion, System, Terminal},
        geometry::Axis,
        model::{Model, mode_key},
    },
    expressions::engine::ExpressionValue,
    jobs::results::{Array, ArrayData, DiagnosticResult},
    recording::LineImpedance,
};

/// Cells from the face to the TF/SF line: the plane waves' box edge.
const LAUNCH_CELLS: usize = 2;
/// Cells from the face to the measuring line.
pub(super) const MEASURE_CELLS: usize = 3;
/// The largest share of a mode's power in the outer tenth of a line with
/// walls that are not the grid's own.
const EDGE_SHARE: f64 = 0.01;
/// The auxiliary grid's Courant number when the mode's phase velocity is
/// too fast for one cell per normal cell.
const AUX_COURANT: f64 = 0.95;

pub(super) const PORTS: &str = "ports";
/// The id of what `POST /api/jobs/port-modes` answers.
pub(super) const PORT_MODES: &str = "port_modes";

/// A port's line across the grid.
#[derive(Debug, Clone)]
pub(super) struct PortLine {
    pub name: String,
    pub face: Face,
    /// +1 on a min face, whose inward normal is +axis; −1 on a max face.
    side: f64,
    /// Whether the normal is z.
    normal_z: bool,
    /// The line's first and last tangent nodes.
    nodes: (usize, usize),
    periodic: bool,
    /// Its ends are walls the port puts there, not the grid's.
    own_walls: [bool; 2],
    /// Normal node indices of the first total row and of the measuring row.
    launch: usize,
    row: usize,
    /// The normal cell at the measuring row, m.
    delta: f64,
    /// From the face to the measuring row, m.
    pub depth: f64,
    /// The face's position along the normal, m.
    face_position: f64,
    te: LineProblem,
    tm: LineProblem,
    /// Each point's tangent p, per system.
    te_points: Vec<usize>,
    tm_points: Vec<usize>,
    /// The tangent position of each point, per system, m.
    te_positions: Vec<f64>,
    tm_positions: Vec<f64>,
    /// m, positive outward.
    reference_plane: f64,
}

/// A mode's fields on its line at one frequency: E-like Ψ (Eᵧ, or E along
/// the face) and H-like Φ (H along the face, or Hᵧ), both at the measuring
/// row, Φ the mean of the cell rows on either side, for a forward wave of
/// unit power: Σ σ w ψ φ = 1 with σ the sign of the flux along the normal.
#[derive(Debug, Clone)]
pub(super) struct Profile {
    pub frequency: f64,
    pub beta: f64,
    /// Of the grid's wave along the normal, rad/m.
    kappa: f64,
    /// cos(βΔn/2): Φ's mean of two rows against H on the row.
    cosine: f64,
    /// ω̃, rad/s.
    omega: f64,
    /// The eigenvector, Σ w · inverse · u² = 1, signed as Ψ.
    u: Vec<f64>,
    pub psi: Vec<f64>,
    pub phi: Vec<f64>,
}

/// A listed mode of a port: a terminal.
#[derive(Debug, Clone)]
pub(super) struct PortMode {
    pub terminal: Terminal,
    pub line: usize,
    pub system: System,
    /// From 1.
    pub number: usize,
    /// Hz; 0 for none.
    pub cutoff: f64,
    /// At the mode frequency: what it is launched and timed with.
    pub launch: Profile,
    /// At the basis frequencies, ascending.
    pub basis: Vec<Profile>,
    /// (Hz, rad) at each of the plan's frequencies: β(f) times the way
    /// from the measuring row to the reference plane.
    pub phases: Vec<(f64, f64)>,
    /// β per plan frequency, rad/m; 0 below cutoff.
    pub betas: Vec<f64>,
    /// Per plan frequency, what the basis overlaps of the mode's shape are
    /// multiplied by on E and on H; 0 below cutoff.
    pub scales: Vec<(f64, f64)>,
    /// The field-weighted wave impedance at the mode frequency, Ω.
    pub eta: f64,
    /// Its line impedance, from its voltage path.
    pub line_impedance: Option<LineImpedance>,
    /// The reference impedance its port gives, Ω.
    pub reference: Option<f64>,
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

/// A voltage path along a port's line: per cell it crosses, the cell's
/// index among the line's TM points and its signed length, m.
type Path = Vec<(usize, f64)>;

/// V = Σ ψ dl along `path`, for a profile of unit power.
fn voltage(path: &Path, profile: &Profile) -> f64 {
    path.iter()
        .map(|&(i, length)| profile.psi[i] * length)
        .sum()
}

/// Where a mode is measured and with what weights.
#[derive(Debug, Clone)]
struct Measure {
    psi: Component,
    phi: Component,
    /// Per point: Ψ's array index and Φ's on the cell rows either side.
    psi_index: Vec<usize>,
    phi_index: Vec<[usize; 2]>,
    /// Per basis profile, then the launch's last: the weights on Ψ (σ w φ)
    /// and on each of Φ's two rows (σ w ψ / 2).
    weights: Vec<(Vec<f64>, Vec<f64>)>,
}

/// Everything the ports of a model need.
#[derive(Debug, Clone, Default)]
pub(super) struct Ports {
    pub lines: Vec<PortLine>,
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

/// The components a system's mode lives in on a line across `normal_z`:
/// Ψ, Φ and the normal one.
fn roles(system: System, normal_z: bool) -> (Component, Component, Component) {
    use Component::*;
    match (system, normal_z) {
        (System::TeY, true) => (Ey, Hx, Hz),
        (System::TeY, false) => (Ey, Hz, Hx),
        (System::TmY, true) => (Ex, Hy, Ez),
        (System::TmY, false) => (Ez, Hy, Ex),
    }
}

impl PortLine {
    fn new(
        space: &Space,
        name: &str,
        face: Face,
        region: Option<(f64, f64)>,
        reference_plane: f64,
    ) -> Result<Self, String> {
        let normal_z = face.axis() == Axis::Z;
        let (normal, tangent) = if normal_z {
            (&space.z, &space.x)
        } else {
            (&space.x, &space.z)
        };
        let min = matches!(face, Face::XMin | Face::ZMin);
        let side = if min { 1.0 } else { -1.0 };
        let end = if min { normal.ends[0] } else { normal.ends[1] };
        if end != End::Open {
            return Err(format!(
                "port '{name}' is on the {} face, which must be open",
                face.name()
            ));
        }
        if normal.last - normal.first < 2 * MEASURE_CELLS + 2 {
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
        let (launch, row) = (at(LAUNCH_CELLS), at(MEASURE_CELLS));
        let face_position = normal.nodes[at(0)];
        let delta = 0.5 * (normal.h[row - 1] + normal.h[row]);
        let depth = (normal.nodes[row] - face_position).abs();
        let periodic = tangent.periodic() && region.is_none();
        let nearest = |position: f64| {
            (tangent.first..=tangent.last)
                .min_by(|&a, &b| {
                    (tangent.nodes[a] - position)
                        .abs()
                        .total_cmp(&(tangent.nodes[b] - position).abs())
                })
                .unwrap_or(tangent.first)
        };
        let (nodes, own_walls) = match region {
            Some((start, end)) => ((nearest(start), nearest(end)), [true, true]),
            None if periodic => ((0, tangent.len() - 1), [false, false]),
            None => (
                (tangent.first, tangent.last),
                [tangent.ends[0] == End::Open, tangent.ends[1] == End::Open],
            ),
        };
        if nodes.1 < nodes.0 + 2 {
            return Err(format!("port '{name}' spans fewer than two cells"));
        }
        let mut line = Self {
            name: name.to_owned(),
            face,
            side,
            normal_z,
            nodes,
            periodic,
            own_walls,
            launch,
            row,
            delta,
            depth,
            face_position,
            te: LineProblem::default(),
            tm: LineProblem::default(),
            te_points: Vec::new(),
            tm_points: Vec::new(),
            te_positions: Vec::new(),
            tm_positions: Vec::new(),
            reference_plane,
        };
        line.check_face(space, min)?;
        line.te = line.te_problem(space, tangent);
        line.tm = line.tm_problem(space, tangent);
        Ok(line)
    }

    /// The array index of a point at tangent p and normal p.
    fn index(&self, space: &Space, tangent: usize, normal: usize) -> usize {
        if self.normal_z {
            space.layout.at(tangent, normal)
        } else {
            space.layout.at(normal, tangent)
        }
    }

    /// Whether the grid's end at the line's `end` (0 or 1) is magnetic.
    fn magnetic(&self, tangent: &Line, end: usize) -> bool {
        !self.periodic && !self.own_walls[end] && tangent.ends[end] == End::Magnetic
    }

    /// TE: Eᵧ on the nodes.
    fn te_problem(&mut self, space: &Space, tangent: &Line) -> LineProblem {
        let (psi, phi, normal) = roles(System::TeY, self.normal_z);
        let (first, last) = if self.periodic {
            (0, tangent.len() - 2)
        } else {
            self.nodes
        };
        let row = self.row;
        let value = |component: Component, tp: usize, np: usize| {
            space.seen(component).value[self.index(space, tp, np)]
        };
        let mut problem = LineProblem::default();
        let (mut points, mut positions) = (Vec::new(), Vec::new());
        for i in first..=last {
            let p = i + 1;
            problem.weight.push(tangent.dual[i]);
            problem.mass.push(value(psi, p, row + 1));
            problem
                .inverse
                .push(0.5 * (1.0 / value(phi, p, row) + 1.0 / value(phi, p, row + 1)));
            let wall = !self.periodic
                && ((i == first && (self.own_walls[0] || !self.magnetic(tangent, 0)))
                    || (i == last && (self.own_walls[1] || !self.magnetic(tangent, 1))));
            problem
                .fixed
                .push(wall || space.seen(psi).fixed[self.index(space, p, row + 1)]);
            points.push(p);
            positions.push(tangent.nodes[i]);
        }
        let coupling = |c: usize| 1.0 / (tangent.h[c] * value(normal, c + 1, row + 1));
        problem.coupling = (first..last).map(coupling).collect();
        if self.periodic {
            problem.wrap = Some(coupling(tangent.len() - 2));
        }
        self.te_points = points;
        self.te_positions = positions;
        problem
    }

    /// TM: Hᵧ on the cells.
    fn tm_problem(&mut self, space: &Space, tangent: &Line) -> LineProblem {
        let (psi, phi, normal) = roles(System::TmY, self.normal_z);
        let (first, last) = if self.periodic {
            (0, tangent.len() - 2)
        } else {
            (self.nodes.0, self.nodes.1 - 1)
        };
        let row = self.row;
        let index = |tp: usize, np: usize| self.index(space, tp, np);
        let value =
            |component: Component, tp: usize, np: usize| space.seen(component).value[index(tp, np)];
        let mut problem = LineProblem::default();
        let (mut points, mut positions) = (Vec::new(), Vec::new());
        for c in first..=last {
            let p = c + 1;
            problem.weight.push(tangent.h[c]);
            problem
                .mass
                .push(0.5 * (value(phi, p, row) + value(phi, p, row + 1)));
            let held = space.seen(psi).fixed[index(p, row + 1)];
            let eps = value(psi, p, row + 1);
            problem
                .inverse
                .push(if eps > 0.0 { 1.0 / eps } else { 0.0 });
            problem.fixed.push(held || eps <= 0.0);
            points.push(p);
            positions.push(tangent.center(c));
        }
        // The coupling through E along the normal at node i, 0 where it is
        // held: on both rows of cells.
        let through = |i: usize| {
            let p = i + 1;
            let seen = space.seen(normal);
            let rows = [index(p, row), index(p, row + 1)];
            if rows.iter().all(|&k| seen.fixed[k]) {
                return 0.0;
            }
            let eps = 0.5 * (seen.value[rows[0]] + seen.value[rows[1]]);
            1.0 / (tangent.dual[i] * eps)
        };
        problem.coupling = (first + 1..=last).map(through).collect();
        if self.periodic {
            problem.wrap = Some(through(0));
        } else {
            for (end, node) in [(0, self.nodes.0), (1, self.nodes.1)] {
                if self.magnetic(tangent, end) {
                    problem.ends[end] = through(node);
                }
            }
        }
        self.tm_points = points;
        self.tm_positions = positions;
        problem
    }

    /// Between the face and the measuring row every component sees what it
    /// sees on the row, and nothing conducts there.
    fn check_face(&self, space: &Space, min: bool) -> Result<(), String> {
        let (tangent, normal) = if self.normal_z {
            (&space.x, &space.z)
        } else {
            (&space.z, &space.x)
        };
        let rows: Vec<usize> = if min {
            (normal.first + 1..=self.row + 1).collect()
        } else {
            (self.row..=normal.last + 1).collect()
        };
        let reference = self.row + 1;
        for component in Component::ALL {
            let seen = space.seen(component);
            let (lx, lz) = component.lattice();
            let lattice = if self.normal_z { lx } else { lz };
            let last = match lattice {
                super::space::Lattice::Node => self.nodes.1 + 1,
                super::space::Lattice::Cell => self.nodes.1,
            };
            for tp in self.nodes.0 + 1..=last.min(tangent.len()) {
                let at = |np: usize| self.index(space, tp, np);
                if seen.sigma[at(reference)] != 0.0 {
                    return Err(format!(
                        "port '{}' crosses a conducting material, which ports do not support \
                         yet",
                        self.name
                    ));
                }
                for &np in &rows {
                    let (a, b) = (seen.value[at(np)], seen.value[at(reference)]);
                    if (a - b).abs() > 1e-6 * a.abs().max(b.abs()) {
                        return Err(format!(
                            "port '{}': the structure changes between the {} face and the \
                             port's measuring line {} cells inside it; it must cross the face \
                             unchanged that deep",
                            self.name,
                            self.face.name(),
                            MEASURE_CELLS
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    fn problem(&self, system: System) -> &LineProblem {
        match system {
            System::TeY => &self.te,
            System::TmY => &self.tm,
        }
    }

    pub fn positions(&self, system: System) -> &[f64] {
        match system {
            System::TeY => &self.te_positions,
            System::TmY => &self.tm_positions,
        }
    }

    /// The sign of the flux along the inward normal of Ψ Φ.
    fn sigma(&self, system: System) -> f64 {
        let along = match (system, self.normal_z) {
            (System::TeY, true) | (System::TmY, false) => -1.0,
            (System::TeY, false) | (System::TmY, true) => 1.0,
        };
        along * self.side
    }

    /// Mode `number`'s profile at `frequency`, if it propagates there.
    pub fn profile(
        &self,
        system: System,
        number: usize,
        frequency: f64,
        dt: f64,
    ) -> Option<Profile> {
        let omega2 = modes::grid_omega2(frequency, dt);
        let mut found = self.problem(system).modes(omega2, number);
        if found.len() < number {
            return None;
        }
        let mode = found.pop()?;
        self.shaped(system, &mode, frequency, omega2)
    }

    fn shaped(
        &self,
        system: System,
        mode: &LineMode,
        frequency: f64,
        omega2: f64,
    ) -> Option<Profile> {
        let beta = modes::beta(mode.kappa2, self.delta)?;
        let kappa = mode.kappa2.sqrt();
        let omega = omega2.sqrt();
        let cosine = (beta * self.delta / 2.0).cos();
        let problem = self.problem(system);
        let sigma = self.sigma(system);
        // Σ w · inverse · u² = 1 makes Σ σ w ψ φ = κ c / ω̃.
        let scale = (omega / (kappa * cosine)).sqrt();
        let (psi, phi): (Vec<f64>, Vec<f64>) = match system {
            System::TeY => {
                let psi: Vec<f64> = mode.u.iter().map(|u| u * scale).collect();
                let phi = psi
                    .iter()
                    .zip(&problem.inverse)
                    .map(|(psi, inverse)| sigma * kappa * cosine * inverse / omega * psi)
                    .collect();
                (psi, phi)
            }
            System::TmY => {
                let phi = mode.u.iter().map(|u| cosine * u * scale).collect();
                let psi = mode
                    .u
                    .iter()
                    .zip(&problem.inverse)
                    .map(|(u, inverse)| sigma * kappa * inverse / omega * u * scale)
                    .collect();
                (psi, phi)
            }
        };
        // E along the face peaks positive, so a mode points the same way at
        // every port.
        let peak = psi
            .iter()
            .copied()
            .fold(0.0, |a: f64, b: f64| if b.abs() > a.abs() { b } else { a });
        let flip = if peak < 0.0 { -1.0 } else { 1.0 };
        Some(Profile {
            frequency,
            beta,
            kappa,
            cosine,
            omega,
            u: mode.u.iter().map(|value| flip * value).collect(),
            psi: psi.into_iter().map(|value: f64| flip * value).collect(),
            phi: phi.into_iter().map(|value: f64| flip * value).collect(),
        })
    }

    /// How many modes of `system` are guided at ω̃²: above the plane waves
    /// of the media at its ends where those are walls of the port's own,
    /// since others are the walls' own modes of what radiates; above 0 on
    /// a line closed by the grid's walls.
    fn guided(&self, system: System, omega2: f64) -> usize {
        let problem = self.problem(system);
        let n = problem.weight.len();
        let mut threshold: f64 = 0.0;
        for (own, k) in [
            (self.own_walls[0], 1.min(n - 1)),
            (self.own_walls[1], n.saturating_sub(2)),
        ] {
            if own && problem.inverse[k] > 0.0 {
                threshold = threshold.max(omega2 * problem.mass[k] / problem.inverse[k]);
            }
        }
        problem.above(omega2, threshold)
    }

    /// The share of a profile's power in the outer tenth at each end with
    /// a wall of the port's own.
    fn edge_share(&self, system: System, profile: &Profile) -> f64 {
        let problem = self.problem(system);
        let n = problem.weight.len();
        let tenth = (n / 10).max(1);
        let sigma = self.sigma(system);
        let power = |range: std::ops::Range<usize>| -> f64 {
            range
                .map(|i| sigma * problem.weight[i] * profile.psi[i] * profile.phi[i])
                .sum()
        };
        let mut share: f64 = 0.0;
        if self.own_walls[0] {
            share = share.max(power(0..tenth));
        }
        if self.own_walls[1] {
            share = share.max(power(n - tenth..n));
        }
        share
    }

    /// Whether (tangent p) lies on the port's line.
    /// Whether the port's stretch of its face holds tangent node `i` (a
    /// node) or tangent cell `i` (not a node).
    pub fn holds(&self, node: bool, i: usize) -> bool {
        self.periodic
            || if node {
                (self.nodes.0..=self.nodes.1).contains(&i)
            } else {
                (self.nodes.0..self.nodes.1).contains(&i)
            }
    }

    fn covers(&self, tangent: usize) -> bool {
        self.periodic || (self.nodes.0 + 1..=self.nodes.1 + 1).contains(&tangent)
    }

    /// Whether a component at (px, pz) is on the total side of the TF/SF
    /// line: in doubled normal indices, past the launch row.
    pub fn total(&self, component: Component, px: usize, pz: usize) -> bool {
        let (lx, lz) = component.lattice();
        let (p, lattice) = if self.normal_z { (pz, lz) } else { (px, lx) };
        let doubled = 2 * (p as i64 - 1) + i64::from(lattice == super::space::Lattice::Cell);
        let edge = 2 * self.launch as i64;
        if self.side > 0.0 {
            doubled >= edge
        } else {
            doubled <= edge
        }
    }

    /// The tangent p of a point (px, pz).
    fn tangent_p(&self, px: usize, pz: usize) -> usize {
        if self.normal_z { px } else { pz }
    }

    /// A voltage path along the line from `start` to `end` (tangent
    /// positions, m): its ends on the line's nearest nodes, and the cells
    /// between them with their signed lengths; also warnings for an end
    /// that is not on a conductor.
    fn path(
        &self,
        space: &Space,
        start: f64,
        end: f64,
        what: &str,
    ) -> Result<(Path, Vec<String>), String> {
        let tangent = if self.normal_z { &space.x } else { &space.z };
        let (first_node, last_node) = if self.periodic {
            (0, tangent.len() - 1)
        } else {
            self.nodes
        };
        let (low, high) = (tangent.nodes[first_node], tangent.nodes[last_node]);
        let slack = 1e-9 * (high - low).abs().max(1e-12);
        for value in [start, end] {
            if value < low - slack || value > high + slack {
                return Err(format!(
                    "port '{}': {what} leaves the port's stretch of its face, from {:.6} to                      {:.6} m",
                    self.name, low, high
                ));
            }
        }
        let nearest = |value: f64| {
            (first_node..=last_node)
                .min_by(|&a, &b| {
                    (tangent.nodes[a] - value)
                        .abs()
                        .total_cmp(&(tangent.nodes[b] - value).abs())
                })
                .expect("a line has nodes")
        };
        let (from, to) = (nearest(start), nearest(end));
        if from == to {
            return Err(format!(
                "port '{}': {what}'s two ends take the same node",
                self.name
            ));
        }
        let first_cell = if self.periodic { 0 } else { self.nodes.0 };
        let sign = if to > from { 1.0 } else { -1.0 };
        let path = (from.min(to)..from.max(to))
            .map(|c| (c - first_cell, sign * tangent.h[c]))
            .collect();
        // An end is on a conductor where the cell beyond it holds no E, or
        // it is on an electric wall.
        let problem = &self.tm;
        let held = |node: usize, outward: bool| -> bool {
            // The cell beyond the end, among the line's.
            let beyond = if outward {
                Some(node)
            } else {
                node.checked_sub(1)
            };
            match beyond {
                Some(cell) if cell >= first_cell && cell - first_cell < problem.fixed.len() => {
                    problem.fixed[cell - first_cell]
                }
                _ if self.periodic => false,
                _ => {
                    let end = usize::from(outward);
                    self.own_walls[end] || !self.magnetic(tangent, end)
                }
            }
        };
        let mut warnings = Vec::new();
        for (node, outward, name) in [(from, from > to, "start"), (to, to > from, "end")] {
            if !held(node, outward) {
                warnings.push(format!(
                    "port '{}': {what}'s {name} is not on a conductor, so the voltage depends                      on where it stops",
                    self.name
                ));
            }
        }
        Ok((path, warnings))
    }
}

/// A mode's voltage path's two ends along a 2D port's face, m.
fn path_ends(face: Face, voltage: &ModeVoltage<ExpressionValue>) -> Result<(f64, f64), String> {
    let axis = if face.axis() == Axis::Z {
        Axis::X
    } else {
        Axis::Z
    };
    let coordinate = |point: &crate::data::geometry::Point<ExpressionValue>| {
        point
            .get(axis)
            .ok_or_else(|| format!("a voltage path on {} gives {}", face.name(), axis.name()))
            .and_then(|value| constant(value, "a voltage path"))
    };
    Ok((coordinate(&voltage.position)?, coordinate(&voltage.end)?))
}

impl Profile {
    /// The weights a measurement takes: on Ψ, σ w φ; on each row of Φ,
    /// σ w ψ / 2.
    fn weights(&self, problem: &LineProblem, sigma: f64) -> (Vec<f64>, Vec<f64>) {
        let electric = problem
            .weight
            .iter()
            .zip(&self.phi)
            .map(|(w, phi)| sigma * w * phi)
            .collect();
        let magnetic = problem
            .weight
            .iter()
            .zip(&self.psi)
            .map(|(w, psi)| 0.5 * sigma * w * psi)
            .collect();
        (electric, magnetic)
    }

    /// Flips it to agree in sign with `other`.
    fn align(&mut self, other: &Profile) {
        let dot: f64 = self.u.iter().zip(&other.u).map(|(a, b)| a * b).sum();
        if dot < 0.0 {
            self.flip();
        }
    }

    fn flip(&mut self) {
        for value in self.psi.iter_mut().chain(&mut self.phi).chain(&mut self.u) {
            *value = -*value;
        }
    }

    /// The weights of its shape alone, u, which changes smoothly with
    /// frequency even where its normalization does not (near cutoff): on Ψ
    /// and on each row of Φ. [`Self::factors`] makes them its weights.
    fn shape_weights(&self, problem: &LineProblem, system: System) -> (Vec<f64>, Vec<f64>) {
        let plain = |k: usize| problem.weight[k] * self.u[k];
        let inverse = |k: usize| problem.weight[k] * problem.inverse[k] * self.u[k];
        let n = self.u.len();
        match system {
            System::TeY => (
                (0..n).map(inverse).collect(),
                (0..n).map(|k| 0.5 * plain(k)).collect(),
            ),
            System::TmY => (
                (0..n).map(plain).collect(),
                (0..n).map(|k| 0.5 * inverse(k)).collect(),
            ),
        }
    }

    /// What turns the shape weights into the weights of a unit-power mode,
    /// on E and on H, from κ, cos(βΔn/2) and ω̃ here.
    fn factors(&self, system: System, sigma: f64) -> (f64, f64) {
        let scale = (self.omega / (self.kappa * self.cosine)).sqrt();
        match system {
            System::TeY => (self.kappa * self.cosine * scale / self.omega, sigma * scale),
            System::TmY => (sigma * self.cosine * scale, self.kappa * scale / self.omega),
        }
    }
}

impl Ports {
    /// The waveguide ports of `model` on the grid, their modes solved.
    pub fn new(model: &Model, space: &Space, settings: &PortSettings) -> Result<Self, String> {
        let mut ports = Ports::default();
        let dt = space.dt;
        let (start, end) = settings.band;
        let mut listed_systems = [false; 2];
        for excitation in &model.excitations {
            if let ExcitationKind::WaveguidePort { face, modes, .. } = &excitation.kind {
                for mode in modes {
                    if let Some((system, _)) = mode_key(*face, mode) {
                        listed_systems[usize::from(system == System::TmY)] = true;
                    }
                }
            }
        }
        for excitation in &model.excitations {
            let ExcitationKind::WaveguidePort {
                face,
                region,
                modes: listed,
                reference_impedance,
                reference_plane,
                ..
            } = &excitation.kind
            else {
                continue;
            };
            let reference = reference_impedance
                .as_ref()
                .map(|value| constant(value, "a reference impedance"))
                .transpose()?;
            let region = match region {
                Some(PortRegion::Span(span)) => Some((
                    constant(&span.start, "a port's region")?,
                    constant(&span.end, "a port's region")?,
                )),
                Some(PortRegion::Rectangle(_)) => {
                    return Err("a 2D port's region is a stretch of its face".into());
                }
                None => None,
            };
            let plane = match reference_plane {
                Some(value) => constant(value, "a reference plane")?,
                None => 0.0,
            };
            let line = PortLine::new(space, &excitation.name, *face, region, plane)?;
            let index = ports.lines.len();
            let mut highest = [0usize; 2];
            for (mode, listed_mode) in listed.iter().enumerate() {
                let (system, number) = mode_key(*face, listed_mode).ok_or_else(|| {
                    format!(
                        "port '{}': a TEM mode in 2D needs a polarization of 0° or 90°",
                        excitation.name
                    )
                })?;
                let number = number as usize;
                let slot = usize::from(system == System::TmY);
                highest[slot] = highest[slot].max(number);
                let terminal = excitation.terminal(mode);
                let path = match listed_mode.line().0 {
                    Some(voltage) => {
                        if system == System::TeY {
                            return Err(format!(
                                "port '{}' mode {}: a te_y mode's E is along y, with no \
                                 voltage in the plane",
                                excitation.name,
                                mode + 1
                            ));
                        }
                        let (start, end) = path_ends(*face, voltage)?;
                        let what = format!("mode {}'s voltage path", mode + 1);
                        let (path, warnings) = line.path(space, start, end, &what)?;
                        ports.warnings.extend(warnings);
                        Some(path)
                    }
                    None => None,
                };
                ports.modes.push(Self::mode(
                    &line,
                    index,
                    terminal,
                    system,
                    number,
                    settings,
                    dt,
                    space,
                    (path.as_ref(), reference),
                    &mut ports.warnings,
                )?);
            }
            // Guided modes that carry power in the band but are not
            // listed, of systems some port drives.
            let top = modes::grid_omega2(end.max(start), dt);
            for (slot, system) in [System::TeY, System::TmY].into_iter().enumerate() {
                let carried = line.guided(system, top);
                if carried > highest[slot] && listed_systems[slot] {
                    ports.warnings.push(format!(
                        "port '{}' carries {carried} {} mode{} in the band but lists {}: power \
                         in the others leaves through it unseen by the S-parameters",
                        excitation.name,
                        system_name(system),
                        if carried == 1 { "" } else { "s" },
                        highest[slot]
                    ));
                }
            }
            ports.lines.push(line);
        }
        for mode in &ports.modes {
            let line = &ports.lines[mode.line];
            // Lowest in frequency, a mode spreads most.
            let share = mode
                .basis
                .iter()
                .chain(std::iter::once(&mode.launch))
                .map(|profile| line.edge_share(mode.system, profile))
                .fold(0.0, f64::max);
            if share > EDGE_SHARE {
                ports.warnings.push(format!(
                    "port '{}' mode {} {}: up to {:.0} % of its power lies in the outer tenth of \
                     the port's line, whose ends are walls where the structure is open; widen \
                     the port's region or the domain",
                    line.name,
                    system_name(mode.system),
                    mode.number,
                    100.0 * share
                ));
            }
        }
        Ok(ports)
    }

    #[allow(clippy::too_many_arguments)]
    fn mode(
        line: &PortLine,
        index: usize,
        terminal: Terminal,
        system: System,
        number: usize,
        settings: &PortSettings,
        dt: f64,
        space: &Space,
        (path, reference): (Option<&Path>, Option<f64>),
        warnings: &mut Vec<String>,
    ) -> Result<PortMode, String> {
        let problem = line.problem(system);
        let (start, end) = settings.band;
        let frequency = settings.mode_frequency;
        let mut launch = line.profile(system, number, frequency, dt).ok_or_else(|| {
            let count = problem.propagating(modes::grid_omega2(frequency, dt));
            format!(
                "port '{}' has no {} mode {number} at the mode frequency, {:.6} GHz: {count} \
                     propagate{} there",
                line.name,
                system_name(system),
                frequency / 1e9,
                if count == 1 { "s" } else { "" }
            )
        })?;
        // The path fixes the mode's sign: V positive.
        let launch_voltage = match path {
            Some(path) => {
                let v = voltage(path, &launch);
                if v == 0.0 || !v.is_finite() {
                    return Err(format!(
                        "port '{}' mode {} {number}: its voltage path sees no voltage at the \
                         mode frequency; put it across the line's conductors",
                        line.name,
                        system_name(system)
                    ));
                }
                if v < 0.0 {
                    launch.flip();
                }
                Some(v.abs())
            }
            None => None,
        };
        let limit = (2.0 / dt).powi(2) * (1.0 - 1e-12);
        // A TEM mode's cutoff, 0, comes out as rounding.
        let cutoff = problem
            .cutoff(number, limit)
            .map(|omega2| modes::frequency_of(omega2, dt))
            .filter(|&f| f > 1e-4 * frequency)
            .unwrap_or(0.0);
        if cutoff > start {
            warnings.push(format!(
                "port '{}' mode {} {number} cuts off at {:.4} GHz, inside the band: no power \
                 crosses below it, and a run driven there rings long near it, slowest to decay \
                 where the guide is closed",
                line.name,
                system_name(system),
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
            modes::chebyshev(low, end, settings.samples)
        };
        let mut basis = Vec::with_capacity(nodes.len());
        for &node in &nodes {
            let mut profile = line.profile(system, number, node, dt).ok_or_else(|| {
                format!(
                    "port '{}' mode {} {number} does not propagate at {:.6} GHz, inside the \
                         band",
                    line.name,
                    system_name(system),
                    node / 1e9
                )
            })?;
            profile.align(&launch);
            basis.push(profile);
        }
        let way = line.reference_plane + line.depth;
        let mut phases = Vec::with_capacity(settings.frequencies.len());
        let mut betas = Vec::with_capacity(settings.frequencies.len());
        let mut scales = Vec::with_capacity(settings.frequencies.len());
        let mut impedances = Vec::with_capacity(settings.frequencies.len());
        let mut missed = false;
        for &f in settings.frequencies {
            let sigma = line.sigma(system);
            let profile = if f > cutoff {
                line.profile(system, number, f, dt)
            } else {
                None
            };
            // Z = V² for a mode of unit power, where its path sees it.
            if let (Some(path), Some(at_mode)) = (path, launch_voltage) {
                let v = profile.as_ref().map(|profile| voltage(path, profile));
                impedances.push(match v {
                    Some(v) if v.abs() > 1e-3 * at_mode => v * v,
                    Some(_) => {
                        missed = true;
                        f64::NAN
                    }
                    None => f64::NAN,
                });
            }
            let beta = profile.map(|profile| (profile.beta, profile.factors(system, sigma)));
            phases.push((f, beta.map_or(0.0, |(beta, _)| beta * way)));
            betas.push(beta.map_or(0.0, |(beta, _)| beta));
            scales.push(beta.map_or((0.0, 0.0), |(_, factors)| factors));
        }
        let sigma = line.sigma(system);
        let eta = problem
            .weight
            .iter()
            .zip(&launch.psi)
            .map(|(w, psi)| w * psi * psi)
            .sum();
        let (psi, phi, _) = roles(system, line.normal_z);
        let points = match system {
            System::TeY => &line.te_points,
            System::TmY => &line.tm_points,
        };
        let row = line.row;
        let measure = Measure {
            psi,
            phi,
            psi_index: points
                .iter()
                .map(|&p| line.index(space, p, row + 1))
                .collect(),
            phi_index: points
                .iter()
                .map(|&p| [line.index(space, p, row), line.index(space, p, row + 1)])
                .collect(),
            weights: basis
                .iter()
                .map(|profile| profile.shape_weights(problem, system))
                .chain(std::iter::once(launch.weights(problem, sigma)))
                .collect(),
        };
        if missed {
            warnings.push(format!(
                "port '{}' mode {} {number}: its voltage path sees almost no voltage at some \
                 frequencies, where its S-parameters stay referred to the mode",
                line.name,
                system_name(system)
            ));
        }
        let line_impedance = launch_voltage.map(|v| LineImpedance {
            spectrum: impedances,
            at_mode: v * v,
            follows: reference.is_none(),
        });
        Ok(PortMode {
            terminal,
            line: index,
            system,
            number,
            cutoff,
            launch,
            basis,
            phases,
            betas,
            scales,
            eta,
            line_impedance,
            reference,
            measure,
        })
    }

    /// The ports diagnostic: per listed mode, its line, its profile at the
    /// mode frequency, β and n_eff over the frequencies and its cutoff.
    pub fn diagnostic(&self, frequencies: &[f64]) -> DiagnosticResult<Array> {
        let mut result = DiagnosticResult::new(PORTS, "Ports", None).array(
            "frequency",
            Array::real("Hz", frequencies.to_vec()),
            &[],
        );
        for mode in &self.modes {
            let line = &self.lines[mode.line];
            let key = format!("{}.{}", mode.terminal.source(), mode.terminal.mode);
            let k0 = |f: f64| 2.0 * std::f64::consts::PI * f / super::medium::C_0;
            let positions = format!("{key}.position");
            // For a mode carrying 1 W per meter of y.
            let (e_unit, h_unit) = ("V/m", "A/m");
            result = result
                .text(
                    &format!("{key}.mode"),
                    format!(
                        "{} mode {} {}",
                        line.name,
                        system_name(mode.system),
                        mode.number
                    ),
                )
                .number(&format!("{key}.cutoff"), mode.cutoff, "Hz")
                .number(
                    &format!("{key}.mode_frequency"),
                    mode.launch.frequency,
                    "Hz",
                )
                .number(&format!("{key}.wave_impedance"), mode.eta, "Ω")
                .array(
                    &positions,
                    Array::real("m", line.positions(mode.system).to_vec()),
                    &[],
                )
                .array(
                    &format!("{key}.e"),
                    Array::real(e_unit, mode.launch.psi.clone()),
                    &[&positions],
                )
                .array(
                    &format!("{key}.h"),
                    Array::real(
                        h_unit,
                        mode.launch
                            .phi
                            .iter()
                            .map(|phi| phi / mode.launch.cosine)
                            .collect(),
                    ),
                    &[&positions],
                )
                .array(
                    &format!("{key}.beta"),
                    Array::real("rad/m", mode.betas.clone()),
                    &["frequency"],
                )
                .array(
                    &format!("{key}.n_eff"),
                    Array::real(
                        "",
                        mode.betas
                            .iter()
                            .zip(frequencies)
                            .map(|(beta, &f)| beta / k0(f))
                            .collect(),
                    ),
                    &["frequency"],
                );
            if let Some(line) = &mode.line_impedance {
                result = result
                    .number(&format!("{key}.line_impedance_at_mode"), line.at_mode, "Ω")
                    .text(
                        &format!("{key}.line_impedance_from"),
                        "voltage and power".to_owned(),
                    )
                    .array(
                        &format!("{key}.line_impedance"),
                        Array::real("Ω", line.spectrum.clone()),
                        &["frequency"],
                    );
            }
        }
        result
    }
}

/// Modes per system the survey lists beyond the highest a port lists.
const SURVEY_EXTRA: usize = 4;

/// The port modes view: per waveguide port of `model`, its line and the
/// first modes of each system at the mode frequency, whatever the port
/// lists, so that the modes to list can be picked.
pub(super) fn survey(
    model: &Model,
    space: &Space,
    settings: &PortSettings,
) -> Result<DiagnosticResult<Array>, String> {
    let dt = space.dt;
    let frequency = settings.mode_frequency;
    let limit = (2.0 / dt).powi(2) * (1.0 - 1e-12);
    let k0 = 2.0 * std::f64::consts::PI * frequency / super::medium::C_0;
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
            ..
        } = &excitation.kind
        else {
            continue;
        };
        let region = match region {
            Some(PortRegion::Span(span)) => Some((
                constant(&span.start, "a port's region")?,
                constant(&span.end, "a port's region")?,
            )),
            Some(PortRegion::Rectangle(_)) => {
                return Err("a 2D port's region is a stretch of its face".into());
            }
            None => None,
        };
        let line = PortLine::new(space, &excitation.name, *face, region, 0.0)?;
        let highest = listed
            .iter()
            .filter_map(|mode| mode_key(*face, mode))
            .map(|(_, number)| number as usize)
            .max()
            .unwrap_or(0);
        let count = highest.max(1) + SURVEY_EXTRA;
        let key = excitation.source().to_string();
        result = result.text(&format!("{key}.name"), excitation.name.clone());
        // Each listed mode's voltage and line impedance, from its path.
        for (index, mode) in listed.iter().enumerate() {
            let (Some(voltage_path), Some((System::TmY, number))) =
                (mode.line().0, mode_key(*face, mode))
            else {
                continue;
            };
            let (start, end) = path_ends(*face, voltage_path)?;
            let what = format!("mode {}'s voltage path", index + 1);
            let (path, _) = line.path(space, start, end, &what)?;
            if let Some(profile) = line.profile(System::TmY, number as usize, frequency, dt) {
                let v = voltage(&path, &profile).abs();
                result = result
                    .number(&format!("{key}.{index}.voltage"), v, "V")
                    .number(&format!("{key}.{index}.line_impedance"), v * v, "Ω");
            }
        }
        for system in [System::TeY, System::TmY] {
            let tag = format!("{key}.{}", system_tag(system));
            let problem = line.problem(system);
            let positions = format!("{tag}.position");
            let points = line.positions(system).len();
            let found = problem.modes(modes::grid_omega2(frequency, dt), count);
            let numbers = format!("{tag}.number");
            let (mut n_eff, mut cutoffs) = (Vec::new(), Vec::new());
            let (mut e, mut h) = (Vec::new(), Vec::new());
            for (k, mode) in found.iter().enumerate() {
                let profile =
                    line.shaped(system, mode, frequency, modes::grid_omega2(frequency, dt));
                n_eff.push(profile.as_ref().map_or(0.0, |p| p.beta / k0));
                cutoffs.push(
                    problem
                        .cutoff(k + 1, limit)
                        .map(|omega2| modes::frequency_of(omega2, dt))
                        .filter(|&f| f > 1e-4 * frequency)
                        .unwrap_or(0.0),
                );
                match profile {
                    Some(profile) => {
                        e.extend(profile.psi.iter().copied());
                        h.extend(profile.phi.iter().map(|phi| phi / profile.cosine));
                    }
                    None => {
                        e.extend(std::iter::repeat_n(0.0, points));
                        h.extend(std::iter::repeat_n(0.0, points));
                    }
                }
            }
            let modes = found.len();
            result = result
                .array(
                    &positions,
                    Array::real("m", line.positions(system).to_vec()),
                    &[],
                )
                .array(
                    &numbers,
                    Array::real("", (1..=modes).map(|n| n as f64).collect()),
                    &[],
                )
                .array(&format!("{tag}.n_eff"), Array::real("", n_eff), &[&numbers])
                .array(
                    &format!("{tag}.cutoff"),
                    Array::real("Hz", cutoffs),
                    &[&numbers],
                )
                .array(
                    &format!("{tag}.e"),
                    Array::new(vec![modes, points], "V/m", ArrayData::Real(e)),
                    &[&numbers, &positions],
                )
                .array(
                    &format!("{tag}.h"),
                    Array::new(vec![modes, points], "A/m", ArrayData::Real(h)),
                    &[&numbers, &positions],
                );
        }
    }
    Ok(result)
}

/// The key of a system in the port diagnostics: as the project names it.
fn system_tag(system: System) -> &'static str {
    match system {
        System::TeY => "te_y",
        System::TmY => "tm_y",
    }
}

pub(super) fn system_name(system: System) -> &'static str {
    match system {
        System::TeY => "TE_y",
        System::TmY => "TM_y",
    }
}

impl PortMode {
    /// The overlaps with the fields: (Σ on E, Σ on H) with the weights of
    /// basis profile `k`, or the launch's for `k` past the basis.
    fn overlaps(&self, fields: &Fields, k: usize) -> (f64, f64) {
        let (psi, phi) = (
            fields.component(self.measure.psi),
            fields.component(self.measure.phi),
        );
        if psi.is_empty() || phi.is_empty() {
            return (0.0, 0.0);
        }
        let (electric, magnetic) = &self.measure.weights[k.min(self.basis.len())];
        let e: f64 = self
            .measure
            .psi_index
            .iter()
            .zip(electric)
            .map(|(&i, w)| w * psi[i])
            .sum();
        let h: f64 = self
            .measure
            .phi_index
            .iter()
            .zip(magnetic)
            .map(|(&[a, b], w)| w * (phi[a] + phi[b]))
            .sum();
        (e, h)
    }

    /// The array values its overlaps read.
    pub fn reads(&self) -> impl Iterator<Item = (Component, usize)> + '_ {
        let measure = &self.measure;
        measure
            .psi_index
            .iter()
            .map(|&index| (measure.psi, index))
            .chain(
                measure
                    .phi_index
                    .iter()
                    .flatten()
                    .map(|&index| (measure.phi, index)),
            )
    }

    /// The outgoing wave now, with the profile at the mode frequency, √W/m.
    pub fn outgoing(&self, fields: &Fields) -> f64 {
        let (e, h) = self.overlaps(fields, usize::MAX);
        0.5 * (e - h)
    }

    /// The overlaps at each basis frequency, into `electric` and
    /// `magnetic`.
    pub fn basis_overlaps(&self, fields: &Fields, electric: &mut [f64], magnetic: &mut [f64]) {
        for k in 0..self.basis.len() {
            let (e, h) = self.overlaps(fields, k);
            electric[k] = e;
            magnetic[k] = h;
        }
    }

    pub fn basis_frequencies(&self) -> Vec<f64> {
        self.basis.iter().map(|profile| profile.frequency).collect()
    }
}

/// A mode being launched: its profile on the line and the 1D wave along
/// the normal.
#[derive(Debug, Clone)]
pub(super) struct PortIncident {
    pub aux: Aux,
    psi: Component,
    phi: Component,
    /// Per tangent p: Ψ's profile, and Φ's on its own row times the
    /// auxiliary grid's impedance.
    e: Vec<f64>,
    h: Vec<f64>,
    line: PortLine,
    /// √W/m per unit of signal.
    pub scale: f64,
    /// The auxiliary grid's phase velocity, m/s.
    pub speed: f64,
}

impl PortIncident {
    /// The launch of `mode`, `scale` √W/m per unit of signal, and its TF/SF
    /// corrections.
    pub fn new(
        space: &Space,
        fields: &Fields,
        ports: &Ports,
        mode: &PortMode,
        scale: f64,
    ) -> (Self, Corrections) {
        let line = ports.lines[mode.line].clone();
        let profile = &mode.launch;
        let dt = space.dt;
        let omega = modes::grid_omega2(profile.frequency, dt).sqrt();
        // Spaced as the grid, the 1D wave has κ for a phase velocity ω̃/κ,
        // unless that outruns one cell per step; then it is spaced wider
        // to keep β.
        let mut delta = line.delta;
        let mut speed = omega / profile.kappa;
        if speed * dt > AUX_COURANT * delta {
            let s = (std::f64::consts::PI * profile.frequency * dt).sin() / AUX_COURANT;
            delta = 2.0 / profile.beta * s.min(1.0).asin();
            speed = AUX_COURANT * delta / dt;
        }
        let (mu, eps) = (MU_0, 1.0 / (MU_0 * speed * speed));
        let eta = (mu / eps).sqrt();
        let aux = Aux::new(
            0.0,
            (MEASURE_CELLS + 1) as f64 * line.delta,
            delta,
            (eps, mu),
            dt,
        );
        let (psi, phi, _) = roles(mode.system, line.normal_z);
        let points = match mode.system {
            System::TeY => &line.te_points,
            System::TmY => &line.tm_points,
        };
        let size = if line.normal_z {
            space.layout.sx
        } else {
            space.layout.sz
        };
        let (mut e, mut h) = (vec![0.0; size], vec![0.0; size]);
        for (k, &p) in points.iter().enumerate() {
            e[p] = profile.psi[k];
            h[p] = profile.phi[k] / profile.cosine * eta;
        }
        // The duplicate node of a periodic line is its first.
        if line.periodic && mode.system == System::TeY {
            let last = if line.normal_z {
                space.x.len()
            } else {
                space.z.len()
            };
            e[last] = e[1];
            h[last] = h[1];
        }
        let corrections = Corrections::across(
            space,
            fields,
            |component, px, pz| line.total(component, px, pz),
            |_, px, pz| line.covers(line.tangent_p(px, pz)),
        );
        (
            Self {
                aux,
                psi,
                phi,
                e,
                h,
                line,
                scale,
                speed,
            },
            corrections,
        )
    }

    /// The incident field at a sample on the scattered side of the line,
    /// which the grid there lacks; 0 elsewhere.
    pub fn scattered(&self, tap: Tap) -> f64 {
        if self.line.total(tap.component, tap.px, tap.pz) {
            0.0
        } else {
            self.at(tap, Part::Real)
        }
    }
}

impl Source for PortIncident {
    fn at(&self, tap: Tap, part: Part) -> f64 {
        if part == Part::Imaginary {
            return 0.0;
        }
        let electric = if tap.component == self.psi {
            true
        } else if tap.component == self.phi {
            false
        } else {
            return 0.0;
        };
        let p = self.line.tangent_p(tap.px, tap.pz);
        let profile = if electric { &self.e } else { &self.h };
        let Some(&value) = profile.get(p) else {
            return 0.0;
        };
        if value == 0.0 {
            return 0.0;
        }
        let position = if self.line.normal_z { tap.z } else { tap.x };
        let distance = self.line.side * (position - self.line.face_position);
        self.scale * value * self.aux.value(distance, electric)
    }
}

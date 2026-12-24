//! The 1D frequency-domain solver: finite differences on the same grid as
//! the 1D FDTD, one tridiagonal system per frequency. E sits on the nodes
//! and H on the cells; with phasors of e^(jωt),
//!
//! ```text
//! H_j = −(E_{j+1} − E_j) / (jω μ_j h_j)
//! H_j − H_{j−1} = −jω (ε_{j−1} h_{j−1} + ε_j h_j)/2 · E_j
//! ```
//!
//! where ε and μ are complex: dispersion terms at ω, and conductivities as
//! σ/(jω). An open face is transparent to the grid's own waves: a ghost
//! cell continues the face's cell, and the field there is the incident wave
//! plus the outgoing one, each with the grid's discrete wavenumber, so the
//! face reflects nothing whatever the cell size.

use super::{
    Driver, MESHER, Polarization, Problem, Rectilinear1d, diagnose, mesh_settings,
    sampling::{Along, FdtdMesh},
};
use crate::{
    data::{
        capability::{Capabilities, ExcitationType, OutputType, SignalType, SolverInfo},
        domain::{Boundary, Dimension},
        setting::SettingSpec,
    },
    jobs::{
        Phase, Progress,
        results::{Array, Complex, Results},
        solver::{Mesher, RunContext, Solver, SolverError, SolverInput},
    },
    recording::{Fields, Frame, Loss, Plan},
};
use std::{collections::HashMap, f64::consts::PI, sync::Arc};

const EPSILON_0: f64 = 8.854_187_812_8e-12;
const MU_0: f64 = 1.256_637_062_12e-6;

pub struct Fdfd1d;

impl Solver for Fdfd1d {
    fn info(&self) -> SolverInfo {
        use ExcitationType::*;
        use OutputType::*;
        use SignalType::*;

        SolverInfo {
            id: "fdfd_1d".into(),
            name: "1D FDFD".into(),
            version: env!("APP_VERSION").into(),
            description: "Finite differences in the frequency domain on the 1D FDTD's grid: one \
                tridiagonal system per frequency, each cell with its exact stencil, so layered \
                structures come out exactly at any cell size, dispersion included. Linear, \
                time-invariant structures only."
                .into(),
            capabilities: Capabilities {
                dimensions: vec![Dimension::One],
                time_varying_materials: false,
                space_varying_materials: false,
                booleans: false,
                sheets: false,
                wires: false,
                meshes: false,
                dispersion: true,
                loss_tangent: true,
                anisotropic_materials: false,
                lossy_metal: false,
                ferrites: false,
                nonlinear_materials: false,
                dispersion_tables: true,
                touchstone_blocks: false,
                multiport_blocks: false,
                circuits: false,
                output_bands: false,
                conversion: false,
                lumped_elements: false,
                diodes: false,
                simultaneous: false,
                mesh_rules: false,
                fixed_mesh: false,
                boundaries: vec![Boundary::Electric, Boundary::Magnetic, Boundary::Open],
                shapes: vec![crate::data::object::ShapeKind::Box],
                excitations: vec![PlaneWave, WaveguidePort],
                signals: vec![
                    Gaussian,
                    ModulatedGaussian,
                    GaussianPulse,
                    Ricker,
                    ToneBurst,
                    Sine,
                    Expression,
                ],
                outputs: vec![
                    FieldProbe,
                    FieldMonitorFrequency,
                    SParameters,
                    EnergyBalance,
                ],
            },
            settings: settings(),
            diagnostics: diagnose::specs()
                .into_iter()
                .filter(|spec| spec.id == diagnose::MESH)
                .collect(),
            mesher: Some(MESHER.into()),
            gpu: crate::data::capability::GpuUse::None,
            // It runs on one thread.
            cores: crate::data::capability::CoreUse::One,
        }
    }

    fn mesher(&self) -> Option<Arc<dyn Mesher>> {
        Some(Arc::new(Rectilinear1d))
    }

    fn run(
        &self,
        input: &SolverInput,
        context: &mut RunContext,
    ) -> Result<Results<Array>, SolverError> {
        let failed = SolverError::Failed;
        context.report(Progress::new(Phase::Meshing));
        let problem = Problem::new(input).map_err(failed)?;
        let mut results = Results::default();
        if input.wants(diagnose::MESH) {
            results
                .diagnostics
                .push(diagnose::mesh(&problem.grid, problem.max_frequency));
        }
        let mut mesh = FdtdMesh::new(
            &problem.grid,
            [&problem.materials, &problem.materials],
            &problem.ports,
            &problem.elements,
            1,
        );
        let plan = Plan::new(input, &mut mesh, problem.frequencies.clone()).map_err(failed)?;
        let cells = Cells::new(&problem).map_err(failed)?;
        let frequencies = plan.solve_frequencies();
        let selected = input.setup.setup.excitations().unwrap_or_default();
        let terminals = problem.model.terminals(selected);
        let mut columns = HashMap::new();
        for (index, &terminal) in terminals.iter().enumerate() {
            let alone = problem.alone(terminal).map_err(failed)?;
            let driver = Driver::new(input, &problem, &alone.drives[0]).map_err(failed)?;
            let Some(plane) = &driver.source.plane else {
                return Err(failed(format!(
                    "'{}' does not enter as a wave through a face",
                    driver.name
                )));
            };
            let wave = Wave {
                node: driver.source.node,
                amplitude: driver.source.amplitude * driver.factor,
                delay: driver.delay,
                from_low: plane.direction > 0.0,
                polarization: driver.source.polarization,
            };
            let mut run = plan.frequency_run(terminal, driver.source.incident());
            for (k, &frequency) in frequencies.iter().enumerate() {
                context.check()?;
                context.report(Progress {
                    fraction: Some(
                        (index * frequencies.len() + k) as f64 / total(&terminals, &frequencies),
                    ),
                    terminal: Some(terminal),
                    message: format!("{frequency:.4e} Hz"),
                    ..Progress::new(Phase::Solving)
                });
                let fields = cells.solve(&problem, &wave, frequency).map_err(failed)?;
                run.at(
                    frequency,
                    &View {
                        mesh: &mesh,
                        cells: &cells,
                        problem: &problem,
                        wave: &wave,
                        fields: &fields,
                    },
                );
            }
            let run = run.finish();
            results.outputs.extend(run.outputs);
            results.diagnostics.extend(run.diagnostics);
            if let Some((terminal, column)) = run.column {
                columns.insert(terminal, column);
            }
        }
        context.report(Progress::new(Phase::PostProcessing));
        results
            .outputs
            .extend(plan.finish(&columns).map_err(failed)?);
        Ok(results)
    }
}

fn total(terminals: &[crate::data::excitation::Terminal], frequencies: &[f64]) -> f64 {
    (terminals.len() * frequencies.len()).max(1) as f64
}

/// The mesh's settings and the frequency points.
fn settings() -> Vec<SettingSpec> {
    let mut settings = mesh_settings();
    settings.push(
        SettingSpec::integer("frequency_points", "Frequency points", 1001)
            .min(1.0, true)
            .max(1_000_000.0, true)
            .grouped("Results")
            .described(
                "Frequencies of probe spectra and S-parameters, spread evenly over the \
                 project's frequencies of interest; one system is solved at each.",
            ),
    );
    settings
}

/// A run's incident wave.
struct Wave {
    /// The face node it enters at.
    node: usize,
    /// Its peak E there, V/m.
    amplitude: f64,
    /// s.
    delay: f64,
    /// It enters at the low face, along +z; otherwise at the high one.
    from_low: bool,
    polarization: Polarization,
}

impl Wave {
    /// Its phasor at the entry node at `frequency`.
    fn at(&self, frequency: f64) -> Complex {
        Complex::cis(-2.0 * PI * frequency * self.delay) * self.amplitude
    }
}

/// A cell's constant material, in SI.
struct Cell {
    eps: f64,
    electric: Vec<super::medium::Term>,
    sigma: f64,
    mu: f64,
    magnetic: Vec<super::medium::Term>,
    sigma_m: f64,
}

impl Cell {
    /// ε including dispersion, without conduction, F/m.
    fn permittivity(&self, w: f64) -> Complex {
        self.electric
            .iter()
            .fold(Complex::new(self.eps, 0.0), |sum, term| {
                sum + term.chi(w) * EPSILON_0
            })
    }

    /// ε with conduction as σ/(jω), F/m.
    fn complex_permittivity(&self, w: f64) -> Complex {
        self.permittivity(w) + Complex::new(0.0, -self.sigma / w)
    }

    fn permeability(&self, w: f64) -> Complex {
        self.magnetic
            .iter()
            .fold(Complex::new(self.mu, 0.0), |sum, term| {
                sum + term.chi(w) * MU_0
            })
    }

    fn complex_permeability(&self, w: f64) -> Complex {
        self.permeability(w) + Complex::new(0.0, -self.sigma_m / w)
    }
}

/// Every cell's material.
struct Cells {
    cells: Vec<Cell>,
}

/// The phasors of one solve: E at every node, H at every cell, zero outside
/// the domain.
struct Solved {
    e: Vec<Complex>,
    h: Vec<Complex>,
    w: f64,
}

impl Cells {
    fn new(problem: &Problem) -> Result<Self, String> {
        let grid = &problem.grid;
        let cells = grid
            .cells
            .iter()
            .map(|medium| {
                let material = &problem.materials.list[medium.material];
                let value = |property: &super::medium::Property| property.value(None, 0);
                Cell {
                    eps: EPSILON_0 * value(&material.eps_r),
                    electric: material.electric.iter().map(|t| t.at(None, 0)).collect(),
                    sigma: value(&material.sigma),
                    mu: MU_0 * value(&material.mu_r),
                    magnetic: material.magnetic.iter().map(|t| t.at(None, 0)).collect(),
                    sigma_m: value(&material.sigma_m),
                }
            })
            .collect();
        Ok(Self { cells })
    }

    /// The fields of `wave` at `frequency`.
    fn solve(&self, problem: &Problem, wave: &Wave, frequency: f64) -> Result<Solved, String> {
        if frequency <= 0.0 {
            // The stencils divide by ω: every value would be NaN.
            return Err(
                "the 1D FDFD cannot solve at 0 Hz; start the frequencies of interest above 0"
                    .into(),
            );
        }
        let grid = &problem.grid;
        let w = 2.0 * PI * frequency;
        let (first, last) = (grid.first, grid.last);
        let n = last - first + 1;
        let open_low = grid.first > 0;
        let open_high = grid.last + 1 < grid.nodes();
        let stencils: Vec<Exact> = (first..last)
            .map(|j| Exact::new(&self.cells[j], w, grid.h[j]))
            .collect();
        let (mut lower, mut diagonal, mut upper, mut rhs) = (
            vec![Complex::ZERO; n],
            vec![Complex::ZERO; n],
            vec![Complex::ZERO; n],
            vec![Complex::ZERO; n],
        );
        for r in 0..n {
            let i = first + r;
            if grid.node_pec[i] {
                diagonal[r] = one();
                continue;
            }
            let left = (r > 0).then(|| r - 1);
            let right = (r + 1 < n).then_some(r);
            if let Some(j) = left {
                lower[r] = stencils[j].coupling;
                diagonal[r] = diagonal[r] - stencils[j].own;
            }
            if let Some(j) = right {
                upper[r] = stencils[j].coupling;
                diagonal[r] = diagonal[r] - stencils[j].own;
            }
            let (face, open, boundary_cell, incoming) = match (left, right) {
                (None, _) => (true, open_low, 0, wave.from_low && wave.node == i),
                (_, None) => (true, open_high, n - 2, !wave.from_low && wave.node == i),
                _ => (false, false, 0, false),
            };
            if !face {
                continue;
            }
            let end = if left.is_none() { grid.low } else { grid.high };
            if !open && end == super::grid::End::Electric {
                (lower[r], diagonal[r], upper[r]) = (Complex::ZERO, one(), Complex::ZERO);
                continue;
            }
            if !open {
                // A magnetic wall: H = 0 beyond the face.
                continue;
            }
            // A ghost cell continues the face's, and the ghost node's E is
            // the incident wave there plus the outgoing one: with z the
            // factor a wave gains per cell, E_ghost = z E + A (1/z − z).
            let ghost = &stencils[boundary_cell];
            let z = ghost.step;
            diagonal[r] = diagonal[r] - ghost.own + ghost.coupling * z;
            if incoming {
                let amplitude = wave.at(frequency);
                rhs[r] = rhs[r] - ghost.coupling * amplitude * (one() / z - z);
            }
        }
        let e_domain = thomas(&lower, &diagonal, &upper, &rhs).ok_or_else(|| {
            format!("the system at {frequency:.4e} Hz is singular: a lossless resonance")
        })?;
        let mut e = vec![Complex::ZERO; grid.nodes()];
        e[first..=last].copy_from_slice(&e_domain);
        let mut h = vec![Complex::ZERO; grid.h.len()];
        for (k, j) in (first..last).enumerate() {
            h[j] = Complex::ZERO - stencils[k].center * (e[j + 1] - e[j]);
        }
        Ok(Solved { e, h, w })
    }
}

fn one() -> Complex {
    Complex::new(1.0, 0.0)
}

fn sqrt(z: Complex) -> Complex {
    let (r, theta) = (z.abs(), z.arg());
    Complex::cis(theta / 2.0) * r.sqrt()
}

fn sin(z: Complex) -> Complex {
    Complex::new(z.re.sin() * z.im.cosh(), z.re.cos() * z.im.sinh())
}

fn cos(z: Complex) -> Complex {
    Complex::new(z.re.cos() * z.im.cosh(), -z.re.sin() * z.im.sinh())
}

/// A homogeneous cell's exact relation between the fields at its two nodes.
/// With E = E_j cos(kζ) + C sin(kζ) across it, H at a node or at its center
/// follows from E at both nodes, so continuity of H at every node gives
///
/// ```text
/// α_{i−1} E_{i−1} − (α_{i−1} cos k_{i−1}h_{i−1} + α_i cos k_i h_i) E_i + α_i E_{i+1} = 0
/// ```
///
/// with α = k/(jωμ sin kh): layered media come out exactly, whatever the
/// cell size, where the usual second-order stencil lags by (kh)²/24 per
/// cell.
struct Exact {
    /// α, the coupling of the cell's two nodes.
    coupling: Complex,
    /// α cos kh, its part of each node's own coefficient.
    own: Complex,
    /// k/(jωμ · 2 sin(kh/2)): H at the center is −this × (E_{j+1} − E_j).
    center: Complex,
    /// e^(−jkh), with Im k ≤ 0: what a wave gains crossing it.
    step: Complex,
}

impl Exact {
    fn new(cell: &Cell, w: f64, h: f64) -> Self {
        let (eps, mu) = (cell.complex_permittivity(w), cell.complex_permeability(w));
        let mut k = sqrt(eps * mu) * w;
        if k.im > 0.0 || (k.im == 0.0 && k.re < 0.0) {
            k = Complex::ZERO - k;
        }
        let kh = k * h;
        let jwmu = Complex::new(0.0, w) * mu;
        let coupling = k / (jwmu * sin(kh));
        Self {
            coupling,
            own: coupling * cos(kh),
            center: k / (jwmu * sin(kh * 0.5) * 2.0),
            step: (Complex::new(0.0, -1.0) * kh).exp(),
        }
    }
}

/// Solves the tridiagonal system without pivoting; `None` when a pivot
/// vanishes or is not a number.
fn thomas(
    lower: &[Complex],
    diagonal: &[Complex],
    upper: &[Complex],
    rhs: &[Complex],
) -> Option<Vec<Complex>> {
    let n = diagonal.len();
    let scale = diagonal.iter().map(|d| d.abs()).fold(0.0, f64::max);
    let (mut c, mut d) = (vec![Complex::ZERO; n], vec![Complex::ZERO; n]);
    for i in 0..n {
        let pivot = if i == 0 {
            diagonal[0]
        } else {
            diagonal[i] - lower[i] * c[i - 1]
        };
        if !pivot.abs().is_finite() || pivot.abs() <= 1e-14 * scale {
            return None;
        }
        c[i] = upper[i] / pivot;
        d[i] = if i == 0 {
            rhs[0] / pivot
        } else {
            (rhs[i] - lower[i] * d[i - 1]) / pivot
        };
    }
    let mut x = d;
    for i in (0..n.saturating_sub(1)).rev() {
        x[i] = x[i] - c[i] * x[i + 1];
    }
    Some(x)
}

/// One solve's fields as the recording reads them.
struct View<'a> {
    mesh: &'a FdtdMesh<'a>,
    cells: &'a Cells,
    problem: &'a Problem<'a>,
    wave: &'a Wave,
    fields: &'a Solved,
}

impl View<'_> {
    /// The average over the cells beside node `i`, weighted by length.
    fn node_average(&self, i: usize, value: impl Fn(&Cell) -> Complex) -> Complex {
        let grid = &self.problem.grid;
        let (mut sum, mut length) = (Complex::ZERO, 0.0);
        for j in [i.wrapping_sub(1), i] {
            if j >= grid.first && j < grid.last {
                sum += value(&self.cells.cells[j]) * grid.h[j];
                length += grid.h[j];
            }
        }
        if length > 0.0 {
            sum * (1.0 / length)
        } else {
            Complex::ZERO
        }
    }

    fn node_sigma(&self, i: usize) -> f64 {
        self.node_average(i, |cell| Complex::new(cell.sigma, 0.0))
            .re
    }

    /// ε₀χ E at node `i`: the dispersive polarization.
    fn polarization(&self, i: usize) -> Complex {
        let w = self.fields.w;
        self.node_average(i, |cell| cell.permittivity(w) - Complex::new(cell.eps, 0.0))
            * self.fields.e[i]
    }

    fn magnetization(&self, j: usize) -> Complex {
        let w = self.fields.w;
        let cell = &self.cells.cells[j];
        (cell.permeability(w) - Complex::new(cell.mu, 0.0)) * self.fields.h[j]
    }
}

/// `value` at the stencil, for complex node or cell values.
fn stencil(stencil: super::sampling::Stencil, value: impl Fn(usize) -> Complex) -> Complex {
    use super::sampling::Stencil::*;
    match stencil {
        Zero => Complex::ZERO,
        One(i) => value(i),
        Two(a, wa, b, wb) => value(a) * wa + value(b) * wb,
    }
}

impl Fields<Complex> for View<'_> {
    fn sample(&self, tap: usize, frame: &mut Frame<Complex>) {
        let Polarization { cos, sin } = self.wave.polarization;
        let w = self.fields.w;
        let (e, h) = (&self.fields.e, &self.fields.h);
        let zero = Complex::ZERO;
        let electric = |value: Complex| [value * cos, value * sin, zero];
        let magnetic = |value: Complex| [value * -sin, value * cos, zero];
        for (index, point) in self.mesh.taps[tap].iter().enumerate() {
            frame.e[index] = electric(stencil(point.e, |i| e[i]));
            frame.h[index] = magnetic(stencil(point.h, |j| h[j]));
            frame.d[index] = electric(stencil(point.e, |i| {
                self.node_average(i, |cell| cell.permittivity(w)) * e[i]
            }));
            frame.p[index] = electric(stencil(point.e, |i| self.polarization(i)));
            frame.b[index] = magnetic(stencil(point.h, |j| {
                self.cells.cells[j].permeability(w) * h[j]
            }));
            frame.m[index] = magnetic(stencil(point.h, |j| self.magnetization(j)));
            frame.sigma[index] = point.e.with(|i| self.node_sigma(i));
            frame.sigma_m[index] = point.h.with(|j| self.cells.cells[j].sigma_m);
        }
    }

    fn waves(&self, outgoing: &mut [Complex]) {
        let entering = self.wave.at(self.fields.w / (2.0 * PI));
        for (wave, exit) in outgoing.iter_mut().zip(&self.mesh.exits) {
            let along = match exit.along {
                Along::Polarization(polarization) => polarization.along(self.wave.polarization),
                Along::Axis(0) => 1.0,
                Along::Axis(_) => 0.0,
            };
            let own = if exit.node == self.wave.node {
                entering
            } else {
                Complex::ZERO
            };
            *wave = (self.fields.e[exit.node] - own) * (along / exit.eta.sqrt());
        }
    }

    fn losses(&self, losses: &mut [Loss<Complex>]) {
        let (e, h) = (&self.fields.e, &self.fields.h);
        for (loss, &(_, point)) in losses.iter_mut().zip(&self.mesh.lossy) {
            *loss = match point {
                super::sampling::LossPoint::Node(i) => Loss {
                    field: e[i],
                    current: e[i] * self.node_sigma(i),
                    polarization: self.polarization(i),
                },
                super::sampling::LossPoint::Cell(j) => Loss {
                    field: h[j],
                    current: h[j] * self.cells.cells[j].sigma_m,
                    polarization: self.magnetization(j),
                },
                super::sampling::LossPoint::Element(_) => Loss {
                    field: Complex::ZERO,
                    current: Complex::ZERO,
                    polarization: Complex::ZERO,
                },
            };
        }
    }
}

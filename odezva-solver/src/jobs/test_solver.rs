//! A solver without physics, for testing everything around solvers.
//!
//! Its field is the excitation's signal traveling along +z at c from the
//! domain's start, unchanged by materials and boundaries; ports receive
//! nothing. It records through [`crate::recording`] like real solvers, so
//! results have the right shapes and units. It reports progress and can be
//! slowed down to test cancellation.

use crate::{
    data::{
        capability::{
            Capabilities, DiagnosticSpec, ExcitationType, OutputType, SignalType, SolverInfo,
        },
        domain::{Boundary, Dimension},
        excitation::ExcitationKind,
        field::Quantity,
        geometry::Axis,
        object::ShapeKind,
        setting::SettingSpec,
    },
    jobs::{
        Phase, Progress,
        results::{Array, Complex, DiagnosticResult, Grid, Results},
        solver::{RunContext, Solver, SolverError, SolverInput},
    },
    recording::{
        Drive, Exit, ExitKind, Fields, Frame, Incident, Loss, Lossy, Mesh, Placement, Plan,
        ReferencePlane, Times, spectral::linspace,
    },
    waveform::Waveform,
};
use std::{cell::RefCell, collections::HashMap, f64::consts::PI, time::Duration};

/// Points along the domain in field monitors.
const POINTS: usize = 51;
/// The wave impedance of vacuum, Ω.
const VACUUM_IMPEDANCE: f64 = 376.730_313_668;
/// The speed of light, m/s.
const C_0: f64 = 299_792_458.0;
/// A time-domain run takes at least this many steps.
const SAMPLES: usize = 200;
/// And at most this many.
const MAX_STEPS: usize = 100_000;

/// Whether the test solver acts as a time-domain solver (probes give time
/// signals) or a frequency-domain one (probes give spectra).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestKind {
    TimeDomain,
    FrequencyDomain,
}

impl TestKind {
    pub const ALL: [TestKind; 2] = [TestKind::TimeDomain, TestKind::FrequencyDomain];

    /// What a solver of this kind typically supports.
    pub fn capabilities(self) -> Capabilities {
        use ExcitationType::*;
        use OutputType::*;
        use SignalType::*;

        let boundaries = vec![
            Boundary::Electric,
            Boundary::Magnetic,
            Boundary::Open,
            Boundary::Periodic,
        ];
        match self {
            TestKind::TimeDomain => Capabilities {
                dimensions: vec![Dimension::One],
                time_varying_materials: true,
                space_varying_materials: true,
                booleans: false,
                sheets: false,
                wires: false,
                meshes: false,
                dispersion: true,
                loss_tangent: true,
                anisotropic_materials: true,
                lossy_metal: true,
                ferrites: false,
                nonlinear_materials: true,
                dispersion_tables: true,
                touchstone_blocks: true,
                multiport_blocks: false,
                circuits: true,
                output_bands: false,
                conversion: false,
                lumped_elements: false,
                diodes: false,
                simultaneous: false,
                mesh_rules: false,
                fixed_mesh: false,
                boundaries,
                shapes: vec![ShapeKind::Box],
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
                    FieldMonitorTimes,
                    SParameters,
                    EnergyBalance,
                ],
            },
            // At fixed frequencies nothing may change in time, and signals
            // matter only through their band.
            TestKind::FrequencyDomain => Capabilities {
                dimensions: vec![Dimension::One],
                time_varying_materials: false,
                space_varying_materials: true,
                booleans: false,
                sheets: false,
                wires: false,
                meshes: false,
                dispersion: true,
                loss_tangent: true,
                anisotropic_materials: true,
                lossy_metal: true,
                ferrites: false,
                nonlinear_materials: true,
                dispersion_tables: true,
                touchstone_blocks: true,
                multiport_blocks: false,
                circuits: true,
                output_bands: false,
                conversion: false,
                lumped_elements: false,
                diodes: false,
                simultaneous: false,
                mesh_rules: false,
                fixed_mesh: false,
                boundaries,
                shapes: vec![ShapeKind::Box],
                excitations: vec![PlaneWave, WaveguidePort],
                signals: vec![
                    Gaussian,
                    ModulatedGaussian,
                    GaussianPulse,
                    Ricker,
                    ToneBurst,
                    Sine,
                ],
                outputs: vec![
                    FieldProbe,
                    FieldMonitorFrequency,
                    SParameters,
                    EnergyBalance,
                ],
            },
        }
    }

    /// The key of the setting that counts frequencies.
    fn points_key(self) -> &'static str {
        match self {
            TestKind::TimeDomain => "frequency_points",
            TestKind::FrequencyDomain => "points",
        }
    }

    fn settings(self) -> Vec<SettingSpec> {
        let points = match self {
            TestKind::TimeDomain => {
                SettingSpec::integer("frequency_points", "Frequency points", 1001)
            }
            TestKind::FrequencyDomain => SettingSpec::integer("points", "Frequency points", 101),
        };
        vec![
            SettingSpec::number(
                "cells_per_wavelength",
                "Cells per wavelength",
                Quantity::Dimensionless,
                20.0,
            )
            .min(0.0, false)
            .grouped("Mesh")
            .described("Ignored: the test solver does not mesh."),
            points.min(1.0, true).grouped("Results"),
        ]
    }
}

pub struct TestSolver {
    kind: TestKind,
    /// Steps per excitation, each followed by `step_delay`.
    steps: usize,
    step_delay: Duration,
    capabilities: Capabilities,
}

impl TestSolver {
    pub fn new(kind: TestKind) -> Self {
        Self {
            kind,
            steps: 10,
            step_delay: Duration::ZERO,
            capabilities: kind.capabilities(),
        }
    }

    /// Sleeps `delay` per step, so a run takes `10 × delay` per excitation.
    pub fn with_step_delay(mut self, delay: Duration) -> Self {
        self.step_delay = delay;
        self
    }

    /// Supports only `capabilities`, rather than everything of its kind.
    pub fn with_capabilities(mut self, capabilities: Capabilities) -> Self {
        self.capabilities = capabilities;
        self
    }
}

impl Solver for TestSolver {
    fn info(&self) -> SolverInfo {
        let (id, name) = match self.kind {
            TestKind::TimeDomain => ("test_time_domain", "Test solver (time domain)"),
            TestKind::FrequencyDomain => {
                ("test_frequency_domain", "Test solver (frequency domain)")
            }
        };
        SolverInfo {
            id: id.into(),
            name: name.into(),
            version: env!("APP_VERSION").into(),
            description: "No physics: results of the right shapes and units, for testing \
                everything around solvers."
                .into(),
            capabilities: self.capabilities.clone(),
            settings: self.kind.settings(),
            diagnostics: vec![DiagnosticSpec::new(
                "steps",
                "Steps",
                true,
                "small",
                "Each step of a run and how far along it was.",
            )],
            mesher: None,
            gpu: crate::data::capability::GpuUse::None,
            // It runs on one thread.
            cores: crate::data::capability::CoreUse::One,
        }
    }

    fn run(
        &self,
        input: &SolverInput,
        context: &mut RunContext,
    ) -> Result<Results<Array>, SolverError> {
        let failed = SolverError::Failed;
        let model = input.model;
        let value = |value: &crate::expressions::engine::ExpressionValue| {
            value.constant().unwrap_or_default()
        };
        let band = (
            value(&model.frequencies_of_interest.start),
            value(&model.frequencies_of_interest.end),
        );
        let extent = model
            .domain
            .extent
            .clone()
            .and_then(|extent| extent.along(Axis::Z))
            .map_or((0.0, 1.0), |extent| (extent.start, extent.end));
        let excitations = input.setup.setup.excitations().unwrap_or_default();

        context.report(Progress::new(Phase::Meshing));
        let mut mesh = TestMesh::new(input, extent);
        let frequencies = linspace(
            band.0,
            band.1,
            input.settings.integer(self.kind.points_key()) as usize,
        );
        let plan = Plan::new(input, &mut mesh, frequencies).map_err(failed)?;
        let incident = Incident::Wave {
            amplitude: 1.0,
            eta: VACUUM_IMPEDANCE,
        };
        let mut results = Results::default();
        let mut columns = HashMap::new();
        for terminal in model.terminals(excitations) {
            let excitation = model
                .excitation(terminal)
                .ok_or_else(|| failed("the excitation is not in the model".into()))?;
            let waveform =
                Waveform::of_model(input.project, model, excitation.signal).map_err(failed)?;
            let mut progress = |done: usize| -> Result<(), SolverError> {
                context.check()?;
                context.report(Progress {
                    phase: Phase::Solving,
                    fraction: Some(done as f64 / self.steps as f64),
                    terminal: Some(terminal),
                    message: format!("step {done} of {}", self.steps),
                });
                std::thread::sleep(self.step_delay);
                Ok(())
            };
            let run = match self.kind {
                TestKind::TimeDomain => {
                    let dt = 1.0 / (20.0 * band.1.max(1.0));
                    let end = (waveform.end() + (extent.1 - extent.0) / C_0)
                        .max(plan_end(input))
                        .max(SAMPLES as f64 * dt);
                    let count = ((end / dt).ceil() as usize).min(MAX_STEPS);
                    let drive = Drive { terminal, incident };
                    let mut run = plan.time_run(Some(terminal), &[drive], dt);
                    let mut view = TimeView {
                        mesh: &mesh,
                        waveform: RefCell::new(waveform),
                        start: extent.0,
                        times: Times { e: 0.0, h: 0.0 },
                    };
                    let mut done = 0;
                    for n in 0..=count {
                        while done < self.steps && n >= done * count / self.steps {
                            progress(done)?;
                            done += 1;
                        }
                        let time = n as f64 * dt;
                        view.times = Times {
                            e: time,
                            h: time - dt / 2.0,
                        };
                        let signal = view.signal(time);
                        run.step(&view, view.times, signal, &[signal]);
                    }
                    run.finish(0.0, 0.0, 0.0)
                }
                TestKind::FrequencyDomain => {
                    let mut run = plan.frequency_run(terminal, incident);
                    let solve = plan.solve_frequencies();
                    let mut done = 0;
                    for (index, &frequency) in solve.iter().enumerate() {
                        while done < self.steps && index >= done * solve.len() / self.steps {
                            progress(done)?;
                            done += 1;
                        }
                        run.at(
                            frequency,
                            &PhasorView {
                                mesh: &mesh,
                                start: extent.0,
                                k: 2.0 * PI * frequency / C_0,
                            },
                        );
                    }
                    run.finish()
                }
            };
            if input.wants("steps") {
                let count = self.steps as f64;
                let steps: Vec<f64> = (0..self.steps).map(|step| step as f64).collect();
                let fractions = steps.iter().map(|step| step / count).collect();
                results.diagnostics.push(
                    DiagnosticResult::new("steps", "Steps", Some(terminal))
                        .number("steps", count, "")
                        .text("solver", "test")
                        .array("step", Array::real("", steps), &[])
                        .array("fraction", Array::real("", fractions), &["step"]),
                );
            }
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

/// The latest end of a time monitor, s.
fn plan_end(input: &SolverInput) -> f64 {
    input
        .model
        .outputs
        .iter()
        .filter_map(|output| match &output.kind {
            crate::data::output::OutputKind::FieldMonitor {
                at: crate::data::output::Sampling::Times { end: Some(end), .. },
                ..
            } => end.constant(),
            _ => None,
        })
        .fold(0.0, f64::max)
}

/// Points along z: each tap's positions, and the ports.
struct TestMesh {
    extent: (f64, f64),
    taps: Vec<Vec<f64>>,
    exits: Vec<Exit>,
}

impl TestMesh {
    fn new(input: &SolverInput, extent: (f64, f64)) -> Self {
        let mut exits = Vec::new();
        for excitation in &input.model.excitations {
            if let ExcitationKind::WaveguidePort {
                reference_impedance,
                reference_plane,
                ..
            } = &excitation.kind
            {
                for mode in 0..excitation.kind.terminal_count() {
                    exits.push(Exit {
                        kind: ExitKind::Port {
                            terminal: excitation.terminal(mode),
                            // No media here: a port's own impedance is
                            // vacuum's.
                            reference_impedance: reference_impedance
                                .as_ref()
                                .and_then(|value| value.constant())
                                .unwrap_or(VACUUM_IMPEDANCE),
                            reference: ReferencePlane::Delay(
                                reference_plane
                                    .as_ref()
                                    .and_then(|value| value.constant())
                                    .unwrap_or_default()
                                    / C_0,
                            ),
                        },
                        eta: VACUUM_IMPEDANCE,
                        basis: Vec::new(),
                        phased: None,
                        scales: Vec::new(),
                        cutoff: 0.0,
                        line: None,
                    });
                }
            }
        }
        Self {
            extent,
            taps: Vec::new(),
            exits,
        }
    }
}

impl Mesh for TestMesh {
    /// POINTS along a region or the whole domain.
    fn tap(&mut self, placement: &Placement) -> Result<Grid<Array>, String> {
        let positions = match placement {
            Placement::Point(point) => vec![point.z.unwrap_or_default()],
            Placement::Region(region) => {
                let (start, end) = region
                    .as_ref()
                    .and_then(|region| Some((region.min.z?, region.max.z?)))
                    .unwrap_or(self.extent);
                linspace(start, end, POINTS)
            }
            Placement::Surface(_) => return Err("the test solver records no surfaces".into()),
        };
        self.taps.push(positions.clone());
        Ok(Grid::z(Array::real("m", positions)))
    }

    fn exits(&self) -> Vec<Exit> {
        self.exits.clone()
    }

    fn lossy(&mut self) -> Vec<Lossy> {
        Vec::new()
    }
}

/// The traveling signal at one step.
struct TimeView<'a> {
    mesh: &'a TestMesh,
    waveform: RefCell<Waveform>,
    start: f64,
    times: Times,
}

impl TimeView<'_> {
    fn signal(&self, time: f64) -> f64 {
        self.waveform.borrow_mut().value(time).unwrap_or_default()
    }
}

impl Fields<f64> for TimeView<'_> {
    fn sample(&self, tap: usize, frame: &mut Frame<f64>) {
        for (index, &z) in self.mesh.taps[tap].iter().enumerate() {
            let delay = (z - self.start) / C_0;
            let e = self.signal(self.times.e - delay);
            let h = self.signal(self.times.h - delay) / VACUUM_IMPEDANCE;
            frame.e[index] = [e, 0.0, 0.0];
            frame.h[index] = [0.0, h, 0.0];
            frame.sigma[index] = 0.0;
        }
    }

    fn waves(&self, outgoing: &mut [f64]) {
        outgoing.fill(0.0);
    }

    fn losses(&self, _: &mut [Loss<f64>]) {}
}

/// The traveling wave's phasors at one frequency.
struct PhasorView<'a> {
    mesh: &'a TestMesh,
    start: f64,
    /// The wavenumber, rad/m.
    k: f64,
}

impl Fields<Complex> for PhasorView<'_> {
    fn sample(&self, tap: usize, frame: &mut Frame<Complex>) {
        let zero = Complex::ZERO;
        for (index, &z) in self.mesh.taps[tap].iter().enumerate() {
            let e = Complex::cis(-self.k * (z - self.start));
            frame.e[index] = [e, zero, zero];
            frame.h[index] = [zero, e * (1.0 / VACUUM_IMPEDANCE), zero];
            frame.sigma[index] = 0.0;
        }
    }

    fn waves(&self, outgoing: &mut [Complex]) {
        outgoing.fill(Complex::ZERO);
    }

    fn losses(&self, _: &mut [Loss<Complex>]) {}
}

//! A solver without physics, for testing everything around solvers.
//!
//! It produces results of the right shapes and units: a Gaussian pulse at
//! every probe, zero fields in monitors and zero S-parameters. It reports
//! progress and can be slowed down to test cancellation.

use crate::{
    data::{
        capability::{
            Capabilities, DiagnosticSpec, ExcitationType, OutputType, SignalType, SolverInfo,
        },
        domain::{Boundary, Dimension},
        excitation::ExcitationKind,
        field::Quantity,
        geometry::{Axis, Point, Region},
        model::ModelOutput,
        output::{OutputKind, ProbeField, Sampling},
        setting::{SettingSpec, Settings},
    },
    expressions::engine::ExpressionValue,
    jobs::{
        Phase, Progress,
        results::{
            Array, ArrayData, Complex, DiagnosticResult, FieldSeries, FieldSnapshot, Grid,
            OutputData, OutputResult, Results, SMatrix, Spectrum, TimeSignal,
        },
        solver::{RunContext, Solver, SolverError, SolverInput},
    },
};
use std::time::Duration;

/// Points along the domain in field monitors.
const POINTS: usize = 51;
/// The wave impedance of vacuum, Ω.
const VACUUM_IMPEDANCE: f64 = 376.730_313_668;
/// Samples in probe time signals.
const SAMPLES: usize = 200;
/// At most this many monitor snapshots.
const MAX_TIMES: usize = 1000;
/// Snapshot steps of a time monitor without an end.
const OPEN_STEPS: usize = 10;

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
                dispersion: true,
                boundaries,
                excitations: vec![PlaneWave, Port],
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
                ],
            },
            // At fixed frequencies nothing may change in time, and signals
            // matter only through their band.
            TestKind::FrequencyDomain => Capabilities {
                dimensions: vec![Dimension::One],
                time_varying_materials: false,
                space_varying_materials: true,
                dispersion: true,
                boundaries,
                excitations: vec![PlaneWave, Port],
                signals: vec![
                    Gaussian,
                    ModulatedGaussian,
                    GaussianPulse,
                    Ricker,
                    ToneBurst,
                    Sine,
                ],
                outputs: vec![FieldProbe, FieldMonitorFrequency, SParameters],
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
        }
    }

    fn run(
        &self,
        input: &SolverInput,
        context: &mut RunContext,
    ) -> Result<Results<Array>, SolverError> {
        let model = input.model;
        let value = |value: &ExpressionValue| value.constant().unwrap_or_default();
        let band = (
            value(&model.frequencies_of_interest.start),
            value(&model.frequencies_of_interest.end),
        );
        let extent = model
            .domain
            .extent
            .and_then(|extent| extent.along(Axis::Z))
            .map_or((0.0, 1.0), |extent| (extent.start, extent.end));
        let excitations = input.setup.setup.excitations().unwrap_or_default();

        context.report(Progress::new(Phase::Meshing));
        let mut results = Results::default();
        for terminal in model.terminals(excitations) {
            for step in 0..self.steps {
                context.check()?;
                context.report(Progress {
                    phase: Phase::Solving,
                    fraction: Some(step as f64 / self.steps as f64),
                    terminal: Some(terminal),
                    message: format!("step {step} of {}", self.steps),
                });
                std::thread::sleep(self.step_delay);
            }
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
            for output in &model.outputs {
                if let Some(data) = self.excitation_data(output, input.settings, band, extent) {
                    results.outputs.push(OutputResult {
                        output: output.id,
                        name: output.name.clone(),
                        terminal: Some(terminal),
                        data,
                    });
                }
            }
        }

        context.report(Progress::new(Phase::PostProcessing));
        for output in &model.outputs {
            let OutputKind::SParameters { ports } = &output.kind else {
                continue;
            };
            let terminals = model.terminals(ports.as_deref().unwrap_or_default());
            let reference_impedances = terminals
                .iter()
                .map(|terminal| {
                    model
                        .excitations
                        .iter()
                        .find(|excitation| excitation.id == terminal.excitation)
                        .and_then(|excitation| match &excitation.kind {
                            ExcitationKind::Port {
                                reference_impedance,
                                ..
                            } => reference_impedance
                                .as_ref()
                                .and_then(|value| value.constant()),
                            ExcitationKind::PlaneWave { .. } => None,
                        })
                        // No media here: a port's own impedance is vacuum's.
                        .unwrap_or(VACUUM_IMPEDANCE)
                })
                .collect();
            let frequencies = self.frequencies(input.settings, band);
            let n = terminals.len();
            let count = frequencies.len() * n * n;
            results.outputs.push(OutputResult {
                output: output.id,
                name: output.name.clone(),
                terminal: None,
                data: OutputData::SMatrix(SMatrix {
                    values: Array::new(
                        vec![frequencies.len(), n, n],
                        "",
                        ArrayData::Complex(vec![Complex::ZERO; count]),
                    ),
                    frequencies: Array::real("Hz", frequencies),
                    terminals,
                    reference_impedances,
                }),
            });
        }
        Ok(results)
    }
}

impl TestSolver {
    fn frequencies(&self, settings: &Settings, (start, end): (f64, f64)) -> Vec<f64> {
        linspace(
            start,
            end,
            settings.integer(self.kind.points_key()) as usize,
        )
    }

    /// One output's data for one excitation; `None` for S-parameters, which
    /// belong to the whole run.
    fn excitation_data(
        &self,
        output: &ModelOutput,
        settings: &Settings,
        band: (f64, f64),
        (z_min, z_max): (f64, f64),
    ) -> Option<OutputData<Array>> {
        // POINTS along the monitor's region, or the whole domain.
        let grid = |region: &Option<Region<ExpressionValue>>| {
            let z = |point: &Point<ExpressionValue>| point.z.as_ref()?.constant();
            let (start, end) = region
                .as_ref()
                .and_then(|region| Some((z(&region.min)?, z(&region.max)?)))
                .unwrap_or((z_min, z_max));
            Grid::z(Array::real("m", linspace(start, end, POINTS)))
        };
        Some(match &output.kind {
            OutputKind::FieldProbe { field, .. } => {
                let unit = field_unit(*field);
                match self.kind {
                    TestKind::TimeDomain => {
                        // A Gaussian pulse covering the band.
                        let step = 1.0 / (20.0 * band.1.max(1.0));
                        let width = 1.0 / (std::f64::consts::PI * band.1.max(1.0));
                        let center = 4.0 * width;
                        let values = (0..SAMPLES)
                            .map(|n| (-((n as f64 * step - center) / width).powi(2)).exp())
                            .collect();
                        let frequencies = self.frequencies(settings, band);
                        let spectrum = vec![Complex::new(1.0, 0.0); frequencies.len()];
                        OutputData::TimeSignal(TimeSignal {
                            start: 0.0,
                            step,
                            values: Array::real(unit, values),
                            spectrum: Some(Spectrum {
                                frequencies: Array::real("Hz", frequencies),
                                values: Array::complex(unit, spectrum),
                            }),
                        })
                    }
                    TestKind::FrequencyDomain => {
                        let frequencies = self.frequencies(settings, band);
                        let values = vec![Complex::new(1.0, 0.0); frequencies.len()];
                        OutputData::Spectrum(Spectrum {
                            frequencies: Array::real("Hz", frequencies),
                            values: Array::complex(unit, values),
                        })
                    }
                }
            }
            OutputKind::FieldMonitor {
                field,
                at: Sampling::Frequency { frequency },
                region,
            } => {
                let unit = field.unit();
                OutputData::FieldSnapshot(FieldSnapshot {
                    frequency: frequency.constant().unwrap_or_default(),
                    grid: grid(region),
                    x: Array::complex(unit, vec![Complex::ZERO; POINTS]),
                    y: Array::complex(unit, vec![Complex::ZERO; POINTS]),
                    z: Array::complex(unit, vec![Complex::ZERO; POINTS]),
                })
            }
            OutputKind::FieldMonitor {
                field,
                at: Sampling::Times { start, end, step },
                region,
            } => {
                let (start, step) = (
                    start.constant().unwrap_or_default(),
                    step.constant().unwrap_or(1.0),
                );
                // Without an end, as if the run stopped after ten steps.
                let end = end
                    .as_ref()
                    .map_or(start + OPEN_STEPS as f64 * step, |end| {
                        end.constant().unwrap_or_default()
                    });
                let times: Vec<f64> = (0..MAX_TIMES)
                    .map(|n| start + n as f64 * step)
                    .take_while(|&time| time <= end * (1.0 + 1e-12))
                    .collect();
                let zeros = || {
                    Array::new(
                        vec![times.len(), POINTS],
                        field.unit(),
                        ArrayData::Real(vec![0.0; times.len() * POINTS]),
                    )
                };
                OutputData::FieldSeries(FieldSeries {
                    x: zeros(),
                    y: zeros(),
                    z: zeros(),
                    grid: grid(region),
                    times: Array::real("s", times),
                })
            }
            OutputKind::SParameters { .. } => return None,
        })
    }
}

fn field_unit(field: ProbeField) -> &'static str {
    match field {
        ProbeField::E => "V/m",
        ProbeField::H => "A/m",
    }
}

/// `count` evenly spaced values from `start` to `end`, both included.
fn linspace(start: f64, end: f64, count: usize) -> Vec<f64> {
    match count {
        0 => Vec::new(),
        1 => vec![start],
        _ => (0..count)
            .map(|n| start + (end - start) * n as f64 / (count - 1) as f64)
            .collect(),
    }
}

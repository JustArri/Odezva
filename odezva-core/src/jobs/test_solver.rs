//! A solver without physics, for testing everything around solvers.
//!
//! It produces results of the right shapes and units: a Gaussian pulse at
//! every probe, zero fields in monitors and zero S-parameters. It reports
//! progress and can be slowed down to test cancellation.

use crate::{
    data::{
        capability::SolverKind,
        excitation::ExcitationKind,
        model::{ModelOutput, ModelSetup},
        output::{OutputKind, ProbeField, Sampling},
    },
    expressions::engine::ExpressionValue,
    jobs::{
        Phase, Progress,
        results::{
            Array, ArrayData, Complex, FieldSeries, FieldSnapshot, OutputData, OutputResult,
            Results, SMatrix, Spectrum, TimeSignal,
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

pub struct TestSolver {
    kind: SolverKind,
    /// Steps per excitation, each followed by `step_delay`.
    steps: usize,
    step_delay: Duration,
}

impl TestSolver {
    pub fn new(kind: SolverKind) -> Self {
        Self {
            kind,
            steps: 10,
            step_delay: Duration::ZERO,
        }
    }

    /// Sleeps `delay` per step, so a run takes `10 × delay` per excitation.
    pub fn with_step_delay(mut self, delay: Duration) -> Self {
        self.step_delay = delay;
        self
    }
}

impl Solver for TestSolver {
    fn kind(&self) -> SolverKind {
        self.kind
    }

    fn run(
        &self,
        input: &SolverInput,
        context: &mut RunContext,
    ) -> Result<Results<Array>, SolverError> {
        let model = input.model;
        let value = |value: &ExpressionValue| value.constant().unwrap_or_default();
        let band = (
            value(&model.frequency_range.start),
            value(&model.frequency_range.end),
        );
        let extent = model
            .domain
            .extent
            .map_or((0.0, 1.0), |extent| (extent.start, extent.end));
        let excitations = input.setup.setup.excitations().unwrap_or_default();

        context.report(Progress::new(Phase::Meshing));
        let mut results = Results::default();
        for &excitation in excitations {
            for step in 0..self.steps {
                context.check()?;
                context.report(Progress {
                    phase: Phase::Solving,
                    fraction: Some(step as f64 / self.steps as f64),
                    excitation: Some(excitation),
                    message: format!("step {step} of {}", self.steps),
                });
                std::thread::sleep(self.step_delay);
            }
            for output in &model.outputs {
                if let Some(data) = self.excitation_data(output, input.setup, band, extent) {
                    results.outputs.push(OutputResult {
                        output: output.id,
                        name: output.name.clone(),
                        excitation: Some(excitation),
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
            let ports = ports.clone().unwrap_or_default();
            let reference_impedances = ports
                .iter()
                .map(|&port| {
                    model
                        .excitations
                        .iter()
                        .find(|excitation| excitation.id == port)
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
            let frequencies = self.frequencies(input.setup, band);
            let count = frequencies.len() * ports.len() * ports.len();
            results.outputs.push(OutputResult {
                output: output.id,
                name: output.name.clone(),
                excitation: None,
                data: OutputData::SMatrix(SMatrix {
                    values: Array::new(
                        vec![frequencies.len(), ports.len(), ports.len()],
                        "",
                        ArrayData::Complex(vec![Complex::ZERO; count]),
                    ),
                    frequencies: Array::real("Hz", frequencies),
                    ports,
                    reference_impedances,
                }),
            });
        }
        Ok(results)
    }
}

impl TestSolver {
    fn frequencies(&self, setup: &ModelSetup, (start, end): (f64, f64)) -> Vec<f64> {
        linspace(start, end, setup.setup.frequency_points())
    }

    /// One output's data for one excitation; `None` for S-parameters, which
    /// belong to the whole run.
    fn excitation_data(
        &self,
        output: &ModelOutput,
        setup: &ModelSetup,
        band: (f64, f64),
        (z_min, z_max): (f64, f64),
    ) -> Option<OutputData<Array>> {
        let positions = || Array::real("m", linspace(z_min, z_max, POINTS));
        Some(match &output.kind {
            OutputKind::FieldProbe { field, .. } => {
                let unit = field_unit(*field);
                match self.kind {
                    SolverKind::TimeDomain => {
                        // A Gaussian pulse covering the band.
                        let step = 1.0 / (20.0 * band.1.max(1.0));
                        let width = 1.0 / (std::f64::consts::PI * band.1.max(1.0));
                        let center = 4.0 * width;
                        let values = (0..SAMPLES)
                            .map(|n| (-((n as f64 * step - center) / width).powi(2)).exp())
                            .collect();
                        let frequencies = self.frequencies(setup, band);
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
                    SolverKind::FrequencyDomain => {
                        let frequencies = self.frequencies(setup, band);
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
            } => {
                let unit = field.unit();
                OutputData::FieldSnapshot(FieldSnapshot {
                    frequency: frequency.constant().unwrap_or_default(),
                    positions: positions(),
                    x: Array::complex(unit, vec![Complex::ZERO; POINTS]),
                    y: Array::complex(unit, vec![Complex::ZERO; POINTS]),
                    z: Array::complex(unit, vec![Complex::ZERO; POINTS]),
                })
            }
            OutputKind::FieldMonitor {
                field,
                at: Sampling::Times { start, end, step },
            } => {
                let (start, end, step) = (
                    start.constant().unwrap_or_default(),
                    end.constant().unwrap_or_default(),
                    step.constant().unwrap_or(1.0),
                );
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
                    positions: positions(),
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

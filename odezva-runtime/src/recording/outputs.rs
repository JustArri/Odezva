//! Probes and field monitors.
//!
//! In the time domain probes keep every step, and a DFT for their spectrum;
//! frequency monitors run a DFT of the field and of the signal and divide;
//! time monitors take snapshots at the first step at or after each sample
//! time.

use super::{
    Fields, Frame, Shifted, Times,
    spectral::{self, Dft},
    waves::Recorded,
};
use crate::{
    data::output::{Component, MonitorField, OutputKind, ProbeField, Sampling},
    expressions::engine::ExpressionValue,
    jobs::{
        resonances::Modes,
        results::{
            Array, ArrayData, Complex, FieldSeries, FieldSnapshot, Grid, OutputData, Spectrum,
            TimeSignal,
        },
    },
};
use std::f64::consts::PI;

/// At most this many values (snapshots × points) per time monitor.
const MAX_SERIES_VALUES: usize = 100_000_000;

fn constant(value: &ExpressionValue) -> f64 {
    value.constant().unwrap_or_default()
}

fn component(component: Component) -> usize {
    match component {
        Component::X => 0,
        Component::Y => 1,
        Component::Z => 2,
    }
}

fn probe_unit(field: ProbeField) -> &'static str {
    match field {
        ProbeField::E => "V/m",
        ProbeField::H => "A/m",
    }
}

/// The unit of a probe's absolute spectrum.
fn spectrum_unit(field: ProbeField) -> &'static str {
    match field {
        ProbeField::E => "V·s/m",
        ProbeField::H => "A·s/m",
    }
}

/// A Fourier transform of a probe's samples at its own frequencies, started
/// at the first sample.
pub(super) struct Transform {
    frequencies: Vec<f64>,
    dft: Option<Dft>,
}

impl Transform {
    fn new(frequencies: Vec<f64>) -> Self {
        Self {
            frequencies,
            dft: None,
        }
    }

    fn add(&mut self, value: f64, time: f64, step: f64) {
        let frequencies = &self.frequencies;
        self.dft
            .get_or_insert_with(|| Dft::new(frequencies, time, step))
            .add(value);
    }

    fn add_tail(&mut self, modes: &Modes) {
        if let Some(dft) = &mut self.dft {
            dft.add_tail(modes);
        }
    }

    fn top(&self) -> f64 {
        self.frequencies.iter().copied().fold(0.0, f64::max)
    }

    fn sums(&self) -> Vec<Complex> {
        match &self.dft {
            Some(dft) => dft.sums().to_vec(),
            None => vec![Complex::ZERO; self.frequencies.len()],
        }
    }
}

/// What a frequency monitor needs transformed.
#[derive(Debug, Clone, Copy)]
struct Needs {
    e: bool,
    h: bool,
}

impl Needs {
    fn of(field: MonitorField) -> Self {
        Self {
            e: field != MonitorField::H,
            h: matches!(field, MonitorField::H | MonitorField::PowerFlow),
        }
    }
}

pub(super) enum TimeOutput {
    Probe {
        electric: bool,
        component: usize,
        unit: &'static str,
        tap: usize,
        frame: Frame<f64>,
        start: Option<f64>,
        step: f64,
        values: Vec<f64>,
        dft: Option<Dft>,
        frequencies: Vec<f64>,
        /// The absolute spectrum over the output's band.
        band: Option<Transform>,
        /// The conversion's shifted frequencies and their transform.
        conversion: Option<(Shifted, Transform)>,
        absolute_unit: &'static str,
    },
    Frequency {
        field: MonitorField,
        tap: usize,
        grid: Grid<Array>,
        frame: Frame<f64>,
        frequency: f64,
        /// Of E, or of σE for the current density.
        e: Vec<[Complex; 3]>,
        h: Vec<[Complex; 3]>,
        spectrum: Complex,
    },
    Times {
        field: MonitorField,
        tap: usize,
        grid: Grid<Array>,
        frame: Frame<f64>,
        start: f64,
        step: f64,
        /// `None`: until the run stops.
        end: Option<f64>,
        /// The most snapshots it takes.
        limit: usize,
        times: Vec<f64>,
        rows: [Vec<f64>; 3],
    },
    /// Built by the run's energy balance.
    Balance,
    /// Built by the run's waves.
    PortSignals,
    /// Nothing per run (S-parameters).
    Nothing,
}

impl TimeOutput {
    /// Takes the transforms at input frequency `k` of `frequencies` from
    /// `other`, the same output in a run driven by another tone. A band's
    /// absolute spectrum and the time signal stay this run's; a field
    /// monitor takes the tone nearest its frequency.
    pub fn adopt(&mut self, other: &TimeOutput, k: usize, frequencies: &[f64]) {
        let count = frequencies.len();
        match (self, other) {
            (
                TimeOutput::Probe {
                    dft, conversion, ..
                },
                TimeOutput::Probe {
                    dft: theirs,
                    conversion: their_conversion,
                    ..
                },
            ) => {
                if let (Some(mine), Some(theirs)) = (dft, theirs) {
                    mine.adopt(theirs, k, count);
                }
                if let (Some((_, mine)), Some((_, theirs))) = (conversion, their_conversion)
                    && let (Some(mine), Some(theirs)) = (&mut mine.dft, &theirs.dft)
                {
                    mine.adopt(theirs, k, count);
                }
            }
            (
                TimeOutput::Frequency {
                    frequency,
                    e,
                    h,
                    spectrum,
                    ..
                },
                TimeOutput::Frequency {
                    e: their_e,
                    h: their_h,
                    spectrum: their_spectrum,
                    ..
                },
            ) => {
                let distance = |f: &f64| (f - *frequency).abs();
                let nearest = frequencies
                    .iter()
                    .enumerate()
                    .min_by(|a, b| distance(a.1).total_cmp(&distance(b.1)))
                    .map(|(index, _)| index);
                if nearest == Some(k) {
                    e.clone_from(their_e);
                    h.clone_from(their_h);
                    *spectrum = *their_spectrum;
                }
            }
            _ => {}
        }
    }

    pub fn new(
        kind: &OutputKind<ExpressionValue>,
        tap: Option<&(usize, Grid<Array>)>,
        frequencies: &[f64],
        dt: f64,
    ) -> Self {
        let Some((tap, grid)) = tap else {
            return match kind {
                OutputKind::EnergyBalance {} => TimeOutput::Balance,
                OutputKind::PortSignals { .. } => TimeOutput::PortSignals,
                _ => TimeOutput::Nothing,
            };
        };
        let points = grid_points(grid);
        match kind {
            OutputKind::FieldProbe {
                field,
                component: which,
                band,
                conversion,
                ..
            } => TimeOutput::Probe {
                electric: *field == ProbeField::E,
                component: component(*which),
                unit: probe_unit(*field),
                tap: *tap,
                frame: Frame::new(points),
                start: None,
                step: dt,
                values: Vec::new(),
                dft: None,
                frequencies: frequencies.to_vec(),
                band: band.as_ref().map(|band| {
                    Transform::new(spectral::linspace(
                        constant(&band.start),
                        constant(&band.end),
                        frequencies.len(),
                    ))
                }),
                conversion: conversion.as_ref().map(|conversion| {
                    let shifted = Shifted::new(conversion, frequencies);
                    let transform = Transform::new(shifted.frequencies.clone());
                    (shifted, transform)
                }),
                absolute_unit: spectrum_unit(*field),
            },
            OutputKind::FieldMonitor {
                field,
                at: Sampling::Frequency { frequency },
                ..
            } => {
                let needs = Needs::of(*field);
                let sums = |needed: bool| vec![[Complex::ZERO; 3]; if needed { points } else { 0 }];
                TimeOutput::Frequency {
                    field: *field,
                    tap: *tap,
                    grid: grid.clone(),
                    frame: Frame::new(points),
                    frequency: constant(frequency),
                    e: sums(needs.e),
                    h: sums(needs.h),
                    spectrum: Complex::ZERO,
                }
            }
            OutputKind::FieldMonitor {
                field,
                at: Sampling::Times { start, end, step },
                ..
            } => TimeOutput::Times {
                field: *field,
                tap: *tap,
                grid: grid.clone(),
                frame: Frame::new(points),
                start: constant(start),
                step: constant(step),
                end: end.as_ref().map(constant),
                limit: MAX_SERIES_VALUES / points.max(1),
                times: Vec::new(),
                rows: Default::default(),
            },
            OutputKind::SParameters { .. }
            | OutputKind::EnergyBalance {}
            | OutputKind::PortSignals { .. } => TimeOutput::Nothing,
        }
    }

    /// A probe's samples, which extrapolation may continue.
    pub fn recorded(&self) -> Option<Recorded<'_>> {
        match self {
            TimeOutput::Probe {
                start: Some(start),
                step,
                values,
                ..
            } => Some(Recorded {
                values,
                start: *start,
                step: *step,
            }),
            _ => None,
        }
    }

    /// The highest frequency a probe transforms at, Hz.
    pub fn top_frequency(&self) -> f64 {
        match self {
            TimeOutput::Probe {
                frequencies,
                band,
                conversion,
                ..
            } => frequencies
                .iter()
                .copied()
                .chain(band.as_ref().map(Transform::top))
                .chain(conversion.as_ref().map(|(_, transform)| transform.top()))
                .fold(0.0, f64::max),
            _ => 0.0,
        }
    }

    /// Completes a probe's transforms with `modes` from its last sample on.
    pub fn extrapolate(&mut self, modes: &Modes) {
        if let TimeOutput::Probe {
            dft,
            band,
            conversion,
            ..
        } = self
        {
            if let Some(dft) = dft {
                dft.add_tail(modes);
            }
            if let Some(band) = band {
                band.add_tail(modes);
            }
            if let Some((_, transform)) = conversion {
                transform.add_tail(modes);
            }
        }
    }

    /// A probe's transform at the plan's frequencies, once it has samples.
    pub fn transform(&self) -> Option<&Dft> {
        match self {
            TimeOutput::Probe { dft, .. } => dft.as_ref(),
            _ => None,
        }
    }

    /// Whether it transforms whole fields, which extrapolation cannot
    /// continue.
    pub fn transforms_fields(&self) -> bool {
        matches!(self, TimeOutput::Frequency { .. })
    }

    pub fn record(&mut self, fields: &impl Fields<f64>, times: Times, signal: f64, dt: f64) {
        match self {
            TimeOutput::Probe {
                electric,
                component,
                tap,
                frame,
                start,
                step,
                values,
                dft,
                frequencies,
                band,
                conversion,
                ..
            } => {
                let time = if *electric { times.e } else { times.h };
                // H before the first step is not a sample.
                if time < 0.0 {
                    return;
                }
                fields.sample(*tap, frame);
                let value = match electric {
                    true => frame.e[0][*component],
                    false => frame.h[0][*component],
                };
                start.get_or_insert(time);
                values.push(value);
                dft.get_or_insert_with(|| Dft::new(frequencies, time, *step))
                    .add(value);
                if let Some(band) = band {
                    band.add(value, time, *step);
                }
                if let Some((_, transform)) = conversion {
                    transform.add(value, time, *step);
                }
            }
            TimeOutput::Frequency {
                field,
                tap,
                frame,
                frequency,
                e,
                h,
                spectrum,
                ..
            } => {
                fields.sample(*tap, frame);
                let angular = -2.0 * PI * *frequency;
                let phase = Complex::cis(angular * times.e);
                // The current density's transform is taken of σE itself, so
                // a conductivity that changes in time is accounted for.
                let current = *field == MonitorField::CurrentDensity;
                for ((sum, value), sigma) in e.iter_mut().zip(&frame.e).zip(&frame.sigma) {
                    let scale = if current { *sigma } else { 1.0 };
                    for (sum, value) in sum.iter_mut().zip(value) {
                        *sum += phase * (*value * scale);
                    }
                }
                if !h.is_empty() {
                    let phase = Complex::cis(angular * times.h);
                    for (sum, value) in h.iter_mut().zip(&frame.h) {
                        for (sum, value) in sum.iter_mut().zip(value) {
                            *sum += phase * *value;
                        }
                    }
                }
                *spectrum += phase * signal;
            }
            TimeOutput::Times {
                field,
                tap,
                frame,
                start,
                step,
                end,
                limit,
                times: taken,
                rows,
                ..
            } => {
                let mut sampled = false;
                loop {
                    let target = *start + taken.len() as f64 * *step;
                    let due = taken.len() < *limit
                        && end.is_none_or(|end| target <= end * (1.0 + 1e-12))
                        && times.e >= target - dt / 2.0;
                    if !due {
                        break;
                    }
                    if !sampled {
                        fields.sample(*tap, frame);
                        sampled = true;
                    }
                    taken.push(times.e);
                    for ((e, h), sigma) in frame.e.iter().zip(&frame.h).zip(&frame.sigma) {
                        let values = instantaneous(*field, *e, *h, *sigma);
                        for (row, value) in rows.iter_mut().zip(values) {
                            row.push(value);
                        }
                    }
                }
            }
            TimeOutput::Balance | TimeOutput::PortSignals | TimeOutput::Nothing => {}
        }
    }

    /// `signal` is the DFT of the excitation signal at E's steps, over
    /// `frequencies`.
    pub fn finish(self, signal: &Dft, frequencies: &[f64]) -> Option<OutputData<Array>> {
        Some(match self {
            TimeOutput::Probe {
                unit,
                start,
                step,
                values,
                dft,
                band,
                conversion,
                absolute_unit,
                ..
            } => {
                let spectrum = match dft {
                    Some(dft) => dft.divided_by(signal),
                    None => vec![Complex::ZERO; frequencies.len()],
                };
                OutputData::TimeSignal(TimeSignal {
                    start: start.unwrap_or_default(),
                    step,
                    values: Array::real(unit, values),
                    spectrum: Some(Spectrum {
                        frequencies: Array::real("Hz", frequencies.to_vec()),
                        values: Array::complex(unit, spectrum),
                    }),
                    // Σ x e^{-jωt} dt: the Fourier transform of the samples.
                    band: band.map(|band| Spectrum {
                        values: Array::complex(
                            absolute_unit,
                            band.sums().into_iter().map(|sum| sum * step).collect(),
                        ),
                        frequencies: Array::real("Hz", band.frequencies),
                    }),
                    conversion: conversion.map(|(shifted, transform)| {
                        let values = shifted.divide(&transform.sums(), signal.sums());
                        let shape = vec![shifted.orders.len(), frequencies.len()];
                        shifted.data(frequencies, unit, shape, values)
                    }),
                })
            }
            TimeOutput::Frequency {
                field,
                grid,
                frequency,
                e,
                h,
                spectrum,
                ..
            } => {
                let points = grid_points(&grid);
                let at = |sums: &[[Complex; 3]], i: usize| {
                    sums.get(i)
                        .map_or([Complex::ZERO; 3], |sum| sum.map(|value| value / spectrum))
                };
                let phasors = (0..points).map(|i| {
                    // The E sums already hold σE for the current density.
                    phasor(field, at(&e, i), at(&h, i), 1.0)
                });
                snapshot(field, frequency, grid, phasors)
            }
            TimeOutput::Times {
                field,
                grid,
                times,
                rows,
                ..
            } => {
                let shape = [vec![times.len()], grid_shape(&grid)].concat();
                let [x, y, z] =
                    rows.map(|row| Array::new(shape.clone(), field.unit(), ArrayData::Real(row)));
                OutputData::FieldSeries(FieldSeries {
                    times: Array::real("s", times),
                    grid,
                    x,
                    y,
                    z,
                })
            }
            TimeOutput::Balance | TimeOutput::PortSignals | TimeOutput::Nothing => return None,
        })
    }
}

// One per output: their sizes do not matter.
#[allow(clippy::large_enum_variant)]
pub(super) enum FrequencyOutput {
    Probe {
        electric: bool,
        component: usize,
        unit: &'static str,
        tap: usize,
        frame: Frame<Complex>,
        values: Vec<Complex>,
    },
    Frequency {
        field: MonitorField,
        tap: usize,
        grid: Grid<Array>,
        frame: Frame<Complex>,
        frequency: f64,
        solved: bool,
    },
    Balance,
    Nothing,
}

impl FrequencyOutput {
    pub fn new(
        kind: &OutputKind<ExpressionValue>,
        tap: Option<&(usize, Grid<Array>)>,
        frequencies: &[f64],
    ) -> Self {
        let Some((tap, grid)) = tap else {
            return match kind {
                OutputKind::EnergyBalance {} => FrequencyOutput::Balance,
                _ => FrequencyOutput::Nothing,
            };
        };
        let points = grid_points(grid);
        match kind {
            OutputKind::FieldProbe {
                field,
                component: which,
                ..
            } => FrequencyOutput::Probe {
                electric: *field == ProbeField::E,
                component: component(*which),
                unit: probe_unit(*field),
                tap: *tap,
                frame: Frame::new(points),
                values: vec![Complex::ZERO; frequencies.len()],
            },
            OutputKind::FieldMonitor {
                field,
                at: Sampling::Frequency { frequency },
                ..
            } => FrequencyOutput::Frequency {
                field: *field,
                tap: *tap,
                grid: grid.clone(),
                frame: Frame::new(points),
                frequency: constant(frequency),
                solved: false,
            },
            // A frequency-domain solver has no time monitors.
            _ => FrequencyOutput::Nothing,
        }
    }

    /// `index` is the frequency's in the sweep, if it is one of them.
    pub fn record(&mut self, fields: &impl Fields<Complex>, frequency: f64, index: Option<usize>) {
        match self {
            FrequencyOutput::Probe {
                electric,
                component,
                tap,
                frame,
                values,
                ..
            } => {
                if let Some(index) = index {
                    fields.sample(*tap, frame);
                    values[index] = match electric {
                        true => frame.e[0][*component],
                        false => frame.h[0][*component],
                    };
                }
            }
            FrequencyOutput::Frequency {
                tap,
                frame,
                frequency: wanted,
                solved,
                ..
            } => {
                if frequency == *wanted {
                    fields.sample(*tap, frame);
                    *solved = true;
                }
            }
            FrequencyOutput::Balance | FrequencyOutput::Nothing => {}
        }
    }

    pub fn finish(self, frequencies: &[f64]) -> Option<OutputData<Array>> {
        Some(match self {
            FrequencyOutput::Probe { unit, values, .. } => OutputData::Spectrum(Spectrum {
                frequencies: Array::real("Hz", frequencies.to_vec()),
                values: Array::complex(unit, values),
            }),
            FrequencyOutput::Frequency {
                field,
                grid,
                frame,
                frequency,
                solved: true,
                ..
            } => {
                let phasors = (0..frame.e.len())
                    .map(|i| phasor(field, frame.e[i], frame.h[i], frame.sigma[i]));
                snapshot(field, frequency, grid, phasors)
            }
            _ => return None,
        })
    }
}

fn snapshot(
    field: MonitorField,
    frequency: f64,
    grid: Grid<Array>,
    phasors: impl Iterator<Item = [Complex; 3]>,
) -> OutputData<Array> {
    let shape = grid_shape(&grid);
    let mut columns: [Vec<Complex>; 3] = Default::default();
    for values in phasors {
        for (column, value) in columns.iter_mut().zip(values) {
            column.push(value);
        }
    }
    let [x, y, z] =
        columns.map(|column| Array::new(shape.clone(), field.unit(), ArrayData::Complex(column)));
    OutputData::FieldSnapshot(FieldSnapshot {
        frequency,
        grid,
        x,
        y,
        z,
    })
}

/// A monitored quantity from E, H and σ at a point, at one time.
fn instantaneous(field: MonitorField, e: [f64; 3], h: [f64; 3], sigma: f64) -> [f64; 3] {
    match field {
        MonitorField::E => e,
        MonitorField::H => h,
        MonitorField::CurrentDensity => e.map(|value| sigma * value),
        MonitorField::PowerFlow => [
            e[1] * h[2] - e[2] * h[1],
            e[2] * h[0] - e[0] * h[2],
            e[0] * h[1] - e[1] * h[0],
        ],
    }
}

/// The phasor form of [`instantaneous`]; the power flow is the complex
/// Poynting vector ½ E × H*.
fn phasor(field: MonitorField, e: [Complex; 3], h: [Complex; 3], sigma: f64) -> [Complex; 3] {
    match field {
        MonitorField::E => e,
        MonitorField::H => h,
        MonitorField::CurrentDensity => e.map(|value| value * sigma),
        MonitorField::PowerFlow => {
            let h = h.map(Complex::conj);
            [
                (e[1] * h[2] - e[2] * h[1]) * 0.5,
                (e[2] * h[0] - e[0] * h[2]) * 0.5,
                (e[0] * h[1] - e[1] * h[0]) * 0.5,
            ]
        }
    }
}

/// The shape of a grid's values.
fn grid_shape(grid: &Grid<Array>) -> Vec<usize> {
    match grid {
        Grid::Rectilinear { x, y, z } => [x, y, z]
            .into_iter()
            .flatten()
            .map(|axis| axis.data.len())
            .collect(),
        Grid::Points { positions } => vec![positions.shape[0]],
    }
}

fn grid_points(grid: &Grid<Array>) -> usize {
    grid_shape(grid).iter().product()
}

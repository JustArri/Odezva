//! Probes and field monitors.
//!
//! In the time domain probes keep every step, and a DFT for their spectrum;
//! frequency monitors run a DFT of the field and of the signal and divide;
//! time monitors take a snapshot every whole number of steps, the nearest
//! to their step.

use super::{
    Fields, Frame, Shifted, Times, Wants,
    spectral::{self, Dft},
    waves::Recorded,
};
use crate::{
    data::output::{Component, MonitorField, OutputKind, ProbeField, Sampling},
    expressions::engine::ExpressionValue,
    jobs::{
        packed::{Encoding, Packed},
        resonances::Modes,
        results::{
            Array, ArrayData, Complex, Dtype, FieldSeries, FieldSnapshot, Grid, OutputData,
            ScalarSeries, ScalarSnapshot, Spectrum, TimeSignal,
        },
    },
};
use std::{f64::consts::PI, path::Path};

/// A time monitor that keeps its snapshots in memory, packed, keeps them
/// until they take this many bytes; one that writes them to disk, all.
pub const MAX_SERIES_BYTES: usize = 1_000_000_000;

/// Snapshots per period of the highest frequency of interest, at least,
/// for a time monitor that leaves its spacing to the solver.
const AUTOMATIC_SNAPSHOTS: f64 = 20.0;

/// Every how many steps of `dt` a time monitor takes a snapshot: its
/// `every`, or the most steps that still give [`AUTOMATIC_SNAPSHOTS`] per
/// period of `top`, the highest frequency of interest; at least 1.
pub fn snapshot_every(every: Option<f64>, top: f64, dt: f64) -> usize {
    match every {
        Some(every) => (every.round() as usize).max(1),
        None if top > 0.0 => ((1.0 / (AUTOMATIC_SNAPSHOTS * top * dt)).floor() as usize).max(1),
        None => 1,
    }
}

/// When a time monitor's quantity is: E's time or H's, half a step apart.
/// One that needs both is taken at H's, with E averaged over the two steps
/// around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Timing {
    Electric,
    Magnetic,
    Both,
}

/// What a tap's sample must hold to record its output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Needs {
    Electric,
    Magnetic,
    Both,
}

fn timing(field: MonitorField) -> Timing {
    match field {
        MonitorField::E
        | MonitorField::CurrentDensity
        | MonitorField::ElectricEnergyDensity
        | MonitorField::SurfaceCharge => Timing::Electric,
        MonitorField::H | MonitorField::MagneticEnergyDensity | MonitorField::SurfaceCurrent => {
            Timing::Magnetic
        }
        MonitorField::PowerFlow | MonitorField::PowerLossDensity => Timing::Both,
    }
}

fn needs(field: MonitorField) -> Needs {
    match timing(field) {
        Timing::Electric => Needs::Electric,
        Timing::Magnetic => Needs::Magnetic,
        Timing::Both => Needs::Both,
    }
}

/// A frame for a monitor of `field` over time, wanting only what it takes.
fn monitor_frame(field: MonitorField, points: usize) -> Frame<f64> {
    let timing = timing(field);
    Frame {
        wants: Wants {
            electric: timing != Timing::Magnetic,
            magnetic: timing != Timing::Electric,
            conductivity: matches!(
                field,
                MonitorField::CurrentDensity | MonitorField::PowerLossDensity
            ),
        },
        ..Frame::new(points)
    }
}

fn constant(value: &ExpressionValue) -> f64 {
    value.constant().unwrap_or_default()
}

/// The unit vector along `component`.
fn unit_vector(component: Component) -> [f64; 3] {
    match component {
        Component::X => [1.0, 0.0, 0.0],
        Component::Y => [0.0, 1.0, 0.0],
        Component::Z => [0.0, 0.0, 1.0],
    }
}

/// Σ value · weight over the points.
fn weighted<T>(values: &[[T; 3]], weights: &[[f64; 3]]) -> T
where
    T: Copy + Default + std::ops::Add<Output = T> + std::ops::Mul<f64, Output = T>,
{
    values
        .iter()
        .zip(weights)
        .flat_map(|(value, weight)| (0..3).map(move |a| value[a] * weight[a]))
        .fold(T::default(), |sum, term| sum + term)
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
    /// Every how many samples it takes one.
    every: usize,
}

impl Transform {
    fn new(frequencies: Vec<f64>, every: usize) -> Self {
        Self {
            frequencies,
            dft: None,
            every,
        }
    }

    fn add(&mut self, value: f64, time: f64, step: f64) {
        let (frequencies, every) = (&self.frequencies, self.every);
        self.dft
            .get_or_insert_with(|| Dft::new(frequencies, time, step).every(every))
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

/// The phasors of every quantity at one point, as a frame holds them, with
/// the conduction currents σE and σ_m H.
#[derive(Debug, Clone, Copy, Default)]
struct Phasors {
    e: [Complex; 3],
    h: [Complex; 3],
    d: [Complex; 3],
    b: [Complex; 3],
    p: [Complex; 3],
    m: [Complex; 3],
    current: [Complex; 3],
    magnetic_current: [Complex; 3],
}

impl Phasors {
    fn of(frame: &Frame<Complex>, i: usize) -> Self {
        Self {
            e: frame.e[i],
            h: frame.h[i],
            d: frame.d[i],
            b: frame.b[i],
            p: frame.p[i],
            m: frame.m[i],
            current: frame.e[i].map(|value| value * frame.sigma[i]),
            magnetic_current: frame.h[i].map(|value| value * frame.sigma_m[i]),
        }
    }
}

/// Running transforms of what a frequency monitor needs, per point: only
/// those its quantity uses are kept.
#[derive(Debug, Clone, Default)]
pub(super) struct Sums {
    /// At E's time: E, D, P and σE.
    electric: [Vec<[Complex; 3]>; 4],
    /// At H's time: H, B, μ₀M and σ_m H.
    magnetic: [Vec<[Complex; 3]>; 4],
}

impl Sums {
    fn new(field: MonitorField, points: usize) -> Self {
        // E, D, P, σE and H, B, μ₀M, σ_m H.
        let (electric, magnetic): ([bool; 4], [bool; 4]) = match field {
            MonitorField::E => ([true, false, false, false], [false; 4]),
            MonitorField::H => ([false; 4], [true, false, false, false]),
            MonitorField::PowerFlow => ([true, false, false, false], [true, false, false, false]),
            MonitorField::CurrentDensity => ([false, false, false, true], [false; 4]),
            MonitorField::ElectricEnergyDensity => ([true, true, false, false], [false; 4]),
            MonitorField::MagneticEnergyDensity => ([false; 4], [true, true, false, false]),
            MonitorField::PowerLossDensity => {
                ([true, false, true, true], [true, false, true, true])
            }
            MonitorField::SurfaceCurrent => ([false; 4], [true, false, false, false]),
            MonitorField::SurfaceCharge => ([false, true, false, false], [false; 4]),
        };
        let sums = |needed: bool| vec![[Complex::ZERO; 3]; if needed { points } else { 0 }];
        Self {
            electric: electric.map(sums),
            magnetic: magnetic.map(sums),
        }
    }

    /// Adds a frame sampled at E's time and H's, with their phases.
    fn add(&mut self, frame: &Frame<f64>, electric: Complex, magnetic: Complex) {
        let add = |sums: &mut Vec<[Complex; 3]>,
                   values: &mut dyn Iterator<Item = [f64; 3]>,
                   phase: Complex| {
            for (sum, value) in sums.iter_mut().zip(values) {
                for (sum, value) in sum.iter_mut().zip(value) {
                    *sum += phase * value;
                }
            }
        };
        let [e, d, p, current] = &mut self.electric;
        add(e, &mut frame.e.iter().copied(), electric);
        add(d, &mut frame.d.iter().copied(), electric);
        add(p, &mut frame.p.iter().copied(), electric);
        // σE itself, so a conductivity that changes in time is accounted for.
        add(
            current,
            &mut frame
                .e
                .iter()
                .zip(&frame.sigma)
                .map(|(e, sigma)| e.map(|value| value * sigma)),
            electric,
        );
        let [h, b, m, magnetic_current] = &mut self.magnetic;
        add(h, &mut frame.h.iter().copied(), magnetic);
        add(b, &mut frame.b.iter().copied(), magnetic);
        add(m, &mut frame.m.iter().copied(), magnetic);
        add(
            magnetic_current,
            &mut frame
                .h
                .iter()
                .zip(&frame.sigma_m)
                .map(|(h, sigma)| h.map(|value| value * sigma)),
            magnetic,
        );
    }

    /// The phasors at point `i`, divided by `spectrum`.
    fn at(&self, i: usize, spectrum: Complex) -> Phasors {
        let at = |sums: &Vec<[Complex; 3]>| {
            sums.get(i)
                .map_or([Complex::ZERO; 3], |sum| sum.map(|value| value / spectrum))
        };
        let [e, d, p, current] = &self.electric;
        let [h, b, m, magnetic_current] = &self.magnetic;
        Phasors {
            e: at(e),
            h: at(h),
            d: at(d),
            b: at(b),
            p: at(p),
            m: at(m),
            current: at(current),
            magnetic_current: at(magnetic_current),
        }
    }
}

pub(super) enum TimeOutput {
    /// A field probe, or a voltage or current: Σ field · weight over the
    /// tap's points.
    Probe {
        electric: bool,
        weights: Vec<[f64; 3]>,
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
        /// Every how many samples its transforms take one.
        every: usize,
    },
    Frequency {
        field: MonitorField,
        tap: usize,
        grid: Grid<Array>,
        /// A surface's normals, else empty.
        normals: Vec<[f64; 3]>,
        frame: Frame<f64>,
        frequency: f64,
        precision: Encoding,
        sums: Sums,
        spectrum: Complex,
        /// Every how many steps it takes a sample, and the steps so far.
        every: usize,
        steps: usize,
    },
    Times {
        field: MonitorField,
        tap: usize,
        grid: Grid<Array>,
        /// A surface's normals, else empty.
        normals: Vec<[f64; 3]>,
        frame: Frame<f64>,
        start: f64,
        /// `None`: until the run stops.
        end: Option<f64>,
        /// Every how many steps it takes a snapshot, the steps recorded so
        /// far, and the one it took its first at.
        every: usize,
        steps: usize,
        first: Option<usize>,
        /// E one step before a snapshot, for a quantity that needs both.
        before: Vec<[f64; 3]>,
        /// The most snapshots it takes: as many as come, until its packed
        /// snapshots reach [`MAX_SERIES_BYTES`].
        limit: usize,
        times: Vec<f64>,
        /// A snapshot's components, then each component's snapshots.
        rows: [Vec<f64>; 3],
        packed: Vec<Packed>,
    },
    /// Built by the run's energy balance.
    Balance,
    /// Built by the run's waves.
    PortSignals,
    /// A far field's running transform.
    FarField(Box<super::far::FarRecording>),
    /// Nothing per run (S-parameters).
    Nothing,
}

/// What a time monitor kept over a run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeriesKept {
    pub snapshots: usize,
    /// Values over every snapshot and component.
    pub values: usize,
    /// Their size packed, bytes.
    pub bytes: usize,
    /// The time of the last snapshot, s.
    pub last: f64,
    /// Whether it stopped at its limit while the run went on.
    pub cut: bool,
}

impl TimeOutput {
    /// For a time monitor, what it kept.
    pub fn series_kept(&self) -> Option<SeriesKept> {
        let TimeOutput::Times {
            field,
            grid,
            every,
            steps,
            first,
            limit,
            times,
            packed,
            ..
        } = self
        else {
            return None;
        };
        let snapshots = times.len();
        let components = if field.is_scalar() { 1 } else { 3 };
        // A snapshot would have been due after the last one.
        let cut =
            snapshots >= *limit && first.is_some_and(|first| *steps > first + snapshots * every);
        Some(SeriesKept {
            snapshots,
            values: snapshots * grid_points(grid) * components,
            bytes: packed.iter().map(Packed::bytes).sum(),
            last: times.last().copied().unwrap_or(0.0),
            cut,
        })
    }

    /// Joins `other`, the same output of the run that stepped the
    /// imaginary part of a complex field this one stepped the real part
    /// of: transforms become the complex field's. Time signals and
    /// snapshots stay the real part.
    pub fn join_imaginary(&mut self, other: &TimeOutput) {
        let transform = |mine: &mut Transform, theirs: &Transform| {
            if let (Some(mine), Some(theirs)) = (&mut mine.dft, &theirs.dft) {
                mine.join_imaginary(theirs);
            }
        };
        match (self, other) {
            (
                TimeOutput::Probe {
                    dft,
                    band,
                    conversion,
                    ..
                },
                TimeOutput::Probe {
                    dft: their_dft,
                    band: their_band,
                    conversion: their_conversion,
                    ..
                },
            ) => {
                if let (Some(mine), Some(theirs)) = (dft, their_dft) {
                    mine.join_imaginary(theirs);
                }
                if let (Some(mine), Some(theirs)) = (band, their_band) {
                    transform(mine, theirs);
                }
                if let (Some((_, mine)), Some((_, theirs))) = (conversion, their_conversion) {
                    transform(mine, theirs);
                }
            }
            (
                TimeOutput::Frequency { sums, .. },
                TimeOutput::Frequency {
                    sums: their_sums, ..
                },
            ) => {
                let pairs = sums
                    .electric
                    .iter_mut()
                    .zip(&their_sums.electric)
                    .chain(sums.magnetic.iter_mut().zip(&their_sums.magnetic));
                for (mine, theirs) in pairs {
                    for (mine, theirs) in mine.iter_mut().zip(theirs) {
                        super::spectral::join(mine, theirs);
                    }
                }
            }
            (TimeOutput::FarField(mine), TimeOutput::FarField(theirs)) => {
                mine.join_imaginary(theirs);
            }
            _ => {}
        }
    }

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
                    sums,
                    spectrum,
                    ..
                },
                TimeOutput::Frequency {
                    sums: their_sums,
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
                    sums.clone_from(their_sums);
                    *spectrum = *their_spectrum;
                }
            }
            (TimeOutput::FarField(mine), TimeOutput::FarField(theirs)) => {
                let distance = |f: &f64| (f - mine.frequency).abs();
                let nearest = frequencies
                    .iter()
                    .enumerate()
                    .min_by(|a, b| distance(a.1).total_cmp(&distance(b.1)))
                    .map(|(index, _)| index);
                if nearest == Some(k) {
                    mine.adopt(theirs);
                }
            }
            _ => {}
        }
    }

    /// A time monitor writes its snapshots into `recording` as it takes
    /// them, if given (and it can), and keeps them in memory otherwise.
    pub fn new(
        kind: &OutputKind<ExpressionValue>,
        tap: Option<&super::Tapped>,
        frequencies: &[f64],
        dt: f64,
        every: usize,
        recording: Option<&Path>,
    ) -> Self {
        let Some((tap, grid, lengths)) = tap else {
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
                weights: vec![unit_vector(*which)],
                unit: probe_unit(*field),
                tap: *tap,
                frame: Frame::new(points),
                start: None,
                step: dt,
                values: Vec::new(),
                dft: None,
                frequencies: frequencies.to_vec(),
                band: band.as_ref().map(|band| {
                    Transform::new(
                        spectral::linspace(
                            constant(&band.start),
                            constant(&band.end),
                            frequencies.len(),
                        ),
                        every,
                    )
                }),
                conversion: conversion.as_ref().map(|conversion| {
                    let shifted = Shifted::new(conversion, frequencies);
                    let transform = Transform::new(shifted.frequencies.clone(), every);
                    (shifted, transform)
                }),
                absolute_unit: spectrum_unit(*field),
                every,
            },
            OutputKind::Voltage {
                band, conversion, ..
            }
            | OutputKind::Current {
                band, conversion, ..
            } => {
                let electric = matches!(kind, OutputKind::Voltage { .. });
                TimeOutput::Probe {
                    electric,
                    weights: lengths.clone(),
                    unit: if electric { "V" } else { "A" },
                    tap: *tap,
                    frame: Frame::new(points),
                    start: None,
                    step: dt,
                    values: Vec::new(),
                    dft: None,
                    frequencies: frequencies.to_vec(),
                    band: band.as_ref().map(|band| {
                        Transform::new(
                            spectral::linspace(
                                constant(&band.start),
                                constant(&band.end),
                                frequencies.len(),
                            ),
                            every,
                        )
                    }),
                    conversion: conversion.as_ref().map(|conversion| {
                        let shifted = Shifted::new(conversion, frequencies);
                        let transform = Transform::new(shifted.frequencies.clone(), every);
                        (shifted, transform)
                    }),
                    absolute_unit: if electric { "V·s" } else { "A·s" },
                    every,
                }
            }
            OutputKind::FieldMonitor {
                field,
                at: Sampling::Frequency { frequency },
                precision,
                ..
            } => TimeOutput::Frequency {
                field: *field,
                tap: *tap,
                grid: grid.clone(),
                normals: surface_normals(grid),
                frame: monitor_frame(*field, points),
                frequency: constant(frequency),
                precision: *precision,
                sums: Sums::new(*field, points),
                spectrum: Complex::ZERO,
                every,
                steps: 0,
            },
            OutputKind::FieldMonitor {
                field,
                at: Sampling::Times { start, end, every },
                precision,
                ..
            } => TimeOutput::Times {
                field: *field,
                tap: *tap,
                grid: grid.clone(),
                normals: surface_normals(grid),
                frame: monitor_frame(*field, points),
                start: constant(start),
                end: end.as_ref().map(constant),
                every: snapshot_every(
                    every.as_ref().map(constant),
                    frequencies.iter().copied().fold(0.0, f64::max),
                    dt,
                ),
                steps: 0,
                first: None,
                before: Vec::new(),
                limit: usize::MAX,
                times: Vec::new(),
                rows: Default::default(),
                packed: (0..if field.is_scalar() { 1 } else { 3 })
                    .map(|_| {
                        recording
                            .and_then(|dir| {
                                Packed::spilled(Dtype::Real, *precision, points, dir).ok()
                            })
                            .unwrap_or_else(|| Packed::new(Dtype::Real, *precision, points))
                    })
                    .collect(),
            },
            OutputKind::SParameters { .. }
            | OutputKind::EnergyBalance {}
            | OutputKind::PortSignals { .. }
            | OutputKind::FarField { .. } => TimeOutput::Nothing,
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
        matches!(self, TimeOutput::Frequency { .. } | TimeOutput::FarField(_))
    }

    /// The tap that record call `call` samples (0 is the call before the
    /// first step), and what it needs; `time` gives each call's times.
    /// The same as [`Self::record`] decides, without its state.
    pub fn reads(
        &self,
        call: usize,
        time: &impl Fn(usize) -> Times,
        dt: f64,
    ) -> Option<(usize, Needs)> {
        match self {
            TimeOutput::Probe { tap, .. } => Some((*tap, Needs::Both)),
            TimeOutput::Frequency {
                field, tap, every, ..
            } => call.is_multiple_of(*every).then_some((*tap, needs(*field))),
            TimeOutput::Times {
                field,
                tap,
                start,
                end,
                every,
                limit,
                ..
            } => {
                let timing = timing(*field);
                let at = |call: usize| {
                    let times = time(call);
                    match timing {
                        Timing::Electric => times.e,
                        Timing::Magnetic | Timing::Both => times.h,
                    }
                };
                let threshold = *start - dt / 2.0;
                let estimate = ((threshold - at(0)) / dt).floor().max(0.0) as usize;
                let mut first = estimate.saturating_sub(2);
                while at(first) < threshold {
                    first += 1;
                }
                let open = |taken: usize| {
                    taken < *limit
                        && end.is_none_or(|end| at(first + taken * *every) <= end + dt / 2.0)
                };
                let due = |call: usize| call >= first && (call - first).is_multiple_of(*every);
                let taken = |call: usize| call.saturating_sub(first).div_ceil(*every);
                let now = due(call) && open(taken(call));
                let next = timing == Timing::Both && due(call + 1) && open(taken(call + 1));
                (now || next).then_some((*tap, needs(*field)))
            }
            TimeOutput::Balance
            | TimeOutput::PortSignals
            | TimeOutput::FarField(_)
            | TimeOutput::Nothing => None,
        }
    }

    pub fn record(&mut self, fields: &impl Fields<f64>, times: Times, signal: f64, dt: f64) {
        match self {
            TimeOutput::Probe {
                electric,
                weights,
                tap,
                frame,
                start,
                step,
                values,
                dft,
                frequencies,
                band,
                conversion,
                every,
                ..
            } => {
                let time = if *electric { times.e } else { times.h };
                // H before the first step is not a sample.
                if time < 0.0 {
                    return;
                }
                fields.sample(*tap, frame);
                let value = weighted(if *electric { &frame.e } else { &frame.h }, weights);
                start.get_or_insert(time);
                values.push(value);
                dft.get_or_insert_with(|| Dft::new(frequencies, time, *step).every(*every))
                    .add(value);
                if let Some(band) = band {
                    band.add(value, time, *step);
                }
                if let Some((_, transform)) = conversion {
                    transform.add(value, time, *step);
                }
            }
            TimeOutput::Frequency {
                tap,
                frame,
                frequency,
                sums,
                spectrum,
                every,
                steps,
                ..
            } => {
                let taken = steps.is_multiple_of(*every);
                *steps += 1;
                if !taken {
                    return;
                }
                fields.sample(*tap, frame);
                let angular = -2.0 * PI * *frequency;
                let weight = Complex::new(*every as f64, 0.0);
                let phase = Complex::cis(angular * times.e) * weight;
                sums.add(frame, phase, Complex::cis(angular * times.h) * weight);
                *spectrum += phase * signal;
            }
            TimeOutput::Times {
                field,
                tap,
                frame,
                start,
                end,
                every,
                steps,
                first,
                before,
                limit,
                times: taken,
                rows,
                packed,
                normals,
                ..
            } => {
                let timing = timing(*field);
                let time = match timing {
                    Timing::Electric => times.e,
                    Timing::Magnetic | Timing::Both => times.h,
                };
                let step = *steps;
                *steps += 1;
                let mut full = None;
                // Snapshots on every `every`th step up to its end, the
                // next one `(taken − taken so far)·every` steps away.
                let open = |taken: usize, due_at: f64| {
                    taken < *limit && end.is_none_or(|end| due_at <= end + dt / 2.0)
                };
                let due = |step: usize, time: f64, first: Option<usize>| match first {
                    None => time >= *start - dt / 2.0,
                    Some(first) => (step - first).is_multiple_of(*every),
                };
                if open(taken.len(), time) && due(step, time, *first) {
                    first.get_or_insert(step);
                    fields.sample(*tap, frame);
                    if timing == Timing::Both && before.len() == frame.e.len() {
                        for (e, before) in frame.e.iter_mut().zip(before.iter()) {
                            *e = std::array::from_fn(|k| 0.5 * (e[k] + before[k]));
                        }
                    }
                    taken.push(time);
                    let rows = if field.is_scalar() {
                        &mut rows[..1]
                    } else {
                        &mut rows[..]
                    };
                    for i in 0..frame.e.len() {
                        let normal = normals.get(i).copied().unwrap_or_default();
                        let values = instantaneous(*field, frame, i, normal);
                        for (row, value) in rows.iter_mut().zip(values) {
                            row.push(value);
                        }
                    }
                    for (row, packed) in rows.iter_mut().zip(packed.iter_mut()) {
                        packed.push_real(row);
                        row.clear();
                    }
                    let held = packed
                        .iter()
                        .filter(|packed| !packed.is_spilled())
                        .map(Packed::bytes)
                        .sum::<usize>();
                    if held >= MAX_SERIES_BYTES {
                        full = Some(taken.len());
                    }
                }
                // E for the next step's snapshot, at H's time between them.
                before.clear();
                if timing == Timing::Both
                    && open(taken.len(), time + dt)
                    && due(step + 1, time + dt, *first)
                {
                    // A snapshot this step averaged its E: sample afresh.
                    fields.sample(*tap, frame);
                    before.extend_from_slice(&frame.e);
                }
                if let Some(taken) = full {
                    *limit = taken;
                }
            }
            TimeOutput::FarField(recording) => recording.record(fields, times, signal),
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
                normals,
                frequency,
                precision,
                sums,
                spectrum,
                ..
            } => {
                let points = grid_points(&grid);
                let phasors = (0..points).map(|i| sums.at(i, spectrum));
                snapshot(field, frequency, precision, grid, &normals, phasors)
            }
            TimeOutput::Times {
                field,
                grid,
                times,
                packed,
                ..
            } => {
                let shape = [vec![times.len()], grid_shape(&grid)].concat();
                let mut arrays = packed.into_iter().map(|packed| {
                    Array::new(shape.clone(), field.unit(), ArrayData::Packed(packed))
                });
                let mut array = || arrays.next().expect("a packed array per component");
                if field.is_scalar() {
                    return Some(OutputData::ScalarSeries(ScalarSeries {
                        times: Array::real("s", times),
                        grid,
                        values: array(),
                    }));
                }
                let [x, y, z] = [array(), array(), array()];
                OutputData::FieldSeries(FieldSeries {
                    times: Array::real("s", times),
                    grid,
                    x,
                    y,
                    z,
                })
            }
            TimeOutput::Balance
            | TimeOutput::PortSignals
            | TimeOutput::FarField(_)
            | TimeOutput::Nothing => return None,
        })
    }
}

// One per output: their sizes do not matter.
#[allow(clippy::large_enum_variant)]
pub(super) enum FrequencyOutput {
    Probe {
        electric: bool,
        weights: Vec<[f64; 3]>,
        unit: &'static str,
        tap: usize,
        frame: Frame<Complex>,
        values: Vec<Complex>,
    },
    Frequency {
        field: MonitorField,
        tap: usize,
        grid: Grid<Array>,
        normals: Vec<[f64; 3]>,
        frame: Frame<Complex>,
        frequency: f64,
        precision: Encoding,
        solved: bool,
    },
    Balance,
    Nothing,
}

impl FrequencyOutput {
    pub fn new(
        kind: &OutputKind<ExpressionValue>,
        tap: Option<&super::Tapped>,
        frequencies: &[f64],
    ) -> Self {
        let Some((tap, grid, lengths)) = tap else {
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
                weights: vec![unit_vector(*which)],
                unit: probe_unit(*field),
                tap: *tap,
                frame: Frame::new(points),
                values: vec![Complex::ZERO; frequencies.len()],
            },
            OutputKind::Voltage { .. } | OutputKind::Current { .. } => {
                let electric = matches!(kind, OutputKind::Voltage { .. });
                FrequencyOutput::Probe {
                    electric,
                    weights: lengths.clone(),
                    unit: if electric { "V" } else { "A" },
                    tap: *tap,
                    frame: Frame::new(points),
                    values: vec![Complex::ZERO; frequencies.len()],
                }
            }
            OutputKind::FieldMonitor {
                field,
                at: Sampling::Frequency { frequency },
                precision,
                ..
            } => FrequencyOutput::Frequency {
                field: *field,
                tap: *tap,
                grid: grid.clone(),
                normals: surface_normals(grid),
                frame: Frame::new(points),
                frequency: constant(frequency),
                precision: *precision,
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
                weights,
                tap,
                frame,
                values,
                ..
            } => {
                if let Some(index) = index {
                    fields.sample(*tap, frame);
                    values[index] = weighted(if *electric { &frame.e } else { &frame.h }, weights);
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
                normals,
                frame,
                frequency,
                precision,
                solved: true,
                ..
            } => {
                let phasors = (0..frame.e.len()).map(|i| Phasors::of(&frame, i));
                snapshot(field, frequency, precision, grid, &normals, phasors)
            }
            _ => return None,
        })
    }
}

fn snapshot(
    field: MonitorField,
    frequency: f64,
    precision: Encoding,
    grid: Grid<Array>,
    normals: &[[f64; 3]],
    phasors: impl Iterator<Item = Phasors>,
) -> OutputData<Array> {
    let shape = grid_shape(&grid);
    let angular = 2.0 * PI * frequency;
    let normal = |i: usize| normals.get(i).copied().unwrap_or_default();
    if field == MonitorField::SurfaceCharge {
        // Linear in the fields: a phasor, not an average.
        let values = phasors
            .enumerate()
            .map(|(i, at)| complex_dot(normal(i), at.d))
            .collect();
        return OutputData::ScalarSnapshot(ScalarSnapshot {
            frequency,
            grid,
            values: packed(shape, field.unit(), ArrayData::Complex(values), precision),
        });
    }
    if field.is_scalar() {
        let values = phasors.map(|at| average(field, &at, angular)).collect();
        return OutputData::ScalarSnapshot(ScalarSnapshot {
            frequency,
            grid,
            values: packed(shape, field.unit(), ArrayData::Real(values), precision),
        });
    }
    let mut columns: [Vec<Complex>; 3] = Default::default();
    for (i, at) in phasors.enumerate() {
        for (column, value) in columns.iter_mut().zip(phasor(field, &at, normal(i))) {
            column.push(value);
        }
    }
    let [x, y, z] = columns.map(|column| {
        packed(
            shape.clone(),
            field.unit(),
            ArrayData::Complex(column),
            precision,
        )
    });
    OutputData::FieldSnapshot(FieldSnapshot {
        frequency,
        grid,
        x,
        y,
        z,
    })
}

/// A snapshot packed as one frame.
fn packed(shape: Vec<usize>, unit: &str, data: ArrayData, precision: Encoding) -> Array {
    let values = data.len();
    Array::new(
        shape,
        unit,
        ArrayData::Packed(Packed::of(&data, precision, values)),
    )
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// Re(a·b*).
fn real_dot(a: [Complex; 3], b: [Complex; 3]) -> f64 {
    a.iter().zip(b).map(|(a, b)| (*a * b.conj()).re).sum()
}

/// A monitored quantity at point `i` of `frame`, at one time: a vector, or
/// a scalar in its first component.
/// On a surface, `normal` is the cell's, out of the conductor.
fn instantaneous(field: MonitorField, frame: &Frame<f64>, i: usize, normal: [f64; 3]) -> [f64; 3] {
    let (e, h) = (frame.e[i], frame.h[i]);
    match field {
        MonitorField::E => e,
        MonitorField::H => h,
        MonitorField::CurrentDensity => e.map(|value| frame.sigma[i] * value),
        MonitorField::PowerFlow => [
            e[1] * h[2] - e[2] * h[1],
            e[2] * h[0] - e[0] * h[2],
            e[0] * h[1] - e[1] * h[0],
        ],
        MonitorField::ElectricEnergyDensity => [0.5 * dot(e, frame.d[i]), 0.0, 0.0],
        MonitorField::MagneticEnergyDensity => [0.5 * dot(h, frame.b[i]), 0.0, 0.0],
        // The conduction losses: a polarization gives back part of what it
        // takes within a period.
        MonitorField::PowerLossDensity => [
            frame.sigma[i] * dot(e, e) + frame.sigma_m[i] * dot(h, h),
            0.0,
            0.0,
        ],
        MonitorField::SurfaceCurrent => cross(normal, h),
        MonitorField::SurfaceCharge => [dot(normal, frame.d[i]), 0.0, 0.0],
    }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// a·b for a real `a`.
fn complex_dot(a: [f64; 3], b: [Complex; 3]) -> Complex {
    b[0] * a[0] + b[1] * a[1] + b[2] * a[2]
}

/// A surface grid's normals, one per cell; empty for any other grid.
fn surface_normals(grid: &Grid<Array>) -> Vec<[f64; 3]> {
    let Grid::Surface { normals, .. } = grid else {
        return Vec::new();
    };
    match &normals.data {
        ArrayData::Real(values) => values.as_chunks::<3>().0.to_vec(),
        _ => Vec::new(),
    }
}

/// The phasor of a vector quantity; the power flow is the complex Poynting
/// vector ½ E × H*.
fn phasor(field: MonitorField, at: &Phasors, normal: [f64; 3]) -> [Complex; 3] {
    match field {
        MonitorField::H => at.h,
        MonitorField::SurfaceCurrent => {
            let (n, h) = (normal, at.h);
            [
                h[2] * n[1] - h[1] * n[2],
                h[0] * n[2] - h[2] * n[0],
                h[1] * n[0] - h[0] * n[1],
            ]
        }
        MonitorField::CurrentDensity => at.current,
        MonitorField::PowerFlow => {
            let (e, h) = (at.e, at.h.map(Complex::conj));
            [
                (e[1] * h[2] - e[2] * h[1]) * 0.5,
                (e[2] * h[0] - e[0] * h[2]) * 0.5,
                (e[0] * h[1] - e[1] * h[0]) * 0.5,
            ]
        }
        _ => at.e,
    }
}

/// The average over a period of a scalar quantity, at angular frequency
/// `angular`. The polarization currents are jωP and jωμ₀M.
fn average(field: MonitorField, at: &Phasors, angular: f64) -> f64 {
    let rate = |values: [Complex; 3]| values.map(|value| value * Complex::new(0.0, angular));
    let sum = |a: [Complex; 3], b: [Complex; 3]| [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
    match field {
        MonitorField::ElectricEnergyDensity => 0.25 * real_dot(at.e, at.d),
        MonitorField::MagneticEnergyDensity => 0.25 * real_dot(at.h, at.b),
        MonitorField::PowerLossDensity => {
            0.5 * real_dot(sum(at.current, rate(at.p)), at.e)
                + 0.5 * real_dot(sum(at.magnetic_current, rate(at.m)), at.h)
        }
        _ => f64::NAN,
    }
}

/// The shape of a grid's values.
fn grid_shape(grid: &Grid<Array>) -> Vec<usize> {
    match grid {
        Grid::Rectilinear { x, y, z, .. } => [x, y, z]
            .into_iter()
            .flatten()
            .map(|axis| axis.data.len())
            .collect(),
        Grid::Points { positions } => vec![positions.shape[0]],
        Grid::Surface { areas, .. } => vec![areas.data.len()],
    }
}

pub(super) fn grid_points(grid: &Grid<Array>) -> usize {
    grid_shape(grid).iter().product()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A time monitor of E over `points` points along z, every 2 steps from
    /// step 3, with at most `limit` snapshots, after `steps` recorded steps.
    fn monitor(points: usize, limit: usize, steps: usize) -> TimeOutput {
        let taken = steps.saturating_sub(3).div_ceil(2).min(limit);
        TimeOutput::Times {
            field: MonitorField::E,
            tap: 0,
            normals: Vec::new(),
            grid: Grid::Rectilinear {
                x: None,
                y: None,
                z: Some(Array::real("m", vec![0.0; points])),
                materials: None,
            },
            frame: monitor_frame(MonitorField::E, points),
            start: 0.0,
            end: None,
            every: 2,
            steps,
            first: Some(3),
            before: Vec::new(),
            limit,
            times: (0..taken).map(|k| k as f64 * 2e-12).collect(),
            rows: Default::default(),
            packed: Vec::new(),
        }
    }

    #[test]
    fn a_time_monitor_knows_when_its_limit_cut_it_short() {
        // Snapshots at steps 3, 5, 7 and 9: the limit, with the run ending
        // before step 11 was due, or going on past it.
        let full = monitor(10, 4, 10).series_kept().unwrap();
        assert_eq!(
            full,
            SeriesKept {
                snapshots: 4,
                values: 4 * 10 * 3,
                bytes: 0,
                last: 6e-12,
                cut: false
            }
        );
        assert!(monitor(10, 4, 12).series_kept().unwrap().cut);
        assert!(!monitor(10, 5, 12).series_kept().unwrap().cut);
    }
}

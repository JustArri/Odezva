//! Recording outputs during a run.
//!
//! Probes keep every time step, and a DFT for their spectrum. Frequency monitors run a DFT of the field
//! and of the signal, and divide: the result is the steady-state phasor for
//! the excitation's signal replaced by `cos(2πft)` (amplitude kept), with
//! `x(t) = Re(X e^{jωt})`. Time monitors take snapshots at the first step at
//! or after each sample time; H is half a step later than E.

use super::{
    grid::{End, Grid},
    spectral::Dft,
};
use crate::{
    data::{
        excitation::Polarization,
        output::{Component, MonitorField, OutputKind, ProbeField, Sampling},
    },
    expressions::engine::ExpressionValue,
    jobs::results::{
        Array, ArrayData, Complex, FieldSeries, FieldSnapshot, OutputData, Spectrum, TimeSignal,
    },
};
use std::{
    f64::consts::PI,
    ops::{Add, Mul},
};

/// At most this many values (snapshots × points) per time monitor.
const MAX_SERIES_VALUES: usize = 100_000_000;

pub(super) enum Recorder {
    Probe {
        electric: bool,
        unit: &'static str,
        /// The field's sign in the requested component (0 when the run's
        /// polarization has none).
        factor: f64,
        /// The sample index and the weight of the next one.
        at: (usize, f64),
        start: Option<f64>,
        step: f64,
        values: Vec<f64>,
        dft: Dft,
    },
    Frequency {
        field: MonitorField,
        polarization: Polarization,
        frequency: f64,
        e: Vec<Complex>,
        h: Vec<Complex>,
        spectrum: Complex,
    },
    Times {
        field: MonitorField,
        polarization: Polarization,
        targets: Vec<f64>,
        times: Vec<f64>,
        rows: [Vec<f64>; 3],
    },
    /// Nothing per excitation (S-parameters).
    Nothing,
}

impl Recorder {
    /// `frequencies` are those of probe spectra, Hz.
    pub fn new(
        grid: &Grid,
        kind: &OutputKind<ExpressionValue>,
        polarization: Polarization,
        frequencies: &[f64],
    ) -> Self {
        let value = |value: &ExpressionValue| value.constant().unwrap_or_default();
        match kind {
            OutputKind::FieldProbe {
                field,
                component,
                position,
            } => {
                let z = position.z.as_ref().map(value).unwrap_or_default();
                let (electric, unit, factor, at) = match field {
                    ProbeField::E => (
                        true,
                        "V/m",
                        match (component, polarization) {
                            (Component::X, Polarization::X) | (Component::Y, Polarization::Y) => {
                                1.0
                            }
                            _ => 0.0,
                        },
                        locate(&grid.x, z),
                    ),
                    ProbeField::H => {
                        let centers: Vec<f64> = (0..grid.h.len()).map(|j| grid.center(j)).collect();
                        (
                            false,
                            "A/m",
                            match (component, polarization) {
                                (Component::Y, Polarization::X) => 1.0,
                                (Component::X, Polarization::Y) => -1.0,
                                _ => 0.0,
                            },
                            locate(&centers, z),
                        )
                    }
                };
                // E is sampled from t = 0, H from dt/2.
                let first = if electric { 0.0 } else { grid.dt / 2.0 };
                Recorder::Probe {
                    electric,
                    unit,
                    factor,
                    at,
                    start: None,
                    step: grid.dt,
                    values: Vec::new(),
                    dft: Dft::new(frequencies, first, grid.dt),
                }
            }
            OutputKind::FieldMonitor {
                field,
                at: Sampling::Frequency { frequency },
            } => Recorder::Frequency {
                field: *field,
                polarization,
                frequency: value(frequency),
                e: vec![Complex::ZERO; grid.nodes()],
                h: vec![Complex::ZERO; grid.h.len()],
                spectrum: Complex::ZERO,
            },
            OutputKind::FieldMonitor {
                field,
                at: Sampling::Times { start, end, step },
            } => {
                let (start, end, step) = (value(start), value(end), value(step));
                let points = grid.last - grid.first + 1;
                let limit = MAX_SERIES_VALUES / points;
                let targets = (0..)
                    .map(|n| start + n as f64 * step)
                    .take_while(|&time| time <= end * (1.0 + 1e-12))
                    .take(limit)
                    .collect();
                Recorder::Times {
                    field: *field,
                    polarization,
                    targets,
                    times: Vec::new(),
                    rows: Default::default(),
                }
            }
            OutputKind::SParameters { .. } => Recorder::Nothing,
        }
    }

    /// After an H update; `time` is H's time.
    pub fn record_h(&mut self, h: &[f64], time: f64) {
        match self {
            Recorder::Probe {
                electric: false,
                factor,
                at,
                start,
                values,
                dft,
                ..
            } => {
                start.get_or_insert(time);
                let value = *factor * interpolate(h, *at);
                values.push(value);
                dft.add(value);
            }
            Recorder::Frequency {
                h: sums, frequency, ..
            } => {
                let phase = Complex::cis(-2.0 * PI * *frequency * time);
                for (sum, value) in sums.iter_mut().zip(h) {
                    *sum += phase * *value;
                }
            }
            _ => {}
        }
    }

    /// After an E update; `time` is E's time, `signal` the signal's value
    /// then and `sigma` the conductivity of each node (without the PML's).
    pub fn record_e(
        &mut self,
        grid: &Grid,
        e: &[f64],
        h: &[f64],
        sigma: &[f64],
        time: f64,
        signal: f64,
    ) {
        match self {
            Recorder::Probe {
                electric: true,
                factor,
                at,
                start,
                values,
                dft,
                ..
            } => {
                start.get_or_insert(time);
                let value = *factor * interpolate(e, *at);
                values.push(value);
                dft.add(value);
            }
            Recorder::Frequency {
                field,
                e: sums,
                frequency,
                spectrum,
                ..
            } => {
                let phase = Complex::cis(-2.0 * PI * *frequency * time);
                // The current density's transform is taken of σE itself, so
                // a conductivity that changes in time is accounted for.
                if *field == MonitorField::CurrentDensity {
                    for ((sum, value), sigma) in sums.iter_mut().zip(e).zip(sigma) {
                        *sum += phase * (*value * *sigma);
                    }
                } else {
                    for (sum, value) in sums.iter_mut().zip(e) {
                        *sum += phase * *value;
                    }
                }
                *spectrum += phase * signal;
            }
            Recorder::Times {
                field,
                polarization,
                targets,
                times,
                rows,
            } => {
                while times.len() < targets.len() && time >= targets[times.len()] - grid.dt / 2.0 {
                    times.push(time);
                    for (i, &e) in e.iter().enumerate().take(grid.last + 1).skip(grid.first) {
                        let values =
                            components(*field, *polarization, e, node_h(grid, h, i, 0.0), sigma[i]);
                        for (row, value) in rows.iter_mut().zip(values) {
                            row.push(value);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// `signal` is the DFT of the excitation signal at E's steps, over
    /// `frequencies`.
    pub fn finish(
        self,
        grid: &Grid,
        signal: &Dft,
        frequencies: &[f64],
    ) -> Option<OutputData<Array>> {
        let positions = || Array::real("m", grid.x[grid.first..=grid.last].to_vec());
        Some(match self {
            Recorder::Probe {
                unit,
                start,
                step,
                values,
                dft,
                ..
            } => OutputData::TimeSignal(TimeSignal {
                start: start.unwrap_or_default(),
                step,
                values: Array::real(unit, values),
                spectrum: Some(Spectrum {
                    frequencies: Array::real("Hz", frequencies.to_vec()),
                    values: Array::complex(unit, dft.divided_by(signal)),
                }),
            }),
            Recorder::Frequency {
                field,
                polarization,
                frequency,
                e,
                h,
                spectrum,
            } => {
                let mut columns: [Vec<Complex>; 3] = Default::default();
                for (i, &e) in e.iter().enumerate().take(grid.last + 1).skip(grid.first) {
                    let values = phasor_components(
                        field,
                        polarization,
                        e / spectrum,
                        node_h(grid, &h, i, Complex::ZERO) / spectrum,
                        // The E sums already hold σE.
                        1.0,
                    );
                    for (column, value) in columns.iter_mut().zip(values) {
                        column.push(value);
                    }
                }
                let [x, y, z] = columns.map(|column| Array::complex(field.unit(), column));
                OutputData::FieldSnapshot(FieldSnapshot {
                    frequency,
                    positions: positions(),
                    x,
                    y,
                    z,
                })
            }
            Recorder::Times {
                field, times, rows, ..
            } => {
                let points = grid.last - grid.first + 1;
                let shape = vec![times.len(), points];
                let [x, y, z] =
                    rows.map(|row| Array::new(shape.clone(), field.unit(), ArrayData::Real(row)));
                OutputData::FieldSeries(FieldSeries {
                    times: Array::real("s", times),
                    positions: positions(),
                    x,
                    y,
                    z,
                })
            }
            Recorder::Nothing => return None,
        })
    }
}

/// The interval of sorted `points` that holds `z`, and `z`'s weight towards
/// its end; clamped to the ends.
fn locate(points: &[f64], z: f64) -> (usize, f64) {
    let last = points.len() - 1;
    if z <= points[0] {
        return (0, 0.0);
    }
    if z >= points[last] {
        return (last, 0.0);
    }
    let i = points.partition_point(|&point| point <= z) - 1;
    (i, (z - points[i]) / (points[i + 1] - points[i]))
}

fn interpolate(values: &[f64], (i, weight): (usize, f64)) -> f64 {
    if weight == 0.0 {
        values[i]
    } else {
        values[i] * (1.0 - weight) + values[i + 1] * weight
    }
}

/// H at node `i`, interpolated between the adjacent cell centres; zero on a
/// magnetic wall.
fn node_h<T: Copy + Add<Output = T> + Mul<f64, Output = T>>(
    grid: &Grid,
    h: &[T],
    i: usize,
    zero: T,
) -> T {
    let cells = h.len();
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
            h[l] * (hr / (hl + hr)) + h[r] * (hl / (hl + hr))
        }
        (Some(only), None) if grid.high != End::Magnetic => h[only],
        (None, Some(only)) if grid.low != End::Magnetic => h[only],
        _ => zero,
    }
}

/// x, y, z of a monitored quantity from the run's E and H (H = Hᵧ for an
/// x-polarized run, −Hₓ for a y-polarized one).
fn components(
    field: MonitorField,
    polarization: Polarization,
    e: f64,
    h: f64,
    sigma: f64,
) -> [f64; 3] {
    let (ex, ey, hx, hy) = match polarization {
        Polarization::X => (e, 0.0, 0.0, h),
        Polarization::Y => (0.0, e, -h, 0.0),
    };
    match field {
        MonitorField::E => [ex, ey, 0.0],
        MonitorField::H => [hx, hy, 0.0],
        MonitorField::CurrentDensity => [sigma * ex, sigma * ey, 0.0],
        MonitorField::PowerFlow => [0.0, 0.0, ex * hy - ey * hx],
    }
}

/// The phasor form of [`components`]; the power flow is the complex
/// Poynting vector ½ E × H*.
fn phasor_components(
    field: MonitorField,
    polarization: Polarization,
    e: Complex,
    h: Complex,
    sigma: f64,
) -> [Complex; 3] {
    let zero = Complex::ZERO;
    let (ex, ey, hx, hy) = match polarization {
        Polarization::X => (e, zero, zero, h),
        Polarization::Y => (zero, e, h * -1.0, zero),
    };
    match field {
        MonitorField::E => [ex, ey, zero],
        MonitorField::H => [hx, hy, zero],
        MonitorField::CurrentDensity => [ex * sigma, ey * sigma, zero],
        MonitorField::PowerFlow => [zero, zero, (ex * hy.conj() - ey * hx.conj()) * 0.5],
    }
}

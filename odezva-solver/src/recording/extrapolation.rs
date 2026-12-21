//! Stopping a time-domain run early and completing its transforms from
//! the modes its signals ring with. See `book/src/design/extrapolation.md`.

use super::{spectral::Dft, waves::Recorded};
use crate::jobs::{
    resonances::{MAX_ORDER, MAX_SAMPLES, Modes, Span, fit_modes},
    results::Complex,
};

/// A signal this far below its peak (in energy) needs no extrapolation.
const DECAYED: f64 = 1e-8;

/// Whether `signal` has died out: its latest tenth since `after` (s) is
/// far below its peak.
pub fn decayed(signal: &Recorded, after: f64) -> bool {
    let values = signal.values;
    let first = ((after - signal.start) / signal.step).ceil().max(0.0) as usize;
    if first >= values.len() {
        return false;
    }
    let peak = values.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    let recent = &values[values.len() - (values.len() - first).div_ceil(10)..];
    let now = recent.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    peak == 0.0 || now * now <= DECAYED * peak * peak
}

/// How many periods of a run's highest frequency after its drives end the
/// spectra are first checked, and at least between checks. Short: two
/// checks must agree, and later ones are a quarter of the ringing apart.
pub const CHECK_PERIODS: f64 = 3.0;

/// The arithmetic one check takes per signal, roughly: the QR of the fit's
/// matrix, and as much again for the roots and amplitudes.
pub const CHECK_WORK: f64 = 4.0 * MAX_SAMPLES as f64 * (MAX_ORDER * MAX_ORDER) as f64;

/// The modes `signal` rings with from `after` (s) to its end, over the band
/// from DC to `top` (Hz).
pub fn modes(signal: &Recorded, after: f64, top: f64) -> Result<Modes, String> {
    let band = Span {
        start: 0.0,
        end: top,
    };
    let fit = fit_modes(signal.values, signal.start, signal.step, band, after, true);
    fit.map(|fit| fit.modes)
}

/// The signal's spectrum completed by `modes`, divided by the reference
/// signal's: the estimate an S-parameter or a probe spectrum would get.
pub fn estimate(transform: &Dft, modes: &Modes, reference: &Dft) -> Vec<Complex> {
    transform
        .sums()
        .iter()
        .zip(transform.tail(modes))
        .zip(reference.sums())
        .map(|((&sum, tail), &reference)| (sum + tail) / reference)
        .collect()
}

/// How far `current` moved from `previous`, against its largest value.
pub fn change(previous: &[Complex], current: &[Complex]) -> f64 {
    let largest = current.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    if largest == 0.0 {
        return 0.0;
    }
    let moved = previous
        .iter()
        .zip(current)
        .map(|(&a, &b)| (a - b).abs())
        .fold(0.0, f64::max);
    moved / largest
}

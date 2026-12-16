//! Resonances: the frequencies, decay rates and quality factors of a
//! structure's modes, whatever found them. Today they are fitted to time
//! signals. See `book/src/design/resonances.md`.

use crate::jobs::results::Complex;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// One mode of a structure.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resonance {
    /// Hz.
    pub frequency: f64,

    /// α, 1/s: the amplitude falls as e^(−αt).
    pub decay_rate: f64,

    /// π f / α.
    pub q: f64,

    /// At the fit window's start, in the signal's unit; absent where the
    /// source measures none, as an eigenmode solver.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amplitude: Option<f64>,

    /// rad, of `amplitude · cos(2πf(t − t₀) + phase)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<f64>,
}

/// From `start` to `end`.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub start: f64,
    pub end: f64,
}

/// The resonances within a band, and how they were found.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resonances {
    /// Hz.
    pub band: Span,

    /// The time signal's stretch that was fitted, s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<Span>,

    /// ‖x − fit‖ / ‖x‖ over the window, within the band.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub residual: Option<f64>,

    /// Decaying modes within the band, by frequency.
    pub resonances: Vec<Resonance>,
}

/// Samples per band width after decimation.
const OVERSAMPLING: f64 = 8.0;

/// Stages of the moving average before decimating: aliases fall by about
/// 100 dB.
const STAGES: i32 = 6;

const MAX_SAMPLES: usize = 2000;
const MAX_ORDER: usize = 60;

/// Fits decaying sinusoids within `band` (Hz) to `values`, sampled every
/// `step` from `start` (s), using the samples from `window_start` on.
pub fn fit_time_signal(
    values: &[f64],
    start: f64,
    step: f64,
    band: Span,
    window_start: f64,
) -> Result<Resonances, String> {
    if !(band.start >= 0.0 && band.end > band.start && band.end.is_finite()) {
        return Err(format!(
            "the band must be positive and increasing, not {} to {} Hz",
            band.start, band.end
        ));
    }
    if step.is_nan() || step <= 0.0 {
        return Err("the signal has no time step".into());
    }
    // A window starting on a sample keeps it despite rounding.
    let first = ((window_start - start) / step - 1e-6).ceil().max(0.0) as usize;
    if first >= values.len() {
        return Err(format!(
            "the window starts at {window_start:e} s, after the signal ends"
        ));
    }
    let samples = &values[first..];
    let time = |n: usize| start + (first + n) as f64 * step;

    // A band reaching near DC is fitted whole, as a real signal: mixing it
    // down would fold its negative frequencies into it.
    let width = band.end - band.start;
    let (center, half) = if band.start < width / 3.0 {
        (0.0, band.end)
    } else {
        (band.start + width / 2.0, width / 2.0)
    };
    let factor = ((1.0 / (step * OVERSAMPLING * half)).floor() as usize).max(1);
    let mixed: Vec<Complex> = samples
        .iter()
        .enumerate()
        .map(|(n, &x)| Complex::cis(-2.0 * PI * center * time(n)) * x)
        .collect();
    let mut filtered = mixed;
    if factor > 1 {
        for _ in 0..STAGES {
            filtered = moving_average(&filtered, factor);
        }
    }
    // Sample m of the decimated signal is sample `offset + m·factor` of
    // the window.
    let offset = if factor > 1 {
        STAGES as usize * (factor - 1)
    } else {
        0
    };
    let data: Vec<Complex> = filtered
        .iter()
        .step_by(factor)
        .take(MAX_SAMPLES)
        .copied()
        .collect();
    let count = data.len();
    if count < 12 {
        return Err(format!(
            "the window holds {count} samples at the band's width, too few to fit"
        ));
    }
    let dt = factor as f64 * step;
    let first_time = time(offset);
    let last_time = time(offset + (count - 1) * factor);
    let norm = data.iter().map(|x| x.abs().powi(2)).sum::<f64>().sqrt();
    let mut result = Resonances {
        band,
        window: Some(Span {
            start: time(0),
            end: last_time,
        }),
        residual: Some(0.0),
        resonances: Vec::new(),
    };
    if norm == 0.0 {
        return Ok(result);
    }

    // Kumaresan–Tufts: backward linear prediction, solved by truncated SVD.
    // The modes' roots of 1 − Σ bₖ zᵏ lie inside the unit circle, the
    // extraneous ones outside.
    let order = (count / 3).min(MAX_ORDER);
    let rows = count - order;
    let mut matrix = vec![Complex::default(); rows * order];
    for n in 0..rows {
        for k in 0..order {
            matrix[n * order + k] = data[n + k + 1];
        }
    }
    let prediction = least_squares(&matrix, rows, order, &data[..rows], 1e-9);
    let mut polynomial = vec![Complex::new(1.0, 0.0)];
    polynomial.extend(prediction.iter().map(|&b| b * -1.0));
    let poles: Vec<Complex> = roots(&polynomial)
        .into_iter()
        .filter(|z| z.abs() < 1.0 && z.abs() > 1e-12)
        .collect();
    if poles.is_empty() {
        result.residual = Some(1.0);
        return Ok(result);
    }

    // Amplitudes by least squares on the modes found.
    let mut vandermonde = vec![Complex::default(); count * poles.len()];
    for (i, &z) in poles.iter().enumerate() {
        let mut power = Complex::new(1.0, 0.0);
        for m in 0..count {
            vandermonde[m * poles.len() + i] = power;
            power = power * z;
        }
    }
    let amplitudes = least_squares(&vandermonde, count, poles.len(), &data, 1e-12);
    let error = (0..count)
        .map(|m| {
            let fit = (0..poles.len()).fold(Complex::default(), |sum, i| {
                sum + vandermonde[m * poles.len() + i] * amplitudes[i]
            });
            (data[m] - fit).abs().powi(2)
        })
        .sum::<f64>()
        .sqrt();
    result.residual = Some(error / norm);

    for (&z, &c) in poles.iter().zip(&amplitudes) {
        // z = e^(s Δt) with s = −α + j2πν, ν relative to the center.
        let s = Complex::new(z.abs().ln(), z.arg()) * (1.0 / dt);
        let frequency = center + s.im / (2.0 * PI);
        if frequency <= 0.0 || frequency < band.start || frequency > band.end {
            continue;
        }
        let decay_rate = -s.re;
        // c = H(s) (A/2) e^(jφ) e^(−j2π f_c t₀) e^(s (τ₀ − t₀)), t₀ the
        // window's start and τ₀ the first decimated sample's time.
        let response = if factor > 1 {
            average_response(s, step, factor).powi_complex(STAGES)
        } else {
            Complex::new(1.0, 0.0)
        };
        let phasor = c
            / (response
                * Complex::cis(-2.0 * PI * center * time(0))
                * (s * (first_time - time(0))).exp());
        result.resonances.push(Resonance {
            frequency,
            decay_rate,
            q: PI * frequency / decay_rate,
            amplitude: Some(2.0 * phasor.abs()),
            phase: Some(phasor.arg()),
        });
    }
    result
        .resonances
        .sort_by(|a, b| a.frequency.total_cmp(&b.frequency));
    Ok(result)
}

/// Means of `length` consecutive values: entry i averages i to i + length − 1.
fn moving_average(values: &[Complex], length: usize) -> Vec<Complex> {
    if values.len() < length {
        return Vec::new();
    }
    let scale = 1.0 / length as f64;
    let mut sum = values[..length]
        .iter()
        .fold(Complex::default(), |sum, &x| sum + x);
    let mut out = Vec::with_capacity(values.len() - length + 1);
    out.push(sum * scale);
    for i in length..values.len() {
        sum = sum + values[i] - values[i - length];
        out.push(sum * scale);
    }
    out
}

/// What a moving average of `length` samples `step` apart does to e^(st),
/// referred to its last sample: (1/L) Σₖ e^(−s k step).
fn average_response(s: Complex, step: f64, length: usize) -> Complex {
    let mut sum = Complex::default();
    let decay = (s * -step).exp();
    let mut term = Complex::new(1.0, 0.0);
    for _ in 0..length {
        sum += term;
        term = term * decay;
    }
    sum * (1.0 / length as f64)
}

trait Power {
    fn powi_complex(self, n: i32) -> Self;
}

impl Power for Complex {
    fn powi_complex(self, n: i32) -> Self {
        (0..n).fold(Complex::new(1.0, 0.0), |product, _| product * self)
    }
}

/// The minimum-norm least-squares solution of `A x = b`, `A` row-major
/// `rows × cols`, with singular values below `tolerance` times the largest
/// dropped. A one-sided Jacobi SVD: the columns are rotated until they
/// are orthogonal.
fn least_squares(
    matrix: &[Complex],
    rows: usize,
    cols: usize,
    rhs: &[Complex],
    tolerance: f64,
) -> Vec<Complex> {
    let mut columns: Vec<Vec<Complex>> = (0..cols)
        .map(|j| (0..rows).map(|i| matrix[i * cols + j]).collect())
        .collect();
    let mut v: Vec<Vec<Complex>> = (0..cols)
        .map(|j| {
            let mut column = vec![Complex::default(); cols];
            column[j] = Complex::new(1.0, 0.0);
            column
        })
        .collect();
    let dot = |a: &[Complex], b: &[Complex]| {
        a.iter()
            .zip(b)
            .fold(Complex::default(), |sum, (&x, &y)| sum + x.conj() * y)
    };
    for _ in 0..60 {
        let mut rotated = false;
        for p in 0..cols {
            for q in p + 1..cols {
                let alpha = dot(&columns[p], &columns[p]).re;
                let beta = dot(&columns[q], &columns[q]).re;
                let gamma = dot(&columns[p], &columns[q]);
                let magnitude = gamma.abs();
                if magnitude <= 1e-15 * (alpha * beta).sqrt() || magnitude == 0.0 {
                    continue;
                }
                rotated = true;
                // Turn column q by γ's phase, then a real Jacobi rotation.
                let phase = (gamma * (1.0 / magnitude)).conj();
                let zeta = (beta - alpha) / (2.0 * magnitude);
                let t = zeta.signum() / (zeta.abs() + (1.0 + zeta * zeta).sqrt());
                let c = 1.0 / (1.0 + t * t).sqrt();
                let s = c * t;
                for vectors in [&mut columns, &mut v] {
                    let (left, right) = vectors.split_at_mut(q);
                    let (a, b) = (&mut left[p], &mut right[0]);
                    for (x, y) in a.iter_mut().zip(b.iter_mut()) {
                        let turned = *y * phase;
                        let (old_x, old_y) = (*x, turned);
                        *x = old_x * c - old_y * s;
                        *y = old_x * s + old_y * c;
                    }
                }
            }
        }
        if !rotated {
            break;
        }
    }
    let sigmas: Vec<f64> = columns
        .iter()
        .map(|column| dot(column, column).re.sqrt())
        .collect();
    let largest = sigmas.iter().copied().fold(0.0, f64::max);
    let mut solution = vec![Complex::default(); cols];
    for k in 0..cols {
        if sigmas[k] <= tolerance * largest || sigmas[k] == 0.0 {
            continue;
        }
        // uₖ = wₖ/σₖ; x += vₖ (uₖᴴ b)/σₖ.
        let weight = dot(&columns[k], rhs) * (1.0 / (sigmas[k] * sigmas[k]));
        for (x, &entry) in solution.iter_mut().zip(&v[k]) {
            *x += entry * weight;
        }
    }
    solution
}

/// The roots of Σ cₖ zᵏ by Aberth's iteration.
fn roots(coefficients: &[Complex]) -> Vec<Complex> {
    let largest = coefficients.iter().map(|c| c.abs()).fold(0.0, f64::max);
    let mut coefficients = coefficients.to_vec();
    while coefficients.len() > 1 && coefficients.last().unwrap().abs() <= 1e-14 * largest {
        coefficients.pop();
    }
    let degree = coefficients.len() - 1;
    if degree == 0 {
        return Vec::new();
    }
    let lead = coefficients[degree];
    let radius = (coefficients[0].abs() / lead.abs()).powf(1.0 / degree as f64);
    let radius = if radius.is_finite() && radius > 0.0 {
        radius
    } else {
        1.0
    };
    let mut z: Vec<Complex> = (0..degree)
        .map(|k| Complex::cis(2.0 * PI * k as f64 / degree as f64 + 0.4) * radius)
        .collect();
    let evaluate = |x: Complex| {
        let mut value = Complex::default();
        let mut derivative = Complex::default();
        for &c in coefficients.iter().rev() {
            derivative = derivative * x + value;
            value = value * x + c;
        }
        (value, derivative)
    };
    for _ in 0..500 {
        let mut moved = 0.0_f64;
        for i in 0..degree {
            let (value, derivative) = evaluate(z[i]);
            if value.abs() == 0.0 {
                continue;
            }
            let ratio = value / derivative;
            let repulsion = (0..degree)
                .filter(|&j| j != i)
                .fold(Complex::default(), |sum, j| {
                    sum + Complex::new(1.0, 0.0) / (z[i] - z[j])
                });
            let step = ratio / (Complex::new(1.0, 0.0) - ratio * repulsion);
            if step.re.is_finite() && step.im.is_finite() {
                z[i] = z[i] - step;
                moved = moved.max(step.abs() / z[i].abs().max(1e-300));
            }
        }
        if moved < 1e-15 {
            break;
        }
    }
    z
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Σ A e^(−αt) cos(2πft + φ) from t = 0, every `step`.
    fn ringing(modes: &[(f64, f64, f64, f64)], step: f64, count: usize) -> Vec<f64> {
        (0..count)
            .map(|n| {
                let t = n as f64 * step;
                modes
                    .iter()
                    .map(|&(f, alpha, a, phi)| {
                        a * (-alpha * t).exp() * (2.0 * PI * f * t + phi).cos()
                    })
                    .sum()
            })
            .collect()
    }

    fn band(start: f64, end: f64) -> Span {
        Span { start, end }
    }

    #[test]
    fn two_damped_cosines_come_back_exactly() {
        let modes = [(4.2e9, 3e7, 1.0, 0.3), (5.5e9, 8e7, 0.4, -1.1)];
        let step = 1e-12;
        let values = ringing(&modes, step, 20_000);
        let window = 1e-9;
        let fit = fit_time_signal(&values, 0.0, step, band(4e9, 6e9), window).unwrap();
        assert!(fit.residual.unwrap() < 1e-6, "residual {:?}", fit.residual);
        assert_eq!(fit.resonances.len(), 2, "{:?}", fit.resonances);
        for (found, &(f, alpha, a, phi)) in fit.resonances.iter().zip(&modes) {
            assert!((found.frequency / f - 1.0).abs() < 1e-9, "{found:?}");
            assert!((found.decay_rate / alpha - 1.0).abs() < 1e-6, "{found:?}");
            assert!((found.q / (PI * f / alpha) - 1.0).abs() < 1e-6);
            // At the window's start.
            assert_eq!(fit.window.unwrap().start, 1000.0 * step);
            let amplitude = a * (-alpha * window).exp();
            let phase = (2.0 * PI * f * window + phi).rem_euclid(2.0 * PI);
            assert!(
                (found.amplitude.unwrap() / amplitude - 1.0).abs() < 1e-6,
                "{found:?}"
            );
            let off = (found.phase.unwrap().rem_euclid(2.0 * PI) - phase).abs();
            assert!(off.min(2.0 * PI - off) < 1e-6, "{found:?} not {phase}");
        }
    }

    #[test]
    fn modes_outside_the_band_are_left_out() {
        let modes = [(4.2e9, 3e7, 1.0, 0.3), (8.5e9, 5e7, 2.0, 0.0)];
        let values = ringing(&modes, 1e-12, 20_000);
        let fit = fit_time_signal(&values, 0.0, 1e-12, band(4e9, 6e9), 0.0).unwrap();
        assert_eq!(fit.resonances.len(), 1, "{:?}", fit.resonances);
        assert!((fit.resonances[0].frequency / 4.2e9 - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_noisy_signal_still_gives_frequency_and_q() {
        let (f, alpha) = (3e9, 2e7);
        let mut values = ringing(&[(f, alpha, 1.0, 0.0)], 1e-12, 30_000);
        // Deterministic noise at 10⁻⁶.
        let mut state = 12345_u64;
        for value in &mut values {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            *value += 1e-6 * ((state >> 11) as f64 / (1u64 << 53) as f64 - 0.5);
        }
        let fit = fit_time_signal(&values, 0.0, 1e-12, band(2e9, 4e9), 0.0).unwrap();
        let found = fit
            .resonances
            .iter()
            .max_by(|a, b| a.amplitude.unwrap().total_cmp(&b.amplitude.unwrap()))
            .unwrap();
        assert!((found.frequency / f - 1.0).abs() < 1e-6, "{found:?}");
        assert!((found.q / (PI * f / alpha) - 1.0).abs() < 1e-4, "{found:?}");
    }

    #[test]
    fn a_band_from_near_dc_is_fitted_as_a_real_signal() {
        let modes = [(0.3e9, 1e7, 1.0, 0.5), (1.1e9, 2e7, 0.5, 0.0)];
        let values = ringing(&modes, 1e-11, 20_000);
        let fit = fit_time_signal(&values, 0.0, 1e-11, band(0.1e9, 2e9), 0.0).unwrap();
        assert_eq!(fit.resonances.len(), 2, "{:?}", fit.resonances);
        for (found, &(f, alpha, a, _)) in fit.resonances.iter().zip(&modes) {
            assert!((found.frequency / f - 1.0).abs() < 1e-9, "{found:?}");
            assert!((found.decay_rate / alpha - 1.0).abs() < 1e-6, "{found:?}");
            assert!(
                (found.amplitude.unwrap() / a - 1.0).abs() < 1e-6,
                "{found:?}"
            );
        }
    }

    #[test]
    fn bad_requests_are_refused() {
        let values = ringing(&[(1e9, 1e7, 1.0, 0.0)], 1e-11, 1000);
        assert!(fit_time_signal(&values, 0.0, 1e-11, band(2e9, 1e9), 0.0).is_err());
        assert!(fit_time_signal(&values, 0.0, 1e-11, band(1e9, 2e9), 1.0).is_err());
        // 10 ns at 8 samples per 0.1 GHz is 8 samples.
        assert!(fit_time_signal(&values, 0.0, 1e-11, band(1e9, 1.1e9), 0.0).is_err());
    }
}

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

    /// Decaying modes within the band, by frequency; a lossless one with a
    /// decay rate of either sign too small for the fit to tell from 0.
    pub resonances: Vec<Resonance>,
}

/// Samples per band width after decimation.
const OVERSAMPLING: f64 = 8.0;

/// Stages of the moving average before decimating: aliases fall by about
/// 100 dB.
const STAGES: i32 = 6;

/// The most samples a fit takes, at the band's rate.
pub const MAX_SAMPLES: usize = 2000;

/// The linear prediction's highest order.
pub const MAX_ORDER: usize = 60;

/// How far outside the unit circle a root may lie and still be a mode: a
/// lossless mode's root lies on the circle, and rounding puts it either
/// side (by some 10⁻¹¹ in a PEC cavity); the extraneous roots outside lie
/// further out.
const ON_CIRCLE: f64 = 1e-8;

/// Decaying exponentials fitted to a real signal:
/// x(t) ≈ 2 Re Σₖ Aₖ e^(σₖ (t − t₀)), each σₖ = −αₖ + j2πfₖ.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Modes {
    /// t₀, s.
    reference: f64,
    /// (σₖ, Aₖ).
    terms: Vec<(Complex, Complex)>,
}

impl Modes {
    /// The fitted signal at `time` (s).
    pub fn value(&self, time: f64) -> f64 {
        let tau = time - self.reference;
        2.0 * self
            .terms
            .iter()
            .map(|&(sigma, a)| (a * (sigma * tau).exp()).re)
            .sum::<f64>()
    }

    /// The same modes times `factor`.
    pub fn scaled(&self, factor: f64) -> Self {
        Self {
            reference: self.reference,
            terms: self
                .terms
                .iter()
                .map(|&(sigma, a)| (sigma, a * factor))
                .collect(),
        }
    }

    /// Each mode with its conjugate: x(t) = Σ cᵢ e^(pᵢ (t − t₀)).
    fn exponentials(&self) -> impl Iterator<Item = (Complex, Complex)> + '_ {
        self.terms
            .iter()
            .flat_map(|&(sigma, a)| [(sigma, a), (sigma.conj(), a.conj())])
    }

    /// Σₙ≥₀ x(tₙ) e^(−j2πf tₙ) over tₙ = `next` + n·`step`, in closed form:
    /// what a running transform still lacks after its last sample.
    pub fn transform_tail(&self, frequency: f64, next: f64, step: f64) -> Complex {
        let omega = Complex::new(0.0, -2.0 * PI * frequency);
        let one = Complex::new(1.0, 0.0);
        self.exponentials()
            .map(|(p, c)| {
                c * (p * (next - self.reference) + omega * next).exp()
                    / (one - ((p + omega) * step).exp())
            })
            .fold(Complex::default(), |sum, term| sum + term)
    }

    /// Σₙ≥₀ x(tₙ)² over tₙ = `next` + n·`step`, in closed form.
    pub fn square_tail(&self, next: f64, step: f64) -> f64 {
        self.product_tail(self, next, next, step)
    }

    /// Σₙ≥₀ x(tₙ) y(uₙ) with tₙ = `next` + n·`step` and uₙ = `other_next` +
    /// n·`step`, y being `other`: in closed form.
    pub fn product_tail(&self, other: &Modes, next: f64, other_next: f64, step: f64) -> f64 {
        let one = Complex::new(1.0, 0.0);
        let mut sum = Complex::default();
        for (p, c) in self.exponentials() {
            for (q, d) in other.exponentials() {
                let start = p * (next - self.reference) + q * (other_next - other.reference);
                sum += c * d * start.exp() / (one - ((p + q) * step).exp());
            }
        }
        sum.re
    }
}

/// What a fit found: the modes, the window fitted (s) and the relative
/// residual within the band.
#[derive(Debug, Clone, PartialEq)]
pub struct Fit {
    pub modes: Modes,
    pub window: Span,
    pub residual: f64,
    /// Whether the band reached DC and was fitted as a real signal.
    real: bool,
}

/// Fits decaying sinusoids within `band` (Hz) to `values`, sampled every
/// `step` from `start` (s), using the samples from `window_start` on.
pub fn fit_time_signal(
    values: &[f64],
    start: f64,
    step: f64,
    band: Span,
    window_start: f64,
) -> Result<Resonances, String> {
    let fit = fit_modes(values, start, step, band, window_start, false)?;
    let t0 = fit.window.start;
    let mut resonances: Vec<Resonance> = fit
        .modes
        .terms
        .iter()
        .filter_map(|&(sigma, a)| {
            let frequency = sigma.im / (2.0 * PI);
            if frequency <= 0.0 || frequency < band.start || frequency > band.end {
                return None;
            }
            let decay_rate = -sigma.re;
            // In a real fit each mode's conjugate is a term of its own.
            let phasor = a * (sigma * (t0 - fit.modes.reference)).exp();
            let amplitude = if fit.real { 4.0 } else { 2.0 } * phasor.abs();
            Some(Resonance {
                frequency,
                decay_rate,
                q: PI * frequency / decay_rate,
                amplitude: Some(amplitude),
                phase: Some(phasor.arg()),
            })
        })
        .collect();
    resonances.sort_by(|a, b| a.frequency.total_cmp(&b.frequency));
    Ok(Resonances {
        band,
        window: Some(fit.window),
        residual: Some(fit.residual),
        resonances,
    })
}

/// Fits modes within `band` (Hz) to the samples of `values` from
/// `window_start` on, every mode found, in the band or near it. At most
/// a few thousand samples at the band's rate are used: the first ones, or
/// with `latest` the last ones.
pub fn fit_modes(
    values: &[f64],
    start: f64,
    step: f64,
    band: Span,
    window_start: f64,
    latest: bool,
) -> Result<Fit, String> {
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

    // A band reaching near DC is fitted whole, as a real signal: mixing it
    // down would fold its negative frequencies into it.
    let width = band.end - band.start;
    let real = band.start < width / 3.0;
    let (center, half) = if real {
        (0.0, band.end)
    } else {
        (band.start + width / 2.0, width / 2.0)
    };
    let factor = ((1.0 / (step * OVERSAMPLING * half)).floor() as usize).max(1);
    // The latest fit filters only the samples it takes, and those the
    // filter needs before them.
    let first = if latest {
        let needed = (MAX_SAMPLES - 1) * factor + 1 + STAGES as usize * (factor - 1);
        first.max(values.len().saturating_sub(needed))
    } else {
        first
    };
    let samples = &values[first..];
    let time = |n: usize| start + (first + n) as f64 * step;
    let mut filtered: Vec<Complex> = samples
        .iter()
        .enumerate()
        .map(|(n, &x)| Complex::cis(-2.0 * PI * center * time(n)) * x)
        .collect();
    if factor > 1 {
        for _ in 0..STAGES {
            filtered = moving_average(&filtered, factor);
        }
    }
    // Filtered sample j is sample `offset + j` of the window.
    let offset = if factor > 1 {
        STAGES as usize * (factor - 1)
    } else {
        0
    };
    let available = if filtered.is_empty() {
        0
    } else {
        (filtered.len() - 1) / factor + 1
    };
    let count = available.min(MAX_SAMPLES);
    if count < 12 {
        return Err(format!(
            "the window holds {count} samples at the band's width, too few to fit"
        ));
    }
    let skip = if latest {
        filtered.len() - 1 - (count - 1) * factor
    } else {
        0
    };
    let data: Vec<Complex> = (0..count).map(|m| filtered[skip + m * factor]).collect();
    let dt = factor as f64 * step;
    let first_time = time(offset + skip);
    let last_time = time(offset + skip + (count - 1) * factor);
    let window = Span {
        start: if latest { first_time } else { time(0) },
        end: last_time,
    };
    let norm = data.iter().map(|x| x.abs().powi(2)).sum::<f64>().sqrt();
    let mut fit = Fit {
        modes: Modes {
            reference: first_time,
            terms: Vec::new(),
        },
        window,
        residual: 0.0,
        real,
    };
    if norm == 0.0 {
        return Ok(fit);
    }

    // Kumaresan–Tufts: backward linear prediction, solved by truncated SVD.
    // The modes' roots of 1 − Σ bₖ zᵏ lie inside the unit circle (on it for
    // a lossless mode), the extraneous ones outside.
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
        .filter(|z| z.abs() < 1.0 + ON_CIRCLE && z.abs() > 1e-12)
        .collect();
    if poles.is_empty() {
        fit.residual = 1.0;
        return Ok(fit);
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
    fit.residual = error / norm;

    for (&z, &c) in poles.iter().zip(&amplitudes) {
        // z = e^(s Δt), s = −α + j2πν with ν relative to the center. The
        // decimated sample is H(s) X e^(−j2π f_c τ₀) e^(s (τ − τ₀)) for a
        // term X e^(σ (t − τ₀)) of the signal, τ₀ the first one's time.
        let s = Complex::new(z.abs().ln(), z.arg()) * (1.0 / dt);
        let response = if factor > 1 {
            average_response(s, step, factor).powi_complex(STAGES)
        } else {
            Complex::new(1.0, 0.0)
        };
        let x = c / (response * Complex::cis(-2.0 * PI * center * first_time));
        let sigma = s + Complex::new(0.0, 2.0 * PI * center);
        // A real fit has each mode's conjugate as a term of its own.
        let a = if real { x * 0.5 } else { x };
        fit.modes.terms.push((sigma, a));
    }
    Ok(fit)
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
/// The least-squares solution of `matrix` (row-major) x = `rhs`, by an SVD
/// that drops singular values below `tolerance` of the largest. A tall
/// matrix is first reduced to its square triangle R by Householder QR; R
/// has the same singular values and right vectors, and its system's
/// right side is Qᴴ `rhs`.
pub(crate) fn least_squares(
    matrix: &[Complex],
    rows: usize,
    cols: usize,
    rhs: &[Complex],
    tolerance: f64,
) -> Vec<Complex> {
    let dot = |a: &[Complex], b: &[Complex]| {
        a.iter()
            .zip(b)
            .fold(Complex::default(), |sum, (&x, &y)| sum + x.conj() * y)
    };
    let mut columns: Vec<Vec<Complex>> = (0..cols)
        .map(|j| (0..rows).map(|i| matrix[i * cols + j]).collect())
        .collect();
    let mut rhs = rhs.to_vec();
    let size = rows.min(cols);
    for k in 0..size {
        let norm = columns[k][k..]
            .iter()
            .map(|x| x.abs().powi(2))
            .sum::<f64>()
            .sqrt();
        if norm == 0.0 {
            continue;
        }
        let head = columns[k][k];
        let phase = if head.abs() == 0.0 {
            Complex::new(1.0, 0.0)
        } else {
            head * (1.0 / head.abs())
        };
        // Reflect x onto −e^{j arg x₀}‖x‖ e₀, with v = x − that.
        let alpha = phase * -norm;
        let mut reflector = columns[k][k..].to_vec();
        reflector[0] = reflector[0] - alpha;
        let length = reflector.iter().map(|x| x.abs().powi(2)).sum::<f64>();
        if length == 0.0 {
            continue;
        }
        let reflect = |target: &mut [Complex]| {
            let weight = dot(&reflector, target) * (2.0 / length);
            for (x, &v) in target.iter_mut().zip(&reflector) {
                *x = *x - v * weight;
            }
        };
        for column in columns.iter_mut().skip(k + 1) {
            reflect(&mut column[k..]);
        }
        reflect(&mut rhs[k..]);
        columns[k][k] = alpha;
        for x in &mut columns[k][k + 1..] {
            *x = Complex::default();
        }
    }
    for column in &mut columns {
        column.truncate(size);
    }
    rhs.truncate(size);

    // One-sided Jacobi on R, keeping each column's squared norm.
    let mut v: Vec<Vec<Complex>> = (0..cols)
        .map(|j| {
            let mut column = vec![Complex::default(); cols];
            column[j] = Complex::new(1.0, 0.0);
            column
        })
        .collect();
    for _ in 0..60 {
        let mut norms: Vec<f64> = columns.iter().map(|c| dot(c, c).re).collect();
        let mut rotated = false;
        for p in 0..cols {
            for q in p + 1..cols {
                let (alpha, beta) = (norms[p], norms[q]);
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
                norms[p] = (alpha - t * magnitude).max(0.0);
                norms[q] = beta + t * magnitude;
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
        let weight = dot(&columns[k], &rhs) * (1.0 / (sigmas[k] * sigmas[k]));
        for (x, &entry) in solution.iter_mut().zip(&v[k]) {
            *x += entry * weight;
        }
    }
    solution
}

/// The roots of Σ cₖ zᵏ by Aberth's iteration.
pub(crate) fn roots(coefficients: &[Complex]) -> Vec<Complex> {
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
    fn lossless_modes_are_all_found() {
        // A PEC cavity's probe: undamped modes, whose roots rounding puts
        // either side of the unit circle.
        let modes = [
            (6.24e9, 0.0, 1.0, 0.2),
            (8.37e9, 0.0, 0.6, 1.0),
            (9.75e9, 0.0, 0.4, -0.7),
        ];
        let step = 1.83e-12;
        let fit = fit_time_signal(
            &ringing(&modes, step, 16000),
            0.0,
            step,
            band(5.5e9, 11e9),
            0.0,
        )
        .unwrap();
        assert_eq!(fit.resonances.len(), 3, "{fit:?}");
        for (found, &(f, _, a, _)) in fit.resonances.iter().zip(&modes) {
            assert!((found.frequency / f - 1.0).abs() < 1e-9, "{found:?}");
            assert!(found.decay_rate.abs() < 1e2, "{found:?}");
            assert!(
                (found.amplitude.unwrap() / a - 1.0).abs() < 1e-6,
                "{found:?}"
            );
        }
        assert!(fit.residual.unwrap() < 1e-6, "{fit:?}");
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
    fn the_tails_are_the_long_sums() {
        let modes = [(4.2e9, 3e8, 1.0, 0.3), (5.5e9, 8e8, 0.4, -1.1)];
        let step = 1e-12;
        let values = ringing(&modes, step, 4000);
        let fit = fit_modes(&values, 0.0, step, band(0.0, 8e9), 0.0, true).unwrap();
        // Continue the signal past its end, sample by sample.
        let next = 4000.0 * step;
        let (mut sum, mut squares) = (Complex::default(), 0.0);
        for n in 0..200_000 {
            let t = next + n as f64 * step;
            let x: f64 = modes
                .iter()
                .map(|&(f, alpha, a, phi)| a * (-alpha * t).exp() * (2.0 * PI * f * t + phi).cos())
                .sum::<f64>();
            sum += Complex::cis(-2.0 * PI * 5e9 * t) * x;
            squares += x * x;
        }
        let tail = fit.modes.transform_tail(5e9, next, step);
        assert!(
            (tail - sum).abs() < 1e-6 * sum.abs(),
            "{tail:?} not {sum:?}"
        );
        let square = fit.modes.square_tail(next, step);
        assert!(
            (square / squares - 1.0).abs() < 1e-6,
            "{square} not {squares}"
        );
        let at = next + 123.0 * step;
        assert!((fit.modes.value(at) - ringing(&modes, step, 4124)[4123]).abs() < 1e-6);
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

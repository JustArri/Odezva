//! Running Fourier transforms, and renormalizing S-matrices.
//!
//! Every spectrum is divided by the excitation signal's, sampled at the
//! same steps: the result is the steady-state response to the signal
//! replaced by `cos(2πft)`, amplitude kept, as for frequency monitors.

use crate::jobs::results::Complex;
use std::f64::consts::PI;

/// Phasors are renormalized to unit length this often, against rounding
/// drift of the rotation.
const RENORMALIZE_INTERVAL: usize = 1024;

/// `count` frequencies spread evenly from `start` to `end`, Hz.
pub fn linspace(start: f64, end: f64, count: usize) -> Vec<f64> {
    match count {
        0 => Vec::new(),
        1 => vec![start],
        _ => (0..count)
            .map(|n| start + (end - start) * n as f64 / (count - 1) as f64)
            .collect(),
    }
}

/// A running DFT of a signal sampled every `dt` from `start`, at fixed
/// frequencies: `Σ x(t) e^{-jωt}`. The phasors advance by one rotation per
/// sample.
#[derive(Debug, Clone)]
pub struct Dft {
    sums: Vec<Complex>,
    phases: Vec<Complex>,
    steps: Vec<Complex>,
    samples: usize,
}

impl Dft {
    pub fn new(frequencies: &[f64], start: f64, dt: f64) -> Self {
        let angular = |f: f64| 2.0 * PI * f;
        Self {
            sums: vec![Complex::ZERO; frequencies.len()],
            phases: frequencies
                .iter()
                .map(|&f| Complex::cis(-angular(f) * start))
                .collect(),
            steps: frequencies
                .iter()
                .map(|&f| Complex::cis(-angular(f) * dt))
                .collect(),
            samples: 0,
        }
    }

    pub fn add(&mut self, value: f64) {
        for ((sum, phase), step) in self.sums.iter_mut().zip(&mut self.phases).zip(&self.steps) {
            *sum += *phase * value;
            *phase = *phase * *step;
        }
        self.samples += 1;
        if self.samples.is_multiple_of(RENORMALIZE_INTERVAL) {
            for phase in &mut self.phases {
                *phase = *phase / Complex::new(phase.abs(), 0.0);
            }
        }
    }

    /// The sums so far, unscaled by the time step.
    pub fn sums(&self) -> &[Complex] {
        &self.sums
    }

    /// This spectrum divided by `reference`'s, frequency by frequency.
    pub fn divided_by(&self, reference: &Dft) -> Vec<Complex> {
        self.sums
            .iter()
            .zip(&reference.sums)
            .map(|(value, reference)| *value / *reference)
            .collect()
    }
}

/// Running DFTs of many signals sampled together, sharing their phasors.
/// Sums are frequency-major: `sums[k * series + s]`.
#[derive(Debug, Clone)]
pub struct DftBank {
    series: usize,
    sums: Vec<Complex>,
    phases: Vec<Complex>,
    steps: Vec<Complex>,
    samples: usize,
}

impl DftBank {
    pub fn new(frequencies: &[f64], series: usize, start: f64, dt: f64) -> Self {
        let Dft { phases, steps, .. } = Dft::new(frequencies, start, dt);
        Self {
            series,
            sums: vec![Complex::ZERO; frequencies.len() * series],
            phases,
            steps,
            samples: 0,
        }
    }

    /// One sample of every series.
    pub fn add(&mut self, values: &[f64]) {
        for (k, (phase, step)) in self.phases.iter_mut().zip(&self.steps).enumerate() {
            let sums = &mut self.sums[k * self.series..(k + 1) * self.series];
            for (sum, &value) in sums.iter_mut().zip(values) {
                *sum += *phase * value;
            }
            *phase = *phase * *step;
        }
        self.samples += 1;
        if self.samples.is_multiple_of(RENORMALIZE_INTERVAL) {
            for phase in &mut self.phases {
                *phase = *phase / Complex::new(phase.abs(), 0.0);
            }
        }
    }

    /// Series `s`'s sum at frequency `k`.
    pub fn sum(&self, k: usize, s: usize) -> Complex {
        self.sums[k * self.series + s]
    }
}

/// Renormalizes an S-matrix from each port's own impedance `eta` to its
/// reference impedance `reference` (real, Ω), with power waves:
/// `S' = C (S − Γ)(I − Γ S)⁻¹ C⁻¹`, `Γᵢ = (Rᵢ − ηᵢ)/(Rᵢ + ηᵢ)`,
/// `Cᵢ = (ηᵢ + Rᵢ)/(2√(ηᵢRᵢ))`. `s` is row-major, `n × n`.
pub fn renormalize(s: &[Complex], eta: &[f64], reference: &[f64]) -> Vec<Complex> {
    let n = eta.len();
    let gamma: Vec<f64> = eta
        .iter()
        .zip(reference)
        .map(|(eta, r)| (r - eta) / (r + eta))
        .collect();
    let c: Vec<f64> = eta
        .iter()
        .zip(reference)
        .map(|(eta, r)| (eta + r) / (2.0 * (eta * r).sqrt()))
        .collect();
    let one = Complex::new(1.0, 0.0);
    let mut left = vec![Complex::ZERO; n * n];
    let mut right = vec![Complex::ZERO; n * n];
    for i in 0..n {
        for j in 0..n {
            let identity = if i == j { one } else { Complex::ZERO };
            left[i * n + j] = s[i * n + j] - identity * gamma[i];
            right[i * n + j] = identity - s[i * n + j] * gamma[i];
        }
    }
    let product = multiply(&left, &inverse(&right, n), n);
    (0..n * n)
        .map(|index| {
            let (i, j) = (index / n, index % n);
            product[index] * (c[i] / c[j])
        })
        .collect()
}

fn multiply(a: &[Complex], b: &[Complex], n: usize) -> Vec<Complex> {
    let mut product = vec![Complex::ZERO; n * n];
    for i in 0..n {
        for j in 0..n {
            for k in 0..n {
                product[i * n + j] += a[i * n + k] * b[k * n + j];
            }
        }
    }
    product
}

/// The inverse of a row-major `n × n` matrix, by Gauss–Jordan elimination
/// with partial pivoting; a singular matrix gives NaN.
fn inverse(matrix: &[Complex], n: usize) -> Vec<Complex> {
    let mut a = matrix.to_vec();
    let mut inverse = vec![Complex::ZERO; n * n];
    for i in 0..n {
        inverse[i * n + i] = Complex::new(1.0, 0.0);
    }
    for column in 0..n {
        let pivot = (column..n)
            .max_by(|&p, &q| a[p * n + column].abs().total_cmp(&a[q * n + column].abs()))
            .unwrap_or(column);
        for k in 0..n {
            a.swap(column * n + k, pivot * n + k);
            inverse.swap(column * n + k, pivot * n + k);
        }
        let scale = Complex::new(1.0, 0.0) / a[column * n + column];
        for k in 0..n {
            a[column * n + k] = a[column * n + k] * scale;
            inverse[column * n + k] = inverse[column * n + k] * scale;
        }
        for row in (0..n).filter(|&row| row != column) {
            let factor = a[row * n + column];
            for k in 0..n {
                let (pivot_a, pivot_inverse) = (a[column * n + k], inverse[column * n + k]);
                a[row * n + k] = a[row * n + k] - factor * pivot_a;
                inverse[row * n + k] = inverse[row * n + k] - factor * pivot_inverse;
            }
        }
    }
    inverse
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Complex, b: Complex) -> bool {
        (a - b).abs() < 1e-12
    }

    #[test]
    fn the_dft_matches_the_direct_sum() {
        let frequencies = [1e9, 3.3e9, 7e9];
        let (start, dt) = (0.5e-12, 1e-12);
        let mut dft = Dft::new(&frequencies, start, dt);
        let samples: Vec<f64> = (0..5000).map(|n| (n as f64 * 0.37).sin()).collect();
        for &sample in &samples {
            dft.add(sample);
        }
        for (k, &f) in frequencies.iter().enumerate() {
            let direct = samples
                .iter()
                .enumerate()
                .fold(Complex::ZERO, |sum, (n, &x)| {
                    sum + Complex::cis(-2.0 * PI * f * (start + n as f64 * dt)) * x
                });
            assert!((dft.sums()[k] - direct).abs() < 1e-9, "{f} Hz");
        }
    }

    #[test]
    fn renormalizing_a_load_gives_its_reflection_against_the_new_impedance() {
        // A 100 Ω load seen from a 377 Ω line, renormalized to 50 Ω.
        let (eta, load, reference) = (377.0, 100.0, 50.0);
        let s = Complex::new((load - eta) / (load + eta), 0.0);
        let renormalized = renormalize(&[s], &[eta], &[reference]);
        let expected = Complex::new((load - reference) / (load + reference), 0.0);
        assert!(close(renormalized[0], expected));
    }

    #[test]
    fn renormalizing_keeps_a_matched_thru_when_the_references_agree() {
        let (zero, one) = (Complex::ZERO, Complex::new(1.0, 0.0));
        let thru = [zero, one, one, zero];
        let same = renormalize(&thru, &[377.0, 377.0], &[377.0, 377.0]);
        assert!(same.iter().zip(&thru).all(|(a, b)| close(*a, *b)));
        // A thru between 50 Ω references: the line is invisible, so the
        // references meet directly.
        let fifty = renormalize(&thru, &[377.0, 377.0], &[50.0, 50.0]);
        assert!(fifty.iter().zip(&thru).all(|(a, b)| close(*a, *b)));
        // Between 50 Ω and 100 Ω references: a 50 → 100 Ω step.
        let step = renormalize(&thru, &[377.0, 377.0], &[50.0, 100.0]);
        let gamma = (100.0 - 50.0) / 150.0;
        assert!(close(step[0], Complex::new(gamma, 0.0)));
        assert!(close(step[3], Complex::new(-gamma, 0.0)));
        // |S11|² + |S21|² = 1: lossless.
        assert!((step[0].abs().powi(2) + step[2].abs().powi(2) - 1.0).abs() < 1e-12);
    }
}

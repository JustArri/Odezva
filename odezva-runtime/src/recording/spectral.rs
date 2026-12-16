//! Running Fourier transforms.
//!
//! Every spectrum is divided by the excitation signal's, sampled at the
//! same steps: the result is the steady-state response to the signal
//! replaced by `cos(2πft)`, amplitude kept, as for frequency monitors.

use crate::jobs::{resonances::Modes, results::Complex};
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
    frequencies: Vec<f64>,
    start: f64,
    dt: f64,
    sums: Vec<Complex>,
    phases: Vec<Complex>,
    steps: Vec<Complex>,
    samples: usize,
}

impl Dft {
    pub fn new(frequencies: &[f64], start: f64, dt: f64) -> Self {
        let angular = |f: f64| 2.0 * PI * f;
        Self {
            frequencies: frequencies.to_vec(),
            start,
            dt,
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

    /// Adds what the signal would still give after its last sample, were
    /// it `modes` from then on.
    pub fn add_tail(&mut self, modes: &Modes) {
        let tail = self.tail(modes);
        for (sum, tail) in self.sums.iter_mut().zip(tail) {
            *sum += tail;
        }
    }

    /// Takes the sums at input frequency `k` of `count` from `other`, a
    /// transform of another run: at index `k` itself, or at every shifted
    /// copy `n·count + k` of a conversion's order-major frequencies.
    pub fn adopt(&mut self, other: &Dft, k: usize, count: usize) {
        for index in (k..self.sums.len()).step_by(count.max(1)) {
            self.sums[index] = other.sums[index];
        }
    }

    /// What the signal would still add after its last sample, were it
    /// `modes` from then on.
    pub fn tail(&self, modes: &Modes) -> Vec<Complex> {
        let next = self.start + self.samples as f64 * self.dt;
        self.frequencies
            .iter()
            .map(|&frequency| modes.transform_tail(frequency, next, self.dt))
            .collect()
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

    /// Takes every series' sum at frequency `k` from `other`.
    pub fn adopt(&mut self, other: &DftBank, k: usize) {
        let range = k * self.series..(k + 1) * self.series;
        self.sums[range.clone()].copy_from_slice(&other.sums[range]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}

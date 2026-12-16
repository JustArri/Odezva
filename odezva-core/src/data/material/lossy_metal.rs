//! Lossy metal: a good conductor seen only through its surface.
//!
//! Where σ ≫ ωε the field dies within a skin depth δ = √(2/(ωμσ)), and a
//! thick metal is fully described by its surface impedance, the Leontovich
//! condition E_t = Z_s (H_t × n̂) with Z_s = √(jωμ/σ) = (1 + j)/(σδ).
//!
//! Time-domain solvers need its admittance Y_s = 1/Z_s = √(σ/μ) (jω)^{−1/2}
//! as a rational function. [`fit`] writes (jω)^{−1/2} over a band as a sum
//! of first-order terms r/(jω + p), each a series R–L branch, so Y_s is
//! those branches in parallel.

use super::{FieldSet, FieldSpec, Quantity};
use crate::jobs::results::Complex;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// The vacuum permeability, H/m.
const MU_0: f64 = 1.256_637_062_12e-6;
/// Terms per decade of pole frequency.
const TERMS_PER_DECADE: f64 = 3.0;
/// How far the poles reach past each end of the band, decades.
const MARGIN_DECADES: f64 = 1.5;
/// Fitting frequencies per decade of the band.
const SAMPLES_PER_DECADE: f64 = 10.0;

/// A metal by its conductivity and permeability; the field inside is not
/// solved. Both are constants.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LossyMetal<F> {
    /// Conductivity in S/m.
    pub sigma: F,
    /// Relative permeability.
    pub mu_r: F,
}

static SIGMA: FieldSpec = FieldSpec::constant("sigma", Quantity::Conductivity).positive();
static MU_R: FieldSpec = FieldSpec::constant("mu_r", Quantity::Dimensionless).positive();

impl<F> FieldSet<F> for LossyMetal<F> {
    type With<G> = LossyMetal<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        [(&SIGMA, &self.sigma), (&MU_R, &self.mu_r)]
            .into_iter()
            .map(|(spec, field)| (spec.name.to_owned(), spec, field))
            .collect()
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> LossyMetal<G> {
        LossyMetal {
            sigma: f(&SIGMA, self.sigma),
            mu_r: f(&MU_R, self.mu_r),
        }
    }
}

/// √z, on the principal branch.
fn sqrt(z: Complex) -> Complex {
    let (magnitude, phase) = (z.abs().sqrt(), z.arg() / 2.0);
    Complex::new(magnitude * phase.cos(), magnitude * phase.sin())
}

/// The surface impedance √(jωμ/σ) at `frequency` (Hz), Ω.
pub fn surface_impedance(sigma: f64, mu_r: f64, frequency: f64) -> Complex {
    sqrt(Complex::new(
        0.0,
        2.0 * PI * frequency * mu_r * MU_0 / sigma,
    ))
}

/// The skin depth √(2/(ωμσ)) at `frequency` (Hz), m.
pub fn skin_depth(sigma: f64, mu_r: f64, frequency: f64) -> f64 {
    (2.0 / (2.0 * PI * frequency * mu_r * MU_0 * sigma)).sqrt()
}

/// One series branch of the surface admittance, per unit area: Ω and H.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Branch {
    pub resistance: f64,
    pub inductance: f64,
}

impl Branch {
    /// Its admittance at angular frequency `omega`, S.
    pub fn admittance(&self, omega: f64) -> Complex {
        let z = Complex::new(self.resistance, omega * self.inductance);
        let norm = z.re * z.re + z.im * z.im;
        Complex::new(z.re / norm, -z.im / norm)
    }
}

/// The surface admittance over `low`…`high` (Hz) as parallel series R–L
/// branches: poles spaced evenly in log frequency past both ends, residues
/// by least squares on the relative error. Within the band the error is
/// below 10⁻³; below it the admittance stays finite, as a metal's does not.
pub fn fit(sigma: f64, mu_r: f64, low: f64, high: f64) -> Vec<Branch> {
    let (low, high) = (2.0 * PI * low, 2.0 * PI * high.max(low * 10.0));
    let decades = (high / low).log10();
    let first = low.log10() - MARGIN_DECADES;
    let count = ((decades + 2.0 * MARGIN_DECADES) * TERMS_PER_DECADE).ceil() as usize + 1;
    let poles: Vec<f64> = (0..count)
        .map(|k| 10f64.powf(first + k as f64 / TERMS_PER_DECADE))
        .collect();
    let samples = (decades * SAMPLES_PER_DECADE).ceil() as usize + 1;
    // Rows: real and imaginary parts of (jω)^{1/2} Σ r_k/(jω + p_k) − 1.
    let mut matrix = Vec::with_capacity(2 * samples * count);
    let mut rhs = Vec::with_capacity(2 * samples);
    for part in 0..2 {
        for m in 0..samples {
            let omega = low * 10f64.powf(decades * m as f64 / (samples - 1) as f64);
            let root = sqrt(Complex::new(0.0, omega));
            for &pole in &poles {
                let term = Complex::new(pole, -omega) * (1.0 / (pole * pole + omega * omega));
                let value = root * term;
                matrix.push(Complex::new(
                    if part == 0 { value.re } else { value.im },
                    0.0,
                ));
            }
            rhs.push(Complex::new(if part == 0 { 1.0 } else { 0.0 }, 0.0));
        }
    }
    let residues = crate::jobs::resonances::least_squares(&matrix, 2 * samples, count, &rhs, 1e-13);
    // Y_s = √(σ/μ) Σ r/(jω + p): a branch of L = 1/(√(σ/μ) r), R = p L.
    let scale = (sigma / (mu_r * MU_0)).sqrt();
    poles
        .into_iter()
        .zip(residues)
        .map(|(pole, residue)| {
            let inductance = 1.0 / (scale * residue.re);
            Branch {
                resistance: pole * inductance,
                inductance,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fit_matches_the_surface_admittance_in_its_band() {
        let (sigma, mu_r) = (5.8e7, 1.0);
        let branches = fit(sigma, mu_r, 1e6, 1e10);
        for k in 0..=40 {
            let frequency = 1e6 * 10f64.powf(k as f64 / 10.0);
            let omega = 2.0 * PI * frequency;
            let fitted = branches
                .iter()
                .fold(Complex::ZERO, |sum, branch| sum + branch.admittance(omega));
            let z = surface_impedance(sigma, mu_r, frequency);
            let exact = Complex::new(z.re, -z.im) * (1.0 / (z.re * z.re + z.im * z.im));
            let error = (fitted - exact).abs() / exact.abs();
            assert!(error < 1e-3, "{error} at {frequency} Hz");
        }
        // Copper at 10 GHz: 26 mΩ and 0.66 µm.
        let z = surface_impedance(sigma, mu_r, 1e10);
        assert!((z.re - 0.0261).abs() < 1e-4 && (z.im - z.re).abs() < 1e-12);
        assert!((skin_depth(sigma, mu_r, 1e10) - 0.661e-6).abs() < 1e-9);
    }
}

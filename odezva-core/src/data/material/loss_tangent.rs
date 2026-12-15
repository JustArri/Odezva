//! Loss tangents: a material given as ε_r (or μ_r) and tan δ at one
//! frequency, as datasheets give it, made wideband by the Djordjevic–Sarkar
//! model. Everything here is the same for ε and μ: `relative` is either.
//!
//! The model spreads Debye relaxations uniformly over log f, three decades
//! either side of the given frequency, so tan δ stays nearly constant over
//! the band and the response is causal:
//!
//! ε_r(f) = ε∞ + Δε / (m₂ − m₁) · log₁₀((f₂ + jf) / (f₁ + jf)), f₁,₂ = 10^m₁,₂.
//!
//! Time-domain solvers run [`fit`], the same model as a sum of Debye terms.

use crate::{
    data::field::{FieldSet, FieldSpec, Quantity},
    jobs::results::Complex,
};
use serde::{Deserialize, Serialize};
use std::f64::consts::{LN_10, PI};

/// Decades either side of the given frequency.
pub const HALF_BAND_DECADES: f64 = 3.0;

/// Debye terms per decade of [`fit`].
pub const TERMS_PER_DECADE: usize = 2;

/// Electric or magnetic loss at one frequency. With it, the material's
/// `epsilon_r` (or `mu_r`) is the real part at `frequency`.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LossTangent<F> {
    /// tan δ = −Im ε / Re ε (or of μ) at `frequency`; constant.
    pub tan_delta: F,
    /// The frequency the values hold at; constant.
    pub frequency: F,
}

static TAN_DELTA: FieldSpec =
    FieldSpec::constant("tan_delta", Quantity::Dimensionless).non_negative();
static FREQUENCY: FieldSpec = FieldSpec::constant("frequency", Quantity::Frequency).positive();

impl<F> FieldSet<F> for LossTangent<F> {
    type With<G> = LossTangent<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        [(&TAN_DELTA, &self.tan_delta), (&FREQUENCY, &self.frequency)]
            .into_iter()
            .map(|(spec, field)| (spec.name.to_owned(), spec, field))
            .collect()
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> LossTangent<G> {
        LossTangent {
            tan_delta: f(&TAN_DELTA, self.tan_delta),
            frequency: f(&FREQUENCY, self.frequency),
        }
    }
}

/// A Debye term Δ / (1 + j 2πf τ), in SI.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DebyeTerm {
    pub delta: f64,
    /// Seconds.
    pub relaxation_time: f64,
}

/// A loss tangent as Debye terms: ε_r(f) = ε∞ + Σ Δ / (1 + j 2πf τ), or
/// the same for μ_r.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LossTangentFit {
    /// ε∞ (or μ∞): the relative value at infinite frequency.
    pub infinite: f64,
    pub terms: Vec<DebyeTerm>,
}

impl LossTangentFit {
    /// The relative value at `frequency` (Hz), e^{jωt} convention.
    pub fn at(&self, frequency: f64) -> Complex {
        self.terms
            .iter()
            .fold(Complex::new(self.infinite, 0.0), |sum, term| {
                sum + debye(term.delta, term.relaxation_time, frequency)
            })
    }
}

fn debye(delta: f64, relaxation_time: f64, frequency: f64) -> Complex {
    Complex::new(delta, 0.0) / Complex::new(1.0, 2.0 * PI * frequency * relaxation_time)
}

fn ln(z: Complex) -> Complex {
    Complex::new(z.abs().ln(), z.arg())
}

/// The model's shape at `frequency`, normalized so that ε_r = ε∞ + Δε · L.
fn shape(center: f64, frequency: f64) -> Complex {
    let (low, high) = band(center);
    ln(Complex::new(high, frequency) / Complex::new(low, frequency))
        * (1.0 / (LN_10 * 2.0 * HALF_BAND_DECADES))
}

/// The model's band, Hz.
pub fn band(center: f64) -> (f64, f64) {
    let decades = 10f64.powf(HALF_BAND_DECADES);
    (center / decades, center * decades)
}

/// ε∞ and Δε that give `relative` and `tan_delta` where the shape is `at`;
/// `None` when ε∞ would not be positive.
fn levels(relative: f64, tan_delta: f64, at: Complex) -> Option<(f64, f64)> {
    let delta = relative * tan_delta / -at.im;
    let infinite = relative - delta * at.re;
    (infinite > 0.0 && delta.is_finite()).then_some((infinite, delta))
}

/// The exact Djordjevic–Sarkar relative value at `at` (Hz) of a material with
/// `relative` and `tan_delta` at `frequency` (Hz); `None` when the loss is
/// too large for the band (see [`fit`]).
pub fn exact(relative: f64, tan_delta: f64, frequency: f64, at: f64) -> Option<Complex> {
    let (infinite, delta) = levels(relative, tan_delta, shape(frequency, frequency))?;
    Some(Complex::new(infinite, 0.0) + shape(frequency, at) * delta)
}

/// The model as [`TERMS_PER_DECADE`] Debye terms per decade at the decades'
/// midpoints, weighted so the sum has exactly `relative` and `tan_delta` at
/// `frequency` (Hz). Over f/100 … 100 f it is within 10⁻⁴ of
/// [`exact`].
///
/// `None` when ε∞ would not be positive: over six decades that happens
/// near tan δ = 0.22, whatever the relative value. With no loss there are
/// no terms.
pub fn fit(relative: f64, tan_delta: f64, frequency: f64) -> Option<LossTangentFit> {
    if tan_delta == 0.0 {
        return Some(LossTangentFit {
            infinite: relative,
            terms: Vec::new(),
        });
    }
    let count = (2.0 * HALF_BAND_DECADES) as usize * TERMS_PER_DECADE;
    let weight = 1.0 / count as f64;
    let (low, _) = band(frequency);
    let relaxation_times: Vec<f64> = (0..count)
        .map(|index| {
            let decades = (index as f64 + 0.5) / TERMS_PER_DECADE as f64;
            1.0 / (2.0 * PI * low * 10f64.powf(decades))
        })
        .collect();
    let at = relaxation_times.iter().fold(Complex::ZERO, |sum, &tau| {
        sum + debye(weight, tau, frequency)
    });
    let (infinite, delta) = levels(relative, tan_delta, at)?;
    Some(LossTangentFit {
        infinite,
        terms: relaxation_times
            .into_iter()
            .map(|relaxation_time| DebyeTerm {
                delta: delta * weight,
                relaxation_time,
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tan(epsilon: Complex) -> f64 {
        -epsilon.im / epsilon.re
    }

    #[test]
    fn the_fit_matches_the_given_values_and_the_exact_model() {
        let (relative, tan_delta, frequency) = (4.4, 0.02, 1e9);
        let fit = fit(relative, tan_delta, frequency).unwrap();
        assert_eq!(fit.terms.len(), 12);

        let at = fit.at(frequency);
        assert!((at.re - relative).abs() < 1e-12);
        assert!((tan(at) - tan_delta).abs() < 1e-12);
        let model = exact(relative, tan_delta, frequency, frequency).unwrap();
        assert!((model.re - relative).abs() < 1e-12 && (tan(model) - tan_delta).abs() < 1e-12);

        for step in 0..=80 {
            let f = frequency * 10f64.powf(-2.0 + step as f64 / 20.0);
            let model = exact(relative, tan_delta, frequency, f).unwrap();
            let error = (fit.at(f) - model).abs() / model.abs();
            assert!(error < 1e-4, "{error} at {f} Hz");
            // Nearly constant: the point of the model.
            assert!(
                (tan(model) / tan_delta - 1.0).abs() < 0.15,
                "{} at {f} Hz",
                tan(model)
            );
        }
    }

    #[test]
    fn no_loss_has_no_terms_and_too_much_has_no_fit() {
        let lossless = fit(2.0, 0.0, 1e9).unwrap();
        assert_eq!(lossless.infinite, 2.0);
        assert!(lossless.terms.is_empty());

        assert!(fit(4.0, 0.2, 1e9).is_some());
        assert!(fit(4.0, 0.25, 1e9).is_none());
        assert!(exact(4.0, 0.25, 1e9, 1e9).is_none());
    }
}

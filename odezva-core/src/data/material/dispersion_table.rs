//! Dispersion tables: a relative permittivity (or permeability) given at
//! frequencies, as measured, fitted by vector fitting to poles a
//! time-domain solver runs:
//!
//! ε_r(f) ≈ ε∞ + Σ rₖ/(j2πf − pₖ),
//!
//! poles real or in conjugate pairs, the fit passive. The lowest order whose
//! weighted RMS error is within the limit is kept, up to the maximum order;
//! past that, the best fit found.

use crate::{
    jobs::results::Complex,
    vector_fitting::{self, Options, Passivity, Sample},
};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

/// The most points a table may have.
pub const MAX_POINTS: usize = 10_000;
/// The highest order a fit may use.
pub const MAX_ORDER: usize = 30;

/// ε_r (or μ_r) at frequencies, e^{jωt} convention: ε = ε′ − jε″. In SI.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DispersionTable {
    /// By increasing frequency.
    pub points: Vec<TablePoint>,
    /// The most poles the fit may use, a complex pair counting twice.
    #[serde(default = "default_max_order")]
    pub max_order: usize,
    /// The weighted RMS of |ε_fit − ε| the fit stops at.
    #[serde(default = "default_error_limit")]
    pub error_limit: f64,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TablePoint {
    /// Hz.
    pub frequency: f64,
    /// ε′.
    pub real: f64,
    /// ε″, positive for a lossy material.
    pub loss: f64,
    /// How much the point's error counts, 0 or more.
    #[serde(default = "one")]
    pub weight: f64,
}

fn default_max_order() -> usize {
    6
}

fn default_error_limit() -> f64 {
    0.01
}

fn one() -> f64 {
    1.0
}

/// A pole of a fit and its residue, rad/s. A complex pole stands for its
/// conjugate pair and has Im > 0.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FittedPole {
    pub pole: Complex,
    pub residue: Complex,
}

/// A table's fit: ε∞ + Σ rₖ/(jω − pₖ).
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableFit {
    /// ε∞ (or μ∞).
    pub infinite: f64,
    pub poles: Vec<FittedPole>,
    /// Poles, a pair counting twice.
    pub order: usize,
    /// The weighted RMS of |ε_fit − ε| over the table.
    pub error: f64,
}

impl TableFit {
    /// The relative value at `frequency`, Hz.
    pub fn at(&self, frequency: f64) -> Complex {
        self.rational().at(TAU * frequency)
    }

    fn rational(&self) -> vector_fitting::Rational {
        vector_fitting::Rational {
            constant: self.infinite,
            proportional: 0.0,
            poles: self
                .poles
                .iter()
                .map(|pole| vector_fitting::Pole {
                    pole: pole.pole,
                    residue: pole.residue,
                })
                .collect(),
        }
    }
}

impl TablePoint {
    pub fn value(&self) -> Complex {
        Complex::new(self.real, -self.loss)
    }
}

impl DispersionTable {
    /// Why the table cannot be fitted as it is.
    pub fn check(&self) -> Result<(), String> {
        if self.points.len() < 2 {
            return Err("a dispersion table needs at least two points".into());
        }
        if self.points.len() > MAX_POINTS {
            return Err(format!(
                "a dispersion table has at most {MAX_POINTS} points"
            ));
        }
        if !(1..=MAX_ORDER).contains(&self.max_order) {
            return Err(format!("the maximum order must be 1 to {MAX_ORDER}"));
        }
        if !(self.error_limit >= 0.0 && self.error_limit.is_finite()) {
            return Err("the error limit must be 0 or more".into());
        }
        for (index, point) in self.points.iter().enumerate() {
            if !(point.frequency > 0.0 && point.frequency.is_finite()) {
                return Err(format!("point {index}'s frequency must be above 0 Hz"));
            }
            if !(point.real.is_finite() && point.loss.is_finite()) {
                return Err(format!("point {index}'s value must be finite"));
            }
            if !(point.weight >= 0.0 && point.weight.is_finite()) {
                return Err(format!("point {index}'s weight must be 0 or more"));
            }
        }
        if self
            .points
            .windows(2)
            .any(|pair| pair[1].frequency <= pair[0].frequency)
        {
            return Err("a dispersion table's frequencies must increase".into());
        }
        if self.points.iter().all(|point| point.weight == 0.0) {
            return Err("a dispersion table needs a point of weight above 0".into());
        }
        Ok(())
    }

    /// The weighted RMS of |`fit` − ε| over the table.
    pub fn error(&self, fit: &TableFit) -> f64 {
        let (sum, weights) = self
            .points
            .iter()
            .fold((0.0, 0.0), |(sum, weights), point| {
                let error = (fit.at(point.frequency) - point.value()).abs();
                (sum + point.weight * error * error, weights + point.weight)
            });
        (sum / weights).sqrt()
    }

    /// The lowest order within the error limit, or the best fit up to the
    /// maximum order.
    pub fn fit(&self) -> Result<TableFit, String> {
        self.check()?;
        let samples: Vec<Sample> = self
            .points
            .iter()
            .map(|point| Sample {
                omega: TAU * point.frequency,
                value: point.value(),
                weight: point.weight,
            })
            .collect();
        // Two real values per point fix the poles, residues and ε∞.
        let highest = self.max_order.min(2 * self.points.len() - 1);
        let mut best: Option<TableFit> = None;
        let mut failure = None;
        for order in 1..=highest {
            let options = Options {
                order,
                constant: true,
                proportional: false,
                passivity: Some(Passivity::Lossy),
            };
            let rational = match vector_fitting::fit(&samples, options) {
                Ok(rational) => rational,
                Err(error) => {
                    failure = Some(error);
                    continue;
                }
            };
            // A solver needs ε∞ > 0.
            if rational.constant.is_nan() || rational.constant <= 0.0 {
                failure = Some(format!(
                    "the fit's value at infinite frequency, {:.4}, is not above 0",
                    rational.constant
                ));
                continue;
            }
            let mut fit = TableFit {
                infinite: rational.constant,
                order: rational.order(),
                poles: rational
                    .poles
                    .iter()
                    .map(|pole| FittedPole {
                        pole: pole.pole,
                        residue: pole.residue,
                    })
                    .collect(),
                error: 0.0,
            };
            fit.error = self.error(&fit);
            let done = fit.error <= self.error_limit;
            if best.as_ref().is_none_or(|best| fit.error < best.error) {
                best = Some(fit);
            }
            if done {
                break;
            }
        }
        best.ok_or_else(|| {
            failure.unwrap_or_else(|| "the dispersion table could not be fitted".into())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Debye relaxation and a Lorentz resonance, ε∞ = 2.5.
    fn material(frequency: f64) -> Complex {
        let jw = Complex::new(0.0, TAU * frequency);
        let one = Complex::new(1.0, 0.0);
        let debye = Complex::new(3.0, 0.0) / (one + jw * Complex::new(1e-10, 0.0));
        let w0 = TAU * 8e9;
        let lorentz = Complex::new(0.5 * w0 * w0, 0.0)
            / (Complex::new(w0 * w0, 0.0) + jw * Complex::new(TAU * 4e8, 0.0) + jw * jw);
        Complex::new(2.5, 0.0) + debye + lorentz
    }

    fn table(points: usize) -> DispersionTable {
        DispersionTable {
            points: (0..points)
                .map(|k| {
                    let frequency = 1e8 * 200f64.powf(k as f64 / (points - 1) as f64);
                    let value = material(frequency);
                    TablePoint {
                        frequency,
                        real: value.re,
                        loss: -value.im,
                        weight: 1.0,
                    }
                })
                .collect(),
            max_order: 8,
            error_limit: 1e-4,
        }
    }

    #[test]
    fn a_table_is_fitted_at_the_lowest_order_within_its_limit() {
        let table = table(80);
        let fit = table.fit().unwrap();
        // A real pole and a pair.
        assert_eq!(fit.order, 3, "{fit:?}");
        assert!(fit.error < 1e-4, "{}", fit.error);
        assert!((fit.infinite - 2.5).abs() < 1e-3, "{}", fit.infinite);
        for k in 0..500 {
            let frequency = 1e6 * 1e6f64.powf(k as f64 / 499.0);
            assert!(fit.at(frequency).im <= 1e-9);
        }
    }

    #[test]
    fn a_loose_limit_keeps_a_low_order() {
        let mut table = table(80);
        table.error_limit = 10.0;
        assert_eq!(table.fit().unwrap().order, 1);
    }

    #[test]
    fn bad_tables_are_refused() {
        let mut table = table(5);
        table.points.swap(1, 2);
        assert!(table.fit().unwrap_err().contains("increase"));
        let mut table = self::table(5);
        table.max_order = 0;
        assert!(table.fit().unwrap_err().contains("order"));
        let mut table = self::table(2);
        table.points.truncate(1);
        assert!(table.fit().unwrap_err().contains("two points"));
    }
}

//! Touchstone blocks: a one-port given by its S, Y or Z parameters at
//! frequencies, as a Touchstone file holds them, fitted by vector fitting
//! to an admittance a time-domain solver can step:
//!
//! Y(s) ≈ G + sC + Σ rₖ/(s − pₖ),
//!
//! poles real or in conjugate pairs, Re Y ≥ 0 at every frequency and C ≥ 0,
//! so the block never gives energy. The lowest order whose RMS error in S
//! is within the limit is kept, up to the maximum order; past that, the
//! best fit found.

use crate::{
    data::material::dispersion_table::FittedPole,
    jobs::results::Complex,
    vector_fitting::{self, Options, Passivity, Sample},
};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

/// The most frequencies a block may have.
pub const MAX_POINTS: usize = 100_000;
/// The highest order a fit may use.
pub const MAX_ORDER: usize = 40;

/// What a block's values are.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockParameter {
    /// Reflection, referred to `reference_impedance`.
    S,
    /// Admittance, S.
    Y,
    /// Impedance, Ω.
    Z,
}

/// A one-port's response at frequencies, in SI. In 1D it is a sheet of the
/// one-port in every square: J = Y E.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TouchstoneBlock {
    pub parameter: BlockParameter,
    /// Ω: what S is referred to, and what the fit's error in S is measured
    /// against.
    #[serde(default = "fifty")]
    pub reference_impedance: f64,
    /// Hz, increasing.
    pub frequencies: Vec<f64>,
    /// One per frequency.
    pub values: Vec<Complex>,
    /// The most poles the fit may use, a complex pair counting twice.
    #[serde(default = "default_max_order")]
    pub max_order: usize,
    /// The RMS of |S_fit − S| the fit stops at.
    #[serde(default = "default_error_limit")]
    pub error_limit: f64,
    /// Where the data came from, such as the file's name; only shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

fn fifty() -> f64 {
    50.0
}

fn default_max_order() -> usize {
    10
}

fn default_error_limit() -> f64 {
    0.01
}

/// A block's fit: Y(s) = G + sC + Σ rₖ/(s − pₖ), in SI.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockFit {
    /// G, S.
    pub conductance: f64,
    /// C, F.
    pub capacitance: f64,
    /// rad/s; residues in S·rad/s.
    pub poles: Vec<FittedPole>,
    /// Poles, a pair counting twice.
    pub order: usize,
    /// The RMS of |S_fit − S| over the data.
    pub error: f64,
}

impl BlockFit {
    /// Y at `frequency`, Hz.
    pub fn at(&self, frequency: f64) -> Complex {
        self.rational().at(TAU * frequency)
    }

    fn rational(&self) -> vector_fitting::Rational {
        vector_fitting::Rational {
            constant: self.conductance,
            proportional: self.capacitance,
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

impl TouchstoneBlock {
    /// Y from a value of the block's parameter.
    fn admittance(&self, value: Complex) -> Complex {
        let one = Complex::new(1.0, 0.0);
        match self.parameter {
            BlockParameter::Y => value,
            BlockParameter::Z => one / value,
            BlockParameter::S => {
                (one - value) / ((one + value) * Complex::new(self.reference_impedance, 0.0))
            }
        }
    }

    /// S from Y.
    fn reflection(&self, admittance: Complex) -> Complex {
        let one = Complex::new(1.0, 0.0);
        let y = admittance * Complex::new(self.reference_impedance, 0.0);
        (one - y) / (one + y)
    }

    /// The data as admittances.
    pub fn admittances(&self) -> Vec<Complex> {
        self.values
            .iter()
            .map(|&value| self.admittance(value))
            .collect()
    }

    /// The data as S, referred to `reference_impedance`.
    pub fn reflections(&self) -> Vec<Complex> {
        self.admittances()
            .into_iter()
            .map(|y| self.reflection(y))
            .collect()
    }

    /// Why the block cannot be fitted as it is.
    pub fn check(&self) -> Result<(), String> {
        let count = self.frequencies.len();
        if count < 2 {
            return Err("a block needs at least two frequencies".into());
        }
        if count > MAX_POINTS {
            return Err(format!("a block has at most {MAX_POINTS} frequencies"));
        }
        if self.values.len() != count {
            return Err(format!(
                "a block has {} values for {count} frequencies",
                self.values.len()
            ));
        }
        if !(1..=MAX_ORDER).contains(&self.max_order) {
            return Err(format!("the maximum order must be 1 to {MAX_ORDER}"));
        }
        if !(self.error_limit >= 0.0 && self.error_limit.is_finite()) {
            return Err("the error limit must be 0 or more".into());
        }
        if !(self.reference_impedance > 0.0 && self.reference_impedance.is_finite()) {
            return Err("the reference impedance must be above 0 Ω".into());
        }
        if let Some(index) = self
            .frequencies
            .iter()
            .position(|f| !(f.is_finite() && *f > 0.0))
        {
            return Err(format!("frequency {index} must be above 0 Hz"));
        }
        if self.frequencies.windows(2).any(|pair| pair[1] <= pair[0]) {
            return Err("a block's frequencies must increase".into());
        }
        for (index, value) in self.values.iter().enumerate() {
            let y = self.admittance(*value);
            if !(y.re.is_finite() && y.im.is_finite()) {
                return Err(format!(
                    "value {index} has no finite admittance: a short circuit cannot be fitted"
                ));
            }
        }
        Ok(())
    }

    /// The RMS of |S_fit − S| over the data.
    pub fn error(&self, fit: &BlockFit) -> f64 {
        let sum: f64 = self
            .frequencies
            .iter()
            .zip(self.reflections())
            .map(|(&f, s)| {
                let error = (self.reflection(fit.at(f)) - s).abs();
                error * error
            })
            .sum();
        (sum / self.frequencies.len() as f64).sqrt()
    }

    /// The lowest order within the error limit, or the best fit up to the
    /// maximum order.
    pub fn fit(&self) -> Result<BlockFit, String> {
        self.check()?;
        // Each point weighs as its error in S does: dS/dY = −2Z₀/(1 + Z₀Y)².
        let samples: Vec<Sample> = self
            .frequencies
            .iter()
            .zip(self.admittances())
            .map(|(&f, y)| {
                let z0 = self.reference_impedance;
                let denominator = Complex::new(1.0, 0.0) + y * Complex::new(z0, 0.0);
                let slope = 2.0 * z0 / (denominator.abs() * denominator.abs());
                Sample {
                    omega: TAU * f,
                    value: y,
                    weight: slope * slope,
                }
            })
            .collect();
        let highest = self.max_order.min(2 * self.frequencies.len() - 2);
        let mut best: Option<BlockFit> = None;
        let mut failure = None;
        'orders: for order in 0..=highest {
            // A negative C would give energy: drop it and fit again.
            for proportional in [true, false] {
                let options = Options {
                    order,
                    constant: true,
                    proportional,
                    passivity: Some(Passivity::Resistive),
                };
                let rational = match vector_fitting::fit(&samples, options) {
                    Ok(rational) => rational,
                    Err(error) => {
                        failure = Some(error);
                        continue;
                    }
                };
                if rational.proportional < 0.0 {
                    continue;
                }
                let mut fit = BlockFit {
                    conductance: rational.constant,
                    capacitance: rational.proportional,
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
                if !fit.error.is_finite() {
                    continue;
                }
                let done = fit.error <= self.error_limit;
                if best.as_ref().is_none_or(|best| fit.error < best.error) {
                    best = Some(fit);
                }
                if done {
                    break 'orders;
                }
                break;
            }
        }
        best.ok_or_else(|| failure.unwrap_or_else(|| "the block could not be fitted".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// S of a series R–L–C, R = 20 Ω, L = 2 nH, C = 1 pF, against 50 Ω.
    fn series_rlc(frequency: f64) -> Complex {
        let w = TAU * frequency;
        let z = Complex::new(20.0, w * 2e-9 - 1.0 / (w * 1e-12));
        let z0 = Complex::new(50.0, 0.0);
        (z - z0) / (z + z0)
    }

    fn block(parameter: BlockParameter, value: impl Fn(f64) -> Complex) -> TouchstoneBlock {
        let frequencies: Vec<f64> = (0..101).map(|k| 0.1e9 + k as f64 * 0.1e9).collect();
        TouchstoneBlock {
            parameter,
            reference_impedance: 50.0,
            values: frequencies.iter().map(|&f| value(f)).collect(),
            frequencies,
            max_order: 10,
            error_limit: 1e-4,
            source: None,
        }
    }

    #[test]
    fn a_series_resonator_is_one_pole_pair() {
        let block = block(BlockParameter::S, series_rlc);
        let fit = block.fit().unwrap();
        assert_eq!(fit.order, 2, "{fit:?}");
        assert!(fit.error < 1e-4, "{}", fit.error);
        // Y = 1/(R + jωL + 1/jωC) has its pole at ω₀ = 1/√(LC).
        let w0 = 1.0 / (2e-9f64 * 1e-12).sqrt();
        assert!((fit.poles[0].pole.abs() - w0).abs() < 1e-3 * w0, "{fit:?}");
        for k in 0..1000 {
            let f = 1e6 * 1e5f64.powf(k as f64 / 999.0);
            assert!(fit.at(f).re >= -1e-12);
        }
    }

    #[test]
    fn a_shunt_capacitance_and_conductance_need_no_pole() {
        // Y = 0.01 + jω 0.5 pF, given as Z.
        let block = block(BlockParameter::Z, |f| {
            Complex::new(1.0, 0.0) / Complex::new(0.01, TAU * f * 0.5e-12)
        });
        let fit = block.fit().unwrap();
        assert_eq!(fit.order, 0, "{fit:?}");
        assert!((fit.conductance - 0.01).abs() < 1e-8);
        assert!((fit.capacitance - 0.5e-12).abs() < 1e-18);
    }

    #[test]
    fn a_short_and_bad_frequencies_are_refused() {
        let short = block(BlockParameter::S, |_| Complex::new(-1.0, 0.0));
        assert!(short.fit().unwrap_err().contains("short circuit"));
        let mut swapped = block(BlockParameter::S, series_rlc);
        swapped.frequencies.swap(3, 4);
        assert!(swapped.fit().unwrap_err().contains("increase"));
        let mut short_of_values = block(BlockParameter::S, series_rlc);
        short_of_values.values.pop();
        assert!(short_of_values.fit().unwrap_err().contains("values"));
    }
}

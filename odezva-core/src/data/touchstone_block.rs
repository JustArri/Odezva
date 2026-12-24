//! Touchstone blocks: an N-port given by its S, Y or Z parameters at
//! frequencies, as a Touchstone file holds them, fitted by vector fitting
//! to an admittance a time-domain solver can step:
//!
//! Y(s) ≈ G + sC + Σ Rₖ/(s − pₖ),
//!
//! G, C and every Rₖ N×N, the poles shared by all entries, real or in
//! conjugate pairs; Re Y positive semidefinite at every frequency and C's
//! symmetric part too, so the block never gives energy. The lowest order
//! whose RMS error in S is within the limit is kept, up to the maximum
//! order; past that, the best fit found. A one-port takes the scalar fit.

use crate::{
    jobs::results::Complex,
    vector_fitting::{
        self, Options, Passivity, Sample,
        matrix::{self, MatrixOptions, MatrixSample},
    },
};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

/// The most frequencies a block may have.
pub const MAX_POINTS: usize = 100_000;
/// The highest order a fit may use.
pub const MAX_ORDER: usize = 40;
/// The most ports a block may have.
pub const MAX_PORTS: usize = 8;
/// How far S may be from reciprocal, |Sᵢⱼ − Sⱼᵢ|, for a symmetric fit.
pub const RECIPROCITY: f64 = 0.01;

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

/// An N-port's response at frequencies, in SI. In 1D a one-port is a sheet
/// of it in every square: J = Y E; in 3D each port spans its own path.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TouchstoneBlock {
    pub parameter: BlockParameter,
    /// Ω: what S is referred to, and what the fit's error in S is measured
    /// against.
    #[serde(default = "fifty")]
    pub reference_impedance: f64,
    /// N, 1 to 8.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub ports: usize,
    /// Hz, increasing.
    pub frequencies: Vec<f64>,
    /// An N×N matrix per frequency, row by row.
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
    /// Each port's name, such as the result's port it came from; only
    /// shown. Empty, or one per port.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub port_names: Vec<String>,
}

fn one() -> usize {
    1
}

fn is_one(ports: &usize) -> bool {
    *ports == 1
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

/// A pole shared by a block's entries and its residues, N×N row by row.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockPole {
    /// rad/s; a complex pole stands for its conjugate pair.
    pub pole: Complex,
    /// S·rad/s.
    pub residues: Vec<Complex>,
}

/// A block's fit: Y(s) = G + sC + Σ Rₖ/(s − pₖ), in SI, matrices N×N row
/// by row.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockFit {
    pub ports: usize,
    /// G, S.
    pub conductance: Vec<f64>,
    /// C, F.
    pub capacitance: Vec<f64>,
    pub poles: Vec<BlockPole>,
    /// Poles, a pair counting twice.
    pub order: usize,
    /// The RMS of |S_fit − S| over the data, every entry.
    pub error: f64,
}

impl BlockFit {
    /// Y at `frequency`, Hz, row by row.
    pub fn at(&self, frequency: f64) -> Vec<Complex> {
        matrix::MatrixRational {
            ports: self.ports,
            constant: self.conductance.clone(),
            proportional: self.capacitance.clone(),
            poles: self
                .poles
                .iter()
                .map(|pole| matrix::MatrixPole {
                    pole: pole.pole,
                    residues: pole.residues.clone(),
                })
                .collect(),
        }
        .at(TAU * frequency)
    }
}

/// The identity's entry `k` of an n × n matrix.
pub(crate) fn identity(k: usize, n: usize) -> Complex {
    Complex::new(if k % (n + 1) == 0 { 1.0 } else { 0.0 }, 0.0)
}

/// a b, both n × n.
pub(crate) fn product(a: &[Complex], b: &[Complex], n: usize) -> Vec<Complex> {
    (0..n * n)
        .map(|k| {
            let (i, j) = (k / n, k % n);
            (0..n).fold(Complex::default(), |sum, m| {
                sum + a[i * n + m] * b[m * n + j]
            })
        })
        .collect()
}

/// The inverse of an n × n matrix, `None` when it is singular.
pub(crate) fn inverse(m: &[Complex], n: usize) -> Option<Vec<Complex>> {
    let mut a = m.to_vec();
    let mut inv: Vec<Complex> = (0..n * n).map(|k| identity(k, n)).collect();
    let size = m.iter().fold(0.0_f64, |s, x| s.max(x.abs()));
    for c in 0..n {
        let pivot = (c..n).max_by(|&i, &j| a[i * n + c].abs().total_cmp(&a[j * n + c].abs()))?;
        if !(a[pivot * n + c].abs() > 1e-12 * size) {
            return None;
        }
        for k in 0..n {
            a.swap(c * n + k, pivot * n + k);
            inv.swap(c * n + k, pivot * n + k);
        }
        let d = Complex::new(1.0, 0.0) / a[c * n + c];
        for k in 0..n {
            a[c * n + k] = a[c * n + k] * d;
            inv[c * n + k] = inv[c * n + k] * d;
        }
        for i in (0..n).filter(|&i| i != c) {
            let f = a[i * n + c];
            for k in 0..n {
                a[i * n + k] = a[i * n + k] - f * a[c * n + k];
                inv[i * n + k] = inv[i * n + k] - f * inv[c * n + k];
            }
        }
    }
    Some(inv)
}

impl TouchstoneBlock {
    /// Y from a matrix of the block's parameter; `None` when it has none.
    fn admittance(&self, values: &[Complex]) -> Option<Vec<Complex>> {
        let n = self.ports;
        match self.parameter {
            BlockParameter::Y => Some(values.to_vec()),
            BlockParameter::Z => inverse(values, n),
            BlockParameter::S => {
                let plus: Vec<Complex> = (0..n * n).map(|k| identity(k, n) + values[k]).collect();
                let minus: Vec<Complex> = (0..n * n).map(|k| identity(k, n) - values[k]).collect();
                let y = product(&minus, &inverse(&plus, n)?, n);
                Some(
                    y.into_iter()
                        .map(|y| y * (1.0 / self.reference_impedance))
                        .collect(),
                )
            }
        }
    }

    /// S from Y, referred to `reference_impedance`.
    fn reflection(&self, admittance: &[Complex]) -> Vec<Complex> {
        let n = self.ports;
        let zy: Vec<Complex> = admittance
            .iter()
            .map(|&y| y * self.reference_impedance)
            .collect();
        let plus: Vec<Complex> = (0..n * n).map(|k| identity(k, n) + zy[k]).collect();
        let minus: Vec<Complex> = (0..n * n).map(|k| identity(k, n) - zy[k]).collect();
        match inverse(&plus, n) {
            Some(inv) => product(&minus, &inv, n),
            None => vec![Complex::new(f64::NAN, f64::NAN); n * n],
        }
    }

    /// The data's matrices.
    fn matrices(&self) -> impl Iterator<Item = &[Complex]> {
        self.values.chunks(self.ports * self.ports)
    }

    /// The data as admittances, a matrix per frequency.
    pub fn admittances(&self) -> Vec<Vec<Complex>> {
        self.matrices()
            .map(|values| {
                self.admittance(values)
                    .unwrap_or_else(|| vec![Complex::new(f64::NAN, f64::NAN); values.len()])
            })
            .collect()
    }

    /// The data as S, referred to `reference_impedance`.
    pub fn reflections(&self) -> Vec<Vec<Complex>> {
        self.admittances()
            .iter()
            .map(|y| self.reflection(y))
            .collect()
    }

    /// The largest |Sᵢⱼ − Sⱼᵢ| over the data: 0 for a reciprocal block.
    pub fn nonreciprocity(&self) -> f64 {
        let n = self.ports;
        self.reflections()
            .iter()
            .flat_map(|s| {
                (0..n).flat_map(move |i| (0..i).map(move |j| (s[i * n + j] - s[j * n + i]).abs()))
            })
            .fold(0.0, f64::max)
    }

    /// Why the block cannot be fitted as it is.
    pub fn check(&self) -> Result<(), String> {
        let count = self.frequencies.len();
        if !(1..=MAX_PORTS).contains(&self.ports) {
            return Err(format!("a block has 1 to {MAX_PORTS} ports"));
        }
        if count < 2 {
            return Err("a block needs at least two frequencies".into());
        }
        if count > MAX_POINTS {
            return Err(format!("a block has at most {MAX_POINTS} frequencies"));
        }
        let per = self.ports * self.ports;
        if self.values.len() != count * per {
            return Err(if per == 1 {
                format!(
                    "a block has {} values for {count} frequencies",
                    self.values.len()
                )
            } else {
                format!(
                    "a block of {} ports has {} values for {count} frequencies: it needs \
                     {per} for each",
                    self.ports,
                    self.values.len()
                )
            });
        }
        if !self.port_names.is_empty() && self.port_names.len() != self.ports {
            return Err(format!(
                "a block of {} ports has {} port names: give one per port, or none",
                self.ports,
                self.port_names.len()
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
        for (index, values) in self.matrices().enumerate() {
            let finite = self
                .admittance(values)
                .is_some_and(|y| y.iter().all(|y| y.re.is_finite() && y.im.is_finite()));
            if !finite {
                return Err(if self.ports == 1 {
                    format!(
                        "value {index} has no finite admittance: a short circuit cannot be \
                         fitted"
                    )
                } else {
                    format!(
                        "the matrix at {} Hz has no finite admittance: ports joined by a \
                         short cannot be fitted",
                        self.frequencies[index]
                    )
                });
            }
        }
        Ok(())
    }

    /// The RMS of |S_fit − S| over the data, every entry.
    pub fn error(&self, fit: &BlockFit) -> f64 {
        let sum: f64 = self
            .frequencies
            .iter()
            .zip(self.reflections())
            .map(|(&f, s)| {
                self.reflection(&fit.at(f))
                    .iter()
                    .zip(&s)
                    .map(|(a, b)| (*a - *b).abs().powi(2))
                    .sum::<f64>()
            })
            .sum();
        (sum / self.values.len() as f64).sqrt()
    }

    /// The lowest order within the error limit, or the best fit up to the
    /// maximum order.
    pub fn fit(&self) -> Result<BlockFit, String> {
        self.check()?;
        let highest = self.max_order.min(2 * self.frequencies.len() - 2);
        let mut best: Option<BlockFit> = None;
        let mut failure = None;
        for order in 0..=highest {
            let fit = if self.ports == 1 {
                self.fit_one(order)
            } else {
                self.fit_matrix(order)
            };
            let mut fit = match fit {
                Ok(Some(fit)) => fit,
                Ok(None) => continue,
                Err(error) => {
                    failure = Some(error);
                    continue;
                }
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
                break;
            }
        }
        best.ok_or_else(|| failure.unwrap_or_else(|| "the block could not be fitted".into()))
    }

    /// A one-port's fit of `order`, by the scalar fit; `None` when none
    /// keeps C ≥ 0.
    fn fit_one(&self, order: usize) -> Result<Option<BlockFit>, String> {
        // Each point weighs as its error in S does: dS/dY = −2Z₀/(1 + Z₀Y)².
        let samples: Vec<Sample> = self
            .frequencies
            .iter()
            .zip(self.admittances())
            .map(|(&f, y)| {
                let y = y[0];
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
        let mut failure = None;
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
            return Ok(Some(BlockFit {
                ports: 1,
                conductance: vec![rational.constant],
                capacitance: vec![rational.proportional],
                order: rational.order(),
                poles: rational
                    .poles
                    .iter()
                    .map(|pole| BlockPole {
                        pole: pole.pole,
                        residues: vec![pole.residue],
                    })
                    .collect(),
                error: 0.0,
            }));
        }
        failure.map_or(Ok(None), Err)
    }

    /// An N-port's fit of `order`, by the matrix fit of Z₀Y, so that its
    /// entries are near 1; symmetric when the data are reciprocal.
    fn fit_matrix(&self, order: usize) -> Result<Option<BlockFit>, String> {
        let n = self.ports;
        let z0 = self.reference_impedance;
        // dS = −2 (I + Z₀Y)⁻¹ Z₀dY (I + Z₀Y)⁻¹: each frequency weighs as
        // the square of that factor's size.
        let samples: Vec<MatrixSample> = self
            .frequencies
            .iter()
            .zip(self.admittances())
            .map(|(&f, y)| {
                let values: Vec<Complex> = y.iter().map(|&y| y * z0).collect();
                let plus: Vec<Complex> = (0..n * n).map(|k| identity(k, n) + values[k]).collect();
                let size = inverse(&plus, n).map_or(0.0, |inv| {
                    inv.iter().map(|x| x.abs().powi(2)).sum::<f64>() / n as f64
                });
                MatrixSample {
                    omega: TAU * f,
                    values,
                    weight: (2.0 * size).powi(2),
                }
            })
            .collect();
        let options = MatrixOptions {
            order,
            proportional: true,
            passive: true,
            symmetric: self.nonreciprocity() <= RECIPROCITY,
        };
        let rational = matrix::fit(&samples, n, options)?;
        let scaled = |values: Vec<f64>| values.into_iter().map(|x| x / z0).collect();
        Ok(Some(BlockFit {
            ports: n,
            order: rational.order(),
            conductance: scaled(rational.constant),
            capacitance: scaled(rational.proportional),
            poles: rational
                .poles
                .into_iter()
                .map(|pole| BlockPole {
                    pole: pole.pole,
                    residues: pole.residues.into_iter().map(|r| r * (1.0 / z0)).collect(),
                })
                .collect(),
            error: 0.0,
        }))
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
            ports: 1,
            values: frequencies.iter().map(|&f| value(f)).collect(),
            frequencies,
            max_order: 10,
            error_limit: 1e-4,
            source: None,
            port_names: Vec::new(),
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
            assert!(fit.at(f)[0].re >= -1e-12);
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
        assert!((fit.conductance[0] - 0.01).abs() < 1e-8);
        assert!((fit.capacitance[0] - 0.5e-12).abs() < 1e-18);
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

    /// Y of a branch-line coupler at `frequency`: λ/4 lines at 2 GHz, 1–2
    /// and 3–4 of Z₀/√2, 1–4 and 2–3 of Z₀, stamped into a 4 × 4 matrix.
    fn branch_line(frequency: f64) -> Vec<Complex> {
        let theta = std::f64::consts::FRAC_PI_2 * frequency / 2e9;
        let mut y = vec![Complex::default(); 16];
        for (a, b, z) in [
            (0, 1, 50.0 / 2f64.sqrt()),
            (2, 3, 50.0 / 2f64.sqrt()),
            (0, 3, 50.0),
            (1, 2, 50.0),
        ] {
            let own = Complex::new(0.0, -1.0 / (theta.tan() * z));
            let mutual = Complex::new(0.0, 1.0 / (theta.sin() * z));
            y[a * 4 + a] += own;
            y[b * 4 + b] += own;
            y[a * 4 + b] += mutual;
            y[b * 4 + a] += mutual;
        }
        y
    }

    #[test]
    fn a_branch_line_coupler_fits_as_one_four_port() {
        let frequencies: Vec<f64> = (0..81).map(|k| 1.2e9 + k as f64 * 0.02e9).collect();
        let block = TouchstoneBlock {
            parameter: BlockParameter::Y,
            reference_impedance: 50.0,
            ports: 4,
            values: frequencies.iter().flat_map(|&f| branch_line(f)).collect(),
            frequencies,
            max_order: 20,
            error_limit: 0.01,
            source: None,
            port_names: Vec::new(),
        };
        let fit = block.fit().unwrap();
        assert!(fit.error < 0.01, "{}", fit.error);
        // At 2 GHz the through and coupled ports take half the power each,
        // 90° apart.
        let s = block.reflection(&fit.at(2e9));
        assert!((s[1].abs() - 0.5f64.sqrt()).abs() < 0.03, "{s:?}");
        assert!((s[2].abs() - 0.5f64.sqrt()).abs() < 0.03, "{s:?}");
        assert!(s[3].abs() < 0.05, "{s:?}");
        assert!(block.nonreciprocity() < 1e-9);
    }

    #[test]
    fn ports_joined_by_a_short_and_short_matrices_are_refused() {
        // S = [0 1; 1 0] is a through: I + S is singular.
        let through = TouchstoneBlock {
            parameter: BlockParameter::S,
            reference_impedance: 50.0,
            ports: 2,
            frequencies: vec![1e9, 2e9],
            values: [0.0, 1.0, 1.0, 0.0, 0.0, -1.0, -1.0, 0.0]
                .map(|x| Complex::new(x, 0.0))
                .to_vec(),
            max_order: 4,
            error_limit: 0.01,
            source: None,
            port_names: Vec::new(),
        };
        assert!(
            through.fit().unwrap_err().contains("short"),
            "{:?}",
            through.fit()
        );
        let mut short = through.clone();
        short.values.pop();
        assert!(short.fit().unwrap_err().contains("needs 4"));
    }
}

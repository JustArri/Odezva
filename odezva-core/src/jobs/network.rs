//! Other forms of an S-matrix: referred to other impedances, and the
//! impedance and admittance matrices. Matrices are row-major `n × n`, with
//! power waves and real reference impedances. See
//! `book/src/design/network-parameters.md`.

use crate::jobs::results::Complex;
use serde::{Deserialize, Serialize};

/// The form of a network matrix.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkParameters {
    /// Scattering parameters, referred to reference impedances.
    #[default]
    S,
    /// The impedance matrix, Ω.
    Z,
    /// The admittance matrix, S.
    Y,
}

impl NetworkParameters {
    /// The SI unit of the matrix's entries.
    pub fn unit(self) -> &'static str {
        match self {
            NetworkParameters::S => "",
            NetworkParameters::Z => "Ω",
            NetworkParameters::Y => "S",
        }
    }
}

/// Renormalizes an S-matrix from the impedances `from` to `to` (real, Ω):
/// `S' = C (S − Γ)(I − Γ S)⁻¹ C⁻¹`, `Γᵢ = (toᵢ − fromᵢ)/(toᵢ + fromᵢ)`,
/// `Cᵢ = (fromᵢ + toᵢ)/(2√(fromᵢ toᵢ))`.
pub fn renormalize(s: &[Complex], from: &[f64], to: &[f64]) -> Vec<Complex> {
    let n = from.len();
    let gamma: Vec<f64> = from
        .iter()
        .zip(to)
        .map(|(from, to)| (to - from) / (to + from))
        .collect();
    let c: Vec<f64> = from
        .iter()
        .zip(to)
        .map(|(from, to)| (from + to) / (2.0 * (from * to).sqrt()))
        .collect();
    let left = combine(s, |i, j, s| s - identity(i, j) * gamma[i]);
    let right = combine(s, |i, j, s| identity(i, j) - s * gamma[i]);
    let product = multiply(&left, &inverse(&right, n), n);
    (0..n * n)
        .map(|index| {
            let (i, j) = (index / n, index % n);
            product[index] * (c[i] / c[j])
        })
        .collect()
}

/// The impedance matrix of an S-matrix referred to `reference` (Ω):
/// `Z = √R (I + S)(I − S)⁻¹ √R`.
pub fn impedance(s: &[Complex], reference: &[f64]) -> Vec<Complex> {
    let n = reference.len();
    let plus = combine(s, |i, j, s| identity(i, j) + s);
    let minus = combine(s, |i, j, s| identity(i, j) - s);
    let normalized = multiply(&plus, &inverse(&minus, n), n);
    scale(&normalized, reference, |r| r.sqrt())
}

/// The admittance matrix of an S-matrix referred to `reference` (Ω):
/// `Y = √R⁻¹ (I − S)(I + S)⁻¹ √R⁻¹`.
pub fn admittance(s: &[Complex], reference: &[f64]) -> Vec<Complex> {
    let n = reference.len();
    let plus = combine(s, |i, j, s| identity(i, j) + s);
    let minus = combine(s, |i, j, s| identity(i, j) - s);
    let normalized = multiply(&minus, &inverse(&plus, n), n);
    scale(&normalized, reference, |r| 1.0 / r.sqrt())
}

/// Each frequency's `n × n` matrix of `values` (`[frequencies, n, n]`) in
/// the form `parameters`, the S-matrices referred to `reference`, and
/// renormalized to `to` for S.
pub fn convert(
    values: &[Complex],
    reference: &[f64],
    parameters: NetworkParameters,
    to: Option<&[f64]>,
) -> Vec<Complex> {
    let n = reference.len();
    if n == 0 {
        return Vec::new();
    }
    values
        .chunks(n * n)
        .flat_map(|s| match parameters {
            NetworkParameters::S => match to {
                Some(to) => renormalize(s, reference, to),
                None => s.to_vec(),
            },
            NetworkParameters::Z => impedance(s, reference),
            NetworkParameters::Y => admittance(s, reference),
        })
        .collect()
}

fn identity(i: usize, j: usize) -> Complex {
    Complex::new(if i == j { 1.0 } else { 0.0 }, 0.0)
}

/// The matrix of `entry(i, j, sᵢⱼ)`.
fn combine(s: &[Complex], entry: impl Fn(usize, usize, Complex) -> Complex) -> Vec<Complex> {
    let n = (s.len() as f64).sqrt().round() as usize;
    (0..n * n)
        .map(|index| entry(index / n, index % n, s[index]))
        .collect()
}

/// `D M D` with `D = diag(f(Rᵢ))`.
fn scale(matrix: &[Complex], reference: &[f64], f: impl Fn(f64) -> f64) -> Vec<Complex> {
    let factors: Vec<f64> = reference.iter().map(|&r| f(r)).collect();
    combine(matrix, |i, j, m| m * (factors[i] * factors[j]))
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
        (a - b).abs() < 1e-9 * (1.0 + b.abs())
    }

    fn all_close(a: &[Complex], b: &[Complex]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| close(*a, *b))
    }

    fn real(value: f64) -> Complex {
        Complex::new(value, 0.0)
    }

    /// The S-matrix of an impedance `z` in series between ports referred
    /// to `r1` and `r2`.
    fn series(z: Complex, r1: f64, r2: f64) -> Vec<Complex> {
        let total = z + real(r1 + r2);
        let through = real(2.0 * (r1 * r2).sqrt()) / total;
        vec![
            (z + real(r2 - r1)) / total,
            through,
            through,
            (z + real(r1 - r2)) / total,
        ]
    }

    #[test]
    fn renormalizing_a_load_gives_its_reflection_against_the_new_impedance() {
        // A 100 Ω load seen from a 377 Ω line, renormalized to 50 Ω.
        let (eta, load, reference) = (377.0, 100.0, 50.0);
        let s = real((load - eta) / (load + eta));
        let renormalized = renormalize(&[s], &[eta], &[reference]);
        assert!(close(
            renormalized[0],
            real((load - reference) / (load + reference))
        ));
    }

    #[test]
    fn renormalizing_keeps_a_matched_thru_when_the_references_agree() {
        let (zero, one) = (Complex::ZERO, real(1.0));
        let thru = [zero, one, one, zero];
        let same = renormalize(&thru, &[377.0, 377.0], &[377.0, 377.0]);
        assert!(all_close(&same, &thru));
        // A thru between 50 Ω references: the line is invisible, so the
        // references meet directly.
        let fifty = renormalize(&thru, &[377.0, 377.0], &[50.0, 50.0]);
        assert!(all_close(&fifty, &thru));
        // Between 50 Ω and 100 Ω references: a 50 → 100 Ω step.
        let step = renormalize(&thru, &[377.0, 377.0], &[50.0, 100.0]);
        let gamma = (100.0 - 50.0) / 150.0;
        assert!(close(step[0], real(gamma)));
        assert!(close(step[3], real(-gamma)));
        // |S11|² + |S21|² = 1: lossless.
        assert!((step[0].abs().powi(2) + step[2].abs().powi(2) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn a_series_impedance_has_the_textbook_admittance_matrix() {
        let z = Complex::new(30.0, -45.0);
        let s = series(z, 50.0, 75.0);
        let y = real(1.0) / z;
        let minus_y = Complex::ZERO - y;
        assert!(all_close(
            &admittance(&s, &[50.0, 75.0]),
            &[y, minus_y, minus_y, y]
        ));
        // Its renormalization is the same impedance between other ports.
        let other = renormalize(&s, &[50.0, 75.0], &[20.0, 377.0]);
        assert!(all_close(&other, &series(z, 20.0, 377.0)));
    }

    #[test]
    fn a_shunt_admittance_has_the_textbook_impedance_matrix() {
        // An admittance y across the junction of two ports referred to R.
        let (y, r) = (Complex::new(0.01, 0.02), 50.0);
        let total = y * r + real(2.0);
        let reflection = (Complex::ZERO - y * r) / total;
        let through = real(2.0) / total;
        let s = [reflection, through, through, reflection];
        let z = real(1.0) / y;
        assert!(all_close(&impedance(&s, &[r, r]), &[z, z, z, z]));
    }

    #[test]
    fn z_and_y_are_inverses_and_do_not_depend_on_the_reference() {
        let s = [
            Complex::new(0.2, -0.1),
            Complex::new(0.5, 0.3),
            Complex::new(0.1, 0.0),
            Complex::new(0.4, 0.2),
            Complex::new(-0.3, 0.1),
            Complex::new(0.0, 0.25),
            Complex::new(0.15, -0.2),
            Complex::new(0.05, 0.05),
            Complex::new(0.3, -0.35),
        ];
        let (from, to) = ([50.0, 75.0, 120.0], [10.0, 377.0, 50.0]);
        let (z, y) = (impedance(&s, &from), admittance(&s, &from));
        let product = multiply(&z, &y, 3);
        let unit: Vec<Complex> = (0..9).map(|k| identity(k / 3, k % 3)).collect();
        assert!(all_close(&product, &unit));
        let renormalized = renormalize(&s, &from, &to);
        assert!(all_close(&impedance(&renormalized, &to), &z));
        assert!(all_close(&renormalize(&renormalized, &to, &from), &s));
    }

    #[test]
    fn an_open_has_no_impedance_matrix() {
        let z = impedance(&[real(1.0)], &[50.0]);
        assert!(z[0].re.is_nan() || z[0].re.is_infinite());
        assert!(close(admittance(&[real(1.0)], &[50.0])[0], Complex::ZERO));
    }

    #[test]
    fn convert_works_per_frequency() {
        let first = series(real(10.0), 50.0, 50.0);
        let second = series(real(20.0), 50.0, 50.0);
        let values = [first.clone(), second.clone()].concat();
        let y = convert(&values, &[50.0, 50.0], NetworkParameters::Y, None);
        assert!(close(y[0], real(0.1)) && close(y[4], real(0.05)));
        let same = convert(&values, &[50.0, 50.0], NetworkParameters::S, None);
        assert!(all_close(&same, &values));
    }
}

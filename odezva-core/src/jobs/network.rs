//! Other forms of an S-matrix: referred to other impedances, and the
//! impedance and admittance matrices. Matrices are row-major `n × n`, with
//! power waves and real reference impedances. See
//! `book/src/design/network-parameters.md`.

use crate::jobs::results::{Array, ArrayData, Complex, SMatrix};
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

/// An S-matrix referred to `reference` (Ω) as power waves referred to the
/// complex impedances `load` (Ω, real parts above 0), as Kurokawa defines
/// them: `S' = F (Z − R*)(Z + R)⁻¹ F⁻¹`, `R = diag(load)`,
/// `Fᵢ = 1/(2√Re Rᵢ)`. For one port it is `(Z − R*)/(Z + R)`, zero at the
/// conjugate match; real loads give [`renormalize`]'s matrix.
pub fn power_waves(s: &[Complex], reference: &[f64], load: &[Complex]) -> Vec<Complex> {
    let n = reference.len();
    let z = impedance(s, reference);
    let minus = combine(&z, |i, j, z| z - identity(i, j) * load[i].conj());
    let plus = combine(&z, |i, j, z| z + identity(i, j) * load[i]);
    let product = multiply(&minus, &inverse(&plus, n), n);
    let f: Vec<f64> = load.iter().map(|r| 1.0 / (2.0 * r.re.sqrt())).collect();
    combine(&product, |i, j, p| p * (f[i] / f[j]))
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
    let references = vec![reference.to_vec(); values.len() / (n * n)];
    convert_each(values, &references, parameters, to)
}

/// As [`convert`], with each frequency's matrix referred to its own
/// impedances: `references[k]` for the k-th.
pub fn convert_each(
    values: &[Complex],
    references: &[Vec<f64>],
    parameters: NetworkParameters,
    to: Option<&[f64]>,
) -> Vec<Complex> {
    let Some(n) = references.first().map(Vec::len).filter(|&n| n > 0) else {
        return Vec::new();
    };
    values
        .chunks(n * n)
        .zip(references)
        .flat_map(|(s, reference)| match parameters {
            NetworkParameters::S => match to {
                Some(to) => renormalize(s, reference, to),
                None => s.to_vec(),
            },
            NetworkParameters::Z => impedance(s, reference),
            NetworkParameters::Y => admittance(s, reference),
        })
        .collect()
}

/// The TDR impedance profile of port modes from their waves `incident`
/// and `outgoing` (`[times, n]`, real), referred to `reference` (Ω, one per
/// port mode): `Z(t) = R (A(t) + B(t))/(A(t) − B(t))`, A and B the running
/// integrals of the waves, which is ∫V / ∫I at the port. A port mode whose
/// incident wave carries too little DC (|∫a| under a tenth of ∫|a|) gets
/// NaN, and so does every time before its step has risen to 1 % of its
/// height; `None` when no port mode has a profile.
pub fn tdr_impedance(incident: &[f64], outgoing: &[f64], reference: &[f64]) -> Option<Vec<f64>> {
    let n = reference.len();
    if n == 0 {
        return None;
    }
    let times = incident.len() / n;
    let mut profile = vec![f64::NAN; times * n];
    let mut any = false;
    for (i, &r) in reference.iter().enumerate() {
        let a = |t: usize| incident[t * n + i];
        let total: f64 = (0..times).map(a).sum();
        let spread: f64 = (0..times).map(|t| a(t).abs()).sum();
        if spread == 0.0 || total.abs() < 0.1 * spread {
            continue;
        }
        any = true;
        let (mut a_sum, mut b_sum) = (0.0, 0.0);
        for t in 0..times {
            a_sum += a(t);
            b_sum += outgoing[t * n + i];
            if a_sum.abs() >= 0.01 * total.abs() {
                profile[t * n + i] = r * (a_sum + b_sum) / (a_sum - b_sum);
            }
        }
    }
    any.then_some(profile)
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

/// The S-matrix of a split job, from its parts' S-matrices (see
/// [`SMatrix::driven`]): each column from the part that ran it, then the
/// whole matrix referred to the reference impedances. The parts must agree
/// on everything but their columns, and run each column once.
pub fn join_columns(parts: &[&SMatrix<Array>]) -> Result<SMatrix<Array>, String> {
    let Some(&first) = parts.first() else {
        return Err("there are no parts to join".into());
    };
    let n = first.terminals.len();
    let complex = |array: &Array| match &array.data {
        ArrayData::Complex(values) => Ok(values.clone()),
        _ => Err("an S-matrix's values are complex".to_owned()),
    };
    let mut owner: Vec<Option<usize>> = vec![None; n];
    for (index, part) in parts.iter().enumerate() {
        if part.terminals != first.terminals
            || part.frequencies != first.frequencies
            || part.reference_impedances != first.reference_impedances
            || part.wave_impedances != first.wave_impedances
            || part.line_impedances != first.line_impedances
            || part.reference_impedance_spectrum != first.reference_impedance_spectrum
            || part.load_impedances != first.load_impedances
            || part.values.shape != first.values.shape
        {
            return Err(format!(
                "part {} has another S-matrix than part 1: its ports, frequencies or impedances \
                 differ",
                index + 1
            ));
        }
        let driven: Vec<usize> = if part.driven.is_empty() {
            (0..n).collect()
        } else {
            part.driven.clone()
        };
        for j in driven {
            if j >= n {
                return Err(format!("part {} ran column {j} of {n}", index + 1));
            }
            if let Some(other) = owner[j].replace(index) {
                return Err(format!(
                    "parts {} and {} both ran terminal {}",
                    other + 1,
                    index + 1,
                    first.terminals[j]
                ));
            }
        }
    }
    if let Some(j) = owner.iter().position(Option::is_none) {
        return Err(format!("no part ran terminal {}", first.terminals[j]));
    }
    let owner: Vec<usize> = owner.into_iter().map(|index| index.unwrap_or(0)).collect();
    let values: Vec<Vec<Complex>> = parts
        .iter()
        .map(|part| complex(&part.values))
        .collect::<Result<_, _>>()?;
    let count = values[0].len() / (n * n).max(1);
    let mut joined = Vec::with_capacity(values[0].len());
    for k in 0..count {
        let mut s = vec![Complex::ZERO; n * n];
        for i in 0..n {
            for j in 0..n {
                s[i * n + j] = values[owner[j]][(k * n + i) * n + j];
            }
        }
        // A part's columns are unreferred; a whole job's already are.
        if parts.iter().any(|part| !part.driven.is_empty()) {
            s = renormalize(&s, &first.own_at(k), &first.references_at(k));
        }
        joined.extend(s);
    }
    let conversion = match &first.conversion {
        Some(conversion) => {
            let mut sources = Vec::with_capacity(parts.len());
            for part in parts {
                let Some(own) = &part.conversion else {
                    return Err("only some parts have the conversion matrix".into());
                };
                sources.push(complex(&own.values)?);
            }
            let mut values = sources[0].clone();
            for (at, value) in values.iter_mut().enumerate() {
                *value = sources[owner[at % n]][at];
            }
            Some(super::results::ConversionData {
                values: Array {
                    data: ArrayData::Complex(values),
                    ..conversion.values.clone()
                },
                ..conversion.clone()
            })
        }
        None => None,
    };
    Ok(SMatrix {
        values: Array {
            data: ArrayData::Complex(joined),
            ..first.values.clone()
        },
        conversion,
        driven: Vec::new(),
        ..first.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_waves_are_zero_at_the_conjugate_match() {
        // A one-port of Z = 30 + j40 Ω, stored against 50 Ω.
        let z = Complex::new(30.0, 40.0);
        let s = [(z - real(50.0)) / (z + real(50.0))];
        let matched = power_waves(&s, &[50.0], &[z.conj()]);
        assert!(matched[0].abs() < 1e-12, "{matched:?}");
        let load = Complex::new(10.0, -5.0);
        let expected = (z - load.conj()) / (z + load);
        assert!(close(power_waves(&s, &[50.0], &[load])[0], expected));
        // Real loads renormalize.
        let s = [
            Complex::new(0.2, 0.1),
            Complex::new(0.5, -0.3),
            Complex::new(0.5, -0.3),
            Complex::new(-0.1, 0.4),
        ];
        assert!(all_close(
            &power_waves(&s, &[50.0, 75.0], &[real(20.0), real(100.0)]),
            &renormalize(&s, &[50.0, 75.0], &[20.0, 100.0])
        ));
    }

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
    fn a_tdr_profile_is_the_load_a_step_sees() {
        // A smooth unit step into a 377 Ω line: the first half of the time
        // matched, then reflecting −1/3 (a 188.5 Ω load), the second port
        // never driven.
        let r = 377.0;
        let pulse: Vec<f64> = (0..200)
            .map(|t| (-((t as f64 - 20.0) / 5.0).powi(2)).exp())
            .collect();
        let mut incident = vec![0.0; 400];
        let mut outgoing = vec![0.0; 400];
        for (t, &a) in pulse.iter().enumerate() {
            incident[2 * t] = a;
            if t >= 100 {
                outgoing[2 * t] = -pulse[t - 100] / 3.0;
            }
        }
        let profile = tdr_impedance(&incident, &outgoing, &[r, 50.0]).unwrap();
        assert!(profile[0].is_nan(), "before the step");
        assert!((profile[2 * 60] - r).abs() < 1e-9);
        assert!((profile[2 * 199] - r / 2.0).abs() < 1e-6);
        assert!(profile.iter().skip(1).step_by(2).all(|z| z.is_nan()));

        // A pulse without DC has no profile.
        let ricker: Vec<f64> = (0..200)
            .map(|t| {
                let x = (t as f64 - 100.0) / 10.0;
                (1.0 - x * x) * (-x * x / 2.0).exp()
            })
            .collect();
        assert!(tdr_impedance(&ricker, &vec![0.0; 200], &[r]).is_none());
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

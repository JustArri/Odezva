//! Rational fits of sampled frequency responses, by vector fitting.
//!
//! A response h(s), s = jω, sampled at real frequencies, is fitted by
//!
//! h(s) ≈ d + s e + Σ rₖ/(s − pₖ),
//!
//! with poles real or in conjugate pairs, so that h is real in time. The
//! poles are found by Gustavsen and Semlyen's iteration: a scaling function
//! σ(s) = 1 + Σ r̃ₖ/(s − pₖ) is fitted with σh, and its zeros are the next
//! poles. Unstable poles are reflected into the left half-plane. Residues
//! and d then follow by linear least squares.
//!
//! A fit is passive when a linear function of it, the loss it describes,
//! is not negative at any frequency: −Im h for a permittivity (e^{jωt}),
//! Re h for an admittance. Where it is, the residues are fitted again with
//! those frequencies held at zero loss, until none is left.

pub mod matrix;

use crate::jobs::{
    resonances::{least_squares, roots},
    results::Complex,
};

/// A pole of a real rational function and its residue. A complex pole
/// stands for its conjugate pair: only the one with Im > 0 is kept.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pole {
    /// rad/s.
    pub pole: Complex,
    /// rad/s, times the response's unit.
    pub residue: Complex,
}

impl Pole {
    pub fn is_pair(&self) -> bool {
        self.pole.im != 0.0
    }

    /// Its value at `s` (rad/s), its conjugate's added for a pair.
    pub fn at(&self, s: Complex) -> Complex {
        let one = self.residue / (s - self.pole);
        if self.is_pair() {
            one + self.residue.conj() / (s - self.pole.conj())
        } else {
            one
        }
    }
}

/// d + s e + Σ rₖ/(s − pₖ).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Rational {
    /// d.
    pub constant: f64,
    /// e, s.
    pub proportional: f64,
    pub poles: Vec<Pole>,
}

impl Rational {
    /// Its value at angular frequency `omega`, rad/s.
    pub fn at(&self, omega: f64) -> Complex {
        let s = Complex::new(0.0, omega);
        self.poles.iter().fold(
            Complex::new(self.constant, omega * self.proportional),
            |sum, pole| sum + pole.at(s),
        )
    }

    /// Its order: the number of poles, a pair counting twice.
    pub fn order(&self) -> usize {
        self.poles
            .iter()
            .map(|pole| 1 + pole.is_pair() as usize)
            .sum()
    }
}

/// One sampled value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    /// rad/s, above 0.
    pub omega: f64,
    pub value: Complex,
    /// How much its error counts, 0 or more; 1 is the usual.
    pub weight: f64,
}

impl Sample {
    pub fn new(omega: f64, value: Complex) -> Self {
        Self {
            omega,
            value,
            weight: 1.0,
        }
    }
}

/// What makes a fit passive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Passivity {
    /// −Im h ≥ 0: a permittivity's or permeability's loss, e^{jωt}.
    Lossy,
    /// Re h ≥ 0: an admittance's or impedance's.
    Resistive,
}

impl Passivity {
    /// The loss of a value.
    fn loss(self, value: Complex) -> f64 {
        match self {
            Passivity::Lossy => -value.im,
            Passivity::Resistive => value.re,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    /// How many poles, a pair counting twice.
    pub order: usize,
    /// Whether to fit d; otherwise d = 0.
    pub constant: bool,
    /// Whether to fit e; otherwise e = 0.
    pub proportional: bool,
    pub passivity: Option<Passivity>,
}

/// The terms fitted beside the poles, d and s e, as columns after theirs.
#[derive(Debug, Clone, Copy)]
struct Extras {
    constant: bool,
    proportional: bool,
}

impl Extras {
    fn count(self) -> usize {
        self.constant as usize + self.proportional as usize
    }

    /// Their columns at `s`.
    fn row(self, s: Complex) -> Vec<Complex> {
        let mut row = Vec::new();
        if self.constant {
            row.push(Complex::new(1.0, 0.0));
        }
        if self.proportional {
            row.push(s);
        }
        row
    }
}

/// Pole relocations; they settle in a few.
const ITERATIONS: usize = 12;
/// Rounds of passivity enforcement.
const PASSIVITY_ROUNDS: usize = 30;
/// Frequencies checked for passivity, from a decade below the data to a
/// decade above.
const PASSIVITY_POINTS: usize = 2000;

/// Fits `samples`.
pub fn fit(samples: &[Sample], options: Options) -> Result<Rational, String> {
    if samples.len() < 2 {
        return Err("a fit needs at least two samples".into());
    }
    if let Some(sample) = samples
        .iter()
        .find(|sample| sample.omega.is_nan() || sample.omega <= 0.0)
    {
        return Err(format!(
            "frequencies must be positive, not {} Hz",
            sample.omega / TAU
        ));
    }
    if samples.iter().any(|sample| {
        !(sample.omega.is_finite() && sample.value.re.is_finite() && sample.value.im.is_finite())
    }) {
        return Err("samples must be finite".into());
    }
    if samples
        .iter()
        .any(|sample| !(sample.weight >= 0.0 && sample.weight.is_finite()))
        || samples.iter().all(|sample| sample.weight == 0.0)
    {
        return Err("weights must be 0 or more, and one above 0".into());
    }
    let extras = Extras {
        constant: options.constant,
        proportional: options.proportional,
    };
    let unknowns = options.order + extras.count();
    if unknowns == 0 || 2 * samples.len() < unknowns {
        return Err(format!(
            "{} samples cannot fix {} poles: give at least {}",
            samples.len(),
            options.order,
            unknowns.div_ceil(2)
        ));
    }
    // Normalized frequencies keep the polynomials and systems well scaled.
    let scale = samples
        .iter()
        .map(|sample| sample.omega)
        .fold(0.0, f64::max);
    let points: Vec<Point> = samples
        .iter()
        .map(|sample| Point {
            s: Complex::new(0.0, sample.omega / scale),
            h: sample.value,
            weight: sample.weight.sqrt(),
        })
        .collect();
    let low = samples
        .iter()
        .map(|sample| sample.omega)
        .fold(f64::MAX, f64::min)
        / scale;

    let mut poles = starting_poles(options.order, low.max(1e-6), 1.0);
    for _ in 0..ITERATIONS {
        if poles.is_empty() {
            break;
        }
        poles = relocate(&points, &poles, extras)?;
    }
    let mut constraints: Vec<f64> = Vec::new();
    let mut rational = residues(&points, &poles, extras, &constraints, options.passivity);
    if let Some(passivity) = options.passivity {
        for _ in 0..PASSIVITY_ROUNDS {
            let violations = violations(&rational, passivity, low / 10.0, 10.0);
            if violations.is_empty() {
                break;
            }
            constraints.extend(violations);
            rational = residues(&points, &poles, extras, &constraints, Some(passivity));
        }
        if !violations(&rational, passivity, low / 10.0, 10.0).is_empty() {
            return Err("no passive fit was found: try another number of poles".into());
        }
    }
    // Back to rad/s.
    rational.proportional /= scale;
    for pole in &mut rational.poles {
        pole.pole = pole.pole * scale;
        pole.residue = pole.residue * scale;
    }
    Ok(rational)
}

const TAU: f64 = std::f64::consts::TAU;

/// A sample at normalized s, its rows scaled by `weight`, √ of the sample's.
struct Point {
    s: Complex,
    h: Complex,
    weight: f64,
}

/// Complex pairs spread over `low..high` (normalized rad/s), lightly
/// damped, and a real pole in the middle for an odd order.
pub(crate) fn starting_poles(order: usize, low: f64, high: f64) -> Vec<Complex> {
    let pairs = order / 2;
    let mut poles = Vec::new();
    for k in 0..pairs {
        let fraction = if pairs == 1 {
            0.5
        } else {
            k as f64 / (pairs - 1) as f64
        };
        let beta = low * (high / low).powf(fraction);
        poles.push(Complex::new(-beta / 100.0, beta));
    }
    if order % 2 == 1 {
        poles.push(Complex::new(-(low * high).sqrt(), 0.0));
    }
    poles
}

/// The real basis of a pole set at `s`: 1/(s − p) for a real pole, and for
/// a pair 1/(s − p) + 1/(s − p*) and j/(s − p) − j/(s − p*).
pub(crate) fn basis(poles: &[Complex], s: Complex) -> Vec<Complex> {
    let mut functions = Vec::new();
    let one = Complex::new(1.0, 0.0);
    let j = Complex::new(0.0, 1.0);
    for &pole in poles {
        let a = one / (s - pole);
        if pole.im == 0.0 {
            functions.push(a);
        } else {
            let b = one / (s - pole.conj());
            functions.push(a + b);
            functions.push(j * a - j * b);
        }
    }
    functions
}

/// Solves the real least-squares system whose complex rows are `rows`:
/// each splits into its real and imaginary parts.
fn solve_real(rows: &[Vec<Complex>], rhs: &[Complex], extra: &[(Vec<f64>, f64)]) -> Vec<f64> {
    let cols = rows.first().map_or(0, Vec::len);
    let mut matrix = Vec::with_capacity((2 * rows.len() + extra.len()) * cols);
    let mut right = Vec::new();
    for (row, value) in rows.iter().zip(rhs) {
        matrix.extend(row.iter().map(|x| Complex::new(x.re, 0.0)));
        right.push(Complex::new(value.re, 0.0));
        matrix.extend(row.iter().map(|x| Complex::new(x.im, 0.0)));
        right.push(Complex::new(value.im, 0.0));
    }
    for (row, value) in extra {
        matrix.extend(row.iter().map(|&x| Complex::new(x, 0.0)));
        right.push(Complex::new(*value, 0.0));
    }
    let count = right.len();
    // Columns scaled to one norm, then the solution scaled back.
    let norms: Vec<f64> = (0..cols)
        .map(|c| {
            (0..count)
                .map(|r| matrix[r * cols + c].re.powi(2))
                .sum::<f64>()
                .sqrt()
                .max(f64::MIN_POSITIVE)
        })
        .collect();
    for r in 0..count {
        for c in 0..cols {
            matrix[r * cols + c].re /= norms[c];
        }
    }
    least_squares(&matrix, count, cols, &right, 1e-13)
        .into_iter()
        .zip(&norms)
        .map(|(x, norm)| x.re / norm)
        .collect()
}

/// The next poles: the zeros of σ fitted with σh = Σ cφ + d.
fn relocate(points: &[Point], poles: &[Complex], extras: Extras) -> Result<Vec<Complex>, String> {
    let mut rows = Vec::new();
    let mut rhs = Vec::new();
    for point in points {
        let phi = basis(poles, point.s);
        let mut row = phi.clone();
        row.extend(extras.row(point.s));
        row.extend(phi.iter().map(|&f| Complex::default() - point.h * f));
        rows.push(row.into_iter().map(|x| x * point.weight).collect());
        rhs.push(point.h * point.weight);
    }
    let x = solve_real(&rows, &rhs, &[]);
    let n = basis(poles, Complex::new(0.0, 1.0)).len();
    sigma_zeros(poles, &x[n + extras.count()..])
}

/// The next poles: the zeros of σ = 1 + Σ r̃/(s − p), `tilde` its real
/// coefficients in the order of [`basis`].
pub(crate) fn sigma_zeros(poles: &[Complex], tilde: &[f64]) -> Result<Vec<Complex>, String> {
    // σ = 1 + Σ r̃/(s − p) over every pole, conjugates included.
    let mut all = Vec::new();
    let mut weights = Vec::new();
    let mut k = 0;
    for &pole in poles {
        if pole.im == 0.0 {
            all.push(pole);
            weights.push(Complex::new(tilde[k], 0.0));
            k += 1;
        } else {
            let r = Complex::new(tilde[k], tilde[k + 1]);
            all.push(pole);
            weights.push(r);
            all.push(pole.conj());
            weights.push(r.conj());
            k += 2;
        }
    }
    // Its numerator Π(s − p) + Σ r̃ᵢ Π_{j≠i}(s − pⱼ), lowest power first.
    let product = |skip: Option<usize>| {
        let mut coefficients = vec![Complex::new(1.0, 0.0)];
        for (index, &pole) in all.iter().enumerate() {
            if Some(index) == skip {
                continue;
            }
            let mut next = vec![Complex::default(); coefficients.len() + 1];
            for (power, &c) in coefficients.iter().enumerate() {
                next[power + 1] += c;
                next[power] = next[power] - c * pole;
            }
            coefficients = next;
        }
        coefficients
    };
    let mut numerator = product(None);
    for (index, &weight) in weights.iter().enumerate() {
        for (power, c) in product(Some(index)).into_iter().enumerate() {
            numerator[power] += weight * c;
        }
    }
    let zeros = roots(&numerator);
    if zeros.len() != all.len()
        || zeros
            .iter()
            .any(|z| !(z.re.is_finite() && z.im.is_finite()))
    {
        return Err("the pole iteration failed: try another number of poles".into());
    }
    Ok(pair_up(zeros))
}

/// Stable poles from the zeros: reflected into the left half-plane, the
/// pairs kept by their member with Im > 0, near-real ones made real.
fn pair_up(zeros: Vec<Complex>) -> Vec<Complex> {
    let mut reals = Vec::new();
    let mut uppers = Vec::new();
    let mut lowers = 0;
    for zero in zeros {
        let zero = Complex::new(-zero.re.abs().max(1e-9 * zero.abs()), zero.im);
        if zero.im.abs() <= 1e-8 * zero.abs() {
            reals.push(Complex::new(zero.re, 0.0));
        } else if zero.im > 0.0 {
            uppers.push(zero);
        } else {
            lowers += 1;
        }
    }
    // Unmatched members of pairs are taken as real poles.
    while uppers.len() > lowers {
        let pole = uppers.pop().expect("an upper pole");
        reals.push(Complex::new(pole.re, 0.0));
    }
    for _ in uppers.len()..lowers {
        reals.push(reals.last().copied().unwrap_or(Complex::new(-1.0, 0.0)));
    }
    uppers.sort_by(|a, b| a.im.total_cmp(&b.im));
    reals.sort_by(|a, b| b.re.total_cmp(&a.re));
    uppers.into_iter().chain(reals).collect()
}

/// Residues and d for fixed poles, with each frequency in `constraints`
/// (normalized rad/s) held at a small positive loss.
fn residues(
    points: &[Point],
    poles: &[Complex],
    extras: Extras,
    constraints: &[f64],
    passivity: Option<Passivity>,
) -> Rational {
    let mut rows = Vec::new();
    let mut rhs = Vec::new();
    let mut size = 0.0_f64;
    for point in points {
        let mut row = basis(poles, point.s);
        row.extend(extras.row(point.s));
        rows.push(row.into_iter().map(|x| x * point.weight).collect());
        rhs.push(point.h * point.weight);
        size = size.max(point.h.abs());
    }
    let weight = 10.0 * (points.len() as f64).sqrt();
    let extra: Vec<(Vec<f64>, f64)> = match passivity {
        Some(passivity) => constraints
            .iter()
            .map(|&omega| {
                let s = Complex::new(0.0, omega);
                let mut row = basis(poles, s);
                row.extend(extras.row(s));
                let losses = row.iter().map(|&f| weight * passivity.loss(f)).collect();
                (losses, weight * 1e-6 * size)
            })
            .collect(),
        None => Vec::new(),
    };
    let x = solve_real(&rows, &rhs, &extra);
    let n = x.len() - extras.count();
    let mut rational = Rational {
        constant: if extras.constant { x[n] } else { 0.0 },
        proportional: if extras.proportional {
            x[x.len() - 1]
        } else {
            0.0
        },
        poles: Vec::new(),
    };
    let mut k = 0;
    for &pole in poles {
        if pole.im == 0.0 {
            rational.poles.push(Pole {
                pole,
                residue: Complex::new(x[k], 0.0),
            });
            k += 1;
        } else {
            rational.poles.push(Pole {
                pole,
                residue: Complex::new(x[k], x[k + 1]),
            });
            k += 2;
        }
    }
    rational
}

/// Frequencies (normalized rad/s) in `low..high` where the fit's loss is
/// negative: the worst of each stretch.
fn violations(rational: &Rational, passivity: Passivity, low: f64, high: f64) -> Vec<f64> {
    let size = rational
        .poles
        .iter()
        .map(|pole| pole.residue.abs() / pole.pole.abs().max(f64::MIN_POSITIVE))
        .fold(rational.constant.abs(), f64::max);
    let tolerance = 1e-9 * size;
    let mut found = Vec::new();
    let mut worst: Option<(f64, f64)> = None;
    for k in 0..PASSIVITY_POINTS {
        let omega = low * (high / low).powf(k as f64 / (PASSIVITY_POINTS - 1) as f64);
        let loss = passivity.loss(rational.at(omega));
        if loss < -tolerance {
            if worst.is_none_or(|(_, value)| loss < value) {
                worst = Some((omega, loss));
            }
        } else if let Some((omega, _)) = worst.take() {
            found.push(omega);
        }
    }
    if let Some((omega, _)) = worst {
        found.push(omega);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sampled(rational: &Rational, count: usize, low: f64, high: f64) -> Vec<Sample> {
        (0..count)
            .map(|k| {
                let omega = low * (high / low).powf(k as f64 / (count - 1) as f64);
                Sample::new(omega, rational.at(omega))
            })
            .collect()
    }

    fn worst_error(rational: &Rational, samples: &[Sample]) -> f64 {
        let size = samples
            .iter()
            .map(|sample| sample.value.abs())
            .fold(0.0, f64::max);
        samples
            .iter()
            .map(|sample| (rational.at(sample.omega) - sample.value).abs())
            .fold(0.0, f64::max)
            / size
    }

    #[test]
    fn a_rational_response_is_found_again() {
        // A Debye term and a Lorentz pair of a permittivity, at GHz.
        let exact = Rational {
            constant: 0.0,
            proportional: 0.0,
            poles: vec![
                Pole {
                    pole: Complex::new(-1e9, 0.0),
                    residue: Complex::new(3e9, 0.0),
                },
                Pole {
                    pole: Complex::new(-2e8, 2.0 * TAU * 5e9),
                    residue: Complex::new(0.0, -1e10),
                },
            ],
        };
        let samples = sampled(&exact, 200, TAU * 1e8, TAU * 2e10);
        let fitted = fit(
            &samples,
            Options {
                order: 3,
                constant: false,
                proportional: false,
                passivity: Some(Passivity::Lossy),
            },
        )
        .unwrap();
        assert_eq!(fitted.order(), 3);
        let error = worst_error(&fitted, &samples);
        assert!(error < 1e-6, "{error}: {fitted:?}");
    }

    #[test]
    fn a_measured_like_response_is_fitted_passive() {
        // A Havriliak–Negami-like relaxation is not rational: a few poles
        // fit it closely, and the fit loses energy everywhere.
        let samples: Vec<Sample> = (0..120)
            .map(|k| {
                let f = 1e8 * (1e3_f64).powf(k as f64 / 119.0);
                let x = Complex::new(0.0, f / 3e9);
                // Cole–Cole: Δ/(1 + (jωτ)^0.8).
                let power = Complex::new(
                    x.abs().powf(0.8) * (0.8 * x.arg()).cos(),
                    x.abs().powf(0.8) * (0.8 * x.arg()).sin(),
                );
                Sample::new(
                    TAU * f,
                    Complex::new(5.0, 0.0) / (Complex::new(1.0, 0.0) + power),
                )
            })
            .collect();
        let fitted = fit(
            &samples,
            Options {
                order: 6,
                constant: true,
                proportional: false,
                passivity: Some(Passivity::Lossy),
            },
        )
        .unwrap();
        let error = worst_error(&fitted, &samples);
        assert!(error < 0.01, "{error}");
        for k in 0..1000 {
            let omega = TAU * 1e6 * (1e6_f64).powf(k as f64 / 999.0);
            assert!(fitted.at(omega).im <= 1e-9, "{}", fitted.at(omega).im);
        }
    }

    #[test]
    fn too_few_samples_are_refused() {
        let samples = [
            Sample::new(1.0, Complex::new(1.0, 0.0)),
            Sample::new(2.0, Complex::new(1.0, 0.0)),
        ];
        let error = fit(
            &samples,
            Options {
                order: 6,
                constant: true,
                proportional: false,
                passivity: None,
            },
        )
        .unwrap_err();
        assert!(error.contains("at least 4"), "{error}");
    }
}

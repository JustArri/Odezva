//! Vector fitting of a square matrix of responses sharing their poles, as
//! an N-port's admittance:
//!
//! Y(s) ≈ D + s E + Σₖ Rₖ/(s − pₖ),
//!
//! D, E and every Rₖ N×N, the poles common to all entries. The poles move
//! by the scalar iteration's σ, fitted to every entry at once: each entry's
//! own unknowns are eliminated by a QR factorization, and the rows left for
//! σ are stacked (Deschrijver's fast vector fitting).
//!
//! A passive fit has Re Y = (Y + Yᴴ)/2 positive semidefinite at every
//! frequency. Where an eigenvalue is negative, the residues and D are
//! perturbed as little as the data allow, in the fit's own least-squares
//! norm, so that the eigenvector's form there is slightly positive; the
//! frequencies found are kept as the rounds go on.

use super::{ITERATIONS, PASSIVITY_POINTS, basis, sigma_zeros, starting_poles};
use crate::jobs::{optimize::eigen, resonances::least_squares, results::Complex};

/// Rounds of passivity enforcement.
const PASSIVITY_ROUNDS: usize = 20;

/// A pole shared by every entry and its residue matrix. A complex pole
/// stands for its conjugate pair, as in the scalar fit.
#[derive(Debug, Clone, PartialEq)]
pub struct MatrixPole {
    /// rad/s.
    pub pole: Complex,
    /// N×N, row by row; rad/s times the response's unit.
    pub residues: Vec<Complex>,
}

impl MatrixPole {
    pub fn is_pair(&self) -> bool {
        self.pole.im != 0.0
    }
}

/// D + s E + Σ Rₖ/(s − pₖ), matrices N×N row by row.
#[derive(Debug, Clone, PartialEq)]
pub struct MatrixRational {
    pub ports: usize,
    /// D.
    pub constant: Vec<f64>,
    /// E, s.
    pub proportional: Vec<f64>,
    pub poles: Vec<MatrixPole>,
}

impl MatrixRational {
    /// Its value at angular frequency `omega`, rad/s, row by row.
    pub fn at(&self, omega: f64) -> Vec<Complex> {
        let s = Complex::new(0.0, omega);
        let mut values: Vec<Complex> = self
            .constant
            .iter()
            .zip(&self.proportional)
            .map(|(&d, &e)| Complex::new(d, omega * e))
            .collect();
        for pole in &self.poles {
            let one = Complex::new(1.0, 0.0);
            let a = one / (s - pole.pole);
            let b = one / (s - pole.pole.conj());
            for (value, &residue) in values.iter_mut().zip(&pole.residues) {
                *value += if pole.is_pair() {
                    residue * a + residue.conj() * b
                } else {
                    residue * a
                };
            }
        }
        values
    }

    /// Its order: the number of poles, a pair counting twice.
    pub fn order(&self) -> usize {
        self.poles
            .iter()
            .map(|pole| 1 + pole.is_pair() as usize)
            .sum()
    }
}

/// One sampled matrix.
#[derive(Debug, Clone, PartialEq)]
pub struct MatrixSample {
    /// rad/s, above 0.
    pub omega: f64,
    /// N×N, row by row.
    pub values: Vec<Complex>,
    /// How much its error counts, 0 or more.
    pub weight: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatrixOptions {
    /// How many poles, a pair counting twice.
    pub order: usize,
    /// Whether to fit E; otherwise E = 0.
    pub proportional: bool,
    /// Whether to enforce Re Y ≥ 0, with E's symmetric part made positive
    /// semidefinite.
    pub passive: bool,
    /// Whether to fit Y's symmetric part, so that the fit is reciprocal.
    pub symmetric: bool,
}

/// A sample at normalized s, its rows scaled by √ of its weight.
struct Point {
    s: Complex,
    values: Vec<Complex>,
    weight: f64,
}

/// The entries fitted as one: an entry and, for a symmetric fit, its
/// mirror.
type Group = Vec<(usize, usize)>;

/// Fits `samples` of `ports` × `ports` matrices.
pub fn fit(
    samples: &[MatrixSample],
    ports: usize,
    options: MatrixOptions,
) -> Result<MatrixRational, String> {
    let n2 = ports * ports;
    if ports == 0 {
        return Err("a matrix fit needs at least one port".into());
    }
    if samples.len() < 2 {
        return Err("a fit needs at least two samples".into());
    }
    if samples.iter().any(|sample| sample.values.len() != n2) {
        return Err(format!("every sample must hold {n2} values"));
    }
    if samples
        .iter()
        .any(|sample| !(sample.omega.is_finite() && sample.omega > 0.0))
    {
        return Err("frequencies must be positive".into());
    }
    if samples.iter().any(|sample| {
        sample
            .values
            .iter()
            .any(|value| !(value.re.is_finite() && value.im.is_finite()))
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
    let extras = 1 + options.proportional as usize;
    let unknowns = options.order + extras;
    if 2 * samples.len() < unknowns + options.order {
        return Err(format!(
            "{} samples cannot fix {} poles",
            samples.len(),
            options.order
        ));
    }
    let groups: Vec<Group> = if options.symmetric {
        (0..ports)
            .flat_map(|a| (a..ports).map(move |b| (a, b)))
            .map(|(a, b)| {
                if a == b {
                    vec![(a, a)]
                } else {
                    vec![(a, b), (b, a)]
                }
            })
            .collect()
    } else {
        (0..ports)
            .flat_map(|a| (0..ports).map(move |b| vec![(a, b)]))
            .collect()
    };
    let scale = samples
        .iter()
        .map(|sample| sample.omega)
        .fold(0.0, f64::max);
    let low = samples
        .iter()
        .map(|sample| sample.omega)
        .fold(f64::MAX, f64::min)
        / scale;
    let points: Vec<Point> = samples
        .iter()
        .map(|sample| Point {
            s: Complex::new(0.0, sample.omega / scale),
            values: groups
                .iter()
                .map(|group| {
                    let sum = group.iter().fold(Complex::default(), |sum, &(a, b)| {
                        sum + sample.values[a * ports + b]
                    });
                    sum * (1.0 / group.len() as f64)
                })
                .collect(),
            weight: sample.weight.sqrt(),
        })
        .collect();

    let mut poles = starting_poles(options.order, low.max(1e-6), 1.0);
    for _ in 0..ITERATIONS {
        if poles.is_empty() {
            break;
        }
        poles = relocate(&points, groups.len(), &poles, extras)?;
    }
    let mut fitted = Fitted::new(&points, groups.len(), &poles, extras);
    let mut coefficients = fitted.solve(None);
    if options.passive && options.proportional {
        // E's symmetric part made positive semidefinite: the rest refitted
        // with it held.
        let e = expand(&groups, ports, &coefficients, options.order + 1);
        let clipped = clip_symmetric(&e, ports);
        if clipped != e {
            let held: Vec<f64> = groups
                .iter()
                .map(|group| {
                    let (a, b) = group[0];
                    clipped[a * ports + b]
                })
                .collect();
            fitted = Fitted::new(&points, groups.len(), &poles, 1);
            coefficients = fitted.solve(Some(&held));
            for (x, held) in coefficients.iter_mut().zip(held) {
                x.push(held);
            }
        }
    }
    if options.passive {
        coefficients = enforce(&fitted, &points, &groups, ports, &poles, coefficients, low)?;
    }
    let mut rational = assemble(&groups, ports, &poles, &coefficients, extras);
    // Back to rad/s.
    for e in &mut rational.proportional {
        *e /= scale;
    }
    for pole in &mut rational.poles {
        pole.pole = pole.pole * scale;
        for residue in &mut pole.residues {
            *residue = *residue * scale;
        }
    }
    Ok(rational)
}

/// The next poles: σ fitted with σ h for every entry, each entry's own
/// unknowns eliminated by QR.
fn relocate(
    points: &[Point],
    groups: usize,
    poles: &[Complex],
    extras: usize,
) -> Result<Vec<Complex>, String> {
    let nb = basis(poles, Complex::new(0.0, 1.0)).len();
    let own = nb + extras;
    let cols = own + nb;
    let rows = 2 * points.len();
    let mut stacked = Vec::with_capacity(groups * nb * nb);
    let mut right = Vec::with_capacity(groups * nb);
    let rows_of: Vec<Vec<Complex>> = points
        .iter()
        .map(|point| {
            let mut row = basis(poles, point.s);
            row.push(Complex::new(1.0, 0.0));
            if extras == 2 {
                row.push(point.s);
            }
            row
        })
        .collect();
    for g in 0..groups {
        let mut a = vec![0.0; rows * cols];
        let mut b = vec![0.0; rows];
        for (k, (point, row)) in points.iter().zip(&rows_of).enumerate() {
            let h = point.values[g];
            let w = point.weight;
            for (c, &f) in row.iter().enumerate() {
                a[2 * k * cols + c] = w * f.re;
                a[(2 * k + 1) * cols + c] = w * f.im;
            }
            for (c, &f) in row[..nb].iter().enumerate() {
                let x = Complex::default() - h * f;
                a[2 * k * cols + own + c] = w * x.re;
                a[(2 * k + 1) * cols + own + c] = w * x.im;
            }
            b[2 * k] = w * h.re;
            b[2 * k + 1] = w * h.im;
        }
        householder(&mut a, rows, cols, &mut [&mut b]);
        for r in own..cols.min(rows) {
            stacked.extend(
                a[r * cols + own..(r + 1) * cols]
                    .iter()
                    .map(|&x| Complex::new(x, 0.0)),
            );
            right.push(Complex::new(b[r], 0.0));
        }
    }
    let count = right.len();
    let tilde: Vec<f64> = least_squares(&stacked, count, nb, &right, 1e-13)
        .into_iter()
        .map(|x| x.re)
        .collect();
    let zeros = sigma_zeros(poles, &tilde)?;
    Ok(zeros)
}

/// The least-squares system of every entry's residues and D (and E) for
/// fixed poles: one basis, factored once.
struct Fitted {
    /// Basis columns: the poles', D's and, when fitted, E's.
    cols: usize,
    /// Each column's norm, which the factor's columns were divided by.
    norms: Vec<f64>,
    /// R of the normalized basis, cols × cols.
    r: Vec<f64>,
    /// Qᵀ of each group's data, the first `cols` rows.
    rhs: Vec<Vec<f64>>,
    /// Qᵀ applied to E's columns of the data, for a held E: per group.
    held: Vec<Vec<f64>>,
}

impl Fitted {
    fn new(points: &[Point], groups: usize, poles: &[Complex], extras: usize) -> Self {
        let nb = basis(poles, Complex::new(0.0, 1.0)).len();
        let cols = nb + extras;
        let rows = 2 * points.len();
        let mut a = vec![0.0; rows * cols];
        // A held E: s Eᵢⱼ is subtracted from the data, so its column s is
        // carried as a right side too.
        let mut s_column = vec![0.0; rows];
        let mut data = vec![vec![0.0; rows]; groups];
        for (k, point) in points.iter().enumerate() {
            let w = point.weight;
            let mut row = basis(poles, point.s);
            row.push(Complex::new(1.0, 0.0));
            if extras == 2 {
                row.push(point.s);
            }
            for (c, &f) in row.iter().enumerate() {
                a[2 * k * cols + c] = w * f.re;
                a[(2 * k + 1) * cols + c] = w * f.im;
            }
            s_column[2 * k + 1] = w * point.s.im;
            for (g, column) in data.iter_mut().enumerate() {
                column[2 * k] = w * point.values[g].re;
                column[2 * k + 1] = w * point.values[g].im;
            }
        }
        let norms: Vec<f64> = (0..cols)
            .map(|c| {
                (0..rows)
                    .map(|r| a[r * cols + c].powi(2))
                    .sum::<f64>()
                    .sqrt()
                    .max(f64::MIN_POSITIVE)
            })
            .collect();
        for r in 0..rows {
            for c in 0..cols {
                a[r * cols + c] /= norms[c];
            }
        }
        {
            let mut rhs: Vec<&mut [f64]> = data.iter_mut().map(Vec::as_mut_slice).collect();
            rhs.push(&mut s_column);
            householder(&mut a, rows, cols, &mut rhs);
        }
        let size = cols.min(rows);
        let mut r = vec![0.0; cols * cols];
        for i in 0..size {
            for j in i..cols {
                r[i * cols + j] = a[i * cols + j];
            }
        }
        let s_projected = s_column[..size].to_vec();
        Self {
            cols,
            norms,
            r,
            rhs: data
                .into_iter()
                .map(|column| column[..size].to_vec())
                .collect(),
            held: vec![s_projected; groups],
        }
    }

    /// Each group's coefficients, the basis's order: poles, D, E. With
    /// `held`, each group's E is held at its value and the basis has no
    /// E column.
    fn solve(&self, held: Option<&[f64]>) -> Vec<Vec<f64>> {
        let cols = self.cols;
        let matrix: Vec<Complex> = self.r.iter().map(|&x| Complex::new(x, 0.0)).collect();
        let size = self.rhs.first().map_or(0, Vec::len);
        self.rhs
            .iter()
            .enumerate()
            .map(|(g, rhs)| {
                let right: Vec<Complex> = rhs
                    .iter()
                    .zip(&self.held[g])
                    .map(|(&b, &s)| {
                        let e = held.map_or(0.0, |held| held[g]);
                        Complex::new(b - e * s, 0.0)
                    })
                    .collect();
                least_squares(&matrix[..size * cols], size, cols, &right, 1e-13)
                    .into_iter()
                    .zip(&self.norms)
                    .map(|(x, norm)| x.re / norm)
                    .collect()
            })
            .collect()
    }
}

/// Column `column` of every group's coefficients as an N×N matrix.
fn expand(groups: &[Group], ports: usize, coefficients: &[Vec<f64>], column: usize) -> Vec<f64> {
    let mut matrix = vec![0.0; ports * ports];
    for (group, x) in groups.iter().zip(coefficients) {
        for &(a, b) in group {
            matrix[a * ports + b] = x[column];
        }
    }
    matrix
}

/// A real matrix with its symmetric part's negative eigenvalues set to 0.
fn clip_symmetric(matrix: &[f64], n: usize) -> Vec<f64> {
    let symmetric: Vec<f64> = (0..n * n)
        .map(|k| (matrix[k] + matrix[(k % n) * n + k / n]) / 2.0)
        .collect();
    let size = symmetric.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    if size == 0.0 {
        return matrix.to_vec();
    }
    let scaled: Vec<f64> = symmetric.iter().map(|x| x / size).collect();
    let (vectors, values) = eigen(&scaled, n);
    if values.iter().all(|&value| value >= 0.0) {
        return matrix.to_vec();
    }
    (0..n * n)
        .map(|k| {
            let (i, j) = (k / n, k % n);
            let kept: f64 = (0..n)
                .map(|m| values[m].max(0.0) * vectors[i * n + m] * vectors[j * n + m])
                .sum();
            matrix[k] - symmetric[k] + size * kept
        })
        .collect()
}

/// The fit as matrices from each group's coefficients.
fn assemble(
    groups: &[Group],
    ports: usize,
    poles: &[Complex],
    coefficients: &[Vec<f64>],
    extras: usize,
) -> MatrixRational {
    let nb = basis(poles, Complex::new(0.0, 1.0)).len();
    let mut rational = MatrixRational {
        ports,
        constant: expand(groups, ports, coefficients, nb),
        proportional: if extras == 2 {
            expand(groups, ports, coefficients, nb + 1)
        } else {
            vec![0.0; ports * ports]
        },
        poles: Vec::new(),
    };
    let mut k = 0;
    for &pole in poles {
        let pair = pole.im != 0.0;
        let mut residues = vec![Complex::default(); ports * ports];
        for (group, x) in groups.iter().zip(coefficients) {
            let residue = if pair {
                Complex::new(x[k], x[k + 1])
            } else {
                Complex::new(x[k], 0.0)
            };
            for &(a, b) in group {
                residues[a * ports + b] = residue;
            }
        }
        rational.poles.push(MatrixPole { pole, residues });
        k += 1 + pair as usize;
    }
    rational
}

/// The eigenpairs of the Hermitian part of `y`, N×N row by row, as
/// (value, vector), values in increasing order.
fn hermitian_eigen(y: &[Complex], n: usize) -> Vec<(f64, Vec<Complex>)> {
    // [Re H, −Im H; Im H, Re H] holds each pair of H twice.
    let m = 2 * n;
    let mut embedded = vec![0.0; m * m];
    let mut size = 0.0_f64;
    for i in 0..n {
        for j in 0..n {
            let h = (y[i * n + j] + y[j * n + i].conj()) * 0.5;
            embedded[i * m + j] = h.re;
            embedded[(i + n) * m + j + n] = h.re;
            embedded[i * m + j + n] = -h.im;
            embedded[(i + n) * m + j] = h.im;
            size = size.max(h.abs());
        }
    }
    if size == 0.0 {
        return Vec::new();
    }
    for x in &mut embedded {
        *x /= size;
    }
    let (vectors, values) = eigen(&embedded, m);
    let mut pairs: Vec<(f64, Vec<Complex>)> = (0..m)
        .map(|k| {
            let vector = (0..n)
                .map(|i| Complex::new(vectors[i * m + k], vectors[(i + n) * m + k]))
                .collect();
            (values[k] * size, vector)
        })
        .collect();
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    pairs
}

/// A frequency (normalized rad/s, infinite for s → ∞) where Re Y must be
/// positive along a vector.
struct Constraint {
    omega: f64,
    vector: Vec<Complex>,
}

/// The perturbable unknowns' coefficients of vᴴ Re ΔY v at a constraint,
/// per group: the poles' basis, then D.
fn constraint_row(constraint: &Constraint, groups: &[Group], poles: &[Complex]) -> Vec<Vec<f64>> {
    let phi = if constraint.omega.is_finite() {
        basis(poles, Complex::new(0.0, constraint.omega))
    } else {
        vec![Complex::default(); basis(poles, Complex::new(0.0, 1.0)).len()]
    };
    let v = &constraint.vector;
    groups
        .iter()
        .map(|group| {
            let kappa = group
                .iter()
                .fold(Complex::default(), |sum, &(a, b)| sum + v[a].conj() * v[b]);
            phi.iter()
                .map(|&f| (kappa * f).re)
                .chain(std::iter::once(kappa.re))
                .collect()
        })
        .collect()
}

/// Where the fit's Re Y has a negative eigenvalue: the worst point of each
/// stretch, with its negative eigenvectors, and the worst value found.
fn violations(rational: &MatrixRational, low: f64) -> (Vec<Constraint>, f64) {
    let n = rational.ports;
    let size = rational
        .poles
        .iter()
        .flat_map(|pole| {
            let magnitude = pole.pole.abs().max(f64::MIN_POSITIVE);
            pole.residues.iter().map(move |r| r.abs() / magnitude)
        })
        .chain(rational.constant.iter().map(|d| d.abs()))
        .fold(0.0, f64::max);
    let tolerance = 1e-9 * size;
    let mut found = Vec::new();
    let mut worst_value = 0.0_f64;
    let mut worst: Option<(f64, f64)> = None;
    let (from, to) = (low / 100.0, 10.0);
    let stretch_end = |worst: &mut Option<(f64, f64)>, found: &mut Vec<Constraint>| {
        if let Some((omega, _)) = worst.take() {
            for (value, vector) in hermitian_eigen(&rational.at(omega), n) {
                if value < -tolerance {
                    found.push(Constraint { omega, vector });
                }
            }
        }
    };
    for k in 0..PASSIVITY_POINTS {
        let omega = from * (to / from).powf(k as f64 / (PASSIVITY_POINTS - 1) as f64);
        let lowest = hermitian_eigen(&rational.at(omega), n)
            .first()
            .map_or(0.0, |pair| pair.0);
        if lowest < -tolerance {
            worst_value = worst_value.min(lowest);
            if worst.is_none_or(|(_, value)| lowest < value) {
                worst = Some((omega, lowest));
            }
        } else {
            stretch_end(&mut worst, &mut found);
        }
    }
    stretch_end(&mut worst, &mut found);
    // As s → ∞ only D is left.
    let d: Vec<Complex> = rational
        .constant
        .iter()
        .map(|&d| Complex::new(d, 0.0))
        .collect();
    for (value, vector) in hermitian_eigen(&d, n) {
        if value < -tolerance {
            worst_value = worst_value.min(value);
            found.push(Constraint {
                omega: f64::INFINITY,
                vector,
            });
        }
    }
    (found, worst_value)
}

/// Perturbs the residues and D until Re Y has no negative eigenvalue.
fn enforce(
    fitted: &Fitted,
    points: &[Point],
    groups: &[Group],
    ports: usize,
    poles: &[Complex],
    start: Vec<Vec<f64>>,
    low: f64,
) -> Result<Vec<Vec<f64>>, String> {
    let nb = basis(poles, Complex::new(0.0, 1.0)).len();
    let p = nb + 1;
    // E held in the basis or not, the coefficients carry it.
    let extras = start.first().map_or(1, Vec::len) - nb;
    let size = points
        .iter()
        .flat_map(|point| point.values.iter().map(|v| v.abs()))
        .fold(0.0, f64::max);
    let margin = 1e-5 * size;
    // The leading p × p block of R, with a small ridge so it inverts:
    // ‖R Δu‖ is the change in the weighted data's fit.
    let cols = fitted.cols;
    let ridge = 1e-6
        * (0..p)
            .map(|i| fitted.r[i * cols + i].abs())
            .fold(0.0, f64::max);
    let mut stacked = vec![0.0; 2 * p * p];
    for i in 0..p {
        for j in i..p {
            stacked[i * p + j] = fitted.r[i * cols + j];
        }
        stacked[(p + i) * p + i] = ridge;
    }
    householder(&mut stacked, 2 * p, p, &mut []);
    let r: Vec<f64> = (0..p * p)
        .map(|k| if k % p >= k / p { stacked[k] } else { 0.0 })
        .collect();
    let mut constraints: Vec<Constraint> = Vec::new();
    let mut current = start.clone();
    for _ in 0..PASSIVITY_ROUNDS {
        let rational = assemble(groups, ports, poles, &current, extras);
        let (found, _) = violations(&rational, low);
        if found.is_empty() {
            return Ok(current);
        }
        constraints.extend(found);
        // Each constraint: Σ_g c_g · Δx_g = margin − vᴴ Re Y₀ v, with
        // Δx_g = u_g / norms and u_g = R⁻¹ y_g; y of least norm.
        let base = assemble(groups, ports, poles, &start, extras);
        let mut d_rows: Vec<Vec<f64>> = Vec::new();
        let mut targets = Vec::new();
        for constraint in &constraints {
            let y0: Vec<Complex> = if constraint.omega.is_finite() {
                base.at(constraint.omega)
            } else {
                base.constant
                    .iter()
                    .map(|&d| Complex::new(d, 0.0))
                    .collect()
            };
            let v = &constraint.vector;
            let mut form = Complex::default();
            for a in 0..ports {
                for b in 0..ports {
                    form += v[a].conj() * y0[a * ports + b] * v[b];
                }
            }
            targets.push(margin - form.re);
            let mut row = Vec::with_capacity(groups.len() * p);
            for c in constraint_row(constraint, groups, poles) {
                let scaled: Vec<f64> = c
                    .iter()
                    .zip(&fitted.norms)
                    .map(|(c, norm)| c / norm)
                    .collect();
                row.extend(forward(&r, p, &scaled));
            }
            d_rows.push(row);
        }
        let m = d_rows.len();
        let gram: Vec<Complex> = (0..m * m)
            .map(|k| {
                let (i, j) = (k / m, k % m);
                Complex::new(
                    d_rows[i].iter().zip(&d_rows[j]).map(|(a, b)| a * b).sum(),
                    0.0,
                )
            })
            .collect();
        let rhs: Vec<Complex> = targets.iter().map(|&t| Complex::new(t, 0.0)).collect();
        let w: Vec<f64> = least_squares(&gram, m, m, &rhs, 1e-12)
            .into_iter()
            .map(|x| x.re)
            .collect();
        current = start.clone();
        for (g, x) in current.iter_mut().enumerate() {
            let y: Vec<f64> = (0..p)
                .map(|c| {
                    d_rows
                        .iter()
                        .zip(&w)
                        .map(|(row, w)| w * row[g * p + c])
                        .sum()
                })
                .collect();
            let u = backward(&r, p, &y);
            for c in 0..p {
                x[c] += u[c] / fitted.norms[c];
            }
        }
    }
    let rational = assemble(groups, ports, poles, &current, extras);
    let (found, worst) = violations(&rational, low);
    if found.is_empty() {
        return Ok(current);
    }
    let at = found
        .iter()
        .map(|constraint| constraint.omega)
        .next()
        .unwrap_or(f64::INFINITY);
    Err(format!(
        "no passive fit was found: Re Y keeps an eigenvalue of {worst:.3e} near {at} \
         (normalized rad/s); try another number of poles"
    ))
}

/// z with Rᵀ z = c, R upper triangular p × p.
fn forward(r: &[f64], p: usize, c: &[f64]) -> Vec<f64> {
    let mut z = vec![0.0; p];
    for i in 0..p {
        let sum: f64 = (0..i).map(|k| r[k * p + i] * z[k]).sum();
        z[i] = (c[i] - sum) / r[i * p + i];
    }
    z
}

/// u with R u = y, R upper triangular p × p.
fn backward(r: &[f64], p: usize, y: &[f64]) -> Vec<f64> {
    let mut u = vec![0.0; p];
    for i in (0..p).rev() {
        let sum: f64 = (i + 1..p).map(|k| r[i * p + k] * u[k]).sum();
        u[i] = (y[i] - sum) / r[i * p + i];
    }
    u
}

/// Householder QR in place: `a` (row-major rows × cols) becomes R in its
/// upper triangle, and each of `rhs` becomes Qᵀ of itself.
fn householder(a: &mut [f64], rows: usize, cols: usize, rhs: &mut [&mut [f64]]) {
    for k in 0..cols.min(rows) {
        let norm = (k..rows)
            .map(|i| a[i * cols + k].powi(2))
            .sum::<f64>()
            .sqrt();
        if norm == 0.0 {
            continue;
        }
        let alpha = if a[k * cols + k] > 0.0 { -norm } else { norm };
        let mut v: Vec<f64> = (k..rows).map(|i| a[i * cols + k]).collect();
        v[0] -= alpha;
        let length: f64 = v.iter().map(|x| x * x).sum();
        if length == 0.0 {
            continue;
        }
        for j in k..cols {
            let dot: f64 = (k..rows).map(|i| v[i - k] * a[i * cols + j]).sum();
            let f = 2.0 * dot / length;
            for i in k..rows {
                a[i * cols + j] -= f * v[i - k];
            }
        }
        for b in rhs.iter_mut() {
            let dot: f64 = (k..rows).map(|i| v[i - k] * b[i]).sum();
            let f = 2.0 * dot / length;
            for i in k..rows {
                b[i] -= f * v[i - k];
            }
        }
        for i in k + 1..rows {
            a[i * cols + k] = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    /// The complex inverse of an n × n matrix, by Gauss–Jordan.
    fn inverse(m: &[Complex], n: usize) -> Vec<Complex> {
        let mut a = m.to_vec();
        let mut inv: Vec<Complex> = (0..n * n)
            .map(|k| Complex::new((k % (n + 1) == 0) as u8 as f64, 0.0))
            .collect();
        for c in 0..n {
            let pivot = (c..n)
                .max_by(|&i, &j| a[i * n + c].abs().total_cmp(&a[j * n + c].abs()))
                .unwrap();
            for k in 0..n {
                a.swap(c * n + k, pivot * n + k);
                inv.swap(c * n + k, pivot * n + k);
            }
            let d = Complex::new(1.0, 0.0) / a[c * n + c];
            for k in 0..n {
                a[c * n + k] = a[c * n + k] * d;
                inv[c * n + k] = inv[c * n + k] * d;
            }
            for i in 0..n {
                if i != c {
                    let f = a[i * n + c];
                    for k in 0..n {
                        a[i * n + k] = a[i * n + k] - f * a[c * n + k];
                        inv[i * n + k] = inv[i * n + k] - f * inv[c * n + k];
                    }
                }
            }
        }
        inv
    }

    /// Y of a π low-pass: shunt C₁ at port 1, series L, shunt C₂ at port 2,
    /// each port with a shunt R.
    fn pi_filter(omega: f64) -> Vec<Complex> {
        let (c1, l, c2, r) = (1e-12, 5e-9, 2e-12, 1e4);
        let s = Complex::new(0.0, omega);
        let one = Complex::new(1.0, 0.0);
        let yl = one / (s * l);
        vec![
            s * c1 + yl + one * (1.0 / r),
            Complex::default() - yl,
            Complex::default() - yl,
            s * c2 + yl + one * (1.0 / r),
        ]
    }

    fn samples(value: impl Fn(f64) -> Vec<Complex>, count: usize) -> Vec<MatrixSample> {
        (0..count)
            .map(|k| {
                let omega = TAU * (0.1e9 + k as f64 * 0.05e9);
                MatrixSample {
                    omega,
                    values: value(omega),
                    weight: 1.0,
                }
            })
            .collect()
    }

    fn worst(rational: &MatrixRational, samples: &[MatrixSample]) -> f64 {
        let size = samples
            .iter()
            .flat_map(|s| s.values.iter().map(|v| v.abs()))
            .fold(0.0, f64::max);
        samples
            .iter()
            .flat_map(|sample| {
                rational
                    .at(sample.omega)
                    .into_iter()
                    .zip(sample.values.clone())
                    .map(|(a, b)| (a - b).abs())
            })
            .fold(0.0, f64::max)
            / size
    }

    #[test]
    fn a_pi_filter_is_found_again_with_shared_poles() {
        let data = samples(pi_filter, 100);
        let options = MatrixOptions {
            order: 2,
            proportional: true,
            passive: true,
            symmetric: true,
        };
        let rational = fit(&data, 2, options).unwrap();
        assert!(
            worst(&rational, &data) < 1e-6,
            "{}",
            worst(&rational, &data)
        );
        for pole in &rational.poles {
            assert!(pole.pole.re <= 0.0);
        }
    }

    #[test]
    fn a_three_port_divider_from_its_s_parameters_fits_and_is_passive() {
        // A resistive divider of three 50/3 Ω arms, with a shunt LC at the
        // star point: S → Y = (I − S)(I + S)⁻¹/Z₀.
        let z0 = 50.0;
        let y = |omega: f64| -> Vec<Complex> {
            let s = Complex::new(0.0, omega);
            let one = Complex::new(1.0, 0.0);
            let arm = one * (3.0 / 50.0);
            let star = arm * 3.0 + s * 1e-12 + one / (s * 10e-9);
            let mut m = vec![Complex::default(); 9];
            for i in 0..3 {
                for j in 0..3 {
                    m[i * 3 + j] =
                        (if i == j { arm } else { Complex::default() }) - arm * arm / star;
                }
            }
            m
        };
        let data: Vec<MatrixSample> = samples(y, 120)
            .into_iter()
            .map(|mut sample| {
                // Through S and back, as a file's data take.
                let n = 3;
                let identity = |k: usize| Complex::new((k % (n + 1) == 0) as u8 as f64, 0.0);
                let zy: Vec<Complex> = sample.values.iter().map(|&v| v * z0).collect();
                let plus: Vec<Complex> = (0..9).map(|k| identity(k) + zy[k]).collect();
                let minus: Vec<Complex> = (0..9).map(|k| identity(k) - zy[k]).collect();
                let inv = inverse(&plus, n);
                let s: Vec<Complex> = (0..9)
                    .map(|k| {
                        let (i, j) = (k / n, k % n);
                        (0..n).fold(Complex::default(), |sum, m| {
                            sum + minus[i * n + m] * inv[m * n + j]
                        })
                    })
                    .collect();
                let sp: Vec<Complex> = (0..9).map(|k| identity(k) + s[k]).collect();
                let sm: Vec<Complex> = (0..9).map(|k| identity(k) - s[k]).collect();
                let inv = inverse(&sp, n);
                sample.values = (0..9)
                    .map(|k| {
                        let (i, j) = (k / n, k % n);
                        (0..n).fold(Complex::default(), |sum, m| {
                            sum + sm[i * n + m] * inv[m * n + j]
                        }) * (1.0 / z0)
                    })
                    .collect();
                sample
            })
            .collect();
        let options = MatrixOptions {
            order: 2,
            proportional: true,
            passive: true,
            symmetric: true,
        };
        let rational = fit(&data, 3, options).unwrap();
        assert!(
            worst(&rational, &data) < 1e-4,
            "{}",
            worst(&rational, &data)
        );
        let (found, _) = violations(&rational, 1e-3);
        assert!(found.is_empty());
    }

    #[test]
    fn a_fit_that_would_give_energy_is_made_passive() {
        // A lossless two-port (an LC ladder) with noise: unconstrained, its
        // fit dips below Re Y = 0 somewhere.
        let mut seed = 7_u64;
        let mut noise = move || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * 2e-3
        };
        let lossless = |omega: f64| {
            let s = Complex::new(0.0, omega);
            let one = Complex::new(1.0, 0.0);
            let yl = one / (s * 5e-9);
            vec![
                s * 1e-12 + yl,
                Complex::default() - yl,
                Complex::default() - yl,
                s * 1e-12 + yl,
            ]
        };
        let mut data = samples(lossless, 100);
        for sample in &mut data {
            let n = Complex::new(noise(), noise());
            sample.values[0] += n;
            sample.values[3] += n;
            sample.values[1] += Complex::new(noise(), noise());
            sample.values[2] = sample.values[1];
        }
        let options = MatrixOptions {
            order: 4,
            proportional: true,
            passive: false,
            symmetric: true,
        };
        let free = fit(&data, 2, options).unwrap();
        let (before, _) = violations(&free, 1e-3);
        let passive = fit(
            &data,
            2,
            MatrixOptions {
                passive: true,
                ..options
            },
        )
        .unwrap();
        let (after, _) = violations(&passive, 1e-3);
        assert!(!before.is_empty(), "the noisy fit was passive already");
        assert!(after.is_empty());
        assert!(worst(&passive, &data) < 0.05, "{}", worst(&passive, &data));
    }

    #[test]
    fn a_non_reciprocal_matrix_is_fitted_as_it_is() {
        // An isolator-like admittance: Y₂₁ ≠ Y₁₂.
        let y = |omega: f64| {
            let s = Complex::new(0.0, omega);
            let one = Complex::new(1.0, 0.0);
            let g = one * 0.02 + s * 1e-13;
            vec![g, one * 0.001, one * 0.015, g]
        };
        let data = samples(y, 50);
        let options = MatrixOptions {
            order: 0,
            proportional: true,
            passive: true,
            symmetric: false,
        };
        let rational = fit(&data, 2, options).unwrap();
        assert!(worst(&rational, &data) < 1e-6);
        assert!((rational.constant[2] - 0.015).abs() < 1e-9);
    }
}

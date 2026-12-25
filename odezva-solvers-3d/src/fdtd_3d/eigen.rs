//! A few eigenpairs of a sparse real matrix nearest a shift, for the
//! ports' mode solver: shift and invert with a banded LU, a block Krylov
//! space, and Rayleigh–Ritz with a dense QR on the small matrix.
//!
//! The block start finds degenerate eigenvalues, which one start vector's
//! Krylov space misses in exact arithmetic: a square guide's TE₁₀ and
//! TE₀₁, a periodic cell's two polarizations.

// The factorizations index rows and columns as the textbooks write them.
#![allow(clippy::needless_range_loop)]

/// A sparse matrix by rows: each row's (column, value) pairs.
#[derive(Debug, Clone, Default)]
pub(super) struct Sparse {
    pub rows: Vec<Vec<(usize, f64)>>,
}

impl Sparse {
    pub fn new(n: usize) -> Self {
        Self {
            rows: vec![Vec::new(); n],
        }
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn add(&mut self, row: usize, column: usize, value: f64) {
        if value != 0.0 {
            self.rows[row].push((column, value));
        }
    }

    /// Merges each row's repeated columns, in column order.
    pub fn compress(&mut self) {
        for row in &mut self.rows {
            row.sort_by_key(|&(column, _)| column);
            let mut merged: Vec<(usize, f64)> = Vec::with_capacity(row.len());
            for &(column, value) in row.iter() {
                match merged.last_mut() {
                    Some(last) if last.0 == column => last.1 += value,
                    _ => merged.push((column, value)),
                }
            }
            merged.retain(|&(_, value)| value != 0.0);
            *row = merged;
        }
    }

    pub fn apply(&self, x: &[f64], y: &mut [f64]) {
        for (out, row) in y.iter_mut().zip(&self.rows) {
            *out = row.iter().map(|&(column, value)| value * x[column]).sum();
        }
    }
}

/// A banded LU with partial pivoting, as LAPACK's gbtf2: row i keeps
/// columns i − kl to i + kl + ku, the multipliers below the diagonal and
/// the interchanges applied in order when solving.
pub(super) struct BandLu {
    n: usize,
    kl: usize,
    width: usize,
    values: Vec<f64>,
    pivots: Vec<usize>,
}

impl BandLu {
    /// Factors `matrix` + diag(`diagonal`).
    pub fn new(matrix: &Sparse, diagonal: &[f64]) -> Self {
        let n = matrix.len();
        let (mut kl, mut ku) = (0, 0);
        for (i, row) in matrix.rows.iter().enumerate() {
            for &(j, _) in row {
                kl = kl.max(i.saturating_sub(j));
                ku = ku.max(j.saturating_sub(i));
            }
        }
        let width = 2 * kl + ku + 1;
        let mut values = vec![0.0; n * width];
        let at = |i: usize, j: usize| i * width + j + kl - i;
        for (i, row) in matrix.rows.iter().enumerate() {
            for &(j, value) in row {
                values[at(i, j)] += value;
            }
            values[at(i, i)] += diagonal[i];
        }
        let scale = values.iter().fold(0.0f64, |a, v| a.max(v.abs()));
        let tiny = 1e-300f64.max(1e-15 * scale);
        let mut pivots = vec![0; n];
        for j in 0..n {
            let last = (j + kl).min(n - 1);
            let right = (j + kl + ku).min(n - 1);
            let mut p = j;
            for i in j + 1..=last {
                if values[at(i, j)].abs() > values[at(p, j)].abs() {
                    p = i;
                }
            }
            pivots[j] = p;
            if p != j {
                for c in j..=right {
                    values.swap(at(j, c), at(p, c));
                }
            }
            if values[at(j, j)].abs() < tiny {
                values[at(j, j)] = tiny;
            }
            let pivot = values[at(j, j)];
            for i in j + 1..=last {
                let m = values[at(i, j)] / pivot;
                values[at(i, j)] = m;
                if m == 0.0 {
                    continue;
                }
                for c in j + 1..=right {
                    values[at(i, c)] -= m * values[at(j, c)];
                }
            }
        }
        Self {
            n,
            kl,
            width,
            values,
            pivots,
        }
    }

    fn at(&self, i: usize, j: usize) -> f64 {
        self.values[i * self.width + j + self.kl - i]
    }

    /// Solves in place.
    pub fn solve(&self, x: &mut [f64]) {
        let (n, kl) = (self.n, self.kl);
        let ku = self.width - 1 - 2 * kl;
        for j in 0..n {
            let p = self.pivots[j];
            if p != j {
                x.swap(j, p);
            }
            let value = x[j];
            if value == 0.0 {
                continue;
            }
            for i in j + 1..=(j + kl).min(n.saturating_sub(1)) {
                x[i] -= self.at(i, j) * value;
            }
        }
        for i in (0..n).rev() {
            let mut sum = x[i];
            for c in i + 1..=(i + kl + ku).min(n - 1) {
                sum -= self.at(i, c) * x[c];
            }
            x[i] = sum / self.at(i, i);
        }
    }
}

/// An eigenpair: the value and its unit vector.
#[derive(Debug, Clone)]
pub(super) struct Pair {
    pub value: f64,
    pub vector: Vec<f64>,
}

/// The `count` real eigenvalues of `matrix` nearest `shift`, nearest
/// first, with their vectors; fewer if the space holds fewer.
pub(super) fn nearest(matrix: &Sparse, shift: f64, count: usize) -> Vec<Pair> {
    let n = matrix.len();
    let count = count.min(n);
    if count == 0 {
        return Vec::new();
    }
    let lu = BandLu::new(matrix, &vec![-shift; n]);
    let block = (count + 2).clamp(4, 8).min(n);
    let mut random = Random(0x2545_f491_4f6c_dd1d);
    let mut start: Vec<Vec<f64>> = (0..block)
        .map(|_| (0..n).map(|_| random.next()).collect())
        .collect();
    let mut dimension = (8 * block).max(3 * count + 20).min(n);
    // An attempt can do worse than the last: a larger space's QR may give
    // up and leave out the very values nearest the shift, and return far
    // pairs that converged. A Ritz value of (A − σ)⁻¹ is never larger than
    // the one it tends to, so the attempt whose values are the largest is
    // the nearest; between equal ones, the smaller residual.
    let reach = |pairs: &[Pair]| pairs.iter().map(|pair| pair.value.abs()).sum::<f64>();
    let mut best: Vec<Pair> = Vec::new();
    let mut best_residual = f64::INFINITY;
    let mut last_residual = f64::INFINITY;
    for _attempt in 0..5 {
        let (pairs, residual) = krylov(&lu, &start, dimension, count);
        // Rounding sets a floor near CONVERGED for larger matrices: once
        // a larger space stops gaining a factor of ten, another doubling
        // costs some five times as much for nothing.
        let stalled = residual > last_residual / 10.0;
        last_residual = residual;
        let (new, old) = (reach(&pairs), reach(&best));
        let better = pairs.len() > best.len()
            || (pairs.len() == best.len()
                && (new > old * (1.0 + 1e-6)
                    || (new >= old * (1.0 - 1e-6) && residual < best_residual)));
        if better {
            best = pairs;
            best_residual = residual;
        }
        if best.len() == count
            && (best_residual <= CONVERGED || (stalled && best_residual <= STALLED))
        {
            break;
        }
        // Again from the best vectors so far, with a larger space.
        start = best
            .iter()
            .map(|pair| pair.vector.clone())
            .chain((0..block).map(|_| (0..n).map(|_| random.next()).collect()))
            .take(block.max(best.len()))
            .collect();
        dimension = (2 * dimension).min(n);
    }
    best.into_iter()
        .map(|pair| Pair {
            value: shift + 1.0 / pair.value,
            vector: pair.vector,
        })
        .collect()
}

/// The largest relative residual a Ritz pair may keep and count as
/// converged.
const CONVERGED: f64 = 1e-9;

/// The largest relative residual of pairs a larger space no longer
/// improves that may be kept as they are.
const STALLED: f64 = 1e-7;

/// Rayleigh–Ritz of (A − σ)⁻¹ on the block Krylov space of `start` up to
/// `dimension` vectors: the `count` real Ritz pairs of largest magnitude,
/// and their largest relative residual.
fn krylov(lu: &BandLu, start: &[Vec<f64>], dimension: usize, count: usize) -> (Vec<Pair>, f64) {
    let n = start[0].len();
    let mut basis: Vec<Vec<f64>> = Vec::with_capacity(dimension);
    let mut images: Vec<Vec<f64>> = Vec::with_capacity(dimension);
    let mut block: Vec<Vec<f64>> = start.to_vec();
    while basis.len() < dimension {
        let mut added = Vec::new();
        for mut v in block.drain(..) {
            if basis.len() + added.len() >= dimension {
                break;
            }
            let norm0 = norm(&v);
            if norm0 == 0.0 {
                continue;
            }
            for _ in 0..2 {
                for b in basis.iter().chain(&added) {
                    let d = dot(&v, b);
                    axpy(-d, b, &mut v);
                }
            }
            let norm1 = norm(&v);
            if norm1 <= 1e-10 * norm0 {
                continue;
            }
            scale(&mut v, 1.0 / norm1);
            added.push(v);
        }
        if added.is_empty() {
            break;
        }
        for v in &added {
            let mut image = v.clone();
            lu.solve(&mut image);
            block.push(image.clone());
            images.push(image);
        }
        basis.extend(added);
    }
    let m = basis.len();
    // H = Vᵀ T V.
    let mut h = vec![vec![0.0; m]; m];
    for (i, row) in h.iter_mut().enumerate() {
        for (j, value) in row.iter_mut().enumerate() {
            *value = dot(&basis[i], &images[j]);
        }
    }
    let values = eigenvalues(&h);
    let span = values
        .iter()
        .map(|&(re, im)| re.hypot(im))
        .fold(0.0, f64::max);
    let mut real: Vec<f64> = values
        .iter()
        .filter(|&&(re, im)| im.abs() <= 1e-9 * span.max(re.abs()))
        .map(|&(re, _)| re)
        .collect();
    real.sort_by(|a, b| b.abs().total_cmp(&a.abs()));
    real.truncate(count);
    let mut ys: Vec<Vec<f64>> = Vec::with_capacity(real.len());
    let mut pairs = Vec::with_capacity(real.len());
    let mut worst: f64 = 0.0;
    for (k, &theta) in real.iter().enumerate() {
        let near: Vec<usize> = (0..k)
            .filter(|&j| (real[j] - theta).abs() <= 1e-7 * span)
            .collect();
        let y = vector_of(
            &h,
            theta,
            span,
            &near.iter().map(|&j| &ys[j]).collect::<Vec<_>>(),
        );
        let mut x = vec![0.0; n];
        let mut tx = vec![0.0; n];
        for (j, &c) in y.iter().enumerate() {
            axpy(c, &basis[j], &mut x);
            axpy(c, &images[j], &mut tx);
        }
        let size = norm(&x);
        scale(&mut x, 1.0 / size);
        scale(&mut tx, 1.0 / size);
        axpy(-theta, &x, &mut tx);
        worst = worst.max(norm(&tx) / theta.abs());
        ys.push(y);
        pairs.push(Pair {
            value: theta,
            vector: x,
        });
    }
    (pairs, worst)
}

/// A unit vector y with H y = θ y, by inverse iteration, kept apart from
/// `others` (vectors of the same value).
fn vector_of(h: &[Vec<f64>], theta: f64, span: f64, others: &[&Vec<f64>]) -> Vec<f64> {
    let m = h.len();
    let shifted: Vec<Vec<f64>> = (0..m)
        .map(|i| {
            let mut row = h[i].clone();
            row[i] -= theta + 1e-12 * span;
            row
        })
        .collect();
    let (lu, pivots) = dense_lu(shifted);
    let mut y: Vec<f64> = (0..m).map(|i| 1.0 + (i % 7) as f64 * 0.1).collect();
    for _ in 0..3 {
        for other in others {
            let d = dot(&y, other);
            axpy(-d, other, &mut y);
        }
        dense_solve(&lu, &pivots, &mut y);
        let size = norm(&y);
        scale(&mut y, 1.0 / size);
    }
    for other in others {
        let d = dot(&y, other);
        axpy(-d, other, &mut y);
    }
    let size = norm(&y);
    scale(&mut y, 1.0 / size);
    y
}

fn dense_lu(mut a: Vec<Vec<f64>>) -> (Vec<Vec<f64>>, Vec<usize>) {
    let m = a.len();
    let scale = a.iter().flatten().fold(0.0f64, |acc, v| acc.max(v.abs()));
    let tiny = 1e-300f64.max(1e-16 * scale);
    let mut pivots = vec![0; m];
    for j in 0..m {
        let p = (j..m)
            .max_by(|&a1, &a2| a[a1][j].abs().total_cmp(&a[a2][j].abs()))
            .unwrap_or(j);
        pivots[j] = p;
        a.swap(j, p);
        if a[j][j].abs() < tiny {
            a[j][j] = tiny;
        }
        for i in j + 1..m {
            let factor = a[i][j] / a[j][j];
            a[i][j] = factor;
            if factor != 0.0 {
                for c in j + 1..m {
                    a[i][c] -= factor * a[j][c];
                }
            }
        }
    }
    (a, pivots)
}

fn dense_solve(lu: &[Vec<f64>], pivots: &[usize], x: &mut [f64]) {
    let m = lu.len();
    for j in 0..m {
        x.swap(j, pivots[j]);
        for i in j + 1..m {
            x[i] -= lu[i][j] * x[j];
        }
    }
    for i in (0..m).rev() {
        let mut sum = x[i];
        for c in i + 1..m {
            sum -= lu[i][c] * x[c];
        }
        x[i] = sum / lu[i][i];
    }
}

/// The eigenvalues of a small dense matrix: Householder to Hessenberg
/// form, then Francis' double-shift QR (EISPACK's orthes and hqr).
pub(super) fn eigenvalues(matrix: &[Vec<f64>]) -> Vec<(f64, f64)> {
    let mut a = matrix.to_vec();
    hessenberg(&mut a);
    hqr(&mut a)
}

fn hessenberg(a: &mut [Vec<f64>]) {
    let n = a.len();
    if n < 3 {
        return;
    }
    for k in 0..n - 2 {
        let alpha: f64 = (k + 1..n).map(|i| a[i][k] * a[i][k]).sum::<f64>().sqrt();
        if alpha == 0.0 {
            continue;
        }
        let alpha = if a[k + 1][k] > 0.0 { -alpha } else { alpha };
        let mut v = vec![0.0; n];
        v[k + 1] = a[k + 1][k] - alpha;
        for i in k + 2..n {
            v[i] = a[i][k];
        }
        let vv: f64 = v.iter().map(|x| x * x).sum();
        if vv == 0.0 {
            continue;
        }
        // A ← (I − 2vvᵀ/vᵀv) A (I − 2vvᵀ/vᵀv).
        for j in 0..n {
            let s: f64 = (k + 1..n).map(|i| v[i] * a[i][j]).sum::<f64>() * 2.0 / vv;
            for i in k + 1..n {
                a[i][j] -= s * v[i];
            }
        }
        for row in a.iter_mut() {
            let s: f64 = (k + 1..n).map(|j| row[j] * v[j]).sum::<f64>() * 2.0 / vv;
            for j in k + 1..n {
                row[j] -= s * v[j];
            }
        }
        for i in k + 2..n {
            a[i][k] = 0.0;
        }
    }
}

fn sign(a: f64, b: f64) -> f64 {
    if b >= 0.0 { a.abs() } else { -a.abs() }
}

/// Eigenvalues (re, im) of an upper Hessenberg matrix, which it destroys.
fn hqr(a: &mut [Vec<f64>]) -> Vec<(f64, f64)> {
    let n = a.len();
    let mut wr = vec![0.0; n];
    let mut wi = vec![0.0; n];
    let mut norm = 0.0;
    for i in 0..n {
        for j in i.saturating_sub(1)..n {
            norm += a[i][j].abs();
        }
    }
    let mut nn = n as isize - 1;
    let mut t = 0.0;
    while nn >= 0 {
        let mut its = 0;
        loop {
            let u = nn as usize;
            let mut l = u;
            while l >= 1 {
                let mut s = a[l - 1][l - 1].abs() + a[l][l].abs();
                if s == 0.0 {
                    s = norm;
                }
                if a[l][l - 1].abs() + s == s {
                    a[l][l - 1] = 0.0;
                    break;
                }
                l -= 1;
            }
            let mut x = a[u][u];
            if l == u {
                wr[u] = x + t;
                wi[u] = 0.0;
                nn -= 1;
                break;
            }
            let mut y = a[u - 1][u - 1];
            let mut w = a[u][u - 1] * a[u - 1][u];
            if l + 1 == u {
                let p = 0.5 * (y - x);
                let q = p * p + w;
                let z = q.abs().sqrt();
                x += t;
                if q >= 0.0 {
                    let z = p + sign(z, p);
                    wr[u - 1] = x + z;
                    wr[u] = if z != 0.0 { x - w / z } else { x + z };
                    wi[u - 1] = 0.0;
                    wi[u] = 0.0;
                } else {
                    wr[u - 1] = x + p;
                    wr[u] = x + p;
                    wi[u - 1] = -z;
                    wi[u] = z;
                }
                nn -= 2;
                break;
            }
            if its == 60 {
                // No convergence: what is left counts as not found.
                for k in 0..=u {
                    wr[k] = f64::NAN;
                    wi[k] = f64::NAN;
                }
                return wr.into_iter().zip(wi).filter(|v| v.0.is_finite()).collect();
            }
            if its == 10 || its == 20 {
                t += x;
                for i in 0..=u {
                    a[i][i] -= x;
                }
                let s = a[u][u - 1].abs() + a[u - 1][u - 2].abs();
                x = 0.75 * s;
                y = x;
                w = -0.4375 * s * s;
            }
            its += 1;
            let mut m = u - 2;
            let (mut p, mut q, mut r);
            loop {
                let z = a[m][m];
                let rr = x - z;
                let s = y - z;
                p = (rr * s - w) / a[m + 1][m] + a[m][m + 1];
                q = a[m + 1][m + 1] - z - rr - s;
                r = a[m + 2][m + 1];
                let s = p.abs() + q.abs() + r.abs();
                p /= s;
                q /= s;
                r /= s;
                if m == l {
                    break;
                }
                let u1 = a[m][m - 1].abs() * (q.abs() + r.abs());
                let v1 = p.abs() * (a[m - 1][m - 1].abs() + z.abs() + a[m + 1][m + 1].abs());
                if u1 + v1 == v1 {
                    break;
                }
                m -= 1;
            }
            for i in m + 2..=u {
                a[i][i - 2] = 0.0;
                if i != m + 2 {
                    a[i][i - 3] = 0.0;
                }
            }
            let mut k = m;
            while k < u {
                if k != m {
                    p = a[k][k - 1];
                    q = a[k + 1][k - 1];
                    r = if k + 1 != u { a[k + 2][k - 1] } else { 0.0 };
                    x = p.abs() + q.abs() + r.abs();
                    if x != 0.0 {
                        p /= x;
                        q /= x;
                        r /= x;
                    }
                }
                let s = sign((p * p + q * q + r * r).sqrt(), p);
                if s != 0.0 {
                    if k == m {
                        if l != m {
                            a[k][k - 1] = -a[k][k - 1];
                        }
                    } else {
                        a[k][k - 1] = -s * x;
                    }
                    p += s;
                    x = p / s;
                    y = q / s;
                    let z = r / s;
                    q /= p;
                    r /= p;
                    for j in k..=u {
                        let mut pp = a[k][j] + q * a[k + 1][j];
                        if k + 1 != u {
                            pp += r * a[k + 2][j];
                            a[k + 2][j] -= pp * z;
                        }
                        a[k + 1][j] -= pp * y;
                        a[k][j] -= pp * x;
                    }
                    let top = if u < k + 3 { u } else { k + 3 };
                    for i in l..=top {
                        let mut pp = x * a[i][k] + y * a[i][k + 1];
                        if k + 1 != u {
                            pp += z * a[i][k + 2];
                            a[i][k + 2] -= pp * r;
                        }
                        a[i][k + 1] -= pp * q;
                        a[i][k] -= pp;
                    }
                }
                k += 1;
            }
        }
    }
    wr.into_iter().zip(wi).collect()
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn norm(a: &[f64]) -> f64 {
    dot(a, a).sqrt()
}

fn axpy(alpha: f64, x: &[f64], y: &mut [f64]) {
    for (y, x) in y.iter_mut().zip(x) {
        *y += alpha * x;
    }
}

fn scale(x: &mut [f64], factor: f64) {
    for value in x {
        *value *= factor;
    }
}

/// A repeatable stream of numbers in [−1, 1): xorshift.
struct Random(u64);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_qr_finds_real_and_complex_eigenvalues() {
        // Block diagonal: 3, a rotation-scaled block with 1 ± 2j, and 5,
        // mixed by a similarity that keeps them.
        let d = [
            [3.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, -2.0, 0.0],
            [0.0, 2.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 5.0],
        ];
        let s = [
            [1.0, 0.5, 0.0, 0.2],
            [0.0, 1.0, 0.3, 0.0],
            [0.1, 0.0, 1.0, 0.4],
            [0.0, 0.2, 0.0, 1.0],
        ];
        let inverse = {
            let mut lu: Vec<Vec<f64>> = s.iter().map(|row| row.to_vec()).collect();
            let identity: Vec<Vec<f64>> = (0..4)
                .map(|i| (0..4).map(|j| f64::from(i == j)).collect())
                .collect();
            let (factors, pivots) = dense_lu(std::mem::take(&mut lu));
            let columns: Vec<Vec<f64>> = identity
                .into_iter()
                .map(|mut column| {
                    dense_solve(&factors, &pivots, &mut column);
                    column
                })
                .collect();
            (0..4)
                .map(|i| (0..4).map(|j| columns[j][i]).collect::<Vec<f64>>())
                .collect::<Vec<_>>()
        };
        let product = |a: &[Vec<f64>], b: &[Vec<f64>]| -> Vec<Vec<f64>> {
            (0..4)
                .map(|i| {
                    (0..4)
                        .map(|j| (0..4).map(|k| a[i][k] * b[k][j]).sum())
                        .collect()
                })
                .collect()
        };
        let s: Vec<Vec<f64>> = s.iter().map(|row| row.to_vec()).collect();
        let d: Vec<Vec<f64>> = d.iter().map(|row| row.to_vec()).collect();
        let a = product(&product(&s, &d), &inverse);
        let mut values = eigenvalues(&a);
        values.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.total_cmp(&y.1)));
        let expected = [(1.0, -2.0), (1.0, 2.0), (3.0, 0.0), (5.0, 0.0)];
        for ((re, im), (er, ei)) in values.iter().zip(expected) {
            assert!(
                (re - er).abs() < 1e-10 && (im - ei).abs() < 1e-10,
                "{values:?}"
            );
        }
    }

    #[test]
    fn shift_and_invert_finds_degenerate_eigenvalues_nearest_the_shift() {
        // A nonsymmetric tridiagonal-ish matrix similar to a diagonal one
        // whose top value is double.
        let n = 300;
        let wanted: Vec<f64> = (0..n)
            .map(|i| match i {
                0 | 1 => 10.0,
                _ => 9.0 - i as f64 * 0.05,
            })
            .collect();
        // A = S D S⁻¹ with S = I + c E (E the superdiagonal), S⁻¹ by series.
        let c: f64 = 0.3;
        let mut matrix = Sparse::new(n);
        for i in 0..n {
            // (S D S⁻¹)_{ij}: S⁻¹ = Σ (−c E)^k.
            for k in 0..30usize {
                let j = i + k;
                if j >= n {
                    break;
                }
                let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
                let mut value = wanted[i] * sign * c.powi(k as i32);
                if j > i {
                    value += c * wanted[i + 1] * (-sign) * c.powi(k as i32 - 1);
                }
                matrix.add(i, j, value);
            }
        }
        matrix.compress();
        let pairs = nearest(&matrix, 10.5, 4);
        let values: Vec<f64> = pairs.iter().map(|pair| pair.value).collect();
        assert_eq!(values.len(), 4);
        for (value, expected) in values.iter().zip([10.0, 10.0, 9.0 - 0.1, 9.0 - 0.15]) {
            assert!((value - expected).abs() < 1e-8, "{values:?}");
        }
        // Independent vectors for the double value, each an eigenvector.
        let mut image = vec![0.0; n];
        for pair in &pairs {
            matrix.apply(&pair.vector, &mut image);
            axpy(-pair.value, &pair.vector, &mut image);
            assert!(norm(&image) < 1e-7, "{}", norm(&image));
        }
        let d = dot(&pairs[0].vector, &pairs[1].vector);
        assert!(d.abs() < 0.99, "{d}");
    }
}

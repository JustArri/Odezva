//! The modes of a port: eigenmodes of the grid's own line across the port.
//!
//! A port's line is a row (or column) of the grid. A wave e^{−jβn} along
//! the face's inward normal n turns the grid's curl–curl operator into an
//! eigenproblem on the line, per system:
//!
//! - TE_y, Eᵧ on the line's nodes: κ² μ_t⁻¹ Eᵧ = ω̃² εᵧ Eᵧ + D (μ_n⁻¹ D Eᵧ),
//! - TM_y, Hᵧ on its cells: κ² ε_t⁻¹ Hᵧ = ω̃² μᵧ Hᵧ + D (ε_n⁻¹ D Hᵧ),
//!
//! with D the grid's difference along the line, t and n the in-plane axes
//! along and across the face, ω̃ = (2/Δt) sin(ωΔt/2) and κ =
//! (2/Δn) sin(βΔn/2) the grid's own frequency and wavenumber. Weighted by
//! the line's lengths both are symmetric tridiagonal (cyclic on a periodic
//! line), generalized by a positive diagonal; the largest κ² come by
//! bisection with Sturm counts and their vectors by inverse iteration. A
//! mode of the discrete line is an exact mode of the discrete guide, so
//! launching one leaks nothing at its frequency.

use std::f64::consts::PI;

/// One system's problem on a line of points, as the grid couples them.
#[derive(Debug, Clone, Default)]
pub(super) struct LineProblem {
    /// Each point's length along the line, m.
    pub weight: Vec<f64>,
    /// What multiplies ω̃²: εᵧ (TE) or μᵧ (TM), absolute.
    pub mass: Vec<f64>,
    /// 1/μ_t (TE) or 1/ε_t (TM), absolute; what multiplies κ².
    pub inverse: Vec<f64>,
    /// The coupling of point i and i + 1: 1 / (length · μ_n or ε_n).
    pub coupling: Vec<f64>,
    /// The coupling of the last point and the first, on a periodic line.
    pub wrap: Option<f64>,
    /// Couplings to a point held at 0 beyond each end: only the diagonal.
    pub ends: [f64; 2],
    /// Points held at 0: E in a conductor or on an electric wall.
    pub fixed: Vec<bool>,
}

/// A mode of a line at one frequency.
#[derive(Debug, Clone)]
pub(super) struct LineMode {
    /// rad²/m².
    pub kappa2: f64,
    /// Per point of the line, unit-free; 0 at fixed points. Normalized so
    /// that Σ weight · inverse · u² = 1.
    pub u: Vec<f64>,
}

/// The symmetric matrix of the free points: a diagonal, the couplings of
/// neighbors, and a corner coupling the last and the first.
#[derive(Debug, Clone)]
struct Tridiagonal {
    diagonal: Vec<f64>,
    off: Vec<f64>,
    corner: f64,
}

impl Tridiagonal {
    fn len(&self) -> usize {
        self.diagonal.len()
    }

    /// Gershgorin's bounds on its eigenvalues.
    fn bounds(&self) -> (f64, f64) {
        let n = self.len();
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        for i in 0..n {
            let mut radius = 0.0;
            if i > 0 {
                radius += self.off[i - 1].abs();
            }
            if i + 1 < n {
                radius += self.off[i].abs();
            }
            if n > 2 && (i == 0 || i == n - 1) {
                radius += self.corner.abs();
            }
            low = low.min(self.diagonal[i] - radius);
            high = high.max(self.diagonal[i] + radius);
        }
        (low, high)
    }

    /// The pivots of (A − σ) eliminated in order, with the border column
    /// the corner fills: (pivots, border).
    fn eliminate(&self, sigma: f64, tiny: f64) -> (Vec<f64>, Vec<f64>) {
        let n = self.len();
        let mut pivots = vec![0.0; n];
        let mut border = vec![0.0; n];
        let guard = |p: f64| if p.abs() < tiny { -tiny } else { p };
        if n == 1 {
            pivots[0] = guard(self.diagonal[0] - sigma);
            return (pivots, border);
        }
        if n == 2 {
            pivots[0] = guard(self.diagonal[0] - sigma);
            let off = self.off[0] + self.corner;
            border[0] = off;
            pivots[1] = guard(self.diagonal[1] - sigma - off * off / pivots[0]);
            return (pivots, border);
        }
        let last = n - 1;
        let mut schur = self.diagonal[last] - sigma;
        for i in 0..last {
            let own = if i == last - 1 { self.off[i] } else { 0.0 }
                + if i == 0 { self.corner } else { 0.0 };
            if i == 0 {
                pivots[0] = guard(self.diagonal[0] - sigma);
                border[0] = own;
            } else {
                let previous = pivots[i - 1];
                let e = if i < last { self.off[i - 1] } else { 0.0 };
                pivots[i] = guard(self.diagonal[i] - sigma - e * e / previous);
                border[i] = own - e * border[i - 1] / previous;
            }
            schur -= border[i] * border[i] / pivots[i];
        }
        pivots[last] = guard(schur);
        (pivots, border)
    }

    /// How many eigenvalues lie below σ: the negative pivots (Sylvester).
    fn below(&self, sigma: f64, tiny: f64) -> usize {
        self.eliminate(sigma, tiny)
            .0
            .iter()
            .filter(|&&p| p < 0.0)
            .count()
    }

    /// Solves (A − σ) x = y.
    fn solve(&self, sigma: f64, tiny: f64, y: &[f64]) -> Vec<f64> {
        let n = self.len();
        let (pivots, border) = self.eliminate(sigma, tiny);
        if n == 1 {
            return vec![y[0] / pivots[0]];
        }
        let last = n - 1;
        let mut reduced = y.to_vec();
        for i in 1..last {
            reduced[i] -= self.off[i - 1] * reduced[i - 1] / pivots[i - 1];
        }
        for i in 0..last {
            reduced[last] -= border[i] * reduced[i] / pivots[i];
        }
        let mut x = vec![0.0; n];
        x[last] = reduced[last] / pivots[last];
        for i in (0..last).rev() {
            let next = if i + 1 < last {
                self.off[i] * x[i + 1]
            } else {
                0.0
            };
            x[i] = (reduced[i] - next - border[i] * x[last]) / pivots[i];
        }
        x
    }
}

impl LineProblem {
    fn len(&self) -> usize {
        self.weight.len()
    }

    /// The free points.
    fn free(&self) -> Vec<usize> {
        (0..self.len()).filter(|&i| !self.fixed[i]).collect()
    }

    /// The standard symmetric matrix of the free points at ω̃²:
    /// B^{−½} A B^{−½}, B = weight · inverse.
    fn matrix(&self, free: &[usize], omega2: f64) -> Tridiagonal {
        let n = self.len();
        let scale: Vec<f64> = free
            .iter()
            .map(|&i| 1.0 / (self.weight[i] * self.inverse[i]).sqrt())
            .collect();
        let mut diagonal: Vec<f64> = free
            .iter()
            .map(|&i| {
                let mut sum = self.weight[i] * omega2 * self.mass[i];
                if i > 0 {
                    sum -= self.coupling[i - 1];
                } else if let Some(wrap) = self.wrap {
                    sum -= wrap;
                } else {
                    sum -= self.ends[0];
                }
                if i + 1 < n {
                    sum -= self.coupling[i];
                } else if let Some(wrap) = self.wrap {
                    sum -= wrap;
                } else {
                    sum -= self.ends[1];
                }
                sum
            })
            .collect();
        for (d, s) in diagonal.iter_mut().zip(&scale) {
            *d *= s * s;
        }
        let off = free
            .windows(2)
            .enumerate()
            .map(|(k, pair)| {
                if pair[1] == pair[0] + 1 {
                    self.coupling[pair[0]] * scale[k] * scale[k + 1]
                } else {
                    0.0
                }
            })
            .collect();
        let corner = match (self.wrap, free.first(), free.last()) {
            (Some(wrap), Some(&first), Some(&last))
                if first == 0 && last == n - 1 && free.len() > 1 =>
            {
                wrap * scale[0] * scale[free.len() - 1]
            }
            _ => 0.0,
        };
        Tridiagonal {
            diagonal,
            off,
            corner,
        }
    }

    /// How many modes have κ² above 0 at ω̃²: those that propagate.
    pub fn propagating(&self, omega2: f64) -> usize {
        self.above(omega2, 0.0)
    }

    /// How many modes have κ² above `threshold` at ω̃².
    pub fn above(&self, omega2: f64, threshold: f64) -> usize {
        let free = self.free();
        if free.is_empty() {
            return 0;
        }
        let matrix = self.matrix(&free, omega2);
        let tiny = tiny(&matrix);
        free.len() - matrix.below(threshold, tiny)
    }

    /// The `count` modes of largest κ² at ω̃², largest first.
    pub fn modes(&self, omega2: f64, count: usize) -> Vec<LineMode> {
        let free = self.free();
        let count = count.min(free.len());
        if count == 0 {
            return Vec::new();
        }
        let matrix = self.matrix(&free, omega2);
        let n = matrix.len();
        let tiny = tiny(&matrix);
        let (low, high) = matrix.bounds();
        let span = (high - low).max(f64::MIN_POSITIVE);
        let (low, high) = (low - 1e-9 * span, high + 1e-9 * span);
        let mut found: Vec<(f64, Vec<f64>)> = Vec::with_capacity(count);
        for rank in 0..count {
            // The eigenvalue with n − 1 − rank below it.
            let wanted = n - 1 - rank;
            let (mut a, mut b) = (low, high);
            for _ in 0..200 {
                let middle = 0.5 * (a + b);
                if middle <= a || middle >= b {
                    break;
                }
                if matrix.below(middle, tiny) > wanted {
                    b = middle;
                } else {
                    a = middle;
                }
            }
            let lambda = 0.5 * (a + b);
            // Inverse iteration, kept apart from the modes it may share a
            // value with.
            let shift = lambda + 1e-10 * span;
            let mut x: Vec<f64> = (0..n)
                .map(|i| 1.0 + 0.37 * ((i * 7 + rank * 13) % 11) as f64 / 11.0)
                .collect();
            for _ in 0..6 {
                for (other, vector) in &found {
                    if (other - lambda).abs() <= 1e-6 * span {
                        let dot: f64 = x.iter().zip(vector).map(|(a, b)| a * b).sum();
                        for (value, v) in x.iter_mut().zip(vector) {
                            *value -= dot * v;
                        }
                    }
                }
                let norm = x.iter().map(|v| v * v).sum::<f64>().sqrt();
                if norm == 0.0 {
                    break;
                }
                for value in &mut x {
                    *value /= norm;
                }
                x = matrix.solve(shift, tiny, &x);
            }
            for (other, vector) in &found {
                if (other - lambda).abs() <= 1e-6 * span {
                    let dot: f64 = x.iter().zip(vector).map(|(a, b)| a * b).sum();
                    for (value, v) in x.iter_mut().zip(vector) {
                        *value -= dot * v;
                    }
                }
            }
            let norm = x.iter().map(|v| v * v).sum::<f64>().sqrt();
            for value in &mut x {
                *value /= norm;
            }
            found.push((lambda, x));
        }
        found
            .into_iter()
            .map(|(kappa2, v)| {
                // Back from v = B^{½} u; ‖v‖ = 1 is Σ weight · inverse · u² = 1.
                let mut u = vec![0.0; self.len()];
                for (&i, value) in free.iter().zip(v) {
                    u[i] = value / (self.weight[i] * self.inverse[i]).sqrt();
                }
                // The largest component positive, so profiles repeat.
                let peak = u
                    .iter()
                    .copied()
                    .fold(0.0, |a: f64, b: f64| if b.abs() > a.abs() { b } else { a });
                if peak < 0.0 {
                    for value in &mut u {
                        *value = -*value;
                    }
                }
                LineMode { kappa2, u }
            })
            .collect()
    }

    /// The lowest ω̃² at which mode `number` (from 1) propagates, if one
    /// below `limit` does.
    pub fn cutoff(&self, number: usize, limit: f64) -> Option<f64> {
        if self.propagating(limit) < number {
            return None;
        }
        if self.propagating(0.0) >= number {
            return Some(0.0);
        }
        let (mut low, mut high) = (0.0, limit);
        for _ in 0..100 {
            let middle = 0.5 * (low + high);
            if self.propagating(middle) >= number {
                high = middle;
            } else {
                low = middle;
            }
        }
        Some(high)
    }
}

/// A pivot this small counts as 0: rounding of the matrix's scale.
fn tiny(matrix: &Tridiagonal) -> f64 {
    let (low, high) = matrix.bounds();
    1e-300_f64.max(1e-15 * low.abs().max(high.abs()))
}

/// The grid's own frequency, ω̃², rad²/s², at `frequency` for step `dt`.
pub(super) fn grid_omega2(frequency: f64, dt: f64) -> f64 {
    let omega = (2.0 / dt) * (PI * frequency * dt).sin();
    omega * omega
}

/// The frequency of a grid frequency ω̃², Hz.
pub(super) fn frequency_of(omega2: f64, dt: f64) -> f64 {
    let s = (omega2.sqrt() * dt / 2.0).min(1.0);
    s.asin() * 2.0 / dt / (2.0 * PI)
}

/// β from the grid's κ² over cells `delta` along the normal; `None` below
/// cutoff or past the grid's limit.
pub(super) fn beta(kappa2: f64, delta: f64) -> Option<f64> {
    if kappa2 <= 0.0 {
        return None;
    }
    let s = kappa2.sqrt() * delta / 2.0;
    (s < 1.0).then(|| 2.0 / delta * s.asin())
}

/// `count` Chebyshev nodes over [low, high], from low; the middle alone
/// for one.
pub(super) fn chebyshev(low: f64, high: f64, count: usize) -> Vec<f64> {
    if count <= 1 || high <= low {
        return vec![0.5 * (low + high)];
    }
    (0..count)
        .map(|k| {
            let x = -((2 * k + 1) as f64 * PI / (2 * count) as f64).cos();
            0.5 * (low + high) + 0.5 * (high - low) * x
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS_0: f64 = 8.854_187_812_8e-12;
    const MU_0: f64 = 1.256_637_062_12e-6;
    const C_0: f64 = 299_792_458.0;

    /// A TE line of `n` cells of `h` with permittivities `eps_r` per node,
    /// electric walls at both ends.
    fn te_line(eps_r: &[f64], h: f64) -> LineProblem {
        let nodes = eps_r.len();
        LineProblem {
            weight: (0..nodes)
                .map(|i| if i == 0 || i == nodes - 1 { h / 2.0 } else { h })
                .collect(),
            mass: eps_r.iter().map(|e| e * EPS_0).collect(),
            inverse: vec![1.0 / MU_0; nodes],
            coupling: vec![1.0 / (h * MU_0); nodes - 1],
            wrap: None,
            ends: [0.0; 2],
            fixed: (0..nodes).map(|i| i == 0 || i == nodes - 1).collect(),
        }
    }

    #[test]
    fn a_parallel_plate_line_has_the_closed_form_te_modes() {
        // Electric walls a apart: κ² = ω̃²/c² − k_m², k_m the discrete
        // wavenumber of sin(mπx/a).
        let (a, n) = (0.01, 100);
        let h = a / n as f64;
        let line = te_line(&vec![1.0; n + 1], h);
        let omega2 = (2.0 * PI * 40e9).powi(2);
        let modes = line.modes(omega2, 3);
        for (m, mode) in modes.iter().enumerate() {
            let k = (2.0 / h) * ((m + 1) as f64 * PI * h / (2.0 * a)).sin();
            let expected = omega2 / (C_0 * C_0) - k * k;
            assert!(
                (mode.kappa2 - expected).abs() < 1e-9 * expected.abs(),
                "{} vs {expected}",
                mode.kappa2
            );
            let shape = (n / (2 * (m + 1))).max(1);
            assert!(mode.u[shape].abs() > 0.0);
        }
        // Cutoffs: c k_m / 2π.
        let cutoff = frequency_of(line.cutoff(2, 1e30).unwrap() * 1.0, 1e-30);
        let k = (2.0 / h) * (2.0 * PI * h / (2.0 * a)).sin();
        assert!((cutoff - C_0 * k / (2.0 * PI)).abs() < 1e-6 * cutoff);
        assert_eq!(line.propagating(omega2), 2);
    }

    #[test]
    fn a_dielectric_slab_has_the_analytic_te_index() {
        // A slab of εr 4, 2 mm thick, in air, at 30 GHz: TE₀ of a symmetric
        // slab, tan(k_x d/2) = γ/k_x.
        let (width, thickness, n_core, f) = (0.03, 0.002, 2.0, 30e9);
        let h = 2e-5;
        let n = (width / h) as usize;
        let eps: Vec<f64> = (0..=n)
            .map(|i| {
                let x = i as f64 * h - width / 2.0;
                if x.abs() < thickness / 2.0 - 1e-12 {
                    n_core * n_core
                } else if (x.abs() - thickness / 2.0).abs() < 1e-12 {
                    (n_core * n_core + 1.0) / 2.0
                } else {
                    1.0
                }
            })
            .collect();
        let line = te_line(&eps, h);
        let k0 = 2.0 * PI * f / C_0;
        let mode = &line.modes((k0 * C_0).powi(2), 1)[0];
        let n_eff = mode.kappa2.sqrt() / k0;
        // Bisection on the dispersion relation.
        let relation = |n_eff: f64| {
            let kx = k0 * (n_core * n_core - n_eff * n_eff).sqrt();
            let gamma = k0 * (n_eff * n_eff - 1.0).sqrt();
            (kx * thickness / 2.0).tan() - gamma / kx
        };
        let (mut low, mut high) = (1.0 + 1e-9, n_core - 1e-9);
        for _ in 0..200 {
            let middle = 0.5 * (low + high);
            // Positive near the cladding's index, falling to −∞ at the core's.
            if relation(middle) > 0.0 {
                low = middle;
            } else {
                high = middle;
            }
        }
        assert!((n_eff - low).abs() < 1e-3, "{n_eff} vs {low}");
        // Normalized, and its peak in the middle.
        let norm: f64 = (0..=n)
            .map(|i| line.weight[i] * line.inverse[i] * mode.u[i] * mode.u[i])
            .sum();
        assert!((norm - 1.0).abs() < 1e-9);
        assert!(mode.u[n / 2] > 0.0);
    }

    #[test]
    fn a_periodic_line_has_its_floquet_orders_in_pairs() {
        // Vacuum, period p: κ² = ω̃²/c² − k_m², each order m ≥ 1 twice.
        let (period, n) = (0.01, 50);
        let h = period / n as f64;
        let line = LineProblem {
            weight: vec![h; n],
            mass: vec![EPS_0; n],
            inverse: vec![1.0 / MU_0; n],
            coupling: vec![1.0 / (h * MU_0); n - 1],
            wrap: Some(1.0 / (h * MU_0)),
            ends: [0.0; 2],
            fixed: vec![false; n],
        };
        let omega2 = (2.0 * PI * 70e9).powi(2);
        let modes = line.modes(omega2, 3);
        let k1 = (2.0 / h) * (PI * h / period).sin();
        let expected = [omega2 / (C_0 * C_0), omega2 / (C_0 * C_0) - k1 * k1];
        assert!((modes[0].kappa2 - expected[0]).abs() < 1e-9 * expected[0]);
        for mode in &modes[1..] {
            assert!((mode.kappa2 - expected[1]).abs() < 1e-8 * expected[0]);
        }
        let dot: f64 = (0..n)
            .map(|i| line.weight[i] * line.inverse[i] * modes[1].u[i] * modes[2].u[i])
            .sum();
        assert!(dot.abs() < 1e-8);
    }

    #[test]
    fn chebyshev_nodes_lie_inside_the_band() {
        let nodes = chebyshev(1.0, 3.0, 5);
        assert_eq!(nodes.len(), 5);
        assert!(nodes.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(nodes[0] > 1.0 && nodes[4] < 3.0);
        assert_eq!(chebyshev(1.0, 3.0, 1), vec![2.0]);
    }
}

//! Local time stepping: the energy-conserving leapfrog of Diaz and Grote
//! (2009) on e″ = −A e + g, A = M_ε⁻¹ Cᵀ M_ν C, the system without its
//! fluxes. A step Δt fits the coarse cells; the voltages whose rows are too
//! stiff for it (`fine`, P) take p substeps of Δt/p within it, the others'
//! pull held over the step. The split is by columns, which keeps the scheme
//! symmetric and so its energy:
//!
//! ```text
//! w(0) = uₙ, w′(0) = 0,  w″ = −A (I − P) uₙ − A P w + g   over p substeps
//! uₙ₊₁ = −uₙ₋₁ + 2 w(Δt)
//! ```
//!
//! A voltage away from the fine ones takes the plain leapfrog; only the fine
//! ones and the coarse ones beside them (`halo`), whose rows A P reaches,
//! are substepped.

use super::System;
use std::time::{Duration, Instant};

pub struct Lts<'a> {
    system: &'a System,
    /// The coarse step, s.
    pub dt: f64,
    pub substeps: usize,
    pub fine: Vec<u32>,
    halo: Vec<u32>,
    /// The faces fine voltages' rows read.
    faces: Vec<u32>,
    is_fine: Vec<bool>,
    /// Fine or halo: the voltages substepped.
    substepped: Vec<bool>,
    /// Aᵀ's rows as Cᵀ M_ν / M_ε, over every face.
    t_ptr: Vec<u32>,
    t_idx: Vec<u32>,
    t_val: Vec<f64>,
    u_prev: Vec<f64>,
    pub u: Vec<f64>,
    w: Vec<f64>,
    w_prev: Vec<f64>,
    held: Vec<f64>,
    next: Vec<f64>,
    y: Vec<f64>,
    y_fine: Vec<f64>,
    pub done: usize,
}

impl<'a> Lts<'a> {
    /// The substeps and fine voltages that step `system` cheapest, its
    /// whole stable step `dt` the substep.
    pub fn choose(system: &'a System, dt: f64) -> Self {
        let mut candidates: Vec<(f64, Self)> = Vec::new();
        // No more substeps than the stiffest row needs against a typical
        // one.
        let limits = row_limits(system);
        let mut sorted = limits.clone();
        sorted.sort_by(f64::total_cmp);
        let spread = sorted[sorted.len() / 2] / sorted[0];
        for p in [1, 2, 3, 4, 6, 8, 9, 12, 16, 18, 27] {
            if p as f64 > 1.5 * spread {
                break;
            }
            // Plain LTS-LF has narrow bands of steps where it grows, so
            // each candidate is tried from random fields; the largest step
            // that stays bounded is taken.
            let debug = std::env::var_os("FIT_DEBUG").is_some();
            let found = [1.0, 0.9, 0.8, 0.7, 0.6, 0.5]
                .into_iter()
                .filter(|&scale| p > 1 || scale == 1.0)
                .flat_map(|scale| (0..3).map(move |layers| (scale, layers)))
                .find_map(|(scale, layers)| {
                    let Some(mut lts) = Self::with_layers(system, dt * scale, p, layers) else {
                        if debug {
                            eprintln!("  p {p} × {scale}, {layers} layers: no stable coarse set");
                        }
                        return None;
                    };
                    let bounded = p == 1 || lts.bounded(50);
                    if debug {
                        eprintln!(
                            "  p {p} × {scale}, {layers} layers: {} fine, bounded {bounded}",
                            lts.fine.len()
                        );
                    }
                    bounded.then_some(lts)
                });
            let Some(mut lts) = found else {
                continue;
            };
            lts.reset();
            // Work per second simulated: a full apply per coarse step, and
            // the fine rows and their halo at each substep.
            let work = (system.dofs + system.faces) as f64
                + p as f64 * (2 * lts.fine.len() + lts.halo.len() + lts.faces.len()) as f64;
            let cost = work / lts.dt;
            if std::env::var_os("FIT_DEBUG").is_some() {
                eprintln!(
                    "p {p}: fine {} halo {} faces {} of {} dofs, cost {:.3e}",
                    lts.fine.len(),
                    lts.halo.len(),
                    lts.faces.len(),
                    system.dofs,
                    cost
                );
            }
            candidates.push((cost, lts));
        }
        // A slow instability passes the short trial: the cheapest candidate
        // must also pass one eight times as long.
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
        candidates
            .into_iter()
            .map(|(_, lts)| lts)
            .find_map(|mut lts| {
                let bounded = lts.substeps == 1 || lts.bounded(400);
                if std::env::var_os("FIT_DEBUG").is_some() {
                    eprintln!("p {}: long trial bounded {bounded}", lts.substeps);
                }
                bounded.then_some(lts)
            })
            .expect("one substep is the plain leapfrog")
    }

    /// `p` substeps of `dt`, the fine voltages those too stiff for p·dt;
    /// `None` when no such set leaves the coarse ones stable.
    pub fn new(system: &'a System, dt: f64, p: usize) -> Option<Self> {
        Self::with_layers(system, dt, p, 0)
    }

    /// As `new`, the fine voltages grown by `layers` of their neighbors,
    /// which eases the coupling across the fine region's edge.
    pub fn with_layers(system: &'a System, dt: f64, p: usize, layers: usize) -> Option<Self> {
        let n = system.dofs;
        let (t_ptr, t_idx, t_val) = transposed(system);
        let limit = row_limits(system);
        let coarse = p as f64 * dt;
        let mut threshold = 1.0;
        let mut is_fine;
        loop {
            if p == 1 {
                is_fine = vec![false; n];
                break;
            }
            is_fine = limit
                .iter()
                .map(|&l| l < coarse * threshold)
                .collect::<Vec<bool>>();
            let lambda = coarse_eigenvalue(system, &t_ptr, &t_idx, &t_val, &is_fine);
            if std::env::var_os("FIT_DEBUG").is_some() {
                let count = is_fine.iter().filter(|&&f| f).count();
                let limit_min = limit.iter().copied().fold(f64::INFINITY, f64::min);
                eprintln!(
                    "  p {p} threshold {threshold:.2}: {count} fine, coarse limit {:.3e} for {coarse:.3e}, smallest row limit {limit_min:.3e}, dt {dt:.3e}",
                    2.0 / lambda.sqrt()
                );
            }
            if coarse <= 0.95 * 2.0 / (lambda * 1.02).sqrt() {
                break;
            }
            threshold *= 1.3;
            if threshold > 4.0 {
                return None;
            }
        }
        for _ in 0..layers {
            let mut grown = is_fine.clone();
            for f in 0..system.faces {
                let range = system.c_ptr[f] as usize..system.c_ptr[f + 1] as usize;
                if range.clone().any(|k| is_fine[system.c_idx[k] as usize]) {
                    for k in range {
                        grown[system.c_idx[k] as usize] = true;
                    }
                }
            }
            is_fine = grown;
        }
        let fine: Vec<u32> = (0..n as u32).filter(|&j| is_fine[j as usize]).collect();
        let mut on_face = vec![false; system.faces];
        for &j in &fine {
            for k in t_ptr[j as usize] as usize..t_ptr[j as usize + 1] as usize {
                on_face[t_idx[k] as usize] = true;
            }
        }
        let faces: Vec<u32> = (0..system.faces as u32)
            .filter(|&f| on_face[f as usize])
            .collect();
        let mut in_halo = vec![false; n];
        for &f in &faces {
            let range = system.c_ptr[f as usize] as usize..system.c_ptr[f as usize + 1] as usize;
            for &i in &system.c_idx[range] {
                let i = i as usize;
                if !is_fine[i] {
                    in_halo[i] = true;
                }
            }
        }
        let halo = (0..n as u32).filter(|&j| in_halo[j as usize]).collect();
        let substepped = (0..n)
            .map(|j| p > 1 && (is_fine[j] || in_halo[j]))
            .collect();
        Some(Self {
            system,
            dt: coarse,
            substeps: p,
            fine,
            halo,
            faces,
            is_fine,
            substepped,
            t_ptr,
            t_idx,
            t_val,
            u_prev: vec![0.0; n],
            u: vec![0.0; n],
            w: vec![0.0; n],
            w_prev: vec![0.0; n],
            held: vec![0.0; n],
            next: vec![0.0; n],
            y: vec![0.0; system.faces],
            y_fine: vec![0.0; system.faces],
            done: 0,
        })
    }

    fn apply_row(&self, j: usize, y: &[f64]) -> f64 {
        let mut sum = 0.0;
        for k in self.t_ptr[j] as usize..self.t_ptr[j + 1] as usize {
            sum += self.t_val[k] * y[self.t_idx[k] as usize];
        }
        sum
    }

    /// Steps `steps` coarse steps, a current `current` on voltage `source`,
    /// recording the probes' fields every `every` steps.
    pub fn step(
        &mut self,
        steps: usize,
        source: usize,
        current: &dyn Fn(f64) -> f64,
        probes: &[usize],
        every: usize,
    ) -> (Vec<Vec<f64>>, Duration) {
        let s = self.system;
        let start = Instant::now();
        let mut signals = vec![Vec::new(); probes.len()];
        // g = −M_ε⁻¹ dI/dt, held as −g in the accelerations.
        let drive = |t: f64| {
            let h = 1e-15;
            (current(t + h) - current(t - h)) / (2.0 * h) / s.m_eps[source]
        };
        let p = self.substeps;
        let tau = self.dt / p as f64;
        for _ in 0..steps {
            let t = self.done as f64 * self.dt;
            // The held part, A (I − P) uₙ, on every row: the coarse
            // voltages' pull.
            for f in 0..s.faces {
                let mut sum = 0.0;
                for k in s.c_ptr[f] as usize..s.c_ptr[f + 1] as usize {
                    let i = s.c_idx[k] as usize;
                    if !self.is_fine[i] {
                        sum += s.c_val[k] * self.u[i];
                    }
                }
                self.y[f] = sum;
            }
            for j in 0..s.dofs {
                self.held[j] = self.apply_row(j, &self.y);
            }
            if !self.is_fine[source] {
                self.held[source] += drive(t);
            }
            if p > 1 {
                for &j in self.fine.iter().chain(&self.halo) {
                    self.w[j as usize] = self.u[j as usize];
                }
                for m in 0..p {
                    // A P w: only the fine voltages', on the faces they bound.
                    for &f in &self.faces {
                        let f = f as usize;
                        let mut sum = 0.0;
                        for k in s.c_ptr[f] as usize..s.c_ptr[f + 1] as usize {
                            let i = s.c_idx[k] as usize;
                            if self.is_fine[i] {
                                sum += s.c_val[k] * self.w[i];
                            }
                        }
                        self.y_fine[f] = sum;
                    }
                    let time = t + m as f64 * tau;
                    let first = m == 0;
                    for index in 0..self.fine.len() + self.halo.len() {
                        let j = if index < self.fine.len() {
                            self.fine[index]
                        } else {
                            self.halo[index - self.fine.len()]
                        } as usize;
                        let mut a = self.held[j] + self.apply_row(j, &self.y_fine);
                        if j == source && self.is_fine[j] {
                            a += drive(time);
                        }
                        let (w, old) = (self.w[j], self.w_prev[j]);
                        self.next[j] = if first {
                            w - 0.5 * tau * tau * a
                        } else {
                            2.0 * w - old - tau * tau * a
                        };
                    }
                    for &j in self.fine.iter().chain(&self.halo) {
                        let j = j as usize;
                        self.w_prev[j] = self.w[j];
                        self.w[j] = self.next[j];
                    }
                }
            }
            let dt2 = self.dt * self.dt;
            for j in 0..s.dofs {
                let next = if self.substepped[j] {
                    -self.u_prev[j] + 2.0 * self.w[j]
                } else {
                    2.0 * self.u[j] - self.u_prev[j] - dt2 * self.held[j]
                };
                self.u_prev[j] = self.u[j];
                self.u[j] = next;
            }
            if self.done.is_multiple_of(every) {
                for (signal, &probe) in signals.iter_mut().zip(probes) {
                    signal.push(self.u[probe] / s.dof_length[probe]);
                }
            }
            self.done += 1;
        }
        (signals, start.elapsed())
    }

    /// Whether random fields stay bounded over 16 rounds of `steps` steps:
    /// their largest M_ε norm over the second eight no more than twice that
    /// over the first. Near
    /// its limit the leapfrog lets the norm swing by several times without
    /// growing; an unstable mode grows exponentially.
    fn bounded(&mut self, steps: usize) -> bool {
        let mut seed = 0x51_7cc1_b727_220au64;
        for j in 0..self.u.len() {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            self.u[j] = (seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5;
            self.u_prev[j] = self.u[j];
        }
        let m = &self.system.m_eps;
        let size = |u: &[f64]| u.iter().zip(m).map(|(v, m)| v * v * m).sum::<f64>().sqrt();
        let mut largest = [0.0f64; 2];
        for round in 0..16 {
            self.step(steps, 0, &|_| 0.0, &[], 1);
            let half = &mut largest[round / 8];
            *half = half.max(size(&self.u));
        }
        let bounded = largest[1].is_finite() && largest[1] < 2.0 * largest[0];
        self.reset();
        bounded
    }

    fn reset(&mut self) {
        for v in [&mut self.u, &mut self.u_prev, &mut self.w, &mut self.w_prev] {
            v.fill(0.0);
        }
        self.done = 0;
    }
}

/// Aᵀ's rows as Cᵀ M_ν / M_ε.
fn transposed(system: &System) -> (Vec<u32>, Vec<u32>, Vec<f64>) {
    let n = system.dofs;
    let mut counts = vec![0u32; n + 1];
    for &j in &system.c_idx {
        counts[j as usize + 1] += 1;
    }
    for j in 0..n {
        counts[j + 1] += counts[j];
    }
    let t_ptr = counts.clone();
    let mut fill = counts;
    let mut t_idx = vec![0u32; system.c_idx.len()];
    let mut t_val = vec![0.0; system.c_idx.len()];
    for f in 0..system.faces {
        for k in system.c_ptr[f] as usize..system.c_ptr[f + 1] as usize {
            let j = system.c_idx[k] as usize;
            let at = fill[j] as usize;
            t_idx[at] = f as u32;
            t_val[at] = system.c_val[k] * system.m_nu[f] / system.m_eps[j];
            fill[j] += 1;
        }
    }
    (t_ptr, t_idx, t_val)
}

/// Each row's own stable step, from a bound on its absolute row sum in the
/// symmetric form M_ε^½ A M_ε^-½.
fn row_limits(system: &System) -> Vec<f64> {
    let mut sums = vec![0.0; system.dofs];
    for f in 0..system.faces {
        let range = system.c_ptr[f] as usize..system.c_ptr[f + 1] as usize;
        for k in range.clone() {
            let j = system.c_idx[k] as usize;
            let weight = (system.c_val[k] * system.m_nu[f]).abs();
            for q in range.clone() {
                let i = system.c_idx[q] as usize;
                sums[j] +=
                    weight * system.c_val[q].abs() / (system.m_eps[j] * system.m_eps[i]).sqrt();
            }
        }
    }
    sums.into_iter().map(|sum| 2.0 / sum.sqrt()).collect()
}

/// λ_max of A with the fine voltages removed, by power iteration.
fn coarse_eigenvalue(
    system: &System,
    t_ptr: &[u32],
    t_idx: &[u32],
    t_val: &[f64],
    is_fine: &[bool],
) -> f64 {
    let n = system.dofs;
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut x: Vec<f64> = (0..n)
        .map(|j| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            if is_fine[j] {
                0.0
            } else {
                (seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5
            }
        })
        .collect();
    let mut y = vec![0.0; system.faces];
    let mut z = vec![0.0; n];
    let mut lambda = 0.0;
    for _ in 0..200 {
        for f in 0..system.faces {
            y[f] = (system.c_ptr[f] as usize..system.c_ptr[f + 1] as usize)
                .map(|k| system.c_val[k] * x[system.c_idx[k] as usize])
                .sum();
        }
        for j in 0..n {
            z[j] = if is_fine[j] {
                0.0
            } else {
                (t_ptr[j] as usize..t_ptr[j + 1] as usize)
                    .map(|k| t_val[k] * y[t_idx[k] as usize])
                    .sum()
            };
        }
        let (mut top, mut bottom, mut norm) = (0.0, 0.0, 0.0);
        for j in 0..n {
            top += x[j] * system.m_eps[j] * z[j];
            bottom += x[j] * system.m_eps[j] * x[j];
            norm += z[j] * system.m_eps[j] * z[j];
        }
        lambda = top / bottom;
        let norm = norm.sqrt();
        if norm == 0.0 {
            return 0.0;
        }
        for j in 0..n {
            x[j] = z[j] / norm;
        }
    }
    lambda
}

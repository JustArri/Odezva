//! Optimization algorithms behind one ask-and-tell interface: an algorithm
//! proposes a batch of points, is told what they cost, and proposes the
//! next. Points live in the unit box: 0 and 1 are a parameter's bounds.
//! See `book/src/design/optimization.md`.

use serde::{Deserialize, Serialize};

/// An algorithm that proposes points and learns from their costs.
pub trait Optimizer: Send {
    /// The next batch to run; empty while it waits to be told the last.
    fn ask(&mut self) -> Vec<Vec<f64>>;

    /// The last batch as it ran, in order: each point (its proposal, or
    /// what replaced it) and its cost, infinite where it failed.
    fn tell(&mut self, batch: Vec<(Vec<f64>, f64)>);

    /// A point it did not propose, and its cost.
    fn observe(&mut self, _point: &[f64], _cost: f64) {}

    /// Whether it has closed in on a minimum.
    fn converged(&self) -> bool;
}

/// Which algorithm proposes a study's points.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Algorithm {
    /// The Nelder–Mead simplex: few parameters, one point at a time.
    #[default]
    NelderMead,
    /// CMA-ES: more parameters, a batch at a time, noisy costs.
    CmaEs,
}

impl Algorithm {
    /// The algorithm, starting at `start` in the unit box. `batch` sets
    /// CMA-ES's population, by default 4 + 3 ln n; `tolerance` the size,
    /// as a fraction of the box, below which it has converged; `seed` its
    /// random numbers.
    pub fn start(
        self,
        start: Vec<f64>,
        batch: Option<usize>,
        tolerance: f64,
        seed: u64,
    ) -> Box<dyn Optimizer> {
        match self {
            Algorithm::NelderMead => Box::new(NelderMead::new(start, tolerance)),
            Algorithm::CmaEs => Box::new(CmaEs::new(start, batch, tolerance, seed)),
        }
    }

    /// The points its first batch asks for over `n` parameters: Nelder–
    /// Mead's starting simplex, or CMA-ES's population.
    pub fn first_batch(self, n: usize, batch: Option<usize>) -> usize {
        match self {
            Algorithm::NelderMead => n + 1,
            Algorithm::CmaEs => population(n, batch),
        }
    }
}

/// CMA-ES's population: `batch`, by default 4 + 3 ln n; at least 2.
fn population(n: usize, batch: Option<usize>) -> usize {
    batch
        .unwrap_or(4 + (3.0 * (n as f64).ln()).floor() as usize)
        .max(2)
}

fn clamp(point: &mut [f64]) {
    for value in point {
        *value = value.clamp(0.0, 1.0);
    }
}

/// `point` folded into the box: reflected at 0 and 1, as a triangle wave,
/// so a simplex keeps its shape where the box cuts it.
fn fold(point: &[f64]) -> Vec<f64> {
    point
        .iter()
        .map(|t| {
            let t = t.rem_euclid(2.0);
            if t > 1.0 { 2.0 - t } else { t }
        })
        .collect()
}

fn distance(a: &[f64], b: &[f64]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f64>()
        .sqrt()
}

//--------------------------------------------------------------------------------------------------

/// Where the simplex is in its step.
enum Step {
    /// The first simplex, all at once.
    Start,
    /// Waiting for the reflection.
    Reflect,
    /// Reflected to `reflected`, which beat the best; trying further.
    Expand { reflected: (Vec<f64>, f64) },
    /// Contracting towards the reflection (`outside`) or the worst.
    Contract { reflected: Option<(Vec<f64>, f64)> },
    /// Every vertex but the best moved halfway to it.
    Shrink,
}

/// The Nelder–Mead simplex. It moves freely, and its points are folded
/// into the box to run.
pub struct NelderMead {
    /// Vertices with their costs, best first once started.
    simplex: Vec<(Vec<f64>, f64)>,
    start: Vec<f64>,
    step: Step,
    /// Points asked and not yet told, as the simplex has them.
    pending: Vec<Vec<f64>>,
    waiting: bool,
    tolerance: f64,
}

impl NelderMead {
    pub fn new(mut start: Vec<f64>, tolerance: f64) -> Self {
        clamp(&mut start);
        Self {
            simplex: Vec::new(),
            start,
            step: Step::Start,
            pending: Vec::new(),
            waiting: false,
            tolerance,
        }
    }

    fn sort(&mut self) {
        self.simplex.sort_by(|a, b| a.1.total_cmp(&b.1));
    }

    /// The centroid of every vertex but the worst.
    fn centroid(&self) -> Vec<f64> {
        let n = self.start.len();
        let mut centroid = vec![0.0; n];
        for (vertex, _) in &self.simplex[..n] {
            for (c, v) in centroid.iter_mut().zip(vertex) {
                *c += v / n as f64;
            }
        }
        centroid
    }

    /// `centroid + factor (centroid − worst)`.
    fn along(&self, factor: f64) -> Vec<f64> {
        let centroid = self.centroid();
        let worst = &self.simplex.last().unwrap().0;
        centroid
            .iter()
            .zip(worst)
            .map(|(c, w)| c + factor * (c - w))
            .collect()
    }

    fn replace_worst(&mut self, vertex: (Vec<f64>, f64)) {
        *self.simplex.last_mut().unwrap() = vertex;
        self.sort();
        self.step = Step::Reflect;
    }
}

impl Optimizer for NelderMead {
    fn ask(&mut self) -> Vec<Vec<f64>> {
        if self.waiting {
            return Vec::new();
        }
        self.waiting = true;
        let n = self.start.len();
        self.pending = match &self.step {
            Step::Start => {
                // The start and a step of 0.15 along each axis, inward.
                let mut batch = vec![self.start.clone()];
                for axis in 0..n {
                    let mut vertex = self.start.clone();
                    vertex[axis] += if vertex[axis] <= 0.85 { 0.15 } else { -0.15 };
                    batch.push(vertex);
                }
                batch
            }
            Step::Reflect => vec![self.along(1.0)],
            Step::Expand { .. } => vec![self.along(2.0)],
            Step::Contract { reflected } => {
                vec![self.along(if reflected.is_some() { 0.5 } else { -0.5 })]
            }
            Step::Shrink => {
                let best = self.simplex[0].0.clone();
                self.simplex[1..]
                    .iter()
                    .map(|(vertex, _)| {
                        vertex
                            .iter()
                            .zip(&best)
                            .map(|(v, b)| b + 0.5 * (v - b))
                            .collect()
                    })
                    .collect()
            }
        };
        self.pending.iter().map(|point| fold(point)).collect()
    }

    fn tell(&mut self, batch: Vec<(Vec<f64>, f64)>) {
        if !self.waiting || batch.is_empty() {
            return;
        }
        self.waiting = false;
        // A point run as proposed keeps the simplex's own coordinates; one
        // that replaced it is taken as it is.
        let pending = std::mem::take(&mut self.pending);
        let batch: Vec<(Vec<f64>, f64)> = batch
            .into_iter()
            .enumerate()
            .map(|(index, (point, cost))| match pending.get(index) {
                Some(own) if distance(&fold(own), &point) < 1e-12 => (own.clone(), cost),
                _ => (point, cost),
            })
            .collect();
        let step = std::mem::replace(&mut self.step, Step::Reflect);
        if let Step::Start = step {
            self.simplex = batch;
            self.sort();
            return;
        }
        if let Step::Shrink = step {
            for (vertex, told) in self.simplex[1..].iter_mut().zip(batch) {
                *vertex = told;
            }
            self.sort();
            return;
        }
        let (point, cost) = batch.into_iter().next().unwrap();
        let n = self.start.len();
        let best = self.simplex[0].1;
        let second_worst = self.simplex[n - 1].1;
        let worst = self.simplex[n].1;
        match step {
            Step::Reflect => {
                if cost < best {
                    self.step = Step::Expand {
                        reflected: (point, cost),
                    };
                } else if cost < second_worst {
                    self.replace_worst((point, cost));
                } else if cost < worst {
                    self.step = Step::Contract {
                        reflected: Some((point, cost)),
                    };
                } else {
                    self.step = Step::Contract { reflected: None };
                }
            }
            Step::Expand { reflected } => {
                let better = if cost < reflected.1 {
                    (point, cost)
                } else {
                    reflected
                };
                self.replace_worst(better);
            }
            Step::Contract { reflected } => {
                let bar = reflected.as_ref().map_or(worst, |r| r.1);
                if cost < bar {
                    self.replace_worst((point, cost));
                } else {
                    self.step = Step::Shrink;
                }
            }
            Step::Start | Step::Shrink => unreachable!(),
        }
    }

    fn observe(&mut self, point: &[f64], cost: f64) {
        // A better point than the worst takes its place between steps.
        if self.waiting || self.simplex.is_empty() || !matches!(self.step, Step::Reflect) {
            return;
        }
        if cost < self.simplex.last().unwrap().1 {
            let mut point = point.to_vec();
            clamp(&mut point);
            self.replace_worst((point, cost));
        }
    }

    fn converged(&self) -> bool {
        let Some((best, _)) = self.simplex.first() else {
            return false;
        };
        self.simplex
            .iter()
            .all(|(vertex, _)| distance(vertex, best) <= self.tolerance)
    }
}

//--------------------------------------------------------------------------------------------------

/// SplitMix64, for reproducible samples.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in (0, 1].
    fn uniform(&mut self) -> f64 {
        ((self.next() >> 11) as f64 + 1.0) / (1u64 << 53) as f64
    }

    /// Standard normal, by Box–Muller.
    fn normal(&mut self) -> f64 {
        let (u, v) = (self.uniform(), self.uniform());
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
    }
}

/// CMA-ES (Hansen's (μ/μ_w, λ) with rank-one and rank-μ updates). Points
/// outside the box are clamped into it, and the clamped point is what it
/// learns from, its step limited as for injected points, so that points a
/// person changed teach it too.
pub struct CmaEs {
    n: usize,
    lambda: usize,
    weights: Vec<f64>,
    mueff: f64,
    cc: f64,
    cs: f64,
    c1: f64,
    cmu: f64,
    damps: f64,
    chi_n: f64,
    mean: Vec<f64>,
    sigma: f64,
    /// Row-major n × n.
    c: Vec<f64>,
    /// Eigenvectors of `c` as columns, and the square roots of its
    /// eigenvalues.
    b: Vec<f64>,
    d: Vec<f64>,
    pc: Vec<f64>,
    ps: Vec<f64>,
    generation: usize,
    waiting: bool,
    tolerance: f64,
    random: Random,
}

impl CmaEs {
    pub fn new(mut start: Vec<f64>, batch: Option<usize>, tolerance: f64, seed: u64) -> Self {
        clamp(&mut start);
        let n = start.len().max(1);
        let nf = n as f64;
        let lambda = population(n, batch);
        let mu = lambda / 2;
        let raw: Vec<f64> = (0..mu)
            .map(|i| ((lambda as f64 + 1.0) / 2.0).ln() - ((i + 1) as f64).ln())
            .collect();
        let total: f64 = raw.iter().sum();
        let weights: Vec<f64> = raw.iter().map(|w| w / total).collect();
        let mueff = 1.0 / weights.iter().map(|w| w * w).sum::<f64>();
        let cc = (4.0 + mueff / nf) / (nf + 4.0 + 2.0 * mueff / nf);
        let cs = (mueff + 2.0) / (nf + mueff + 5.0);
        let c1 = 2.0 / ((nf + 1.3).powi(2) + mueff);
        let cmu = (1.0 - c1).min(2.0 * (mueff - 2.0 + 1.0 / mueff) / ((nf + 2.0).powi(2) + mueff));
        let damps = 1.0 + 2.0 * (((mueff - 1.0) / (nf + 1.0)).sqrt() - 1.0).max(0.0) + cs;
        let chi_n = nf.sqrt() * (1.0 - 1.0 / (4.0 * nf) + 1.0 / (21.0 * nf * nf));
        let identity: Vec<f64> = (0..n * n)
            .map(|i| if i % (n + 1) == 0 { 1.0 } else { 0.0 })
            .collect();
        Self {
            n,
            lambda,
            weights,
            mueff,
            cc,
            cs,
            c1,
            cmu,
            damps,
            chi_n,
            mean: start,
            sigma: 0.3,
            c: identity.clone(),
            b: identity,
            d: vec![1.0; n],
            pc: vec![0.0; n],
            ps: vec![0.0; n],
            generation: 0,
            waiting: false,
            tolerance,
            random: Random(seed),
        }
    }

    /// `B D z`.
    fn transform(&self, z: &[f64]) -> Vec<f64> {
        let n = self.n;
        (0..n)
            .map(|i| (0..n).map(|j| self.b[i * n + j] * self.d[j] * z[j]).sum())
            .collect()
    }

    /// `C^{-1/2} y = B D⁻¹ Bᵀ y`.
    fn whiten(&self, y: &[f64]) -> Vec<f64> {
        let n = self.n;
        let projected: Vec<f64> = (0..n)
            .map(|j| (0..n).map(|i| self.b[i * n + j] * y[i]).sum::<f64>() / self.d[j])
            .collect();
        (0..n)
            .map(|i| (0..n).map(|j| self.b[i * n + j] * projected[j]).sum())
            .collect()
    }
}

impl Optimizer for CmaEs {
    fn ask(&mut self) -> Vec<Vec<f64>> {
        if self.waiting {
            return Vec::new();
        }
        self.waiting = true;
        (0..self.lambda)
            .map(|_| {
                let z: Vec<f64> = (0..self.n).map(|_| self.random.normal()).collect();
                let y = self.transform(&z);
                let mut point: Vec<f64> = self
                    .mean
                    .iter()
                    .zip(&y)
                    .map(|(m, y)| m + self.sigma * y)
                    .collect();
                clamp(&mut point);
                point
            })
            .collect()
    }

    fn tell(&mut self, mut batch: Vec<(Vec<f64>, f64)>) {
        if !self.waiting || batch.is_empty() {
            return;
        }
        self.waiting = false;
        self.generation += 1;
        let n = self.n;
        batch.sort_by(|a, b| a.1.total_cmp(&b.1));
        // Steps from the mean, each no longer (in C's metric) than a
        // sample's usually is.
        let limit = (n as f64).sqrt() + 2.0 * n as f64 / (n as f64 + 2.0);
        let steps: Vec<Vec<f64>> = batch
            .iter()
            .take(self.weights.len())
            .map(|(point, _)| {
                let mut y: Vec<f64> = point
                    .iter()
                    .zip(&self.mean)
                    .map(|(x, m)| (x - m) / self.sigma)
                    .collect();
                let norm = self.whiten(&y).iter().map(|v| v * v).sum::<f64>().sqrt();
                if norm > limit {
                    for value in &mut y {
                        *value *= limit / norm;
                    }
                }
                y
            })
            .collect();
        let weights = &self.weights[..steps.len()];
        let total: f64 = weights.iter().sum();
        let mut step = vec![0.0; n];
        for (w, y) in weights.iter().zip(&steps) {
            for (s, v) in step.iter_mut().zip(y) {
                *s += w / total * v;
            }
        }
        for (m, s) in self.mean.iter_mut().zip(&step) {
            *m += self.sigma * s;
        }
        clamp(&mut self.mean);

        let white = self.whiten(&step);
        let cs = self.cs;
        let scale = (cs * (2.0 - cs) * self.mueff).sqrt();
        for (p, w) in self.ps.iter_mut().zip(&white) {
            *p = (1.0 - cs) * *p + scale * w;
        }
        let ps_norm = self.ps.iter().map(|p| p * p).sum::<f64>().sqrt();
        let hsig =
            ps_norm / (1.0 - (1.0 - cs).powi(2 * self.generation as i32)).sqrt() / self.chi_n
                < 1.4 + 2.0 / (n as f64 + 1.0);
        let hsig = if hsig { 1.0 } else { 0.0 };
        let cc = self.cc;
        let scale = hsig * (cc * (2.0 - cc) * self.mueff).sqrt();
        for (p, s) in self.pc.iter_mut().zip(&step) {
            *p = (1.0 - cc) * *p + scale * s;
        }
        let (c1, cmu) = (self.c1, self.cmu);
        let keep = 1.0 - c1 - cmu + (1.0 - hsig) * c1 * cc * (2.0 - cc);
        for i in 0..n {
            for j in 0..n {
                let rank_mu: f64 = weights
                    .iter()
                    .zip(&steps)
                    .map(|(w, y)| w / total * y[i] * y[j])
                    .sum();
                self.c[i * n + j] =
                    keep * self.c[i * n + j] + c1 * self.pc[i] * self.pc[j] + cmu * rank_mu;
            }
        }
        self.sigma *= ((cs / self.damps) * (ps_norm / self.chi_n - 1.0)).exp();
        self.sigma = self.sigma.min(1.0);
        let (vectors, values) = eigen(&self.c, n);
        self.b = vectors;
        self.d = values.iter().map(|v| v.max(1e-20).sqrt()).collect();
    }

    fn converged(&self) -> bool {
        let widest = self.d.iter().copied().fold(0.0, f64::max);
        self.generation > 0 && self.sigma * widest < self.tolerance
    }
}

/// The eigenvectors (columns, row-major) and eigenvalues of the symmetric
/// `n × n` matrix `a`, by cyclic Jacobi rotations.
fn eigen(a: &[f64], n: usize) -> (Vec<f64>, Vec<f64>) {
    let mut a = a.to_vec();
    // Kept symmetric against rounding.
    for i in 0..n {
        for j in 0..i {
            let mean = 0.5 * (a[i * n + j] + a[j * n + i]);
            a[i * n + j] = mean;
            a[j * n + i] = mean;
        }
    }
    let mut v: Vec<f64> = (0..n * n)
        .map(|i| if i % (n + 1) == 0 { 1.0 } else { 0.0 })
        .collect();
    for _ in 0..100 {
        let off: f64 = (0..n)
            .flat_map(|i| (0..n).filter(move |&j| j != i).map(move |j| (i, j)))
            .map(|(i, j)| a[i * n + j].powi(2))
            .sum();
        if off < 1e-30 {
            break;
        }
        for p in 0..n {
            for q in p + 1..n {
                let apq = a[p * n + q];
                if apq.abs() < 1e-300 {
                    continue;
                }
                let theta = (a[q * n + q] - a[p * n + p]) / (2.0 * apq);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let t = if theta == 0.0 { 1.0 } else { t };
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..n {
                    let (akp, akq) = (a[k * n + p], a[k * n + q]);
                    a[k * n + p] = c * akp - s * akq;
                    a[k * n + q] = s * akp + c * akq;
                }
                for k in 0..n {
                    let (apk, aqk) = (a[p * n + k], a[q * n + k]);
                    a[p * n + k] = c * apk - s * aqk;
                    a[q * n + k] = s * apk + c * aqk;
                }
                for k in 0..n {
                    let (vkp, vkq) = (v[k * n + p], v[k * n + q]);
                    v[k * n + p] = c * vkp - s * vkq;
                    v[k * n + q] = s * vkp + c * vkq;
                }
            }
        }
    }
    let values = (0..n).map(|i| a[i * n + i]).collect();
    (v, values)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `optimizer` on `cost` for at most `budget` points; the best
    /// point and cost found.
    fn run(
        optimizer: &mut dyn Optimizer,
        cost: impl Fn(&[f64]) -> f64,
        budget: usize,
    ) -> (Vec<f64>, f64, usize) {
        let mut best = (Vec::new(), f64::INFINITY);
        let mut used = 0;
        while used < budget && !optimizer.converged() {
            let batch = optimizer.ask();
            assert!(!batch.is_empty());
            let told: Vec<(Vec<f64>, f64)> = batch
                .into_iter()
                .map(|point| {
                    assert!(point.iter().all(|x| (0.0..=1.0).contains(x)), "{point:?}");
                    let value = cost(&point);
                    if value < best.1 {
                        best = (point.clone(), value);
                    }
                    (point, value)
                })
                .collect();
            used += told.len();
            assert!(optimizer.ask().is_empty(), "asks again before it is told");
            optimizer.tell(told);
        }
        (best.0, best.1, used)
    }

    /// A bowl with its bottom at (0.3, 0.7, …).
    fn bowl(point: &[f64]) -> f64 {
        point
            .iter()
            .enumerate()
            .map(|(i, x)| (x - if i % 2 == 0 { 0.3 } else { 0.7 }).powi(2) * (1 + i) as f64)
            .sum()
    }

    fn rosenbrock(point: &[f64]) -> f64 {
        // Its valley's bottom (1, 1) moved to (0.5, 0.5) of the box.
        let (x, y) = (4.0 * point[0] - 1.0, 4.0 * point[1] - 1.0);
        (1.0 - x).powi(2) + 100.0 * (y - x * x).powi(2)
    }

    #[test]
    fn nelder_mead_finds_a_bowls_bottom_and_rosenbrocks_valley() {
        let mut simplex = NelderMead::new(vec![0.9, 0.1], 1e-6);
        let (point, cost, _) = run(&mut simplex, bowl, 400);
        assert!(cost < 1e-9, "{cost} at {point:?}");
        assert!(simplex.converged());

        let mut simplex = NelderMead::new(vec![0.1, 0.9], 1e-7);
        let (point, cost, _) = run(&mut simplex, rosenbrock, 2000);
        assert!(cost < 1e-6, "{cost} at {point:?}");
    }

    #[test]
    fn nelder_mead_learns_from_points_it_did_not_propose() {
        let mut simplex = NelderMead::new(vec![0.9, 0.9], 1e-6);
        let first = simplex.ask();
        let told = first.into_iter().map(|p| {
            let cost = bowl(&p);
            (p, cost)
        });
        simplex.tell(told.collect());
        // A person moves the reflection right onto the bottom.
        let _ = simplex.ask();
        simplex.tell(vec![(vec![0.3, 0.7], 0.0)]);
        // An extra point better than the worst joins the simplex.
        simplex.observe(&[0.31, 0.69], bowl(&[0.31, 0.69]));
        let (_, cost, _) = run(&mut simplex, bowl, 200);
        assert!(cost < 1e-9);
        assert!(simplex.simplex[0].1 < 1e-9);
    }

    #[test]
    fn cma_es_finds_a_bowls_bottom_in_six_dimensions() {
        let mut cma = CmaEs::new(vec![0.9; 6], None, 1e-6, 7);
        let (point, cost, used) = run(&mut cma, bowl, 6000);
        assert!(cost < 1e-8, "{cost} at {point:?} after {used}");
        assert!(cma.converged());

        // It is reproducible with its seed, and its batch is as asked.
        let mut a = CmaEs::new(vec![0.5; 3], Some(10), 1e-6, 3);
        let mut b = CmaEs::new(vec![0.5; 3], Some(10), 1e-6, 3);
        let batch = a.ask();
        assert_eq!(batch.len(), 10);
        assert_eq!(batch, b.ask());
    }

    #[test]
    fn cma_es_survives_failed_points_and_rosenbrock() {
        // A quarter of the box fails.
        let failing = |p: &[f64]| {
            if p[0] > 0.75 && p[1] > 0.75 {
                f64::INFINITY
            } else {
                rosenbrock(p)
            }
        };
        let mut cma = CmaEs::new(vec![0.9, 0.9], Some(12), 1e-7, 11);
        let (point, cost, _) = run(&mut cma, failing, 8000);
        assert!(cost < 1e-6, "{cost} at {point:?}");
    }

    #[test]
    fn jacobi_finds_a_symmetric_matrixs_eigenvalues() {
        let a = [4.0, 1.0, 2.0, 1.0, 3.0, 0.0, 2.0, 0.0, 1.0];
        let (v, d) = eigen(&a, 3);
        for k in 0..3 {
            for i in 0..3 {
                let av: f64 = (0..3).map(|j| a[i * 3 + j] * v[j * 3 + k]).sum();
                assert!((av - d[k] * v[i * 3 + k]).abs() < 1e-10);
            }
        }
        assert!((d.iter().sum::<f64>() - 8.0).abs() < 1e-10);
    }
}

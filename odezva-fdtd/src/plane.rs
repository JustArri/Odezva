//! Plane waves' incident field: a 1D grid along the direction of travel,
//! stepped with the main grid, spaced so that its phase velocity matches
//! the main grid's along that direction.

/// The 1D grid a plane wave's incident field travels on.
#[derive(Debug, Clone)]
pub struct Aux {
    /// Spacing, m.
    delta: f64,
    /// Where its first node lies along the direction, m.
    origin: f64,
    e: Vec<f64>,
    h: Vec<f64>,
    ca: Vec<f64>,
    cb: Vec<f64>,
    da: Vec<f64>,
    db: Vec<f64>,
}

/// Cells of the auxiliary grid's absorbing end.
const AUX_PML: usize = 40;
/// Cells before the first point the box needs and after the last.
const AUX_MARGIN: f64 = 3.0;

impl Aux {
    /// The grid from `start` to `end` along the direction, m, in a medium
    /// of `eps` and `mu`, spaced `delta`.
    pub fn new(start: f64, end: f64, delta: f64, (eps, mu): (f64, f64), dt: f64) -> Self {
        let origin = start - AUX_MARGIN * delta;
        let inner = ((end - origin) / delta).ceil() as usize + AUX_MARGIN as usize;
        let cells = inner + AUX_PML;
        let eta = (mu / eps).sqrt();
        // A graded matched layer reflecting about 10⁻⁸ at normal incidence.
        let sigma_max = (1e8f64).ln() * 4.0 / (2.0 * eta * AUX_PML as f64 * delta);
        let sigma = |position: f64| {
            let depth = ((position - inner as f64) / AUX_PML as f64).clamp(0.0, 1.0);
            sigma_max * depth.powi(3)
        };
        let mut aux = Self {
            delta,
            origin,
            e: vec![0.0; cells + 1],
            h: vec![0.0; cells],
            ca: vec![0.0; cells + 1],
            cb: vec![0.0; cells + 1],
            da: vec![0.0; cells],
            db: vec![0.0; cells],
        };
        for m in 1..cells {
            let loss = sigma(m as f64) * dt / (2.0 * eps);
            aux.ca[m] = (1.0 - loss) / (1.0 + loss);
            aux.cb[m] = dt / eps / (1.0 + loss) / delta;
        }
        for m in 0..cells {
            let loss = sigma(m as f64 + 0.5) * dt / (2.0 * eps);
            aux.da[m] = (1.0 - loss) / (1.0 + loss);
            aux.db[m] = dt / mu / (1.0 + loss) / delta;
        }
        aux
    }

    /// How much earlier the first node sees the wave than `distance` along
    /// the direction does, s.
    pub fn lead(&self, distance: f64, speed: f64) -> f64 {
        (distance - self.origin) / speed
    }

    pub fn step_h(&mut self) {
        for m in 0..self.h.len() {
            self.h[m] = self.da[m] * self.h[m] - self.db[m] * (self.e[m + 1] - self.e[m]);
        }
    }

    /// E to the next step, its first node driven to `value`.
    pub fn step_e(&mut self, value: f64) {
        for m in 1..self.e.len() - 1 {
            self.e[m] = self.ca[m] * self.e[m] - self.cb[m] * (self.h[m] - self.h[m - 1]);
        }
        self.e[0] = value;
    }

    /// E (or H) at `distance` along the direction, linearly interpolated.
    pub fn value(&self, distance: f64, electric: bool) -> f64 {
        let values = if electric { &self.e } else { &self.h };
        match self.stencil(distance, electric) {
            Some((m, w)) => (1.0 - w) * values[m] + w * values[m + 1],
            None => 0.0,
        }
    }

    /// Where [`Aux::value`] interpolates: E's (or H's) m and m + 1, the
    /// second weighing w; none past the grid's end, where the wave is 0.
    pub fn stencil(&self, distance: f64, electric: bool) -> Option<(usize, f64)> {
        let (count, offset) = if electric {
            (self.e.len(), 0.0)
        } else {
            (self.h.len(), 0.5)
        };
        let s = (distance - self.origin) / self.delta - offset;
        if s <= 0.0 {
            return Some((0, 0.0));
        }
        let m = s.floor() as usize;
        (m + 1 < count).then_some((m, s - m as f64))
    }

    /// E's and H's values now.
    pub fn values(&self) -> (&[f64], &[f64]) {
        (&self.e, &self.h)
    }

    /// The updates' coefficients: E ← ca·E − cb·(H − H₋₁) at nodes 1 to the
    /// last but one, H ← da·H − db·(E₊₁ − E) at every cell.
    pub fn coefficients(&self) -> [&[f64]; 4] {
        [&self.ca, &self.cb, &self.da, &self.db]
    }
}

/// The auxiliary grid's spacing that gives it the main grid's phase
/// velocity along the unit `direction` at `frequency`, with cells `cells`
/// along x, y and z and step `dt` in a medium of speed `speed`; never below
/// `speed · dt`, where the 1D grid would turn unstable. An axis the
/// direction has no part along adds nothing, whatever its cell.
pub fn matched_spacing(
    direction: [f64; 3],
    cells: [f64; 3],
    dt: f64,
    speed: f64,
    frequency: f64,
) -> f64 {
    let omega = 2.0 * std::f64::consts::PI * frequency;
    let target = (omega * dt / 2.0).sin() / (speed * dt);
    let floor = speed * dt;
    let main = (0..3)
        .max_by(|&a, &b| direction[a].abs().total_cmp(&direction[b].abs()))
        .expect("three axes");
    let fallback = cells[main].max(floor);
    let grid = |k: f64| {
        (0..3)
            .map(|axis| {
                let term = (k * direction[axis] * cells[axis] / 2.0).sin() / cells[axis];
                term * term
            })
            .sum::<f64>()
            - target * target
    };
    let k0 = omega / speed;
    let (mut low, mut high) = (0.5 * k0, 3.0 * k0);
    if !(grid(low) < 0.0 && grid(high) > 0.0) {
        return fallback;
    }
    for _ in 0..200 {
        let middle = (low + high) / 2.0;
        if grid(middle) < 0.0 {
            low = middle;
        } else {
            high = middle;
        }
    }
    let k = (low + high) / 2.0;
    // sin(kΔ/2)/Δ falls from k/2 as Δ grows, to 0 at Δ = 2π/k.
    let one_d = |delta: f64| (k * delta / 2.0).sin() / delta - target;
    let (mut low, mut high) = (1e-9 / k, std::f64::consts::PI / k);
    if !(one_d(low) > 0.0 && one_d(high) < 0.0) {
        return fallback;
    }
    for _ in 0..200 {
        let middle = (low + high) / 2.0;
        if one_d(middle) > 0.0 {
            low = middle;
        } else {
            high = middle;
        }
    }
    ((low + high) / 2.0).max(floor)
}

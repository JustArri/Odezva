//! Bloch-periodic plane waves: the 1D grid along the normal axis that
//! feeds a wave crossing periodic faces at an angle.
//!
//! The field is e^{−jk_t·t} times a periodic one, k_t along the periodic
//! faces. In axes (u, v, n), u along k_t and n the normal, nothing varies
//! along v, and with E_t = e e^{−jk_t t} the field along n is j e^{−jk_t t}
//! times a real third field:
//!
//! - TE (E along v): ε ∂e/∂t = ∂h/∂n − k̃ g, μ ∂h/∂t = ∂e/∂n,
//!   μ ∂g/∂t = k̃ e; h is H_u, g is H_n;
//! - TM (E along u): ε ∂e/∂t = −∂h/∂n, μ ∂h/∂t = −∂e/∂n + k̃ f,
//!   ε ∂f/∂t = −k̃ h; h is H_v, f is E_n;
//!
//! with k̃ the grid's own transverse wavenumber, so that the feed keeps in
//! step with the grid at every frequency.

/// Cells of the feed's absorbing end.
const PML: usize = 60;

/// A 1D system of the feed: `e` on nodes at E's time, `h` on cells at H's
/// time, and the coupled third field (g on nodes at H's time in TE, f on
/// cells at E's time in TM). The field the third one drives is split in
/// the absorbing end (Berenger): only the part the normal derivative
/// drives is damped, so the end is matched at every angle.
#[derive(Debug, Clone)]
struct System {
    e: Vec<f64>,
    h: Vec<f64>,
    third: Vec<f64>,
    /// The part of e (TE) or h (TM) the third field drives.
    split: Vec<f64>,
    /// The share of the drive it carries in e.
    share: f64,
}

/// What the feed holds, read by [`Feed::value`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// TE's E_v, H_u and H_n (g).
    TeE,
    TeH,
    TeThird,
    /// TM's E_u, H_v and E_n (f).
    TmE,
    TmH,
    TmThird,
}

/// A Bloch run's plane wave: its 1D grid along the normal axis.
#[derive(Debug, Clone)]
pub struct Feed {
    /// The face the wave enters by, m along the normal, and the grid's
    /// direction from it: 1 into growing n, −1 into falling.
    face: f64,
    side: f64,
    delta: f64,
    /// The grid's transverse wavenumber, rad/m.
    k_grid: f64,
    te: Option<System>,
    tm: Option<System>,
    /// Per node and per cell: the damped part's loss factor and its
    /// coefficient over ε (E) and μ (H).
    node_a: Vec<f64>,
    node_b: Vec<f64>,
    cell_a: Vec<f64>,
    cell_b: Vec<f64>,
    e_step: f64,
    h_step: f64,
}

impl Feed {
    /// From the face at `face` (m along the normal) into the side `side`
    /// (1 or −1), to `depth` past it, spaced `delta`; `k_grid` the grid's
    /// transverse wavenumber; the shares of the drive E_t takes in TE (E
    /// along v) and in TM (E along u).
    pub fn new(
        (face, side): (f64, f64),
        depth: f64,
        delta: f64,
        k_grid: f64,
        shares: (f64, f64),
        (eps, mu): (f64, f64),
        dt: f64,
    ) -> Self {
        let inner = (depth / delta).ceil() as usize + 3;
        let cells = inner + PML;
        let eta = (mu / eps).sqrt();
        let sigma_max = (1e10f64).ln() * 4.0 / (2.0 * eta * PML as f64 * delta);
        let loss = |position: f64| {
            let depth = ((position - inner as f64) / PML as f64).clamp(0.0, 1.0);
            sigma_max * depth.powi(3) * dt / (2.0 * eps)
        };
        let factor = |loss: f64| ((1.0 - loss) / (1.0 + loss), 1.0 / (1.0 + loss));
        let (mut node_a, mut node_b) = (vec![0.0; cells + 1], vec![0.0; cells + 1]);
        for m in 0..=cells {
            let (a, b) = factor(loss(m as f64));
            node_a[m] = a;
            node_b[m] = b * dt / eps;
        }
        let (mut cell_a, mut cell_b) = (vec![0.0; cells], vec![0.0; cells]);
        for m in 0..cells {
            let (a, b) = factor(loss(m as f64 + 0.5));
            cell_a[m] = a;
            cell_b[m] = b * dt / mu;
        }
        let system = |share: f64, third: usize, split: usize| {
            (share != 0.0).then(|| System {
                e: vec![0.0; cells + 1],
                h: vec![0.0; cells],
                third: vec![0.0; third],
                split: vec![0.0; split],
                share,
            })
        };
        Self {
            face,
            side,
            delta,
            k_grid,
            te: system(shares.0, cells + 1, cells + 1),
            tm: system(shares.1, cells, cells),
            node_a,
            node_b,
            cell_a,
            cell_b,
            e_step: dt / eps,
            h_step: dt / mu,
        }
    }

    /// The grid's direction from its face: 1 into growing n, −1 into
    /// falling, which mirrors h and the fields along n.
    pub fn side(&self) -> f64 {
        self.side
    }

    /// The fields at H's time to the next half step.
    pub fn step_h(&mut self) {
        let (k, inverse) = (self.k_grid, 1.0 / self.delta);
        let cells = self.cell_a.len();
        if let Some(te) = &mut self.te {
            for m in 0..cells {
                te.h[m] =
                    self.cell_a[m] * te.h[m] + self.cell_b[m] * (te.e[m + 1] - te.e[m]) * inverse;
            }
            for m in 0..te.third.len() {
                te.third[m] += self.h_step * k * te.e[m];
            }
        }
        if let Some(tm) = &mut self.tm {
            // h = its damped part, driven by the normal derivative, plus
            // the part f drives.
            for m in 0..cells {
                let driven = tm.split[m];
                let damped = tm.h[m] - driven;
                let damped =
                    self.cell_a[m] * damped - self.cell_b[m] * (tm.e[m + 1] - tm.e[m]) * inverse;
                tm.split[m] = driven + self.h_step * k * tm.third[m];
                tm.h[m] = damped + tm.split[m];
            }
            // A magnetic wall at the end: an h uniform along the grid, the
            // wave at its cutoff, would otherwise ring there for ever.
            tm.h[cells - 1] = 0.0;
            tm.split[cells - 1] = 0.0;
        }
    }

    /// The fields at E's time to the next step, the first node driven to
    /// `value`.
    pub fn step_e(&mut self, value: f64) {
        let (k, inverse) = (self.k_grid, 1.0 / self.delta);
        let cells = self.cell_a.len();
        if let Some(te) = &mut self.te {
            for m in 1..cells {
                let driven = te.split[m];
                let damped = te.e[m] - driven;
                let damped =
                    self.node_a[m] * damped + self.node_b[m] * (te.h[m] - te.h[m - 1]) * inverse;
                te.split[m] = driven - self.e_step * k * te.third[m];
                te.e[m] = damped + te.split[m];
            }
            te.e[0] = te.share * value;
        }
        if let Some(tm) = &mut self.tm {
            for m in 1..cells {
                tm.e[m] =
                    self.node_a[m] * tm.e[m] - self.node_b[m] * (tm.h[m] - tm.h[m - 1]) * inverse;
            }
            for m in 0..cells {
                tm.third[m] -= self.e_step * k * tm.h[m];
            }
            tm.e[0] = tm.share * value;
        }
    }

    /// `field` at `n`, m along the normal, as the 1D grid holds it:
    /// interpolated between its points, its first one before the face and
    /// 0 past its end; 0 for a system the wave does not drive.
    pub fn value(&self, field: Field, n: f64) -> f64 {
        let (system, values, on_cells) = match field {
            Field::TeE => (&self.te, 0, false),
            Field::TeH => (&self.te, 1, true),
            Field::TeThird => (&self.te, 2, false),
            Field::TmE => (&self.tm, 0, false),
            Field::TmH => (&self.tm, 1, true),
            Field::TmThird => (&self.tm, 2, true),
        };
        let Some(system) = system else {
            return 0.0;
        };
        let values = [&system.e, &system.h, &system.third][values];
        let s = self.side * (n - self.face) / self.delta;
        let s = if on_cells { s - 0.5 } else { s };
        if s <= 0.0 {
            return values[0];
        }
        let m = s.floor() as usize;
        if m + 1 >= values.len() {
            return 0.0;
        }
        let w = s - m as f64;
        (1.0 - w) * values[m] + w * values[m + 1]
    }
}

//! Bloch-periodic runs: a fixed wavenumber along the periodic axes.
//!
//! The field is complex, e^{−jk·r} times a periodic one. Two real field
//! sets step its real and imaginary parts with the same coefficients; they
//! meet only where a periodic axis wraps, where the far side's value comes
//! back turned by the phase across the period.
//!
//! A plane wave enters through the open faces from a 1D grid along the
//! normal axis that carries the transverse wavenumber as a coupling term,
//! so it keeps in step with the 2D grid at every frequency: its angle is
//! arcsin(k_t / k) and changes over the band. With E_t = e e^{−jk_t t},
//! the transverse H (TE_y) or the normal E (TM_y) is j e^{−jk_t t} times a
//! real third field:
//!
//! - TE_y: ε ∂e/∂t = ∂h/∂n − k̃ g, μ ∂h/∂t = ∂e/∂n, μ ∂g/∂t = k̃ e;
//! - TM_y: ε ∂e/∂t = −∂h/∂n, μ ∂h/∂t = −∂e/∂n + k̃ f, ε ∂f/∂t = −k̃ h,
//!
//! with k̃ = (2/Δ) sin(k_t Δ/2) on the transverse cells Δ, the 2D grid's
//! own wavenumber for that phase per cell.

use super::{
    fields::Fields,
    source::{Part, Source, Tap},
    space::{Component, Space},
};

/// How each periodic axis wraps: e^{−jφ} as (cos φ, sin φ), φ the phase
/// across its period; `None` for an axis that does not wrap.
#[derive(Debug, Clone, Copy)]
pub(super) struct Bloch {
    turns: [Option<(f64, f64)>; 2],
}

impl Bloch {
    /// For wavenumbers `k` (x, z), rad/m, along the periodic axes.
    pub fn new(space: &Space, k: [f64; 2]) -> Self {
        let turn = |line: &super::grid::Line, k: f64| {
            line.periodic().then(|| {
                let phase = k * (line.nodes[line.last] - line.nodes[line.first]);
                (phase.cos(), phase.sin())
            })
        };
        Self {
            turns: [turn(&space.x, k[0]), turn(&space.z, k[1])],
        }
    }

    /// Ghost cells of periodic axes take the wrapped H before E steps.
    pub fn wrap_h(&self, space: &Space, re: &mut Fields, im: &mut Fields) {
        let (nx, nz) = (space.x.len(), space.z.len());
        let layout = space.layout;
        if let Some(turn) = self.turns[0] {
            for component in [Component::Hz, Component::Hy] {
                for q in 0..layout.sz {
                    // The left ghost is the last cell a period back, the
                    // right one the first cell a period on.
                    copy(
                        re,
                        im,
                        component,
                        layout.at(nx - 1, q),
                        layout.at(0, q),
                        turn,
                        -1.0,
                    );
                    copy(
                        re,
                        im,
                        component,
                        layout.at(1, q),
                        layout.at(nx, q),
                        turn,
                        1.0,
                    );
                }
            }
        }
        if let Some(turn) = self.turns[1] {
            for component in [Component::Hx, Component::Hy] {
                for p in 0..layout.sx {
                    copy(
                        re,
                        im,
                        component,
                        layout.at(p, nz - 1),
                        layout.at(p, 0),
                        turn,
                        -1.0,
                    );
                    copy(
                        re,
                        im,
                        component,
                        layout.at(p, 1),
                        layout.at(p, nz),
                        turn,
                        1.0,
                    );
                }
            }
        }
    }

    /// The last node of a periodic axis is the first a period on.
    pub fn wrap_e(&self, space: &Space, re: &mut Fields, im: &mut Fields) {
        let (nx, nz) = (space.x.len(), space.z.len());
        let layout = space.layout;
        if let Some(turn) = self.turns[0] {
            for component in [Component::Ey, Component::Ez] {
                for q in 0..layout.sz {
                    copy(
                        re,
                        im,
                        component,
                        layout.at(1, q),
                        layout.at(nx, q),
                        turn,
                        1.0,
                    );
                }
            }
        }
        if let Some(turn) = self.turns[1] {
            for component in [Component::Ey, Component::Ex] {
                for p in 0..layout.sx {
                    copy(
                        re,
                        im,
                        component,
                        layout.at(p, 1),
                        layout.at(p, nz),
                        turn,
                        1.0,
                    );
                }
            }
        }
    }
}

/// `to` takes `from` times e^{−jφ} (`ahead` 1, a period on) or e^{jφ}
/// (`ahead` −1, a period back).
fn copy(
    re: &mut Fields,
    im: &mut Fields,
    component: Component,
    from: usize,
    to: usize,
    (cos, sin): (f64, f64),
    ahead: f64,
) {
    if re.component(component).is_empty() {
        return;
    }
    let (a, b) = (re.component(component)[from], im.component(component)[from]);
    let sin = ahead * sin;
    re.component_mut(component)[to] = a * cos + b * sin;
    im.component_mut(component)[to] = b * cos - a * sin;
}

/// Cells of the feed's absorbing end.
const FEED_PML: usize = 60;

/// A 1D system of the feed: `e` on nodes at E's time, `h` on cells at H's
/// time, and the coupled third field (g on nodes at H's time in TE_y, f on
/// cells at E's time in TM_y). The field the third one drives is split in
/// the absorbing end (Berenger): only the part the normal derivative
/// drives is damped, so the end is matched at every angle.
#[derive(Debug, Clone)]
struct System {
    e: Vec<f64>,
    h: Vec<f64>,
    third: Vec<f64>,
    /// The part of e (TE_y) or h (TM_y) the third field drives.
    split: Vec<f64>,
    /// The share of the drive it carries in e.
    share: f64,
}

/// A Bloch run's plane wave: its 1D grid along the normal axis.
#[derive(Debug, Clone)]
pub(super) struct Feed {
    /// The normal axis, 0 for x and 1 for z; the other is periodic.
    normal: usize,
    /// The face the wave enters by, on the normal axis, m, and the grid's
    /// direction from it: 1 into growing n, −1 into falling.
    face: f64,
    side: f64,
    delta: f64,
    /// The transverse wavenumber and the grid's own, rad/m.
    k: f64,
    k_grid: f64,
    te: Option<System>,
    tm: Option<System>,
    /// Per node and per cell: the damped part's loss factor and its
    /// coefficient over ε (E) and μ (H); the undamped coefficient.
    node_a: Vec<f64>,
    node_b: Vec<f64>,
    cell_a: Vec<f64>,
    cell_b: Vec<f64>,
    e_step: f64,
    h_step: f64,
    /// Its amplitude and drive factor, V/m per unit of signal.
    pub scale: f64,
}

impl Feed {
    /// From the face at `face` (m on the `normal` axis) into the side
    /// `side`, to `depth` past it, spaced `delta`; `k` along the periodic
    /// axis on cells of `cell` on average; the shares of the drive E_t
    /// takes in TE_y (E_y) and TM_y (E along the periodic axis).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        normal: usize,
        (face, side): (f64, f64),
        depth: f64,
        delta: f64,
        (k, cell): (f64, f64),
        shares: (f64, f64),
        (eps, mu): (f64, f64),
        dt: f64,
        scale: f64,
    ) -> Self {
        let inner = (depth / delta).ceil() as usize + 3;
        let cells = inner + FEED_PML;
        let eta = (mu / eps).sqrt();
        let sigma_max = (1e10f64).ln() * 4.0 / (2.0 * eta * FEED_PML as f64 * delta);
        let loss = |position: f64| {
            let depth = ((position - inner as f64) / FEED_PML as f64).clamp(0.0, 1.0);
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
            normal,
            face,
            side,
            delta,
            k,
            k_grid: 2.0 / cell * (k * cell / 2.0).sin(),
            te: system(shares.0, cells + 1, cells + 1),
            tm: system(shares.1, cells, cells),
            node_a,
            node_b,
            cell_a,
            cell_b,
            e_step: dt / eps,
            h_step: dt / mu,
            scale,
        }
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

    /// The real factor of `component` and the field it reads: (system,
    /// which field, sign, whether it is j times it). Fields: 0 e, 1 h, 2
    /// the third.
    fn reads(&self, component: Component) -> Option<(&System, usize, f64, bool)> {
        use Component::*;
        // Mirrored grids flip h, and f with it.
        let flip = self.side;
        let x_periodic = self.normal == 1;
        let (system, field, sign, imaginary) = match (component, x_periodic) {
            (Ey, _) => (self.te.as_ref()?, 0, 1.0, false),
            (Hx, true) => (self.te.as_ref()?, 1, flip, false),
            (Hz, true) => (self.te.as_ref()?, 2, 1.0, true),
            (Hz, false) => (self.te.as_ref()?, 1, -flip, false),
            (Hx, false) => (self.te.as_ref()?, 2, -1.0, true),
            (Ex, true) => (self.tm.as_ref()?, 0, 1.0, false),
            (Hy, _) => (self.tm.as_ref()?, 1, flip, false),
            (Ez, true) => (self.tm.as_ref()?, 2, flip, true),
            (Ez, false) => (self.tm.as_ref()?, 0, -1.0, false),
            (Ex, false) => (self.tm.as_ref()?, 2, -flip, true),
        };
        Some((system, field, sign, imaginary))
    }
}

impl Source for Feed {
    fn at(&self, tap: Tap, part: Part) -> f64 {
        let Some((system, field, sign, imaginary)) = self.reads(tap.component) else {
            return 0.0;
        };
        let (n, t) = if self.normal == 1 {
            (tap.z, tap.x)
        } else {
            (tap.x, tap.z)
        };
        let s = self.side * (n - self.face) / self.delta;
        // TE_y's g sits on nodes, TM_y's f on cells.
        let on_cells = field == 1 || (field == 2 && system.third.len() < system.e.len());
        let values = [&system.e, &system.h, &system.third][field];
        let s = if on_cells { s - 0.5 } else { s };
        let value = if s <= 0.0 {
            values[0]
        } else {
            let m = s.floor() as usize;
            if m + 1 >= values.len() {
                return 0.0;
            }
            let w = s - m as f64;
            (1.0 - w) * values[m] + w * values[m + 1]
        };
        // value e^{−jkt}, or j value e^{−jkt}.
        let (cos, sin) = ((self.k * t).cos(), (self.k * t).sin());
        let (re, im) = if imaginary { (sin, cos) } else { (cos, -sin) };
        self.scale
            * sign
            * value
            * match part {
                Part::Real => re,
                Part::Imaginary => im,
            }
    }
}

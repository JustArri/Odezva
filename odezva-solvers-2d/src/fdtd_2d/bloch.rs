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
use odezva_fdtd::bloch::{self, Field};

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

/// A Bloch run's plane wave: the shared 1D grid along the normal axis,
/// x or z, the other periodic.
#[derive(Debug, Clone)]
pub(super) struct Feed {
    /// The normal axis, 0 for x and 1 for z.
    normal: usize,
    /// The wavenumber along the periodic axis, rad/m.
    k: f64,
    feed: bloch::Feed,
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
        medium: (f64, f64),
        dt: f64,
        scale: f64,
    ) -> Self {
        let k_grid = 2.0 / cell * (k * cell / 2.0).sin();
        Self {
            normal,
            k,
            feed: bloch::Feed::new((face, side), depth, delta, k_grid, shares, medium, dt),
            scale,
        }
    }

    pub fn step_h(&mut self) {
        self.feed.step_h();
    }

    pub fn step_e(&mut self, value: f64) {
        self.feed.step_e(value);
    }

    /// What `component` reads of the feed: the field, its real factor and
    /// whether it is j times it. In axes (u, v, n), u is the periodic
    /// axis and v is y.
    fn reads(&self, component: Component) -> (Field, f64, bool) {
        use Component::*;
        // Mirrored grids flip h, and f with it.
        let flip = self.feed.side();
        match (component, self.normal == 1) {
            (Ey, _) => (Field::TeE, 1.0, false),
            (Hx, true) => (Field::TeH, flip, false),
            (Hz, true) => (Field::TeThird, 1.0, true),
            (Hz, false) => (Field::TeH, -flip, false),
            (Hx, false) => (Field::TeThird, -1.0, true),
            (Ex, true) => (Field::TmE, 1.0, false),
            (Hy, _) => (Field::TmH, flip, false),
            (Ez, true) => (Field::TmThird, flip, true),
            (Ez, false) => (Field::TmE, -1.0, false),
            (Ex, false) => (Field::TmThird, -flip, true),
        }
    }
}

impl Source for Feed {
    fn at(&self, tap: Tap, part: Part) -> f64 {
        let (field, sign, imaginary) = self.reads(tap.component);
        let (n, t) = if self.normal == 1 {
            (tap.z, tap.x)
        } else {
            (tap.x, tap.z)
        };
        let value = self.feed.value(field, n);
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

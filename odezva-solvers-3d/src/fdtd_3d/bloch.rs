//! Bloch-periodic runs: a fixed wavenumber along the periodic axes.
//!
//! The field is complex, e^{−jk_t·r} times a periodic one. Two real field
//! sets step its real and imaginary parts with the same coefficients; they
//! meet only where a periodic axis wraps, where the far side's value comes
//! back turned by the phase across the period.
//!
//! A plane wave enters through the one open axis' faces from the shared
//! 1D grid along that normal ([`odezva_fdtd::bloch`]). In axes (u, v, n),
//! u along the grid's own transverse wavenumber and v = n × u, nothing
//! varies along v, so the wave splits into TE (E along v) and TM (E along
//! u) as in 2D, and each 3D component is its share of u, v or n.

use super::{
    fields::Fields,
    space::{Component, Lattice, Space, plane_indices},
};
use odezva_fdtd::bloch::{Feed, Field};

/// Which part of the complex field a field set holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Part {
    #[default]
    Real,
    Imaginary,
}

/// How each periodic axis wraps: e^{−jφ} as (cos φ, sin φ), φ the phase
/// across its period; `None` for an axis that does not wrap.
#[derive(Debug, Clone, Copy)]
pub(super) struct Bloch {
    turns: [Option<(f64, f64)>; 3],
}

impl Bloch {
    /// For wavenumbers `k` (x, y, z), rad/m, along the periodic axes.
    pub fn new(space: &Space, k: [f64; 3]) -> Self {
        Self {
            turns: std::array::from_fn(|axis| {
                let line = &space.lines[axis];
                line.periodic().then(|| {
                    let phase = k[axis] * (line.nodes[line.last] - line.nodes[line.first]);
                    (phase.cos(), phase.sin())
                })
            }),
        }
    }

    /// Each axis' turn, (cos φ, sin φ), `None` where it does not wrap.
    pub fn turns(&self) -> [Option<(f64, f64)>; 3] {
        self.turns
    }

    /// H's ghost cells on periodic axes, the last cell a period back, as
    /// the update left them in both sets.
    pub fn wrap_h(&self, space: &Space, re: &mut Fields, im: &mut Fields) {
        for component in Component::H {
            for (axis, along) in component.lattice().into_iter().enumerate() {
                if along != Lattice::Cell {
                    continue;
                }
                if let Some(turn) = self.turns[axis] {
                    let n = space.lines[axis].len();
                    copy(space, re, im, component, axis, (n - 1, 0), turn, -1.0);
                }
            }
        }
    }

    /// E's last node on periodic axes, the first a period on.
    pub fn wrap_e(&self, space: &Space, re: &mut Fields, im: &mut Fields) {
        for component in Component::E {
            for (axis, along) in component.lattice().into_iter().enumerate() {
                if along != Lattice::Node {
                    continue;
                }
                if let Some(turn) = self.turns[axis] {
                    let n = space.lines[axis].len();
                    copy(space, re, im, component, axis, (1, n), turn, 1.0);
                }
            }
        }
    }
}

/// Plane `to` of `component` normal to `axis` takes plane `from` times
/// e^{−jφ} (`ahead` 1, a period on) or e^{jφ} (`ahead` −1, a period back).
#[allow(clippy::too_many_arguments)]
fn copy(
    space: &Space,
    re: &mut Fields,
    im: &mut Fields,
    component: Component,
    axis: usize,
    (from, to): (usize, usize),
    (cos, sin): (f64, f64),
    ahead: f64,
) {
    let layout = space.layout;
    let stride = layout.strides()[axis];
    let base = component.index() * layout.size();
    let sin = ahead * sin;
    for target in plane_indices(&layout, axis, to) {
        let source = target - to * stride + from * stride;
        let (a, b) = (re.get(base + source), im.get(base + source));
        re.set(base + target, a * cos + b * sin);
        im.set(base + target, b * cos - a * sin);
    }
}

/// A Bloch run's plane wave: the shared 1D grid along the normal axis and
/// the axes it maps to.
#[derive(Debug, Clone)]
pub(super) struct BlochWave {
    pub feed: Feed,
    normal: usize,
    /// The wavenumber along the periodic axes, rad/m, 0 along the normal.
    k: [f64; 3],
    /// The unit vectors u and v.
    u: [f64; 3],
    v: [f64; 3],
    /// Its amplitude and drive factor, V/m per unit of signal.
    pub scale: f64,
}

impl BlochWave {
    /// For a wave of unit E `e` and direction `direction`, with `k` along
    /// the periodic axes, entering through the open `normal` axis' face.
    pub fn new(
        space: &Space,
        normal: usize,
        (direction, e): ([f64; 3], [f64; 3]),
        k: [f64; 3],
        medium: (f64, f64),
        scale: f64,
    ) -> Self {
        // The grid's own transverse wavenumber, on each axis' mean cell.
        let k_grid: [f64; 3] = std::array::from_fn(|axis| {
            let line = &space.lines[axis];
            if axis == normal || k[axis] == 0.0 {
                return 0.0;
            }
            let cell =
                (line.nodes[line.last] - line.nodes[line.first]) / (line.last - line.first) as f64;
            2.0 / cell * (k[axis] * cell / 2.0).sin()
        });
        let size = k_grid.iter().map(|k| k * k).sum::<f64>().sqrt();
        let u = k_grid.map(|k| k / size);
        let mut n = [0.0; 3];
        n[normal] = 1.0;
        let v = [
            n[1] * u[2] - n[2] * u[1],
            n[2] * u[0] - n[0] * u[2],
            n[0] * u[1] - n[1] * u[0],
        ];
        let dot = |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| a[i] * b[i]).sum::<f64>();
        let line = &space.lines[normal];
        let (face, side, delta) = if direction[normal] > 0.0 {
            (line.nodes[line.first], 1.0, line.h[line.first])
        } else {
            (line.nodes[line.last], -1.0, line.h[line.last - 1])
        };
        let depth = line.nodes[line.last] - line.nodes[line.first];
        Self {
            feed: Feed::new(
                (face, side),
                depth,
                delta,
                size,
                (dot(e, v), dot(e, u)),
                medium,
                space.dt,
            ),
            normal,
            k,
            u,
            v,
            scale,
        }
    }

    /// Component `component`'s incident value at `at`, of part `part`.
    pub fn at(&self, component: Component, at: [f64; 3], part: Part) -> f64 {
        self.terms(component, at, part)
            .map(|(field, n, weight)| weight * self.feed.value(field, n))
            .sum()
    }

    /// What [`BlochWave::at`] sums: the feed's fields at points along the
    /// normal, each with its weight, so that a GPU can take the feed's
    /// values alone per step.
    pub fn terms(
        &self,
        component: Component,
        at: [f64; 3],
        part: Part,
    ) -> impl Iterator<Item = (Field, f64, f64)> {
        let axis = component.axis();
        let flip = self.feed.side();
        let n = at[self.normal];
        // The real field along u, v or n, and whether it is j times it.
        let (list, imaginary) = match (component.electric(), axis == self.normal) {
            (true, true) => ([(Field::TmThird, flip), (Field::TmThird, 0.0)], true),
            (false, true) => ([(Field::TeThird, 1.0), (Field::TeThird, 0.0)], true),
            (true, false) => (
                [(Field::TmE, self.u[axis]), (Field::TeE, self.v[axis])],
                false,
            ),
            (false, false) => (
                [
                    (Field::TeH, flip * self.u[axis]),
                    (Field::TmH, flip * self.v[axis]),
                ],
                false,
            ),
        };
        // value e^{−jk·t}, or j value e^{−jk·t}.
        let phase: f64 = (0..3).map(|a| self.k[a] * at[a]).sum();
        let (cos, sin) = (phase.cos(), phase.sin());
        let (re, im) = if imaginary { (sin, cos) } else { (cos, -sin) };
        let factor = self.scale
            * match part {
                Part::Real => re,
                Part::Imaginary => im,
            };
        list.into_iter()
            .filter(|&(_, weight)| weight != 0.0)
            .map(move |(field, weight)| (field, n, weight * factor))
    }
}

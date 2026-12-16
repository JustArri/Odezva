//! The general update, for nodes and cells whose material varies or is
//! dispersive.
//!
//! It advances the flux (D at nodes, B at cells) and recovers the field
//! from it, so D and B stay continuous when a material changes in time:
//!
//! ```text
//! D* = D + dt curl H
//! E⁺ (ε₀ε_r + Σβ + dt σ/2) = D* − dt σ/2 E − Σ_Debye (α P + β E) − Σ_other P⁺
//! D⁺ = D* − dt σ/2 (E⁺ + E)
//! ```
//!
//! Debye terms use the trapezoid rule (`P⁺ = α P + β (E⁺ + E)`), Lorentz
//! and Drude terms the central difference with the old field. The magnetic
//! side is the same with B, H, μ and magnetization.
//!
//! A term whose values vary takes new coefficients with the conductivity,
//! half a step from the field: its polarization and that polarization's
//! rate of change carry over, so it follows its equation of motion with the
//! values of the moment.

use super::{
    grid::{End, Grid},
    medium::{EPS_0, MU_0, Materials, Property, Term},
};
use crate::{
    expressions::runtime::ExpressionRuntime,
    jobs::{results::Complex, solver::SolverInput},
};

/// A value may fall to this fraction of its sampled minimum before the time
/// step is unstable for it (0.95², from the Courant factor).
const STABLE_FRACTION: f64 = 0.9025;

struct Debye {
    term: Term<Property>,
    /// The share of the point the term's material fills.
    weight: f64,
    alpha: f64,
    beta: f64,
    p: f64,
}

/// A Lorentz or Drude term: `P⁺ = a P + b P⁻ + c F`.
struct Oscillator {
    term: Term<Property>,
    weight: f64,
    a: f64,
    b: f64,
    c: f64,
    p: f64,
    previous: f64,
}

/// A pole pair: `P⁺ = α P + β (F⁺ + F)` for the pole with Im > 0, the
/// pair's polarization 2 Re P.
struct Pair {
    term: Term<Property>,
    weight: f64,
    alpha: Complex,
    beta: Complex,
    p: Complex,
}

pub(super) struct Point {
    /// The node or cell.
    pub index: usize,
    /// `(material, weight)` of the cells that make up the point.
    sides: Vec<(usize, f64)>,
    /// The point's coordinate in the runtime.
    coordinate: usize,
    /// The smallest relative permittivity (or permeability) the time step
    /// allows.
    min_relative: f64,
    vacuum: f64,
    relative: f64,
    /// The relative value before the last evaluation.
    previous: f64,
    conductivity: f64,
    flux: f64,
    /// The new field, until it is stored.
    next: f64,
    debye: Vec<Debye>,
    oscillators: Vec<Oscillator>,
    pairs: Vec<Pair>,
    /// Whether a term's values vary.
    varying_terms: bool,
    /// χ⁽²⁾ and χ⁽³⁾ of a node, weighted by its sides.
    nonlinear: (f64, f64),
}

impl Point {
    /// The conductivity now: S/m at a node, Ω/m at a cell.
    pub fn conductivity(&self) -> f64 {
        self.conductivity
    }

    /// D at a node, B at a cell, at the field's time.
    pub fn flux(&self) -> f64 {
        self.flux
    }

    /// The polarization of its dispersion terms, C/m² at a node (P), T at a
    /// cell (μ₀M), at the field's time.
    pub fn polarization(&self) -> f64 {
        self.debye.iter().map(|term| term.p).sum::<f64>()
            + self.oscillators.iter().map(|term| term.p).sum::<f64>()
            + self.pairs.iter().map(|term| 2.0 * term.p.re).sum::<f64>()
    }

    fn new(
        index: usize,
        sides: Vec<(usize, f64)>,
        coordinate: usize,
        min_relative: f64,
        electric: bool,
        materials: &Materials,
        dt: f64,
    ) -> Self {
        let vacuum = if electric { EPS_0 } else { MU_0 };
        let mut debye = Vec::new();
        let mut oscillators = Vec::new();
        let mut pairs = Vec::new();
        for &(material, weight) in &sides {
            let material = &materials.list[material];
            let terms = if electric {
                &material.electric
            } else {
                &material.magnetic
            };
            for &term in terms {
                match term {
                    Term::Debye { .. } => debye.push(Debye {
                        term,
                        weight,
                        alpha: 0.0,
                        beta: 0.0,
                        p: 0.0,
                    }),
                    Term::Lorentz { .. } | Term::Drude { .. } => oscillators.push(Oscillator {
                        term,
                        weight,
                        a: 0.0,
                        b: 0.0,
                        c: 0.0,
                        p: 0.0,
                        previous: 0.0,
                    }),
                    Term::Pole { .. } => pairs.push(Pair {
                        term,
                        weight,
                        alpha: Complex::default(),
                        beta: Complex::default(),
                        p: Complex::default(),
                    }),
                }
            }
        }
        // Constant terms once; varying ones when evaluated.
        for term in &mut debye {
            if !term.term.is_varying() {
                term.set(term.term.at(None, 0), vacuum, dt);
            }
        }
        for term in &mut oscillators {
            if !term.term.is_varying() {
                term.set(term.term.at(None, 0), vacuum, dt);
            }
        }
        for term in &mut pairs {
            if !term.term.is_varying() {
                term.set(term.term.at(None, 0), vacuum, dt);
            }
        }
        let varying_terms = debye.iter().any(|term| term.term.is_varying())
            || oscillators.iter().any(|term| term.term.is_varying())
            || pairs.iter().any(|term| term.term.is_varying());
        let nonlinear = if electric {
            sides
                .iter()
                .fold((0.0, 0.0), |(chi2, chi3), &(material, weight)| {
                    let (two, three) = materials.list[material].nonlinear;
                    (chi2 + weight * two, chi3 + weight * three)
                })
        } else {
            (0.0, 0.0)
        };
        Self {
            index,
            sides,
            coordinate,
            min_relative,
            vacuum,
            relative: 1.0,
            previous: 1.0,
            conductivity: 0.0,
            flux: 0.0,
            next: 0.0,
            debye,
            oscillators,
            pairs,
            varying_terms,
            nonlinear,
        }
    }

    /// The energy its nonlinear polarization holds at `field`, J/m³:
    /// ∫E d(ε₀χ⁽²⁾E² + ε₀χ⁽³⁾E³).
    pub fn nonlinear_energy(&self, field: f64) -> f64 {
        let (chi2, chi3) = self.nonlinear;
        self.vacuum * (2.0 / 3.0 * chi2 * field.powi(3) + 0.75 * chi3 * field.powi(4))
    }

    /// New coefficients for the varying terms, from `runtime`.
    fn set_terms(&mut self, runtime: Option<&ExpressionRuntime>, dt: f64) -> Result<(), String> {
        let (point, vacuum) = (self.coordinate, self.vacuum);
        let values = |term: &Term<Property>| {
            let values = term.at(runtime, point);
            match values.invalid() {
                Some(why) => Err(format!("a dispersion term has {why}")),
                None => Ok(values),
            }
        };
        for term in self.debye.iter_mut().filter(|term| term.term.is_varying()) {
            term.set(values(&term.term)?, vacuum, dt);
        }
        for term in self
            .oscillators
            .iter_mut()
            .filter(|term| term.term.is_varying())
        {
            term.set(values(&term.term)?, vacuum, dt);
        }
        for term in self.pairs.iter_mut().filter(|term| term.term.is_varying()) {
            term.set(values(&term.term)?, vacuum, dt);
        }
        Ok(())
    }

    /// Advances the point: `delta` is dt times the curl (with its sign),
    /// `old` the field before. Returns the new field; fails when a
    /// nonlinear point's incremental permittivity leaves the stable range.
    pub fn step(&mut self, old: f64, delta: f64, dt: f64) -> Result<f64, String> {
        let flux = self.flux + delta;
        let half_loss = dt * self.conductivity / 2.0;
        let mut numerator = flux - half_loss * old;
        let mut denominator = self.vacuum * self.relative + half_loss;
        for term in &self.debye {
            numerator -= term.alpha * term.p + term.beta * old;
            denominator += term.beta;
        }
        for term in &self.pairs {
            numerator -= 2.0 * (term.alpha * term.p + term.beta * old).re;
            denominator += 2.0 * term.beta.re;
        }
        for term in &mut self.oscillators {
            let next = term.a * term.p + term.b * term.previous + term.c * old;
            term.previous = term.p;
            term.p = next;
            numerator -= next;
        }
        let new = if self.nonlinear == (0.0, 0.0) {
            numerator / denominator
        } else {
            self.solve_nonlinear(numerator, denominator)?
        };
        self.flux = flux - half_loss * (new + old);
        for term in &mut self.debye {
            term.p = term.alpha * term.p + term.beta * (new + old);
        }
        for term in &mut self.pairs {
            term.p = term.alpha * term.p + term.beta * (new + old);
        }
        Ok(new)
    }

    /// E with `denominator` E + ε₀(χ⁽²⁾E² + χ⁽³⁾E³) = `numerator`, by
    /// Newton's method from the linear solution.
    fn solve_nonlinear(&self, numerator: f64, denominator: f64) -> Result<f64, String> {
        let (chi2, chi3) = (
            self.vacuum * self.nonlinear.0,
            self.vacuum * self.nonlinear.1,
        );
        let slope = |e: f64| denominator + 2.0 * chi2 * e + 3.0 * chi3 * e * e;
        let mut e = numerator / denominator;
        for _ in 0..NEWTON_STEPS {
            let residual = denominator * e + chi2 * e * e + chi3 * e * e * e - numerator;
            let step = residual / slope(e);
            e -= step;
            if step.abs() <= 1e-12 * e.abs().max(f64::MIN_POSITIVE) {
                break;
            }
        }
        // The incremental permittivity dD/dE sets the time step's limit.
        let relative = (slope(e) - (denominator - self.vacuum * self.relative)) / self.vacuum;
        let lowest = STABLE_FRACTION * self.min_relative;
        if relative.is_nan() || relative < lowest || !e.is_finite() {
            return Err(format!(
                "the field {e:.4e} V/m drove a nonlinear material's incremental relative \
                 permittivity to {relative:.4}, below the lowest the time step allows \
                 ({lowest:.4}); lower the excitation or the susceptibilities"
            ));
        }
        Ok(e)
    }
}

/// Newton iterations for a nonlinear point's field.
const NEWTON_STEPS: usize = 30;

impl Debye {
    /// The coefficients for `values`, a Debye term's.
    fn set(&mut self, values: Term, vacuum: f64, dt: f64) {
        let Term::Debye { delta, tau } = values else {
            return;
        };
        self.alpha = (2.0 * tau - dt) / (2.0 * tau + dt);
        self.beta = vacuum * delta * self.weight * dt / (2.0 * tau + dt);
    }
}

impl Pair {
    /// The coefficients for `values`, a pole's: of P' = p P + vacuum r F,
    /// by the trapezoidal rule.
    fn set(&mut self, values: Term, vacuum: f64, dt: f64) {
        let Term::Pole { pole, residue } = values else {
            return;
        };
        let p = Complex::new(pole.0, pole.1);
        let r = Complex::new(residue.0, residue.1);
        let one = Complex::new(1.0, 0.0);
        let denominator = one - p * (dt / 2.0);
        self.alpha = (one + p * (dt / 2.0)) / denominator;
        self.beta = r * (vacuum * self.weight * dt / 2.0) / denominator;
    }
}

impl Oscillator {
    /// The coefficients for `values`, a Lorentz or Drude term's: of
    /// `P'' + γ P' + ω₀² P = source F`.
    fn set(&mut self, values: Term, vacuum: f64, dt: f64) {
        let (omega, gamma, source) = match values {
            Term::Lorentz {
                delta,
                omega,
                gamma,
            } => (omega, gamma, vacuum * self.weight * delta * omega * omega),
            Term::Drude { omega, gamma } => (0.0, gamma, vacuum * self.weight * omega * omega),
            Term::Debye { .. } | Term::Pole { .. } => return,
        };
        let c1 = 1.0 / (dt * dt) + gamma / (2.0 * dt);
        self.a = (2.0 / (dt * dt) - omega * omega) / c1;
        self.b = -(1.0 / (dt * dt) - gamma / (2.0 * dt)) / c1;
        self.c = source / c1;
    }
}

/// Which property a point takes from its materials.
#[derive(Clone, Copy)]
enum Quantity {
    Relative,
    Conductivity,
}

pub(super) struct General {
    pub nodes: Vec<Point>,
    pub cells: Vec<Point>,
    runtime: Option<ExpressionRuntime>,
    /// Runtime coordinates, m.
    positions: Vec<f64>,
    time_varying: bool,
    dt: f64,
    /// Each node's point in `nodes`, and each cell's in `cells`.
    node_points: Vec<Option<usize>>,
    cell_points: Vec<Option<usize>>,
}

impl General {
    pub fn new(input: &SolverInput, grid: &Grid, materials: &Materials) -> Result<Self, String> {
        let mut positions = Vec::new();
        let mut nodes = Vec::new();
        let cell_count = grid.h.len();
        for i in grid.first..=grid.last {
            if grid.node_pec[i] {
                continue;
            }
            let left = match i {
                0 if grid.low == End::Periodic => Some(cell_count - 1),
                0 => None,
                _ => Some(i - 1),
            };
            let right = (i < cell_count).then_some(i);
            let cells: Vec<usize> = left.into_iter().chain(right).collect();
            if !cells
                .iter()
                .any(|&j| materials.list[grid.cells[j].material].general_electric())
            {
                continue;
            }
            let length: f64 = cells.iter().map(|&j| grid.h[j]).sum();
            let sides = cells
                .iter()
                .map(|&j| (grid.cells[j].material, grid.h[j] / length))
                .collect();
            nodes.push(Point::new(
                i,
                sides,
                positions.len(),
                grid.node_eps[i] / EPS_0,
                true,
                materials,
                grid.dt,
            ));
            positions.push(grid.x[i]);
        }
        let mut cells = Vec::new();
        for j in grid.first..grid.last {
            let medium = grid.cells[j];
            if !materials.list[medium.material].general_magnetic() {
                continue;
            }
            cells.push(Point::new(
                j,
                vec![(medium.material, 1.0)],
                positions.len(),
                medium.mu / MU_0,
                false,
                materials,
                grid.dt,
            ));
            positions.push(grid.center(j));
        }

        let runtime = if nodes.is_empty() && cells.is_empty() {
            None
        } else {
            materials.runtime(input, positions.iter().copied())?
        };
        let mut node_points = vec![None; grid.nodes()];
        for (k, point) in nodes.iter().enumerate() {
            node_points[point.index] = Some(k);
        }
        let mut cell_points = vec![None; cell_count];
        for (k, point) in cells.iter().enumerate() {
            cell_points[point.index] = Some(k);
        }
        let mut general = Self {
            node_points,
            cell_points,
            nodes,
            cells,
            runtime,
            positions,
            time_varying: materials.time_varying(),
            dt: grid.dt,
        };
        // Constant and space-only values once; time-varying ones are updated
        // every step.
        general.evaluate(materials, 0.0, true)?;
        general.evaluate(materials, 0.0, false)?;
        Ok(general)
    }

    /// Before the H update to `time` = t + dt/2: μ_r of cells and σ of nodes
    /// at that time.
    pub fn half_step(&mut self, materials: &Materials, time: f64) -> Result<(), String> {
        if self.time_varying {
            self.evaluate(materials, time, true)?;
        }
        Ok(())
    }

    /// Before the E update to `time` = t + dt: ε_r of nodes and σ_m of
    /// cells (for the next H update, centered on it).
    pub fn whole_step(&mut self, materials: &Materials, time: f64) -> Result<(), String> {
        if self.time_varying {
            self.evaluate(materials, time, false)?;
        }
        Ok(())
    }

    fn evaluate(&mut self, materials: &Materials, time: f64, half: bool) -> Result<(), String> {
        if let Some(runtime) = &mut self.runtime {
            materials.evaluate(runtime, time)?;
        }
        let runtime = self.runtime.as_ref();
        let (nodes, cells) = if half {
            (Quantity::Conductivity, Quantity::Relative)
        } else {
            (Quantity::Relative, Quantity::Conductivity)
        };
        for (points, quantity, electric) in [
            (&mut self.nodes, nodes, true),
            (&mut self.cells, cells, false),
        ] {
            for point in points.iter_mut() {
                let value: f64 = point
                    .sides
                    .iter()
                    .map(|&(material, weight)| {
                        let material = &materials.list[material];
                        let property = match (quantity, electric) {
                            (Quantity::Relative, true) => &material.eps_r,
                            (Quantity::Relative, false) => &material.mu_r,
                            (Quantity::Conductivity, true) => &material.sigma,
                            (Quantity::Conductivity, false) => &material.sigma_m,
                        };
                        weight * property.value(runtime, point.coordinate)
                    })
                    .sum();
                let at = || {
                    format!(
                        "at z = {:.6e} m, t = {time:.6e} s",
                        self.positions[point.coordinate]
                    )
                };
                match quantity {
                    Quantity::Relative => {
                        if value.is_nan() || value < STABLE_FRACTION * point.min_relative {
                            let name = if electric {
                                "permittivity"
                            } else {
                                "permeability"
                            };
                            return Err(format!(
                                "the relative {name} fell to {value} {}, below the lowest value \
                                 sampled before the run ({}); the time step is not stable for it",
                                at(),
                                point.min_relative
                            ));
                        }
                        point.previous = point.relative;
                        point.relative = value;
                    }
                    Quantity::Conductivity => {
                        if value.is_nan() || value < 0.0 {
                            return Err(format!("a conductivity is {value} {}", at()));
                        }
                        point.conductivity = value;
                        if point.varying_terms {
                            let at = at();
                            point
                                .set_terms(runtime, self.dt)
                                .map_err(|error| format!("{error} {at}"))?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Computes the new H of the general cells from E and the old H; call
    /// before the ordinary update overwrites H, then [`Self::store_h`].
    pub fn step_h(&mut self, grid: &Grid, e: &[f64], h: &[f64]) -> Result<(), String> {
        for point in &mut self.cells {
            let j = point.index;
            let delta = -grid.dt * (e[j + 1] - e[j]) / grid.h[j];
            point.next = point.step(h[j], delta, grid.dt)?;
        }
        Ok(())
    }

    pub fn store_h(&self, h: &mut [f64]) {
        for point in &self.cells {
            h[point.index] = point.next;
        }
    }

    /// Computes the new E of the general nodes from H, the old E and each
    /// node's impressed current K (A/m), if any; call before the ordinary
    /// update overwrites E, then [`Self::store_e`].
    pub fn step_e(
        &mut self,
        grid: &Grid,
        e: &[f64],
        h: &[f64],
        impressed: Option<&[f64]>,
    ) -> Result<(), String> {
        let cells = h.len();
        for point in &mut self.nodes {
            let i = point.index;
            let right = if i < cells { h[i] } else { 0.0 };
            let left = match i {
                0 if grid.low == End::Periodic => h[cells - 1],
                0 => 0.0,
                _ => h[i - 1],
            };
            let k = impressed.map_or(0.0, |k| k[i]);
            let delta = -grid.dt * (right - left + k) / grid.dual[i];
            point.next = point.step(e[i], delta, grid.dt)?;
        }
        Ok(())
    }

    /// The energy the nodes' nonlinear polarization holds, J/m².
    pub fn nonlinear_energy(&self, grid: &Grid, e: &[f64]) -> f64 {
        self.nodes
            .iter()
            .filter(|point| point.nonlinear != (0.0, 0.0))
            .filter(|point| (grid.first..=grid.last).contains(&point.index))
            .map(|point| point.nonlinear_energy(e[point.index]) * grid.dual[point.index])
            .sum()
    }

    pub fn store_e(&self, e: &mut [f64]) {
        for point in &self.nodes {
            e[point.index] = point.next;
        }
    }

    /// The energy per unit area that the last change of ε at the nodes
    /// (`electric`, with E) or of μ at the cells (with H) gave the field.
    /// The flux is continuous, so ε₁ → ε₂ changes ½D²/ε by
    /// ½ ε₀ ε₁ E² (ε₁/ε₂ − 1), E being the field before the change.
    pub fn modulation(&self, grid: &Grid, field: &[f64], electric: bool) -> f64 {
        let (points, lengths) = if electric {
            (&self.nodes, &grid.dual)
        } else {
            (&self.cells, &grid.h)
        };
        points
            .iter()
            .filter(|point| point.previous != point.relative)
            .map(|point| {
                let value = field[point.index];
                0.5 * point.vacuum
                    * point.previous
                    * value
                    * value
                    * (point.previous / point.relative - 1.0)
                    * lengths[point.index]
            })
            .sum()
    }

    /// Each general node's permittivity and each general cell's
    /// permeability now, F/m and H/m.
    pub fn absolutes(
        &self,
    ) -> (
        impl Iterator<Item = (usize, f64)>,
        impl Iterator<Item = (usize, f64)>,
    ) {
        let absolute = |point: &Point| (point.index, point.vacuum * point.relative);
        (
            self.nodes.iter().map(absolute),
            self.cells.iter().map(absolute),
        )
    }

    /// Node `i`'s point, if it has one.
    pub fn node(&self, i: usize) -> Option<&Point> {
        self.node_points[i].map(|k| &self.nodes[k])
    }

    /// Cell `j`'s point, if it has one.
    pub fn cell(&self, j: usize) -> Option<&Point> {
        self.cell_points[j].map(|k| &self.cells[k])
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.cells.is_empty()
    }

    /// Each general node's index, relative permittivity and conductivity
    /// (S/m) now.
    pub fn node_values(&self) -> impl Iterator<Item = (usize, f64, f64)> + '_ {
        self.nodes
            .iter()
            .map(|point| (point.index, point.relative, point.conductivity))
    }

    /// Each general cell's index, relative permeability and magnetic
    /// conductivity (Ω/m) now.
    pub fn cell_values(&self) -> impl Iterator<Item = (usize, f64, f64)> + '_ {
        self.cells
            .iter()
            .map(|point| (point.index, point.relative, point.conductivity))
    }

    /// The conductivity of each general node now, S/m.
    pub fn node_sigma(&self) -> impl Iterator<Item = (usize, f64)> + '_ {
        self.nodes
            .iter()
            .map(|point| (point.index, point.conductivity))
    }
}

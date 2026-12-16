//! The general update, for nodes and cells whose material varies, is
//! dispersive or is nonlinear: each a [`Point`] of the shared update.

use super::{
    grid::{End, Grid},
    medium::{EPS_0, MU_0, Materials},
};
use crate::{expressions::runtime::ExpressionRuntime, jobs::solver::SolverInput};
pub(super) use odezva_fdtd::point::Point;
use odezva_fdtd::point::Quantity;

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
            materials.runtime(input, positions.iter().map(|&z| [0.0, 0.0, z]))?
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
        let positions = &self.positions;
        for (points, quantity) in [(&mut self.nodes, nodes), (&mut self.cells, cells)] {
            for point in points.iter_mut() {
                let z = positions[point.coordinate];
                point.evaluate(materials, runtime, quantity, self.dt, || {
                    format!("{}, t = {time:.6e} s", materials.place([0.0, 0.0, z]))
                })?;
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
            .map(|point| (point.index, point.relative, point.conductivity()))
    }

    /// Each general cell's index, relative permeability and magnetic
    /// conductivity (Ω/m) now.
    pub fn cell_values(&self) -> impl Iterator<Item = (usize, f64, f64)> + '_ {
        self.cells
            .iter()
            .map(|point| (point.index, point.relative, point.conductivity()))
    }

    /// The conductivity of each general node now, S/m.
    pub fn node_sigma(&self) -> impl Iterator<Item = (usize, f64)> + '_ {
        self.nodes
            .iter()
            .map(|point| (point.index, point.conductivity()))
    }
}

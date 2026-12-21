//! Phase 4's prototype: local time steps. The coarse grid steps Δt, the
//! fine box `p` substeps of Δt/p, ordinary leapfrog steps of its own
//! fields. Over a coarse step the hanging fine voltages are held at
//! P (eⁿ + eⁿ⁺¹)/2, and a coarse edge of the surface takes the fine faces'
//! part averaged over the substeps by the trapezoid rule, from the half
//! step before the coarse step's first to its last. The coarse energy
//! taken at whole steps and the fine one at half steps then exchange
//! exactly what the other loses, so their sum is kept and both grids step
//! at their own limits; the price is a linear system on the coarse edges
//! of the surface each step, as in Collino, Fouquet and Joly's
//! conservative space-time refinement.

use super::{Grid, Subgrid};
use std::collections::HashMap;

/// The coupled grids' state between coarse steps, and the surface's system.
pub struct Local {
    pub dt: f64,
    pub substeps: usize,
    /// The coarse edges of the surface: (axis, node).
    surface: Vec<(usize, usize)>,
    /// Per hanging edge, its sources as indices into `surface`.
    sources: Vec<Vec<(usize, f64)>>,
    /// The surface's system, LU-factored, with its pivots.
    lu: Vec<f64>,
    pivots: Vec<usize>,
    /// Per hanging edge, Cᵀ M_ν b of its fine faces at the last half step.
    last: Vec<f64>,
    /// The fine voltages one substep back.
    previous: [Vec<f64>; 3],
}

impl Subgrid {
    /// The fine faces' part at each hanging edge.
    fn pulls(&self) -> Vec<f64> {
        self.hanging
            .iter()
            .map(|edge| self.fine.curl_at(edge.axis, edge.fine))
            .collect()
    }

    /// Holds the hanging voltages at `values` and steps `fine` `substeps`
    /// times by `tau`; the fine faces' part averaged by the trapezoid rule
    /// from `last`, which it leaves at the last half step's.
    fn substep(
        &self,
        fine: &mut Grid,
        values: &[f64],
        tau: f64,
        substeps: usize,
        last: &mut [f64],
        mut previous: Option<&mut [Vec<f64>; 3]>,
    ) -> Vec<f64> {
        for (edge, &value) in self.hanging.iter().zip(values) {
            let i = fine.node(edge.fine);
            fine.e[edge.axis][i] = value;
        }
        let mut sum: Vec<f64> = last.iter().map(|&pull| 0.5 * pull).collect();
        for k in 0..substeps {
            fine.step_b(tau);
            let weight = if k + 1 == substeps { 0.5 } else { 1.0 };
            for (j, edge) in self.hanging.iter().enumerate() {
                let pull = fine.curl_at(edge.axis, edge.fine);
                sum[j] += weight * pull;
                last[j] = pull;
            }
            if let Some(previous) = previous.as_deref_mut()
                && k + 1 == substeps
            {
                previous.clone_from(&fine.e);
            }
            fine.step_e(tau);
        }
        sum.iter().map(|s| s / substeps as f64).collect()
    }

    /// Local time steps of `dt`, the fine box taking `substeps` within each.
    pub fn local(&self, dt: f64, substeps: usize) -> Local {
        let mut index = HashMap::new();
        let mut surface = Vec::new();
        let sources: Vec<Vec<(usize, f64)>> = self
            .hanging
            .iter()
            .map(|edge| {
                edge.sources
                    .iter()
                    .map(|&(node, weight)| {
                        let k = *index.entry((edge.axis, node)).or_insert_with(|| {
                            surface.push((edge.axis, node));
                            surface.len() - 1
                        });
                        (k, weight)
                    })
                    .collect()
            })
            .collect();
        let n = surface.len();
        let mut local = Local {
            dt,
            substeps,
            surface,
            sources,
            lu: vec![0.0; n * n],
            pivots: Vec::new(),
            last: self.pulls(),
            previous: self.fine.e.clone(),
        };
        // x − (Δt/2) M⁻¹ Pᵀ R P x, R the averaged fine part's response to
        // held hanging voltages from rest, column by column.
        let mut rest = self.fine.clone();
        for grid_values in rest.e.iter_mut().chain(rest.b.iter_mut()) {
            grid_values.fill(0.0);
        }
        for j in 0..n {
            let mut unit = vec![0.0; n];
            unit[j] = 1.0;
            let mut fine = rest.clone();
            let mut last = vec![0.0; self.hanging.len()];
            let held = local.spread(&unit);
            let pulled = self.substep(
                &mut fine,
                &held,
                dt / substeps as f64,
                substeps,
                &mut last,
                None,
            );
            let column = local.gather(&pulled);
            for i in 0..n {
                let (axis, node) = local.surface[i];
                let inverse = self.coarse.inverse_mass[axis][node];
                local.lu[i * n + j] = unit[i] - 0.5 * dt * inverse * column[i];
            }
        }
        local.factor();
        local
    }

    /// One coarse step of `local`; returns the kept energy before it.
    pub fn step_local(&mut self, local: &mut Local) -> f64 {
        let (dt, substeps) = (local.dt, local.substeps);
        let tau = dt / substeps as f64;
        let before: Vec<f64> = local
            .surface
            .iter()
            .map(|&(axis, node)| self.coarse.e[axis][node])
            .collect();
        let old_b = self.coarse.b.clone();
        self.coarse.step_b(dt);
        let mut energy = self.coarse.electric_energy();
        for axis in 0..3 {
            for i in 0..old_b[axis].len() {
                energy +=
                    0.5 * self.coarse.face_mass[axis][i] * old_b[axis][i] * self.coarse.b[axis][i];
            }
        }
        energy += self.fine.magnetic_energy();
        for axis in 0..3 {
            for (i, &inverse) in self.fine.inverse_mass[axis].iter().enumerate() {
                if inverse > 0.0 {
                    energy += 0.5 * local.previous[axis][i] * self.fine.e[axis][i] / inverse;
                }
            }
        }
        self.coarse.step_e(dt);
        let explicit: Vec<f64> = local
            .surface
            .iter()
            .map(|&(axis, node)| self.coarse.e[axis][node])
            .collect();
        // The fine part with the hanging voltages at P eⁿ/2, from the
        // current state: the rest is R P x/2.
        let half: Vec<f64> = before.iter().map(|v| 0.5 * v).collect();
        let mut trial = self.fine.clone();
        let mut last = local.last.clone();
        let pulled = self.substep(
            &mut trial,
            &local.spread(&half),
            tau,
            substeps,
            &mut last,
            None,
        );
        let gathered = local.gather(&pulled);
        let mut x: Vec<f64> = (0..local.surface.len())
            .map(|i| {
                let (axis, node) = local.surface[i];
                explicit[i] + dt * self.coarse.inverse_mass[axis][node] * gathered[i]
            })
            .collect();
        local.solve(&mut x);
        let held: Vec<f64> = before.iter().zip(&x).map(|(a, b)| 0.5 * (a + b)).collect();
        let mut fine = std::mem::replace(
            &mut self.fine,
            Grid::new([vec![0.0, 1.0], vec![0.0, 1.0], vec![0.0, 1.0]], 1.0),
        );
        let mut last = local.last.clone();
        let mut previous = local.previous.clone();
        let pulled = self.substep(
            &mut fine,
            &local.spread(&held),
            tau,
            substeps,
            &mut last,
            Some(&mut previous),
        );
        self.fine = fine;
        local.last = last;
        local.previous = previous;
        let gathered = local.gather(&pulled);
        for (i, &(axis, node)) in local.surface.iter().enumerate() {
            self.coarse.e[axis][node] =
                explicit[i] + dt * self.coarse.inverse_mass[axis][node] * gathered[i];
        }
        energy
    }
}

impl Local {
    /// P x: the hanging voltages from the surface's.
    fn spread(&self, x: &[f64]) -> Vec<f64> {
        self.sources
            .iter()
            .map(|sources| sources.iter().map(|&(k, w)| w * x[k]).sum())
            .collect()
    }

    /// Pᵀ q: the surface's share of the hanging edges' values.
    fn gather(&self, q: &[f64]) -> Vec<f64> {
        let mut out = vec![0.0; self.surface.len()];
        for (sources, &value) in self.sources.iter().zip(q) {
            for &(k, w) in sources {
                out[k] += w * value;
            }
        }
        out
    }

    fn factor(&mut self) {
        let n = self.surface.len();
        let a = &mut self.lu;
        self.pivots = (0..n).collect();
        for k in 0..n {
            let p = (k..n)
                .max_by(|&i, &j| a[i * n + k].abs().total_cmp(&a[j * n + k].abs()))
                .unwrap();
            self.pivots.swap(k, p);
            for j in 0..n {
                a.swap(k * n + j, p * n + j);
            }
            for i in k + 1..n {
                let f = a[i * n + k] / a[k * n + k];
                a[i * n + k] = f;
                for j in k + 1..n {
                    a[i * n + j] -= f * a[k * n + j];
                }
            }
        }
    }

    fn solve(&self, x: &mut [f64]) {
        let n = x.len();
        let a = &self.lu;
        let b: Vec<f64> = self.pivots.iter().map(|&p| x[p]).collect();
        x.copy_from_slice(&b);
        for i in 0..n {
            for j in 0..i {
                x[i] -= a[i * n + j] * x[j];
            }
        }
        for i in (0..n).rev() {
            for j in i + 1..n {
                x[i] -= a[i * n + j] * x[j];
            }
            x[i] /= a[i * n + i];
        }
    }

    /// The coarse edges of the surface.
    pub fn size(&self) -> usize {
        self.surface.len()
    }
}

//! The 1D time-domain solver: FDTD on a non-uniform Yee grid along z.
//!
//! Fields are transverse: an x-polarized run has Eₓ and Hᵧ, a y-polarized
//! one Eᵧ and Hₓ. Internally both are one pair (E, H) with H = Hᵧ or −Hₓ, so
//! the update is the same. E sits on nodes at whole time steps, H on cells
//! half a step later.
//!
//! Each excitation is solved on its own. Plane waves and ports enter through
//! a total-field/scattered-field plane at the face they come from.
//!
//! Nodes and cells of constant, non-dispersive materials use the classic
//! update with precomputed coefficients; those of varying or dispersive
//! ones the general update in [`general`].

mod general;
mod grid;
mod medium;
mod record;
mod signal;
#[cfg(test)]
mod tests;

use crate::{
    data::{
        capability::SolverKind,
        domain::Face,
        excitation::{Direction, ExcitationId, ExcitationKind, Polarization},
        model::Model,
        object::Shape,
        setup::{SolverSetup, StopCriterion},
    },
    expressions::engine::ExpressionValue,
    jobs::{
        Phase, Progress,
        results::{Array, OutputResult, Results},
        solver::{RunContext, Solver, SolverError, SolverInput},
    },
};
use general::General;
use grid::{End, Grid, Layout, MeshSettings};
use medium::{C_0, Materials};
use record::Recorder;
use signal::Waveform;

/// Steps between energy checks of the energy-decay criterion.
const ENERGY_INTERVAL: usize = 16;
/// Steps between progress reports.
const PROGRESS_INTERVAL: usize = 1000;
/// A run never takes more steps than this.
const MAX_STEPS: usize = 20_000_000;
/// An energy-decay run stops at this many times the time the signal and one
/// transit of the domain take, decayed or not.
const MAX_TIME_FACTOR: f64 = 100.0;

pub struct Fdtd1d;

impl Solver for Fdtd1d {
    fn kind(&self) -> SolverKind {
        SolverKind::TimeDomain
    }

    fn run(
        &self,
        input: &SolverInput,
        context: &mut RunContext,
    ) -> Result<Results<Array>, SolverError> {
        context.report(Progress::new(Phase::Meshing));
        let problem = Problem::new(input).map_err(SolverError::Failed)?;
        let mut results = Results::default();
        for &excitation in input.setup.setup.excitations().unwrap_or_default() {
            results
                .outputs
                .extend(problem.solve(input, excitation, context)?);
        }
        Ok(results)
    }
}

fn constant(value: &ExpressionValue, what: &str) -> Result<f64, String> {
    value
        .constant()
        .ok_or_else(|| format!("{what} has no constant value"))
}

/// The run time over which time-varying materials are sampled before an
/// energy-decay run: twice the longest signal plus this many vacuum
/// transits of the extent. A value outside the sampled range that would
/// make the run unstable fails it.
const SAMPLED_TRANSITS: f64 = 50.0;

/// What all excitation runs share: the materials, the grid and the stop
/// criterion.
struct Problem<'a> {
    model: &'a Model,
    materials: Materials,
    grid: Grid,
    stop: StopCriterion<f64>,
}

impl<'a> Problem<'a> {
    fn new(input: &SolverInput<'a>) -> Result<Self, String> {
        let model = input.model;
        let SolverSetup::TimeDomain { mesh, stop, .. } = &input.setup.setup else {
            return Err("the setup is not a time-domain setup".into());
        };
        let stop = match stop {
            StopCriterion::EnergyDecay { level_db } => StopCriterion::EnergyDecay {
                level_db: constant(level_db, "the energy decay level")?,
            },
            StopCriterion::Duration { time } => StopCriterion::Duration {
                time: constant(time, "the duration")?,
            },
        };

        let extent = model.domain.extent.ok_or("the domain has no extent")?;

        // Resolve the project band and the band of every signal the run
        // uses.
        let mut max_frequency = constant(&model.frequency_range.end, "the frequency range")?;
        let mut longest_signal: f64 = 0.0;
        let selected = input.setup.setup.excitations().unwrap_or_default();
        for excitation in model
            .excitations
            .iter()
            .filter(|e| selected.contains(&e.id))
        {
            if let Some(band) = model
                .signals
                .iter()
                .find(|signal| signal.id == excitation.signal)
                .and_then(|signal| signal.band)
            {
                max_frequency = max_frequency.max(band.end);
            }
            longest_signal =
                longest_signal.max(Waveform::of(input, model, excitation.signal)?.end());
        }
        if max_frequency <= 0.0 {
            return Err("the highest frequency must be positive".into());
        }

        // Sample every material over the space it fills.
        let materials = Materials::new(input, model)?;
        let mut regions = vec![Vec::new(); materials.list.len()];
        regions[materials.index(model.domain.background)?].push((extent.start, extent.end));
        let mut objects = Vec::new();
        for object in &model.objects {
            let Shape::Interval { start, end } = &object.shape;
            let (start, end) = (
                constant(start, "an object start")?,
                constant(end, "an object end")?,
            );
            let material = materials.index(object.material)?;
            regions[material].push((start, end));
            objects.push((start, end, material));
        }
        let duration = match stop {
            StopCriterion::Duration { time } => time,
            StopCriterion::EnergyDecay { .. } => {
                2.0 * longest_signal + SAMPLED_TRANSITS * (extent.end - extent.start) / C_0
            }
        };
        let media = materials.media(input, &regions, duration, max_frequency)?;
        let objects: Vec<_> = objects
            .into_iter()
            .map(|(start, end, material)| (start, end, media[material]))
            .collect();

        let grid = Grid::build(
            &Layout {
                start: extent.start,
                end: extent.end,
                objects: &objects,
                background: media[materials.index(model.domain.background)?],
            },
            &MeshSettings {
                cells_per_wavelength: constant(&mesh.cells_per_wavelength, "cells per wavelength")?,
                min_cell_size: constant(&mesh.min_cell_size, "the minimum cell size")?,
                max_frequency,
            },
            (model.domain.boundaries.z_min, model.domain.boundaries.z_max),
        )?;

        // The PML and the sources assume a constant medium at open faces.
        let faces = [
            (grid.first > 0, grid.first, "z_min"),
            (grid.last + 1 < grid.nodes(), grid.last - 1, "z_max"),
        ];
        for (open, cell, face) in faces {
            let material = &materials.list[grid.cells[cell].material];
            if open && (material.general_electric() || material.general_magnetic()) {
                return Err(format!(
                    "material '{}' touches the open face {face}, which needs a constant, \
                     non-dispersive material; add padding of another background or an object",
                    material.name
                ));
            }
        }
        Ok(Self {
            model,
            materials,
            grid,
            stop,
        })
    }

    /// Solves one excitation and returns the results of every output that
    /// has some per excitation.
    fn solve(
        &self,
        input: &SolverInput,
        id: ExcitationId,
        context: &mut RunContext,
    ) -> Result<Vec<OutputResult<Array>>, SolverError> {
        let grid = &self.grid;
        let excitation = self
            .model
            .excitations
            .iter()
            .find(|excitation| excitation.id == id)
            .ok_or_else(|| SolverError::Failed(format!("excitation {id} is not in the model")))?;
        let source = Source::new(grid, &excitation.kind).map_err(SolverError::Failed)?;
        let mut waveform =
            Waveform::of(input, self.model, excitation.signal).map_err(SolverError::Failed)?;
        let mut recorders: Vec<Recorder> = self
            .model
            .outputs
            .iter()
            .map(|output| Recorder::new(grid, &output.kind, source.polarization))
            .collect();

        let materials = &self.materials;
        let failed = SolverError::Failed;
        let mut general = General::new(input, grid, materials).map_err(failed)?;
        let dt = grid.dt;
        let (nodes, cells) = (grid.nodes(), grid.h.len());
        let mut e = vec![0.0; nodes];
        let mut h = vec![0.0; cells];
        // The conductivity of each node, for the current density.
        let mut sigma: Vec<f64> = (0..nodes).map(|i| grid.node_sigma_material(i)).collect();
        let update_sigma = |sigma: &mut [f64], general: &General| {
            for (i, value) in general.node_sigma() {
                sigma[i] = value;
            }
        };
        update_sigma(&mut sigma, &general);

        // When to stop.
        let signal_end = waveform.end();
        let slowest = grid
            .cells
            .iter()
            .filter(|medium| !medium.pec)
            .map(|medium| medium.mesh_speed())
            .fold(f64::INFINITY, f64::min);
        let transit = (grid.x[grid.last] - grid.x[grid.first]) / slowest;
        let (end_time, decay) = match self.stop {
            StopCriterion::Duration { time } => (time, None),
            StopCriterion::EnergyDecay { level_db } => (
                MAX_TIME_FACTOR * (signal_end + transit),
                Some(10f64.powf(level_db / 10.0)),
            ),
        };
        let steps = ((end_time / dt).ceil() as usize).min(MAX_STEPS);
        let mut peak_energy: f64 = 0.0;
        let mut energy_db = f64::NEG_INFINITY;

        let mut signal_now = waveform.value(0.0).map_err(SolverError::Failed)?;
        for recorder in &mut recorders {
            recorder.record_e(grid, &e, &h, &sigma, 0.0, signal_now);
        }

        let mut decayed = false;
        for n in 0..steps {
            let t = n as f64 * dt;
            if n % 64 == 0 {
                context.check()?;
            }

            // H to t + dt/2, from E at t.
            let half = t + dt / 2.0;
            if !general.is_empty() {
                general.half_step(materials, half).map_err(failed)?;
                general.step_h(grid, &e, &h);
            }
            for j in 0..cells {
                h[j] = grid.da[j] * h[j] - grid.db[j] * (e[j + 1] - e[j]);
            }
            general.store_h(&mut h);
            source.correct_h(grid, &mut h, signal_now);
            let signal_half = source
                .h_signal(&mut waveform, half)
                .map_err(SolverError::Failed)?;
            // Recorders see the total field, also in the scattered-field
            // cell next to the source, which sits beside the extent's end.
            let scattered = h[source.cell];
            h[source.cell] += source.incident_h(signal_half);
            for recorder in &mut recorders {
                recorder.record_h(&h, half);
            }
            h[source.cell] = scattered;

            // E to t + dt, from H at t + dt/2.
            let time = t + dt;
            if !general.is_empty() {
                general.whole_step(materials, time).map_err(failed)?;
                general.step_e(grid, &e, &h);
            }
            for i in 1..nodes - 1 {
                e[i] = grid.ca[i] * e[i] - grid.cb[i] * (h[i] - h[i - 1]);
            }
            let left = match grid.low {
                End::Periodic => h[cells - 1],
                _ => 0.0,
            };
            e[0] = grid.ca[0] * e[0] - grid.cb[0] * (h[0] - left);
            e[nodes - 1] =
                grid.ca[nodes - 1] * e[nodes - 1] - grid.cb[nodes - 1] * (0.0 - h[cells - 1]);
            general.store_e(&mut e);
            source.correct_e(grid, &mut e, signal_half);
            for (value, pec) in e.iter_mut().zip(&grid.node_pec) {
                if *pec {
                    *value = 0.0;
                }
            }
            if grid.low == End::Periodic {
                e[nodes - 1] = e[0];
            }

            signal_now = waveform.value(time).map_err(SolverError::Failed)?;
            if materials.time_varying() {
                update_sigma(&mut sigma, &general);
            }
            h[source.cell] += source.incident_h(signal_half);
            for recorder in &mut recorders {
                recorder.record_e(grid, &e, &h, &sigma, time, signal_now);
            }
            h[source.cell] = scattered;

            if let Some(level) = decay
                && n % ENERGY_INTERVAL == 0
            {
                let energy = energy(grid, &e, &h);
                peak_energy = peak_energy.max(energy);
                energy_db = 10.0 * (energy / peak_energy).log10();
                if time > signal_end && (peak_energy == 0.0 || energy <= level * peak_energy) {
                    decayed = true;
                    break;
                }
            }
            if n % PROGRESS_INTERVAL == 0 {
                let fraction = match self.stop {
                    StopCriterion::Duration { .. } => time / end_time,
                    StopCriterion::EnergyDecay { level_db } if time > signal_end => {
                        (energy_db / level_db).clamp(0.0, 1.0)
                    }
                    StopCriterion::EnergyDecay { .. } => 0.0,
                };
                context.report(Progress {
                    phase: Phase::Solving,
                    fraction: Some(fraction.min(1.0)),
                    excitation: Some(id),
                    message: match decay {
                        Some(_) => format!("t = {time:.4e} s, energy {energy_db:.1} dB"),
                        None => format!("t = {time:.4e} s of {end_time:.4e} s"),
                    },
                });
            }
        }
        if decay.is_some() && !decayed {
            tracing::warn!(
                "excitation {id}: the energy reached only {energy_db:.1} dB before the time limit"
            );
        }

        context.report(Progress {
            excitation: Some(id),
            ..Progress::new(Phase::PostProcessing)
        });
        Ok(self
            .model
            .outputs
            .iter()
            .zip(recorders)
            .filter_map(|(output, recorder)| {
                Some(OutputResult {
                    output: output.id,
                    name: output.name.clone(),
                    excitation: Some(id),
                    data: recorder.finish(grid)?,
                })
            })
            .collect())
    }
}

/// The electromagnetic energy in the extent per unit area, J/m².
fn energy(grid: &Grid, e: &[f64], h: &[f64]) -> f64 {
    let electric: f64 = (grid.first..=grid.last)
        .map(|i| grid.node_eps[i] * e[i] * e[i] * grid.dual[i])
        .sum();
    let magnetic: f64 = (grid.first..grid.last)
        .map(|j| grid.cells[j].mu * h[j] * h[j] * grid.h[j])
        .sum();
    (electric + magnetic) / 2.0
}

/// A one-sided total-field/scattered-field plane: the incident wave exists
/// only on the total-field side.
struct Source {
    /// The first total-field node.
    node: usize,
    /// The scattered-field cell next to it.
    cell: usize,
    /// +1 for a wave along +z, −1 along −z.
    direction: f64,
    /// Peak E, V/m.
    amplitude: f64,
    eta: f64,
    /// How much earlier the wave reaches the scattered-field cell's centre,
    /// half a cell upstream, than the node, s.
    lead: f64,
    polarization: Polarization,
}

impl Source {
    fn new(grid: &Grid, kind: &ExcitationKind<ExpressionValue>) -> Result<Self, String> {
        let (direction, polarization, amplitude) = match kind {
            ExcitationKind::PlaneWave {
                direction,
                polarization,
                amplitude,
            } => (
                *direction,
                *polarization,
                Some(constant(amplitude, "the amplitude")?),
            ),
            ExcitationKind::Port { face, .. } => (
                match face {
                    Face::ZMin => Direction::PlusZ,
                    Face::ZMax => Direction::MinusZ,
                },
                Polarization::X,
                None,
            ),
        };
        // Enter at the face's node; the model makes sure the face is open,
        // so a PML lies behind it.
        let (node, cell, total_cell, sign) = match direction {
            Direction::PlusZ if grid.first > 0 => (grid.first, grid.first - 1, grid.first, 1.0),
            Direction::MinusZ if grid.last + 1 < grid.nodes() => {
                (grid.last, grid.last, grid.last - 1, -1.0)
            }
            _ => return Err("the excitation must enter through an open face".into()),
        };
        let medium = grid.cells[total_cell];
        if medium.pec {
            return Err("the excitation enters through a perfect conductor".into());
        }
        Ok(Self {
            node,
            cell,
            direction: sign,
            // A port launches 1 √(W/m²) at the signal's peak: E = √η.
            amplitude: amplitude.unwrap_or_else(|| medium.eta().sqrt()),
            eta: medium.eta(),
            lead: grid.h[cell] / (2.0 * medium.speed()),
            polarization,
        })
    }

    /// The signal at the scattered-field cell's centre, where H is
    /// corrected, at `time`.
    fn h_signal(&self, waveform: &mut Waveform, time: f64) -> Result<f64, String> {
        waveform.value(time + self.lead)
    }

    fn correct_h(&self, grid: &Grid, h: &mut [f64], signal: f64) {
        h[self.cell] += self.direction * grid.db[self.cell] * self.amplitude * signal;
    }

    /// The incident H at the scattered-field cell, for `signal` there.
    fn incident_h(&self, signal: f64) -> f64 {
        self.direction * self.amplitude * signal / self.eta
    }

    fn correct_e(&self, grid: &Grid, e: &mut [f64], signal: f64) {
        e[self.node] += self.direction * grid.cb[self.node] * self.incident_h(signal);
    }
}

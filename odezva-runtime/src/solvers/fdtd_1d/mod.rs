//! The 1D time-domain solver: FDTD on a non-uniform Yee grid along z.
//!
//! Fields are transverse. Materials are isotropic, so a run keeps its
//! source's polarization: E along p = (cos α, sin α) and H along ẑ × p.
//! Internally the run is one scalar pair (E, H) along those, so the update
//! is the same for every α. E sits on nodes at whole time steps, H on cells
//! half a step later.
//!
//! Each terminal (each port mode, each plane wave) is solved on its own.
//! Plane waves and waveguide ports enter through a total-field/scattered-
//! field plane at the face they come from; discrete ports drive their
//! sheets, solved with the lumped elements.
//!
//! Outputs are recorded by [`crate::recording`], which samples the fields
//! through [`sampling`].
//!
//! Nodes and cells of constant, non-dispersive materials use the classic
//! update with precomputed coefficients; those of varying or dispersive
//! ones the general update in [`general`]. Lumped elements are sheets at
//! nodes, solved with them in [`elements`].

mod diagnose;
mod diode;
mod elements;
mod general;
mod grid;
mod medium;
mod sampling;
#[cfg(test)]
mod tests;

use crate::{
    data::{
        capability::{Capabilities, ExcitationType, OutputType, SignalType, SolverInfo},
        domain::{Boundary, Dimension, Face},
        excitation::{ExcitationId, ExcitationKind, Mode, Terminal, plane_wave_vectors},
        field::Quantity,
        geometry::Axis,
        model::Model,
        object::Shape,
        setting::{SettingSpec, Settings},
    },
    expressions::engine::ExpressionValue,
    jobs::{
        Phase, Progress,
        results::{Array, DiagnosticResult, Results},
        solver::{RunContext, Solver, SolverError, SolverInput},
    },
    recording::{self, Incident, Plan, Times, spectral},
    waveform::Waveform,
};
use elements::Elements;
use general::General;
use grid::{End, Grid, Layout, MeshSettings};
use medium::{C_0, Materials};
use sampling::{FdtdMesh, LossPoint, Viewer};
use std::collections::HashMap;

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
    fn info(&self) -> SolverInfo {
        use ExcitationType::*;
        use OutputType::*;
        use SignalType::*;

        SolverInfo {
            id: "fdtd_1d".into(),
            name: "1D FDTD".into(),
            version: env!("APP_VERSION").into(),
            description: "Finite differences in the time domain on a non-uniform grid along z, \
                one excitation at a time."
                .into(),
            capabilities: Capabilities {
                dimensions: vec![Dimension::One],
                time_varying_materials: true,
                space_varying_materials: true,
                dispersion: true,
                loss_tangent: true,
                output_bands: true,
                conversion: true,
                lumped_elements: true,
                diodes: true,
                boundaries: vec![
                    Boundary::Electric,
                    Boundary::Magnetic,
                    Boundary::Open,
                    Boundary::Periodic,
                ],
                excitations: vec![
                    PlaneWave,
                    WaveguidePort,
                    DiscretePort,
                    VoltageSource,
                    CurrentSource,
                ],
                signals: vec![
                    Gaussian,
                    ModulatedGaussian,
                    GaussianPulse,
                    Ricker,
                    ToneBurst,
                    Sine,
                    Expression,
                ],
                outputs: vec![
                    FieldProbe,
                    FieldMonitorFrequency,
                    FieldMonitorTimes,
                    SParameters,
                    EnergyBalance,
                ],
            },
            settings: settings(),
            diagnostics: [diagnose::specs(), recording::diagnostics()].concat(),
        }
    }

    fn run(
        &self,
        input: &SolverInput,
        context: &mut RunContext,
    ) -> Result<Results<Array>, SolverError> {
        context.report(Progress::new(Phase::Meshing));
        let problem = Problem::new(input).map_err(SolverError::Failed)?;
        let mut results = Results::default();
        if input.wants(diagnose::MESH) {
            results
                .diagnostics
                .push(diagnose::mesh(&problem.grid, problem.max_frequency));
        }
        if input.wants(diagnose::MATERIALS) {
            let general = General::new(input, &problem.grid, &problem.materials)
                .map_err(SolverError::Failed)?;
            let values = diagnose::MaterialValues::new(&problem.grid, &general);
            results.diagnostics.push(values.diagnostic(&problem.grid));
        }
        let mut mesh = FdtdMesh::new(
            &problem.grid,
            &problem.materials,
            &problem.ports,
            &problem.elements,
        );
        let plan = Plan::new(input, &mut mesh, problem.frequencies.clone())
            .map_err(SolverError::Failed)?;
        let mut columns = HashMap::new();
        let selected = input.setup.setup.excitations().unwrap_or_default();
        for (index, terminal) in problem.model.terminals(selected).into_iter().enumerate() {
            let (run, diagnostics) =
                problem.solve(input, &plan, &mesh, terminal, index == 0, context)?;
            results.outputs.extend(run.outputs);
            results.diagnostics.extend(diagnostics);
            results.diagnostics.extend(run.diagnostics);
            if let Some((terminal, column)) = run.column {
                columns.insert(terminal, column);
            }
        }
        results
            .outputs
            .extend(plan.finish(&columns).map_err(SolverError::Failed)?);
        Ok(results)
    }
}

/// The direction of a run's E in the x–y plane.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Polarization {
    cos: f64,
    sin: f64,
}

impl Polarization {
    /// E along (cos α, sin α), `alpha` in radians. Components below
    /// rounding are 0, so a field along x has exactly no y part.
    fn new(alpha: f64) -> Self {
        let (sin, cos) = alpha.sin_cos();
        let snap = |value: f64| if value.abs() < 1e-15 { 0.0 } else { value };
        Self {
            cos: snap(cos),
            sin: snap(sin),
        }
    }

    /// The share of a field along `self` that lies along `other`.
    fn along(self, other: Polarization) -> f64 {
        self.cos * other.cos + self.sin * other.sin
    }
}

/// A port mode as the solver sees it: where its waves are taken, in which
/// polarization, and its medium's wave impedance.
struct Port {
    terminal: Terminal,
    node: usize,
    polarization: Polarization,
    eta: f64,
    reference_impedance: f64,
}

/// When a run stops.
#[derive(Debug, Clone, Copy)]
enum StopCriterion {
    /// When the energy in the domain has decayed by `level_db` (negative)
    /// from its peak.
    EnergyDecay { level_db: f64 },
    /// After a fixed simulated time.
    Duration { time: f64 },
}

impl StopCriterion {
    fn from_settings(settings: &Settings) -> Self {
        match settings.choice("stop") {
            "duration" => StopCriterion::Duration {
                time: settings.number("duration"),
            },
            _ => StopCriterion::EnergyDecay {
                level_db: settings.number("level_db"),
            },
        }
    }
}

/// What a setup can set, in the order the GUI shows it.
fn settings() -> Vec<SettingSpec> {
    vec![
        SettingSpec::number(
            "cells_per_wavelength",
            "Cells per wavelength",
            Quantity::Dimensionless,
            20.0,
        )
        .min(0.0, false)
        .grouped("Mesh")
        .described(
            "Cells per shortest wavelength in each material, at the highest frequency of the \
             project range and the signals.",
        ),
        SettingSpec::number("min_cell_size", "Minimum cell size", Quantity::Length, 1e-5)
            .min(0.0, false)
            .grouped("Mesh")
            .described("No cell is smaller than this; edges closer together are merged."),
        SettingSpec::choice(
            "stop",
            "Stop when",
            &[
                ("energy_decay", "Energy has decayed"),
                ("duration", "Time has passed"),
            ],
        )
        .grouped("Stop"),
        SettingSpec::number("level_db", "Decay level", Quantity::Dimensionless, -40.0)
            .unit("dB")
            .max(0.0, false)
            .when("stop", &["energy_decay"])
            .grouped("Stop")
            .described("Stops once the energy in the domain is this far below its peak."),
        SettingSpec::number("duration", "Duration", Quantity::Time, 10e-9)
            .min(0.0, false)
            .when("stop", &["duration"])
            .grouped("Stop")
            .described("Stops after this much simulated time."),
        SettingSpec::number(
            "materials_step",
            "Material sampling step",
            Quantity::Time,
            1e-10,
        )
        .min(0.0, false)
        .grouped("Diagnostics")
        .described("How often the materials-over-time diagnostic samples the material properties."),
        SettingSpec::integer("frequency_points", "Frequency points", 1001)
            .min(1.0, true)
            .max(1_000_000.0, true)
            .grouped("Results")
            .described(
                "Frequencies of probe spectra and S-parameters, spread evenly over the project's \
                 frequencies of interest.",
            ),
    ]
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
    elements: Elements,
    grid: Grid,
    stop: StopCriterion,
    /// That the mesh resolves, Hz.
    max_frequency: f64,
    /// Of probe spectra and S-parameters, Hz.
    frequencies: Vec<f64>,
    /// Every port mode.
    ports: Vec<Port>,
}

impl<'a> Problem<'a> {
    fn new(input: &SolverInput<'a>) -> Result<Self, String> {
        let model = input.model;
        let settings = input.settings;
        let stop = StopCriterion::from_settings(settings);

        let extent = model
            .domain
            .extent
            .and_then(|extent| extent.along(Axis::Z))
            .ok_or("the domain has no extent")?;

        // Resolve the project band and the band of every signal the run
        // uses.
        let mut max_frequency = constant(
            &model.frequencies_of_interest.end,
            "the end of the frequencies of interest",
        )?;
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
            longest_signal = longest_signal
                .max(Waveform::of_model(input.project, model, excitation.signal)?.end());
        }
        // Bands and conversions may reach above both.
        if let Some(reach) = model.output_reach() {
            max_frequency = max_frequency.max(reach);
        }
        if max_frequency <= 0.0 {
            return Err("the highest frequency must be positive".into());
        }

        // Sample every material over the space it fills.
        let materials = Materials::new(input, model)?;
        let mut regions = vec![Vec::new(); materials.list.len()];
        regions[materials.index(model.domain.background)?].push((extent.start, extent.end));
        let mut objects = Vec::new();
        for object in &model.geometry {
            let Shape::Box { min, max } = &object.shape;
            let (Some(start), Some(end)) = (&min.z, &max.z) else {
                return Err("an object has no z coordinates".into());
            };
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

        let mut elements = Elements::new(input, model)?;
        let grid = Grid::build(
            &Layout {
                start: extent.start,
                end: extent.end,
                objects: &objects,
                sheets: &elements.positions(),
                background: media[materials.index(model.domain.background)?],
            },
            &MeshSettings {
                cells_per_wavelength: settings.number("cells_per_wavelength"),
                min_cell_size: settings.number("min_cell_size"),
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
        // Elements share no node with the general update.
        let general_node = |i: usize| {
            [i.checked_sub(1), (i < grid.h.len()).then_some(i)]
                .into_iter()
                .flatten()
                .any(|j| materials.list[grid.cells[j].material].general_electric())
        };
        elements.attach(&grid, general_node)?;
        let frequencies = spectral::linspace(
            constant(
                &model.frequencies_of_interest.start,
                "the start of the frequencies of interest",
            )?,
            constant(
                &model.frequencies_of_interest.end,
                "the end of the frequencies of interest",
            )?,
            settings.integer("frequency_points") as usize,
        );
        let mut ports = Vec::new();
        for excitation in &model.excitations {
            let (node, eta, reference_impedance) = match &excitation.kind {
                ExcitationKind::WaveguidePort {
                    face,
                    reference_impedance,
                    ..
                } => {
                    let (node, cell) = match face {
                        Face::ZMin => (grid.first, grid.first),
                        Face::ZMax => (grid.last, grid.last - 1),
                    };
                    let eta = grid.cells[cell].eta();
                    let reference_impedance = match reference_impedance {
                        Some(value) => constant(value, "a reference impedance")?,
                        None => eta,
                    };
                    (node, eta, reference_impedance)
                }
                // Its waves are referred to its own resistance.
                ExcitationKind::DiscretePort { .. } => {
                    let (sheet, resistance) = elements
                        .port(excitation.id)
                        .ok_or("a discrete port without its sheet")?;
                    (elements.list[sheet].node, resistance, resistance)
                }
                ExcitationKind::PlaneWave { .. }
                | ExcitationKind::VoltageSource { .. }
                | ExcitationKind::CurrentSource { .. } => continue,
            };
            for (index, Mode::Tem { polarization }) in excitation.kind.modes().iter().enumerate() {
                ports.push(Port {
                    terminal: Terminal::new(excitation.id, index),
                    node,
                    polarization: Polarization::new(constant(
                        &polarization.angle,
                        "a mode's polarization",
                    )?),
                    eta,
                    reference_impedance,
                });
            }
        }
        Ok(Self {
            model,
            materials,
            elements,
            grid,
            stop,
            max_frequency,
            frequencies,
            ports,
        })
    }

    /// Solves one terminal and returns what the recording made of it, and
    /// the solver's own diagnostics.
    fn solve(
        &self,
        input: &SolverInput,
        plan: &Plan,
        mesh: &FdtdMesh,
        terminal: Terminal,
        first: bool,
        context: &mut RunContext,
    ) -> Result<(recording::Run, Vec<DiagnosticResult<Array>>), SolverError> {
        let grid = &self.grid;
        let id = terminal.excitation;
        let excitation = self
            .model
            .excitations
            .iter()
            .find(|excitation| excitation.id == id)
            .ok_or_else(|| SolverError::Failed(format!("excitation {id} is not in the model")))?;
        let source = Source::new(grid, &self.elements, id, &excitation.kind, terminal.mode)
            .map_err(SolverError::Failed)?;
        let mut waveform = Waveform::of_model(input.project, self.model, excitation.signal)
            .map_err(SolverError::Failed)?;
        // Progress is worded in the project's time unit.
        let time_unit = input.project.units().time;
        let (time_scale, time_symbol) = (time_unit.si_factor(), time_unit.symbol());
        let mut run = plan.time_run(terminal, source.incident(), grid.dt);

        let materials = &self.materials;
        let failed = SolverError::Failed;
        let mut general = General::new(input, grid, materials).map_err(failed)?;
        let mut lumped = self
            .elements
            .run(input, (source.polarization.cos, source.polarization.sin))
            .map_err(failed)?;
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
        // The general point of each lossy scalar.
        let mut node_points = vec![None; nodes];
        let mut cell_points = vec![None; cells];
        for (k, point) in general.nodes.iter().enumerate() {
            node_points[point.index] = Some(k);
        }
        for (k, point) in general.cells.iter().enumerate() {
            cell_points[point.index] = Some(k);
        }
        let viewer = Viewer {
            mesh,
            polarization: source.polarization,
            source: (source.node, source.amplitude),
            driven: source.ideal.and(source.sheet),
            general_points: mesh
                .lossy
                .iter()
                .map(|point| match *point {
                    LossPoint::Node(i) => node_points[i],
                    LossPoint::Cell(j) => cell_points[j],
                    LossPoint::Element(_) => None,
                })
                .collect(),
        };
        let mut material_series =
            (first && materials.time_varying() && input.wants(diagnose::MATERIALS_OVER_TIME))
                .then(|| diagnose::MaterialSeries::new(input.settings.number("materials_step")));
        if let Some(series) = &mut material_series {
            series.record(grid, &general, 0.0);
        }
        let mut energy_series = input
            .wants(diagnose::ENERGY)
            .then(diagnose::EnergySeries::default);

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
        run.step(
            &viewer.view(&e, &h, &sigma, &general, &lumped, signal_now),
            Times {
                e: 0.0,
                h: -dt / 2.0,
            },
            signal_now,
        );

        let mut decayed = false;
        let mut taken = steps;
        let time_varying = materials.time_varying();
        // What time-varying materials gave the field, J/m².
        let mut modulation = 0.0;
        for n in 0..steps {
            let t = n as f64 * dt;
            if n % 64 == 0 {
                context.check()?;
            }

            // H to t + dt/2, from E at t.
            let half = t + dt / 2.0;
            if !general.is_empty() {
                general.half_step(materials, half).map_err(failed)?;
                if time_varying {
                    modulation += general.modulation(grid, &h, false);
                }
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
            let scattered = source.plane.as_ref().map(|plane| h[plane.cell]);

            // E to t + dt, from H at t + dt/2.
            let time = t + dt;
            let before = lumped.before(&e);
            if !general.is_empty() {
                general.whole_step(materials, time).map_err(failed)?;
                if time_varying {
                    modulation += general.modulation(grid, &e, true);
                }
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
            let signal_next = waveform.value(time).map_err(SolverError::Failed)?;
            if !self.elements.is_empty() {
                let drive = source.sheet.map(|sheet| {
                    (
                        sheet,
                        lumped.source(sheet, signal_now),
                        lumped.source(sheet, signal_next),
                    )
                });
                lumped
                    .step(grid, &mut e, &before, time, drive)
                    .map_err(failed)?;
            }
            source.correct_e(grid, &mut e, signal_half);
            for (value, pec) in e.iter_mut().zip(&grid.node_pec) {
                if *pec {
                    *value = 0.0;
                }
            }
            if grid.low == End::Periodic {
                e[nodes - 1] = e[0];
            }

            signal_now = signal_next;
            if materials.time_varying() {
                update_sigma(&mut sigma, &general);
            }
            if let Some(series) = &mut material_series {
                series.record(grid, &general, time);
            }
            // The recording sees the total field, also in the scattered-
            // field cell next to the source, beside the extent's end.
            if let Some(plane) = &source.plane {
                h[plane.cell] += source.incident_h(plane, signal_half);
            }
            run.step(
                &viewer.view(&e, &h, &sigma, &general, &lumped, signal_now),
                Times { e: time, h: half },
                signal_now,
            );
            if let (Some(plane), Some(scattered)) = (&source.plane, scattered) {
                h[plane.cell] = scattered;
            }

            if (decay.is_some() || energy_series.is_some()) && n % ENERGY_INTERVAL == 0 {
                let energy = energy(grid, &general, &e, &h) + lumped.energy(&e);
                peak_energy = peak_energy.max(energy);
                energy_db = 10.0 * (energy / peak_energy).log10();
                if let Some(series) = &mut energy_series {
                    series.record(time, energy);
                }
                if let Some(level) = decay
                    && time > signal_end
                    && (peak_energy == 0.0 || energy <= level * peak_energy)
                {
                    decayed = true;
                    taken = n + 1;
                    break;
                }
            }
            if n % PROGRESS_INTERVAL == 0 {
                // Unknown while the signal still feeds energy in.
                let fraction = match self.stop {
                    StopCriterion::Duration { .. } => Some(time / end_time),
                    StopCriterion::EnergyDecay { level_db } if time > signal_end => {
                        Some((energy_db / level_db).clamp(0.0, 1.0))
                    }
                    StopCriterion::EnergyDecay { .. } => None,
                };
                let shown = |seconds: f64| {
                    format!("{} {time_symbol}", significant(seconds / time_scale, 4))
                };
                context.report(Progress {
                    phase: Phase::Solving,
                    fraction: fraction.map(|fraction| fraction.min(1.0)),
                    terminal: Some(terminal),
                    message: match decay {
                        Some(_) => format!("t = {}, energy {energy_db:.1} dB", shown(time)),
                        None => format!("t = {} of {}", shown(time), shown(end_time)),
                    },
                });
            }
        }
        if decay.is_some() && !decayed {
            tracing::warn!(
                "excitation '{}' mode {}: the energy reached only {energy_db:.1} dB before the \
                 time limit",
                excitation.name,
                terminal.mode + 1
            );
        }

        context.report(Progress {
            terminal: Some(terminal),
            ..Progress::new(Phase::PostProcessing)
        });
        let books = lumped.totals(&e);
        let recorded = run.finish(
            energy(grid, &general, &e, &h) + books.stored,
            modulation + books.modulation,
            books.dissipated,
        );

        let mut diagnostics = Vec::new();
        if let Some(series) = material_series {
            diagnostics.push(series.finish(grid));
        }
        if let Some(series) = energy_series {
            let stop = match (decay, decayed) {
                (Some(_), true) => "the energy decayed",
                (Some(_), false) => "the time limit, before the energy decayed",
                (None, _) => "the duration",
            };
            diagnostics.push(series.finish(terminal, stop, taken));
        }
        Ok((recorded, diagnostics))
    }
}

/// The electromagnetic energy in the extent per unit area, J/m², with the
/// permittivities and permeabilities of the general points as they are now.
fn energy(grid: &Grid, general: &General, e: &[f64], h: &[f64]) -> f64 {
    let electric: f64 = (grid.first..=grid.last)
        .map(|i| grid.node_eps[i] * e[i] * e[i] * grid.dual[i])
        .sum();
    let magnetic: f64 = (grid.first..grid.last)
        .map(|j| grid.cells[j].mu * h[j] * h[j] * grid.h[j])
        .sum();
    // The general points' own values replace the grid's.
    let (nodes, cells) = general.absolutes();
    let nodes: f64 = nodes
        .filter(|&(i, _)| (grid.first..=grid.last).contains(&i))
        .map(|(i, eps)| (eps - grid.node_eps[i]) * e[i] * e[i] * grid.dual[i])
        .sum();
    let cells: f64 = cells
        .filter(|&(j, _)| (grid.first..grid.last).contains(&j))
        .map(|(j, mu)| (mu - grid.cells[j].mu) * h[j] * h[j] * grid.h[j])
        .sum();
    (electric + magnetic + nodes + cells) / 2.0
}

/// How a run's wave comes in: through a one-sided total-field/scattered-
/// field plane, where the incident wave exists only on the total-field
/// side, or from a discrete port's or an ideal source's sheet.
struct Source {
    /// The node the wave enters at: the first total-field node, or the
    /// sheet's.
    node: usize,
    /// Peak E of the incident wave, V/m; for a port, V_s/2 = √R; 0 for an
    /// ideal source.
    amplitude: f64,
    /// The wave impedance it comes in with, Ω; a port's resistance.
    eta: f64,
    polarization: Polarization,
    plane: Option<Plane>,
    /// The driven port's or source's sheet, among the elements.
    sheet: Option<usize>,
    /// An ideal source's peak value and unit.
    ideal: Option<(f64, &'static str)>,
}

/// A total-field/scattered-field plane at a face.
struct Plane {
    /// The scattered-field cell next to the first total-field node.
    cell: usize,
    /// +1 for a wave along +z, −1 along −z.
    direction: f64,
    /// How much earlier the wave reaches the scattered-field cell's center,
    /// half a cell upstream, than the node, s.
    lead: f64,
}

impl Source {
    /// The source of `mode` of an excitation (0 for a plane wave).
    fn new(
        grid: &Grid,
        elements: &Elements,
        id: ExcitationId,
        kind: &ExcitationKind<ExpressionValue>,
        mode: usize,
    ) -> Result<Self, String> {
        let polarization_of = |modes: &[Mode<ExpressionValue>]| {
            let Mode::Tem { polarization } = modes
                .get(mode)
                .ok_or_else(|| format!("the port has no mode {}", mode + 1))?;
            Ok::<_, String>(Polarization::new(constant(
                &polarization.angle,
                "a mode's polarization",
            )?))
        };
        let (forward, polarization, amplitude) = match kind {
            ExcitationKind::PlaneWave {
                direction,
                polarization,
                amplitude,
            } => {
                let (k, e) = plane_wave_vectors(
                    constant(&direction.theta, "the direction")?,
                    constant(&direction.phi, "the direction")?,
                    constant(&polarization.angle, "the polarization")?,
                );
                (
                    k[2] > 0.0,
                    Polarization::new(e[1].atan2(e[0])),
                    Some(constant(amplitude, "the amplitude")?),
                )
            }
            ExcitationKind::WaveguidePort { face, modes, .. } => {
                (*face == Face::ZMin, polarization_of(modes)?, None)
            }
            ExcitationKind::DiscretePort { modes, .. } => {
                let (sheet, resistance) = elements
                    .port(id)
                    .ok_or("a discrete port without its sheet")?;
                return Ok(Self {
                    node: elements.list[sheet].node,
                    // V_s = 2√R at the signal's peak brings in a = 1.
                    amplitude: resistance.sqrt(),
                    eta: resistance,
                    polarization: polarization_of(modes)?,
                    plane: None,
                    sheet: Some(sheet),
                    ideal: None,
                });
            }
            ExcitationKind::VoltageSource { voltage: peak, .. }
            | ExcitationKind::CurrentSource { current: peak, .. } => {
                let (sheet, angle) = elements.source(id).ok_or("a source without its sheet")?;
                let unit = match kind {
                    ExcitationKind::VoltageSource { .. } => "V",
                    _ => "A",
                };
                return Ok(Self {
                    node: elements.list[sheet].node,
                    amplitude: 0.0,
                    eta: 1.0,
                    polarization: Polarization::new(angle),
                    plane: None,
                    sheet: Some(sheet),
                    ideal: Some((constant(peak, "the source's amplitude")?, unit)),
                });
            }
        };
        // Enter at the face's node; the model makes sure the face is open,
        // so a PML lies behind it.
        let (node, cell, total_cell, sign) = match forward {
            true if grid.first > 0 => (grid.first, grid.first - 1, grid.first, 1.0),
            false if grid.last + 1 < grid.nodes() => (grid.last, grid.last, grid.last - 1, -1.0),
            _ => return Err("the excitation must enter through an open face".into()),
        };
        let medium = grid.cells[total_cell];
        if medium.pec {
            return Err("the excitation enters through a perfect conductor".into());
        }
        Ok(Self {
            node,
            // A port launches 1 √(W/m²) at the signal's peak: E = √η.
            amplitude: amplitude.unwrap_or_else(|| medium.eta().sqrt()),
            eta: medium.eta(),
            polarization,
            plane: Some(Plane {
                cell,
                direction: sign,
                lead: grid.h[cell] / (2.0 * medium.speed()),
            }),
            sheet: None,
            ideal: None,
        })
    }

    /// What the run brings in, for the recording.
    fn incident(&self) -> Incident {
        match self.ideal {
            Some((amplitude, unit)) => Incident::Source { amplitude, unit },
            None => Incident::Wave {
                amplitude: self.amplitude,
                eta: self.eta,
            },
        }
    }

    /// The signal at the scattered-field cell's center, where H is
    /// corrected, at `time`; 0 without a plane.
    fn h_signal(&self, waveform: &mut Waveform, time: f64) -> Result<f64, String> {
        match &self.plane {
            Some(plane) => waveform.value(time + plane.lead),
            None => Ok(0.0),
        }
    }

    fn correct_h(&self, grid: &Grid, h: &mut [f64], signal: f64) {
        if let Some(plane) = &self.plane {
            h[plane.cell] += plane.direction * grid.db[plane.cell] * self.amplitude * signal;
        }
    }

    /// The incident H at the scattered-field cell, for `signal` there.
    fn incident_h(&self, plane: &Plane, signal: f64) -> f64 {
        plane.direction * self.amplitude * signal / self.eta
    }

    fn correct_e(&self, grid: &Grid, e: &mut [f64], signal: f64) {
        if let Some(plane) = &self.plane {
            e[self.node] += plane.direction * grid.cb[self.node] * self.incident_h(plane, signal);
        }
    }
}

/// `value` with `digits` significant digits and no exponent: `0.004744`,
/// `12.35`, `1235`.
fn significant(value: f64, digits: i32) -> String {
    if value == 0.0 || !value.is_finite() {
        return format!("{value}");
    }
    let magnitude = value.abs().log10().floor() as i32;
    let decimals = (digits - 1 - magnitude).max(0) as usize;
    format!("{value:.decimals$}")
}

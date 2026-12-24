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

mod currents;
mod diagnose;
mod elements;
mod frequency;
mod general;
mod grid;
mod medium;
mod sampling;
#[cfg(test)]
mod tests;

use crate::{
    data::{
        capability::{
            Capabilities, CellShape, ExcitationType, MesherCapabilities, MesherInfo, OutputType,
            SignalType, SolverInfo,
        },
        domain::{Boundary, Dimension, Face},
        excitation::{
            ExcitationCopy, ExcitationKind, FieldData, Mode, Terminal, plane_wave_vectors,
        },
        field::Quantity,
        geometry::Axis,
        material::{MaterialId, MaterialKind},
        model::{Model, ModelExcitation},
        object::ShapeKind,
        setting::{SettingSpec, Settings},
        shapes::Outline,
        signal::SignalId,
    },
    expressions::engine::ExpressionValue,
    jobs::{
        Phase, Progress,
        results::{Array, DiagnosticResult, Results},
        solver::{Mesher, RunContext, Solver, SolverError, SolverInput},
    },
    recording::{self, Incident, Plan, Times, spectral},
    waveform::Waveform,
};
use currents::Densities;
pub use frequency::Fdfd1d;
use general::General;
use grid::{End, Grid, Layout, MeshSettings};
use medium::{C_0, Material, Materials, Medium, SPACE_SAMPLES};
use odezva_fdtd::{elements::Elements, stop};
use sampling::{Driven, FdtdMesh, LossPoint, Viewer};
use std::{collections::HashMap, f64::consts::FRAC_PI_2};

/// Steps between energy checks of the energy-decay criterion.
const ENERGY_INTERVAL: usize = 16;
/// Steps between progress reports.
const PROGRESS_INTERVAL: usize = 1000;
/// A run never takes more steps than this.
const MAX_STEPS: usize = 20_000_000;

/// The share of a run's arithmetic its extrapolation checks may take.
#[cfg(not(test))]
fn check_share() -> f64 {
    0.1
}

#[cfg(test)]
thread_local! {
    /// Tests lift the limit to check small runs.
    pub(crate) static CHECK_SHARE: std::cell::Cell<f64> = const { std::cell::Cell::new(0.1) };
}

#[cfg(test)]
fn check_share() -> f64 {
    CHECK_SHARE.with(|share| share.get())
}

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
                booleans: false,
                sheets: false,
                wires: false,
                meshes: false,
                dispersion: true,
                loss_tangent: true,
                anisotropic_materials: true,
                lossy_metal: true,
                ferrites: false,
                nonlinear_materials: true,
                dispersion_tables: true,
                touchstone_blocks: true,
                multiport_blocks: false,
                circuits: true,
                output_bands: true,
                conversion: true,
                lumped_elements: true,
                diodes: true,
                simultaneous: true,
                mesh_rules: false,
                fixed_mesh: false,
                boundaries: vec![
                    Boundary::Electric,
                    Boundary::Magnetic,
                    Boundary::Open,
                    Boundary::Periodic,
                ],
                shapes: vec![ShapeKind::Box],
                excitations: vec![
                    PlaneWave,
                    WaveguidePort,
                    DiscretePort,
                    VoltageSource,
                    CurrentSource,
                    CurrentDensity,
                    FieldSource,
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
                    PortSignals,
                ],
            },
            settings: settings(),
            diagnostics: [diagnose::specs(), recording::diagnostics()].concat(),
            mesher: Some(MESHER.into()),
            gpu: crate::data::capability::GpuUse::None,
            // It runs on one thread.
            cores: crate::data::capability::CoreUse::One,
        }
    }

    fn mesher(&self) -> Option<std::sync::Arc<dyn Mesher>> {
        Some(std::sync::Arc::new(Rectilinear1d))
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
        let axes = problem.axes(input).map_err(SolverError::Failed)?;
        let mut mesh = FdtdMesh::new(
            &problem.grid,
            [
                &problem.materials,
                problem
                    .cross
                    .as_ref()
                    .map_or(&problem.materials, |(cross, _)| cross),
            ],
            &problem.ports,
            &problem.elements,
            axes,
        );
        let plan = Plan::new(input, &mut mesh, problem.frequencies.clone())
            .map_err(SolverError::Failed)?;
        let every = fourier_every(
            input.settings,
            problem.grid.dt,
            plan.top_frequency(),
            problem.max_frequency,
            input.model.nonlinear().is_empty() && !problem.elements.time_varying(),
        )
        .map_err(SolverError::Failed)?;
        tracing::info!("Fourier transforms sample every {every} steps");
        let plan = plan.sampling_every(every);
        if let Some(diagnostic) = results
            .diagnostics
            .iter_mut()
            .find(|d| d.id == diagnose::MESH)
        {
            plan.describe_monitors(problem.grid.dt, diagnostic);
        }
        if let Some(together) = problem.together(input).map_err(SolverError::Failed)? {
            let (run, diagnostics) =
                problem.solve(input, &plan, &mesh, &together, true, context)?;
            results.outputs.extend(run.outputs);
            results.diagnostics.extend(diagnostics);
            results.diagnostics.extend(run.diagnostics);
            results.warnings.extend(run.warnings);
            return Ok(results);
        }
        let mut columns = HashMap::new();
        let selected = input.setup.setup.excitations().unwrap_or_default();
        for (index, terminal) in problem.model.terminals(selected).into_iter().enumerate() {
            let alone = problem.alone(terminal).map_err(SolverError::Failed)?;
            let (run, diagnostics) =
                problem.solve(input, &plan, &mesh, &alone, index == 0, context)?;
            results.outputs.extend(run.outputs);
            results.diagnostics.extend(diagnostics);
            results.diagnostics.extend(run.diagnostics);
            results.warnings.extend(run.warnings);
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

    /// Turned by `angle`, radians, from +x towards +y.
    fn turned(self, angle: f64) -> Self {
        Self::new(self.sin.atan2(self.cos) + angle)
    }
}

/// Whether drives lie along more than one axis, so a run needs both.
fn needs_two_axes(drivers: &[Driver]) -> bool {
    let Some(first) = drivers.first() else {
        return false;
    };
    let axis = first.source.polarization;
    drivers
        .iter()
        .any(|driver| (driver.source.polarization.along(axis).abs() - 1.0).abs() > 1e-9)
}

/// One of a run's two scalar systems: E along `polarization`, H along
/// ẑ × it. In isotropic media the two are independent, so each steps on its
/// own with its own share of each drive.
struct RunAxis<'a> {
    /// Its own: the same mesh and step, with what anisotropic materials
    /// show a field along it.
    grid: &'a Grid,
    materials: &'a Materials,
    /// Each driver's share along it: cos of the angle between them for a
    /// wave, a port or a current density; 1 for an ideal source, whose sheet
    /// has its own sign.
    shares: Vec<f64>,
    general: General,
    lumped: elements::Run<'a>,
    densities: &'a Densities,
    /// Each driver's value at the last half step, for its current density.
    currents: Vec<f64>,
    e: Vec<f64>,
    h: Vec<f64>,
    /// Each node's conductivity, for the current density.
    sigma: Vec<f64>,
    /// What time-varying materials gave the field, J/m².
    modulation: f64,
    polarization: Polarization,
}

impl<'a> RunAxis<'a> {
    fn new(
        input: &SolverInput,
        problem: &'a Problem,
        drivers: &[Driver],
        (index, polarization): (usize, Polarization),
    ) -> Result<Self, String> {
        // With anisotropic materials the second axis is y, with its own.
        let (grid, materials) = match (&problem.cross, index) {
            (Some((materials, grid)), 1) => (grid, materials),
            _ => (&problem.grid, &problem.materials),
        };
        let general = General::new(input, grid, materials)?;
        let signs = problem
            .elements
            .signs((polarization.cos, polarization.sin))?;
        let lumped = problem.elements.run(input, signs)?;
        let shares = drivers
            .iter()
            .map(|driver| match driver.source.ideal {
                Some(_) if driver.source.density.is_none() => 1.0,
                _ => driver.source.polarization.along(polarization),
            })
            .collect();
        let mut sigma: Vec<f64> = (0..grid.nodes())
            .map(|i| grid.node_sigma_material(i))
            .collect();
        for (i, value) in general.node_sigma() {
            sigma[i] = value;
        }
        Ok(Self {
            grid,
            materials,
            shares,
            general,
            lumped,
            densities: &problem.densities,
            currents: vec![0.0; drivers.len()],
            e: vec![0.0; grid.nodes()],
            h: vec![0.0; grid.h.len()],
            sigma,
            modulation: 0.0,
            polarization,
        })
    }

    /// H to `half`, from E: each drive's value now is `now`.
    fn step_h(
        &mut self,
        drivers: &[Driver],
        now: &[f64],
        half: f64,
        time_varying: bool,
    ) -> Result<(), String> {
        let Self {
            grid,
            materials,
            e,
            h,
            general,
            modulation,
            shares,
            ..
        } = self;
        if !general.is_empty() {
            general.half_step(materials, half)?;
            if time_varying {
                *modulation += general.modulation(grid, h, false);
            }
            general.step_h(grid, e, h)?;
        }
        for j in 0..h.len() {
            h[j] = grid.da[j] * h[j] - grid.db[j] * (e[j + 1] - e[j]);
        }
        general.store_h(h);
        for ((driver, &value), &share) in drivers.iter().zip(now).zip(shares.iter()) {
            driver.source.correct_h(grid, h, share * value);
        }
        Ok(())
    }

    /// E to `time`, from H, for the drives' values now, next and at the
    /// half step between.
    #[allow(clippy::too_many_arguments)]
    fn step_e(
        &mut self,
        drivers: &[Driver],
        (now, next, halves): (&[f64], &[f64], &[f64]),
        time: f64,
        (time_varying, elements): (bool, bool),
    ) -> Result<(), String> {
        let Self {
            grid,
            materials,
            e,
            h,
            general,
            lumped,
            densities,
            currents,
            sigma,
            modulation,
            shares,
            ..
        } = self;
        let before = elements::gather(lumped, e);
        // Each current density's K at the half step, A/m, as the mean of
        // its drive now and next.
        let mut impressed = None;
        for (index, (driver, &share)) in drivers.iter().zip(shares.iter()).enumerate() {
            let Some(density) = driver.source.density else {
                continue;
            };
            let value = (now[index] + next[index]) / 2.0;
            currents[index] = value;
            let k = impressed.get_or_insert_with(|| vec![0.0; e.len()]);
            for &(i, peak) in &densities.list[density].nodes {
                k[i] += share * value * peak;
            }
        }
        if !general.is_empty() {
            general.whole_step(materials, time)?;
            if time_varying {
                *modulation += general.modulation(grid, e, true);
            }
            general.step_e(grid, e, h, impressed.as_deref())?;
        }
        let (nodes, cells) = (e.len(), h.len());
        for i in 1..nodes - 1 {
            e[i] = grid.ca[i] * e[i] - grid.cb[i] * (h[i] - h[i - 1]);
        }
        if let Some(k) = &impressed {
            for (i, &k) in k.iter().enumerate().filter(|&(_, &k)| k != 0.0) {
                e[i] -= grid.cb[i] * k;
            }
        }
        let left = match grid.low {
            End::Periodic => h[cells - 1],
            _ => 0.0,
        };
        e[0] = grid.ca[0] * e[0] - grid.cb[0] * (h[0] - left);
        e[nodes - 1] =
            grid.ca[nodes - 1] * e[nodes - 1] - grid.cb[nodes - 1] * (0.0 - h[cells - 1]);
        general.store_e(e);
        if elements {
            let drive: Vec<_> = drivers
                .iter()
                .zip(shares.iter())
                .zip(now.iter().zip(next))
                .filter_map(|((driver, &share), (&v0, &v1))| {
                    let sheet = driver.source.sheet?;
                    Some((
                        sheet,
                        lumped.source(sheet, share * v0),
                        lumped.source(sheet, share * v1),
                    ))
                })
                .collect();
            let mut sheets = elements::gather(lumped, e);
            let cb = elements::gather(lumped, &grid.cb);
            lumped.step(grid.dt, &cb, &mut sheets, &before, time, &drive)?;
            elements::scatter(lumped, &sheets, e);
        }
        for ((driver, &value), &share) in drivers.iter().zip(halves).zip(shares.iter()) {
            driver.source.correct_e(grid, e, share * value);
        }
        for (value, pec) in e.iter_mut().zip(&grid.node_pec) {
            if *pec {
                *value = 0.0;
            }
        }
        if grid.low == End::Periodic {
            e[nodes - 1] = e[0];
        }
        if time_varying {
            for (i, value) in general.node_sigma() {
                sigma[i] = value;
            }
        }
        Ok(())
    }

    /// H in each drive's scattered-field cell, before the incident wave is
    /// added for the recording.
    fn scattered(&self, drivers: &[Driver]) -> Vec<Option<f64>> {
        drivers
            .iter()
            .map(|driver| driver.source.plane.as_ref().map(|plane| self.h[plane.cell]))
            .collect()
    }

    /// Adds each drive's incident H in its scattered-field cell.
    fn add_incident(&mut self, drivers: &[Driver], halves: &[f64]) {
        for ((driver, &value), &share) in drivers.iter().zip(halves).zip(&self.shares) {
            if let Some(plane) = &driver.source.plane {
                self.h[plane.cell] += driver.source.incident_h(plane, share * value);
            }
        }
    }

    /// Puts back what [`Self::scattered`] took.
    fn restore(&mut self, drivers: &[Driver], scattered: &[Option<f64>]) {
        for (driver, scattered) in drivers.iter().zip(scattered).rev() {
            if let (Some(plane), Some(scattered)) = (&driver.source.plane, scattered) {
                self.h[plane.cell] = *scattered;
            }
        }
    }

    /// The energy its fields hold, J/m².
    fn energy_fields(&self) -> f64 {
        energy(self.grid, &self.general, &self.e, &self.h)
    }

    /// The energy its fields and elements hold, J/m².
    fn energy(&self) -> f64 {
        self.energy_fields() + self.lumped.energy(&elements::gather(&self.lumped, &self.e))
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
    /// s: the reference plane's distance over the phase speed at the face.
    reference_delay: f64,
}

/// When a run stops.
#[derive(Debug, Clone, Copy)]
enum StopCriterion {
    /// When the energy in the domain has decayed by `level_db` (negative)
    /// from its peak, or earlier once the extrapolated spectra move less
    /// than `extrapolate` (an amplitude ratio) between checks.
    /// `time_limit` is the longest the run may take, if set.
    EnergyDecay {
        level_db: f64,
        extrapolate: Option<f64>,
        time_limit: Option<f64>,
    },
    /// After a fixed simulated time.
    Duration { time: f64 },
}

impl StopCriterion {
    /// A fixed duration of 0 for a solver without the stop settings.
    fn from_settings(settings: &Settings) -> Self {
        if !settings.has("stop") {
            return StopCriterion::Duration { time: 0.0 };
        }
        match settings.choice("stop") {
            "duration" => StopCriterion::Duration {
                time: settings.number("duration"),
            },
            _ => StopCriterion::EnergyDecay {
                level_db: settings.number("level_db"),
                extrapolate: (settings.choice("extrapolate") == "on")
                    .then(|| settings.number("extrapolation_db")),
                time_limit: odezva_fdtd::stop::time_limit(settings),
            },
        }
    }
}

/// The id of the mesher the 1D FDTD meshes with.
const MESHER: &str = "rectilinear_1d";

/// Breakpoints at object edges, then uniform cells between them as fine as
/// each material needs: what the 1D FDTD steps on.
pub struct Rectilinear1d;

impl Mesher for Rectilinear1d {
    fn info(&self) -> MesherInfo {
        MesherInfo {
            id: MESHER.into(),
            name: "1D rectilinear".into(),
            version: env!("APP_VERSION").into(),
            description: "Nodes at every object edge, merged when closer than the minimum cell \
                size, and uniform cells between them no longer than the shortest wavelength in \
                their material over the cells per wavelength. The time step follows from the \
                smallest cell."
                .into(),
            capabilities: MesherCapabilities {
                dimensions: vec![Dimension::One],
                cells: CellShape::Rectilinear,
                graded: true,
                conforming: true,
            },
            settings: mesh_settings(),
        }
    }

    fn mesh(&self, input: &SolverInput) -> Result<DiagnosticResult<Array>, SolverError> {
        let problem = Problem::new(input).map_err(SolverError::Failed)?;
        let mut diagnostic = diagnose::mesh(&problem.grid, problem.max_frequency);
        let axes = problem.axes(input).map_err(SolverError::Failed)?;
        let mut mesh = FdtdMesh::new(
            &problem.grid,
            [
                &problem.materials,
                problem
                    .cross
                    .as_ref()
                    .map_or(&problem.materials, |(cross, _)| cross),
            ],
            &problem.ports,
            &problem.elements,
            axes,
        );
        Plan::new(input, &mut mesh, problem.frequencies.clone())
            .map_err(SolverError::Failed)?
            .describe_monitors(problem.grid.dt, &mut diagnostic);
        Ok(diagnostic)
    }
}

/// The mesher's settings, which the solver's start with.
fn mesh_settings() -> Vec<SettingSpec> {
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
    ]
}

/// What a setup can set, in the order the GUI shows it.
fn settings() -> Vec<SettingSpec> {
    let mut settings = mesh_settings();
    settings.extend([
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
            .described(
                "Stops once the energy in the domain is this far below its peak or, with a \
                 plane wave, below what is left once the wave has crossed the domain.",
            ),
        SettingSpec::choice(
            "extrapolate",
            "Extrapolate",
            &[("off", "Off"), ("on", "When the spectra settle")],
        )
        .when("stop", &["energy_decay"])
        .grouped("Stop")
        .described(
            "Stops earlier once the S-parameters, probe and source spectra, completed from the \
             modes their signals ring with, settle between two checks. Needs a linear, \
             time-invariant structure.",
        ),
        SettingSpec::number(
            "extrapolation_db",
            "Spectrum change",
            Quantity::Dimensionless,
            -40.0,
        )
        .unit("dB")
        .max(0.0, false)
        .when("extrapolate", &["on"])
        .grouped("Stop")
        .described(
            "How little the completed spectra may still change between two checks, against \
             their largest value: −40 dB is 1 %.",
        ),
    ]);
    settings.extend(stop::time_limit_settings());
    settings.extend([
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
        SettingSpec::choice(
            "excitation",
            "Excitation",
            &[
                ("broadband", "The excitations' signals"),
                ("tone_sweep", "A tone per frequency"),
            ],
        )
        .grouped("Results")
        .described(
            "A tone sweep drives one run per frequency with a narrow Gaussian there, instead of \
             the excitations' signals, and keeps only that frequency of each run: conversion \
             orders cannot overlap however wide the frequencies of interest are.",
        ),
        SettingSpec::integer("tones", "Tones", 21)
            .min(2.0, true)
            .max(10_000.0, true)
            .when("excitation", &["tone_sweep"])
            .grouped("Results")
            .described(
                "Runs per excitation, at frequencies spread evenly over the frequencies of \
                 interest; they replace the frequency points.",
            ),
        SettingSpec::integer("frequency_points", "Frequency points", 1001)
            .min(1.0, true)
            .max(1_000_000.0, true)
            .grouped("Results")
            .described(
                "Frequencies of probe spectra and S-parameters, spread evenly over the project's \
                 frequencies of interest.",
            ),
        SettingSpec::choice(
            "fourier_sampling",
            "Fourier sampling",
            &[
                ("every_step", "Every step"),
                ("auto", "Automatic"),
                ("every", "Every n steps"),
            ],
        )
        .grouped("Results")
        .described(
            "How often the running Fourier transforms of spectra, S-parameters, field monitors \
             and the energy balance take a sample. Automatic takes one per quarter period of the \
             highest frequency in the run, which loses nothing when the fields hold nothing \
             above three times it; diodes, nonlinear and time-varying materials or elements make \
             harmonics, so with them it takes every step.",
        ),
        SettingSpec::integer("fourier_every", "Sample every", 4)
            .min(1.0, true)
            .max(1_000_000.0, true)
            .when("fourier_sampling", &["every"])
            .grouped("Results")
            .described(
                "Steps between samples. The run fails if the sampling cannot resolve the \
                 highest frequency it transforms at.",
            ),
    ]);
    settings
}

/// What automatic Fourier sampling resolves, as a multiple of the highest
/// frequency in the run: four samples per its period.
const AUTO_SAMPLES_PER_PERIOD: f64 = 4.0;

/// Every how many steps of `dt` the running transforms take a sample, as
/// the setup asks: `top` is the highest frequency they transform at,
/// `highest` that of the run's signals, and `linear` whether the structure
/// is linear and time-invariant.
fn fourier_every(
    settings: &Settings,
    dt: f64,
    top: f64,
    highest: f64,
    linear: bool,
) -> Result<usize, String> {
    match settings.choice("fourier_sampling") {
        "auto" if linear => {
            let fastest = top.max(highest);
            Ok(((1.0 / (AUTO_SAMPLES_PER_PERIOD * fastest * dt)).floor() as usize).max(1))
        }
        "every" => {
            let every = settings.integer("fourier_every").max(1) as usize;
            let nyquist = 1.0 / (2.0 * every as f64 * dt);
            if nyquist <= top {
                return Err(format!(
                    "Fourier sampling every {every} steps of {dt:.3e} s resolves up to \
                     {nyquist:.4e} Hz, below the highest frequency the run transforms at, \
                     {top:.4e} Hz; sample more often"
                ));
            }
            Ok(every)
        }
        _ => Ok(1),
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
    /// As E along x sees them, or along any axis when no material is
    /// anisotropic.
    materials: Materials,
    elements: Elements,
    densities: Densities,
    grid: Grid,
    /// With anisotropic materials, the materials and grid E along y sees,
    /// on the same mesh and time step; runs then hold x and y.
    cross: Option<(Materials, Grid)>,
    stop: StopCriterion,
    /// That the mesh resolves, Hz.
    max_frequency: f64,
    /// Of probe spectra and S-parameters, Hz.
    frequencies: Vec<f64>,
    /// With a tone sweep, each tone's half band, Hz.
    tone_half_band: Option<f64>,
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
            .clone()
            .and_then(|extent| extent.along(Axis::Z))
            .ok_or("the domain has no extent")?;

        // Resolve the project band and the band of every signal the run
        // uses.
        let mut max_frequency = constant(
            &model.frequencies_of_interest.end,
            "the end of the frequencies of interest",
        )?
        .max(model.mesh_frequency.unwrap_or(0.0));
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
        // A tone sweep drives each run with a Gaussian narrower than the
        // modulation, so the orders stay apart: a quarter of the lowest
        // modulation frequency either side, or half the tones' spacing.
        let (start, end) = (
            constant(
                &model.frequencies_of_interest.start,
                "the start of the frequencies of interest",
            )?,
            constant(
                &model.frequencies_of_interest.end,
                "the end of the frequencies of interest",
            )?,
        );
        let tones = (settings.has("excitation") && settings.choice("excitation") == "tone_sweep")
            .then(|| settings.integer("tones").max(2) as usize);
        let tone_half_band = tones.map(|tones| {
            let modulation = model
                .outputs
                .iter()
                .filter_map(|output| output.kind.spectral().1?.modulation_frequency.constant())
                .filter(|&f| f > 0.0)
                .fold(f64::INFINITY, f64::min);
            let spacing = (end - start) / (tones - 1) as f64;
            let half = (modulation / 4.0).min(spacing / 2.0);
            if half > 0.0 { half } else { modulation / 4.0 }
        });
        if let Some(half) = tone_half_band {
            if !(half.is_finite() && half > 0.0) {
                return Err("a tone sweep needs frequencies of interest wider than 0".into());
            }
            max_frequency = max_frequency.max(end + half);
            longest_signal =
                longest_signal.max(Waveform::gaussian(start - half, start + half).end());
        }
        // Drives start late by their delays and phases.
        longest_signal += model
            .drive_delays(&input.setup.setup)?
            .into_iter()
            .fold(0.0, f64::max);
        // Bands and conversions may reach above both.
        if let Some(reach) = model.output_reach() {
            max_frequency = max_frequency.max(reach);
        }
        if max_frequency <= 0.0 {
            return Err("the highest frequency must be positive".into());
        }

        // Sample every material over the space it fills.
        let materials = Materials::new(input, model, Axis::X)?;
        let anisotropic = model.materials.iter().any(|material| match &material.kind {
            MaterialKind::Normal(normal) => normal.is_anisotropic(),
            MaterialKind::Pec | MaterialKind::LossyMetal(_) => false,
        });
        let cross_materials = anisotropic
            .then(|| Materials::new(input, model, Axis::Y))
            .transpose()?;
        let mut regions = vec![Vec::new(); materials.list.len()];
        regions[materials.index(model.domain.background)?].push((extent.start, extent.end));
        let mut objects = Vec::new();
        for object in &model.geometry {
            let material = materials.index(object.material)?;
            let parts = object
                .body
                .union_parts()
                .ok_or_else(|| format!("object '{}' is a boolean", object.name))?;
            for part in parts {
                let Some(Outline::Interval { start, end }) = part.outline(Dimension::One) else {
                    return Err(format!("object '{}' has no constant interval", object.name));
                };
                regions[material].push((start, end));
                objects.push((start, end, material));
            }
        }
        let duration = match stop {
            StopCriterion::Duration { time } => time,
            StopCriterion::EnergyDecay { .. } => {
                2.0 * longest_signal + SAMPLED_TRANSITS * (extent.end - extent.start) / C_0
            }
        };
        // Each interval sampled evenly along z.
        let samples: Vec<Vec<[f64; 3]>> = regions
            .iter()
            .map(|intervals| {
                let last = (SPACE_SAMPLES - 1) as f64;
                intervals
                    .iter()
                    .flat_map(|&(a, b)| {
                        (0..SPACE_SAMPLES).map(move |n| [0.0, 0.0, a + (b - a) * n as f64 / last])
                    })
                    .collect()
            })
            .collect();
        let mut media = materials.media(input, &samples, duration, max_frequency)?;
        let mut cross_media = match &cross_materials {
            Some(cross) => Some(cross.media(input, &samples, duration, max_frequency)?),
            None => None,
        };
        // Both axes share a mesh: the slower medium sizes it.
        if let Some(cross) = &mut cross_media {
            for (along_x, along_y) in media.iter_mut().zip(cross.iter_mut()) {
                let index = along_x.max_index.max(along_y.max_index);
                let natural = along_x.natural.max(along_y.natural);
                for medium in [along_x, along_y] {
                    medium.max_index = index;
                    medium.natural = natural;
                }
            }
        }

        let mut elements = Elements::new(input, model)?;
        let mut densities = Densities::new(model)?;
        let mut sheets = elements::positions(&elements);
        sheets.extend(densities.positions());
        // Where masked arrays' cells would end with every cell there.
        sheets.extend(&model.mask_planes.z);
        // Field sources' planes.
        for excitation in &model.excitations {
            if let ExcitationKind::FieldSource { position, .. } = &excitation.kind {
                sheets.push(constant(
                    position.z.as_ref().ok_or("a field source needs z")?,
                    "a field source's z",
                )?);
            }
        }
        let mesh_settings = MeshSettings {
            cells_per_wavelength: settings.number("cells_per_wavelength"),
            min_cell_size: settings.number("min_cell_size"),
            max_frequency,
        };
        let boundaries = (model.domain.boundaries.z_min, model.domain.boundaries.z_max);
        let background = materials.index(model.domain.background)?;
        let build = |media: &[Medium], dt: Option<f64>| {
            let objects: Vec<_> = objects
                .iter()
                .map(|&(start, end, material)| (start, end, media[material]))
                .collect();
            Grid::build(
                &Layout {
                    start: extent.start,
                    end: extent.end,
                    objects: &objects,
                    sheets: &sheets,
                    background: media[background],
                },
                &mesh_settings,
                boundaries,
                dt,
            )
        };
        let mut grid = build(&media, None)?;
        let cross = match (cross_materials, &cross_media) {
            (Some(cross_materials), Some(cross_media)) => {
                let mut cross_grid = build(cross_media, None)?;
                // One time step for both: the shorter.
                if cross_grid.dt < grid.dt {
                    grid = build(&media, Some(cross_grid.dt))?;
                } else if grid.dt < cross_grid.dt {
                    cross_grid = build(cross_media, Some(grid.dt))?;
                }
                Some((cross_materials, cross_grid))
            }
            _ => None,
        };

        // The PML and the sources assume a constant medium at open faces.
        let faces = [
            (grid.first > 0, grid.first, "z_min"),
            (grid.last + 1 < grid.nodes(), grid.last - 1, "z_max"),
        ];
        for (open, cell, face) in faces {
            let material = &materials.list[grid.cells[cell].material];
            // The list keeps the model's order.
            if open
                && let MaterialKind::Normal(normal) =
                    &model.materials[grid.cells[cell].material].kind
                && normal.is_anisotropic()
            {
                return Err(format!(
                    "material '{}' is anisotropic and touches the open face {face}, whose \
                     waves need one impedance; add padding of another background or an object",
                    material.name
                ));
            }
            if open && (material.general_electric() || material.general_magnetic()) {
                return Err(format!(
                    "material '{}' touches the open face {face}, which needs a constant, \
                     linear, non-dispersive material; add padding of another background or an \
                     object",
                    material.name
                ));
            }
        }
        // A field source's plane needs a medium its wave crosses unchanged.
        for excitation in &model.excitations {
            let ExcitationKind::FieldSource { position, .. } = &excitation.kind else {
                continue;
            };
            let z = constant(
                position.z.as_ref().ok_or("a field source needs z")?,
                "a field source's z",
            )?;
            let Some(cell) = (0..grid.h.len()).find(|&j| grid.x[j] <= z && z <= grid.x[j + 1])
            else {
                continue;
            };
            let index = grid.cells[cell].material;
            let material = &materials.list[index];
            let anisotropic = matches!(
                &model.materials[index].kind,
                MaterialKind::Normal(normal) if normal.is_anisotropic()
            );
            if material.general_electric() || material.general_magnetic() || anisotropic {
                return Err(format!(
                    "field source '{}' lies in material '{}', which needs a constant, linear, \
                     non-dispersive, isotropic material around it",
                    excitation.name, material.name
                ));
            }
        }
        // Elements share no node with the general update.
        let general_node = |i: usize| {
            [i.checked_sub(1), (i < grid.h.len()).then_some(i)]
                .into_iter()
                .flatten()
                .any(|j| {
                    let index = grid.cells[j].material;
                    materials.list[index].general_electric()
                        || cross
                            .as_ref()
                            .is_some_and(|(cross, _)| cross.list[index].general_electric())
                })
        };
        // Lossy metal faces carry their surface admittance as sheets.
        let metal_ids: HashMap<usize, MaterialId> = materials
            .ids
            .iter()
            .map(|(&id, &index)| (index, id))
            .collect();
        elements::add_surfaces(
            &mut elements,
            &grid,
            |index| {
                let material = &materials.list[index];
                let (sigma, mu_r) = material.metal?;
                Some((metal_ids[&index], material.name.clone(), sigma, mu_r))
            },
            max_frequency,
        );
        elements::attach(&mut elements, &grid, general_node)?;
        densities.attach(input, model, &grid)?;
        let frequencies = spectral::linspace(
            start,
            end,
            tones.unwrap_or(settings.integer("frequency_points") as usize),
        );
        let mut ports = Vec::new();
        for excitation in &model.excitations {
            let (node, eta, reference_impedance, reference_delay) = match &excitation.kind {
                ExcitationKind::WaveguidePort {
                    face,
                    reference_impedance,
                    reference_plane,
                    ..
                } => {
                    let (node, cell) = match face {
                        Face::ZMin => (grid.first, grid.first),
                        Face::ZMax => (grid.last, grid.last - 1),
                        Face::XMin | Face::XMax | Face::YMin | Face::YMax => {
                            return Err("1D ports are on z faces".into());
                        }
                    };
                    let eta = grid.cells[cell].eta();
                    let reference_impedance = match reference_impedance {
                        Some(value) => constant(value, "a reference impedance")?,
                        None => eta,
                    };
                    // The line beyond the face continues the medium at it.
                    let reference_delay = match reference_plane {
                        Some(value) => {
                            constant(value, "a reference plane")? / grid.cells[cell].speed()
                        }
                        None => 0.0,
                    };
                    (node, eta, reference_impedance, reference_delay)
                }
                // Its waves are referred to its own resistance.
                ExcitationKind::DiscretePort { .. } => {
                    let (sheet, resistance) = elements
                        .port(excitation.source())
                        .ok_or("a discrete port without its sheet")?;
                    (elements.list[sheet].node, resistance, resistance, 0.0)
                }
                ExcitationKind::PlaneWave { .. }
                | ExcitationKind::VoltageSource { .. }
                | ExcitationKind::CurrentSource { .. }
                | ExcitationKind::CurrentDensity { .. }
                | ExcitationKind::FieldSource { .. } => continue,
            };
            for (index, mode) in excitation.kind.modes().iter().enumerate() {
                let Mode::Tem { polarization, .. } = mode else {
                    return Err("1D ports have TEM modes only".into());
                };
                ports.push(Port {
                    terminal: excitation.terminal(index),
                    node,
                    polarization: Polarization::new(constant(
                        &polarization.angle,
                        "a mode's polarization",
                    )?),
                    eta,
                    reference_impedance,
                    reference_delay,
                });
            }
        }
        Ok(Self {
            model,
            materials,
            elements,
            densities,
            grid,
            cross,
            stop,
            max_frequency,
            frequencies,
            tone_half_band,
            ports,
        })
    }

    /// The run of `terminal` alone, driven by its own signal.
    fn alone(&self, terminal: Terminal) -> Result<RunPlan, String> {
        Ok(RunPlan {
            terminal: Some(terminal),
            drives: vec![DriveSpec {
                terminal,
                amplitude: 1.0,
                delay: 0.0,
            }],
            reference: self.excitation(terminal)?.signal,
        })
    }

    /// The setup's simultaneous run, if it solves its excitations together.
    fn together(&self, input: &SolverInput) -> Result<Option<RunPlan>, String> {
        let Some(simultaneous) = input.setup.setup.simultaneous() else {
            return Ok(None);
        };
        let delays = input.model.drive_delays(&input.setup.setup)?;
        let drives = simultaneous
            .drives
            .iter()
            .zip(delays)
            .map(|(drive, delay)| {
                let amplitude = drive
                    .amplitude
                    .as_ref()
                    .map_or(Ok(1.0), |value| constant(value, "a drive's amplitude"))?;
                Ok(DriveSpec {
                    terminal: drive.terminal(),
                    amplitude,
                    delay,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let first = drives.first().ok_or("a simultaneous run needs a drive")?;
        let reference = match simultaneous.reference_signal {
            Some(signal) => signal,
            None => self.excitation(first.terminal)?.signal,
        };
        Ok(Some(RunPlan {
            terminal: None,
            drives,
            reference,
        }))
    }

    /// How many axes the setup's runs need: 2 when one drives along two.
    fn axes(&self, input: &SolverInput) -> Result<usize, String> {
        if self.cross.is_some() {
            return Ok(2);
        }
        let plans = match self.together(input)? {
            Some(together) => vec![together],
            None => {
                let selected = input.setup.setup.excitations().unwrap_or_default();
                self.model
                    .terminals(selected)
                    .into_iter()
                    .map(|terminal| self.alone(terminal))
                    .collect::<Result<_, String>>()?
            }
        };
        for plan in &plans {
            if needs_two_axes(&self.drivers(input, plan)?) {
                return Ok(2);
            }
        }
        Ok(1)
    }

    /// The drivers of a run: one per drive, and for an elliptical plane
    /// wave a second along its minor axis, a quarter period of its
    /// reference frequency apart.
    fn drivers(&self, input: &SolverInput, run_plan: &RunPlan) -> Result<Vec<Driver>, String> {
        let mut drivers = Vec::new();
        for drive in &run_plan.drives {
            let mut major = Driver::new(input, self, drive)?;
            let excitation = self.excitation(drive.terminal)?;
            if let ExcitationKind::FieldSource { data, .. } = &excitation.kind {
                drivers.extend(self.field_drivers(input, drive, data)?);
                continue;
            }
            let ExcitationKind::PlaneWave {
                ellipticity: Some(ellipticity),
                reference_frequency,
                ..
            } = &excitation.kind
            else {
                drivers.push(major);
                continue;
            };
            let ellipticity = constant(ellipticity, "the ellipticity")?;
            if ellipticity == 0.0 {
                drivers.push(major);
                continue;
            }
            let frequency = match reference_frequency {
                Some(frequency) => constant(frequency, "the reference frequency")?,
                None => {
                    let range = &self.model.frequencies_of_interest;
                    (constant(&range.start, "the frequencies of interest")?
                        + constant(&range.end, "the frequencies of interest")?)
                        / 2.0
                }
            };
            if frequency.is_nan() || frequency <= 0.0 {
                return Err(format!(
                    "'{}' needs a positive reference frequency for its ellipticity",
                    excitation.name
                ));
            }
            let quarter = 0.25 / frequency;
            // The minor axis lies along k̂ × p.
            let travel = major
                .source
                .plane
                .as_ref()
                .map_or(1.0, |plane| plane.direction);
            let mut minor = Driver::new(input, self, drive)?;
            minor.source.polarization = major.source.polarization.turned(travel * FRAC_PI_2);
            minor.factor *= ellipticity.abs();
            if ellipticity > 0.0 {
                minor.delay += quarter;
            } else {
                major.delay += quarter;
            }
            drivers.push(major);
            drivers.push(minor);
        }
        Ok(drivers)
    }

    /// A field source's drivers, one per polarization its data carries: the
    /// wave along its direction, (E_x + d η H_y)/2 and (E_y − d η H_x)/2.
    fn field_drivers(
        &self,
        input: &SolverInput,
        drive: &DriveSpec,
        data: &FieldData,
    ) -> Result<Vec<Driver>, String> {
        let mut drivers = Vec::new();
        for (axis, angle) in [(0, 0.0), (1, FRAC_PI_2)] {
            let mut driver = Driver::new(input, self, drive)?;
            let (eta, d) = (
                driver.source.eta,
                driver
                    .source
                    .plane
                    .as_ref()
                    .map_or(1.0, |plane| plane.direction),
            );
            let values: Vec<f64> = data
                .e
                .iter()
                .zip(&data.h)
                .map(|(e, h)| match axis {
                    0 => (e[0] + d * eta * h[1]) / 2.0,
                    _ => (e[1] - d * eta * h[0]) / 2.0,
                })
                .collect();
            if axis == 1 && values.iter().all(|&value| value == 0.0) {
                continue;
            }
            driver.source.polarization = Polarization::new(angle);
            driver.waveform = Waveform::Samples {
                start: data.start,
                step: data.step,
                values,
            };
            drivers.push(driver);
        }
        // Without E_x or H_y it drives y alone.
        if drivers.len() == 2
            && let Waveform::Samples { values, .. } = &drivers[0].waveform
            && values.iter().all(|&value| value == 0.0)
        {
            drivers.remove(0);
        }
        Ok(drivers)
    }

    fn excitation(&self, terminal: Terminal) -> Result<&ModelExcitation, String> {
        self.model
            .excitation(terminal)
            .ok_or_else(|| format!("excitation {terminal} is not in the model"))
    }

    /// Solves a run and returns what the recording made of it, and the
    /// solver's own diagnostics.
    /// Runs `run_plan` once, or with a tone sweep once per frequency, each
    /// run giving its own frequency's transforms.
    fn solve<'p>(
        &self,
        input: &SolverInput,
        plan: &'p Plan<'p>,
        mesh: &FdtdMesh,
        run_plan: &RunPlan,
        first: bool,
        context: &mut RunContext,
    ) -> Result<(recording::Run, Vec<DiagnosticResult<Array>>), SolverError> {
        let Some(half) = self.tone_half_band else {
            return Ok(self
                .step(input, plan, mesh, run_plan, first, None, context)?
                .finish());
        };
        let mut swept: Option<Stepped> = None;
        for (k, &frequency) in self.frequencies.iter().enumerate() {
            let tone = (frequency - half, frequency + half);
            let stepped = self.step(
                input,
                plan,
                mesh,
                run_plan,
                first && k == 0,
                Some(tone),
                context,
            )?;
            match &mut swept {
                None => swept = Some(stepped),
                Some(base) => {
                    base.run.adopt(&stepped.run, k);
                    for warning in stepped.warnings {
                        if !base.warnings.contains(&warning) {
                            base.warnings.push(warning);
                        }
                    }
                }
            }
        }
        let swept = swept.ok_or_else(|| SolverError::Failed("a sweep needs tones".into()))?;
        Ok(swept.finish())
    }

    /// Steps one run to its stop, driven by its signals or, with `tone`,
    /// by a Gaussian over that band (Hz).
    #[allow(clippy::too_many_arguments)]
    fn step<'p>(
        &self,
        input: &SolverInput,
        plan: &'p Plan<'p>,
        mesh: &FdtdMesh,
        run_plan: &RunPlan,
        first: bool,
        tone: Option<(f64, f64)>,
        context: &mut RunContext,
    ) -> Result<Stepped<'p>, SolverError> {
        let grid = &self.grid;
        let failed = SolverError::Failed;
        let mut drivers = self.drivers(input, run_plan).map_err(failed)?;
        let polarization = drivers
            .first()
            .ok_or_else(|| failed("a run needs a drive".into()))?
            .source
            .polarization;
        // The second axis only when a drive reaches it; x and y with
        // anisotropic materials, which see each differently.
        let polarizations: Vec<Polarization> = if self.cross.is_some() {
            vec![Polarization::new(0.0), Polarization::new(FRAC_PI_2)]
        } else if needs_two_axes(&drivers) {
            vec![polarization, polarization.turned(FRAC_PI_2)]
        } else {
            vec![polarization]
        };
        if polarizations.len() == 2 && self.materials.list.iter().any(Material::is_nonlinear) {
            return Err(failed(
                "nonlinear materials couple the two polarizations, which the 1D FDTD solves \
                 apart; drive one polarization only"
                    .into(),
            ));
        }
        let mut reference =
            Waveform::of_model(input.project, self.model, run_plan.reference).map_err(failed)?;
        if let Some((start, end)) = tone {
            for driver in &mut drivers {
                driver.waveform = Waveform::gaussian(start, end);
            }
            reference = Waveform::gaussian(start, end);
        }
        // Progress is worded in the project's time unit.
        let time_unit = input.project.units().time;
        let (time_scale, time_symbol) = (time_unit.si_factor(), time_unit.symbol());
        let drives: Vec<_> = drivers
            .iter()
            .map(|driver| recording::Drive {
                terminal: driver.terminal,
                incident: driver.source.incident(),
            })
            .collect();
        let terminal = run_plan.terminal;
        let mut run = plan.time_run(terminal, &drives, grid.dt);
        let run_name = match terminal {
            Some(terminal) => format!(
                "excitation '{}' mode {}",
                drivers[0].name,
                terminal.mode + 1
            ),
            None => "the simultaneous run".to_owned(),
        };
        let mut warnings = Vec::new();
        if self.materials.list.iter().any(Material::is_nonlinear) {
            warnings.push(format!(
                "{run_name}: nonlinear materials move energy between frequencies, so energy \
                 balances hold over the whole run, not frequency by frequency"
            ));
        }
        let extrapolation = match self.stop {
            StopCriterion::EnergyDecay {
                extrapolate: Some(db),
                ..
            } => {
                let reason = if !self.model.nonlinear().is_empty() {
                    Some("it has diodes, nonlinear materials or materials that vary in time")
                } else if self.elements.time_varying() {
                    Some("an element's value varies in time")
                } else {
                    None
                };
                match reason {
                    Some(reason) => {
                        warnings.push(format!("{run_name}: not extrapolated, since {reason}"));
                        None
                    }
                    None => Some(10f64.powf(db / 20.0)),
                }
            }
            _ => None,
        };
        if extrapolation.is_some() {
            run = run.extrapolating();
        }

        let materials = &self.materials;
        let mut axes = polarizations
            .iter()
            .copied()
            .enumerate()
            .map(|along| RunAxis::new(input, self, &drivers, along))
            .collect::<Result<Vec<_>, String>>()
            .map_err(failed)?;
        let dt = grid.dt;
        let (nodes, cells) = (grid.nodes(), grid.h.len());
        let general_points = {
            let general = &axes[0].general;
            // The general point of each lossy scalar.
            let mut node_points = vec![None; nodes];
            let mut cell_points = vec![None; cells];
            for (k, point) in general.nodes.iter().enumerate() {
                node_points[point.index] = Some(k);
            }
            for (k, point) in general.cells.iter().enumerate() {
                cell_points[point.index] = Some(k);
            }
            mesh.lossy
                .iter()
                .map(|&(_, point)| match point {
                    LossPoint::Node(i) => node_points[i],
                    LossPoint::Cell(j) => cell_points[j],
                    LossPoint::Element(_) => None,
                })
                .collect()
        };
        let viewer = Viewer {
            mesh,
            incident: drivers
                .iter()
                .map(|driver| (driver.source.node, driver.source.amplitude))
                .collect(),
            driven: drivers
                .iter()
                .map(
                    |driver| match (driver.source.ideal, driver.source.density) {
                        (Some(_), Some(density)) => Some(Driven::Density(density)),
                        (Some(_), None) => driver.source.sheet.map(Driven::Sheet),
                        _ => None,
                    },
                )
                .collect(),
            general_points,
        };
        let mut material_series =
            (first && materials.time_varying() && input.wants(diagnose::MATERIALS_OVER_TIME))
                .then(|| diagnose::MaterialSeries::new(input.settings.number("materials_step")));
        if let Some(series) = &mut material_series {
            series.record(grid, &axes[0].general, 0.0);
        }
        let mut energy_series = input
            .wants(diagnose::ENERGY)
            .then(diagnose::EnergySeries::default);

        // When to stop.
        let signal_end = drivers
            .iter()
            .map(|driver| driver.waveform.end() + driver.delay)
            .fold(0.0, f64::max);
        let slowest = grid
            .cells
            .iter()
            .filter(|medium| !medium.pec)
            .map(|medium| medium.mesh_speed())
            .fold(f64::INFINITY, f64::min);
        let transit = (grid.x[grid.last] - grid.x[grid.first]) / slowest;
        let (end_time, decay) = match self.stop {
            StopCriterion::Duration { time } => (time, None),
            StopCriterion::EnergyDecay {
                level_db,
                time_limit,
                ..
            } => (
                time_limit.unwrap_or(stop::AUTOMATIC_FACTOR * (signal_end + transit)),
                Some(10f64.powf(level_db / 10.0)),
            ),
        };
        let steps = ((end_time / dt).ceil() as usize).min(MAX_STEPS);
        // A plane wave has crossed the domain a transit after its drive.
        let waves = drivers.iter().any(|driver| driver.wave);
        let mut tracked = stop::Energy::new(signal_end, waves.then_some(signal_end + transit));
        // The spectra are first checked a few periods of the highest
        // frequency after the drives end; then after a quarter of the time since they ended, so a
        // long run checks only a few dozen times. Checks are kept to
        // `check_share` of the run's arithmetic, at some 30 operations per
        // cell and step: in 1D, whose steps are cheap, only long runs on
        // fine meshes check at all.
        let check_every = ((recording::CHECK_PERIODS / self.max_frequency) / dt)
            .ceil()
            .max(1.0) as usize;
        let step_work = 30.0 * (nodes + cells) as f64;
        let drives_end = (signal_end / dt).ceil() as usize;
        let mut next_check = drives_end + check_every;
        let mut extrapolated = false;

        let values = |drivers: &mut [Driver], time: f64| {
            drivers
                .iter_mut()
                .map(|driver| driver.at(time))
                .collect::<Result<Vec<_>, String>>()
        };
        let mut signal_now = reference.value(0.0).map_err(failed)?;
        let mut now = values(&mut drivers, 0.0).map_err(failed)?;
        run.step(
            &viewer.view(&axes, &now),
            Times {
                e: 0.0,
                h: -dt / 2.0,
            },
            signal_now,
            &now,
        );

        let mut decayed = false;
        let mut taken = steps;
        let time_varying = materials.time_varying()
            || self
                .cross
                .as_ref()
                .is_some_and(|(cross, _)| cross.time_varying());
        let elements = !self.elements.is_empty();
        for n in 0..steps {
            let t = n as f64 * dt;
            if n % 64 == 0 {
                context.check()?;
            }

            // H to t + dt/2, from E at t.
            let half = t + dt / 2.0;
            let halves = drivers
                .iter_mut()
                .map(|driver| driver.h_value(half))
                .collect::<Result<Vec<_>, String>>()
                .map_err(failed)?;
            let mut scattered = Vec::with_capacity(axes.len());
            for axis in &mut axes {
                axis.step_h(&drivers, &now, half, time_varying)
                    .map_err(failed)?;
                scattered.push(axis.scattered(&drivers));
            }

            // E to t + dt, from H at t + dt/2.
            let time = t + dt;
            let signal_next = reference.value(time).map_err(failed)?;
            let next = values(&mut drivers, time).map_err(failed)?;
            for axis in &mut axes {
                axis.step_e(
                    &drivers,
                    (&now, &next, &halves),
                    time,
                    (time_varying, elements),
                )
                .map_err(failed)?;
            }

            signal_now = signal_next;
            now = next;
            if let Some(series) = &mut material_series {
                series.record(grid, &axes[0].general, time);
            }
            // The recording sees the total field, also in the scattered-
            // field cell next to each source, beside the extent's end.
            for axis in &mut axes {
                axis.add_incident(&drivers, &halves);
            }
            run.step(
                &viewer.view(&axes, &now),
                Times { e: time, h: half },
                signal_now,
                &now,
            );
            for (axis, scattered) in axes.iter_mut().zip(&scattered) {
                axis.restore(&drivers, scattered);
            }

            // Always, for the warning about energy left at the end.
            if n % ENERGY_INTERVAL == 0 {
                let energy: f64 = axes.iter().map(RunAxis::energy).sum();
                // A diverged run's NaN never raises the peak, which reads as
                // decayed.
                if !energy.is_finite() {
                    return Err(SolverError::Failed(format!(
                        "{run_name}: the fields diverged at t = {:.4} {time_symbol}",
                        time / time_scale
                    )));
                }
                tracked.record(time, energy);
                if let Some(series) = &mut energy_series {
                    series.record(time, energy);
                }
                if let Some(level) = decay
                    && tracked.decayed(time, level)
                {
                    decayed = true;
                    taken = n + 1;
                    break;
                }
            }
            if let Some(level) = extrapolation
                && n + 1 >= next_check
            {
                let affordable = (run.check_work() / check_share() / step_work).ceil() as usize;
                let since = n + 1 - drives_end;
                if since < affordable {
                    next_check = drives_end + affordable;
                } else if run.settled(signal_end, level) {
                    extrapolated = true;
                    taken = n + 1;
                    break;
                } else {
                    next_check = n + 1 + check_every.max(since / 4).max(affordable);
                }
            }
            if n % PROGRESS_INTERVAL == 0 {
                // Unknown while the signal still feeds energy in.
                let fraction = match self.stop {
                    StopCriterion::Duration { .. } => Some(time / end_time),
                    StopCriterion::EnergyDecay { level_db, .. } if time > signal_end => {
                        Some((tracked.db() / level_db).clamp(0.0, 1.0))
                    }
                    StopCriterion::EnergyDecay { .. } => None,
                };
                let shown = |seconds: f64| {
                    format!("{} {time_symbol}", significant(seconds / time_scale, 4))
                };
                context.report(Progress {
                    phase: Phase::Solving,
                    fraction: fraction.map(|fraction| fraction.min(1.0)),
                    terminal,
                    message: match decay {
                        Some(_) if !tracked.started() => {
                            format!("t = {}, no field yet", shown(time))
                        }
                        Some(_) => format!("t = {}, energy {:.1} dB", shown(time), tracked.db()),
                        None => format!("t = {} of {}", shown(time), shown(end_time)),
                    },
                });
            }
        }
        if !decayed && !extrapolated {
            let ended = match decay {
                Some(_) => stop::Ended::TimeLimit,
                None => stop::Ended::Duration,
            };
            if let Some(warning) = stop::leftover(tracked.db(), ended, tracked.reference()) {
                warnings.push(format!("{run_name}: {warning}"));
            }
        }
        if extrapolated {
            for warning in run.extrapolate(signal_end) {
                warnings.push(format!("{run_name}: {warning}"));
            }
        }
        for warning in &warnings {
            tracing::warn!("{warning}");
        }

        context.report(Progress {
            terminal,
            ..Progress::new(Phase::PostProcessing)
        });
        let (mut stored, mut modulation, mut dissipated) = (0.0, 0.0, 0.0);
        for axis in &axes {
            let books = axis.lumped.totals(&elements::gather(&axis.lumped, &axis.e));
            stored += axis.energy_fields() + books.stored;
            modulation += axis.modulation + books.modulation;
            dissipated += books.dissipated;
        }
        let mut diagnostics = Vec::new();
        if let Some(series) = material_series {
            diagnostics.push(series.finish(grid));
        }
        if let Some(series) = energy_series {
            let stop = match (decay, decayed) {
                _ if extrapolated => "the extrapolated spectra settled",
                (Some(_), true) => "the energy decayed",
                (Some(_), false) => "the time limit, before the energy decayed",
                (None, _) => "the duration",
            };
            diagnostics.push(series.finish(terminal, stop, taken));
        }
        Ok(Stepped {
            run,
            stored,
            modulation,
            dissipated,
            diagnostics,
            warnings,
        })
    }
}

/// A run stepped to its stop, before its results are taken.
struct Stepped<'a> {
    run: recording::TimeRun<'a>,
    /// The energy books at the stop, J/m².
    stored: f64,
    modulation: f64,
    dissipated: f64,
    diagnostics: Vec<DiagnosticResult<Array>>,
    warnings: Vec<String>,
}

impl Stepped<'_> {
    fn finish(self) -> (recording::Run, Vec<DiagnosticResult<Array>>) {
        let mut recorded = self
            .run
            .finish(self.stored, self.modulation, self.dissipated);
        recorded.warnings.extend(self.warnings);
        (recorded, self.diagnostics)
    }
}

/// The electromagnetic energy in the extent per unit area, J/m², with the
/// permittivities and permeabilities of the general points as they are now.
fn energy(grid: &Grid, general: &General, e: &[f64], h: &[f64]) -> f64 {
    // A periodic grid's last node is its first again, whose dual length
    // already wraps around.
    let nodes = if grid.low == End::Periodic {
        grid.first..grid.last
    } else {
        grid.first..grid.last + 1
    };
    let electric: f64 = nodes
        .clone()
        .map(|i| grid.node_eps[i] * e[i] * e[i] * grid.dual[i])
        .sum();
    let magnetic: f64 = (grid.first..grid.last)
        .map(|j| grid.cells[j].mu * h[j] * h[j] * grid.h[j])
        .sum();
    // The general points' own values replace the grid's.
    let (general_nodes, cells) = general.absolutes();
    let general_nodes: f64 = general_nodes
        .filter(|&(i, _)| nodes.contains(&i))
        .map(|(i, eps)| (eps - grid.node_eps[i]) * e[i] * e[i] * grid.dual[i])
        .sum();
    let cells: f64 = cells
        .filter(|&(j, _)| (grid.first..grid.last).contains(&j))
        .map(|(j, mu)| (mu - grid.cells[j].mu) * h[j] * h[j] * grid.h[j])
        .sum();
    (electric + magnetic + general_nodes + cells) / 2.0 + general.nonlinear_energy(grid, e)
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
    /// The driven current density, among the problem's.
    density: Option<usize>,
}

/// What a run drives: one terminal alone, or several together.
struct RunPlan {
    /// The terminal solved alone, or `None` for drives together.
    terminal: Option<Terminal>,
    drives: Vec<DriveSpec>,
    /// The signal spectra are referred to.
    reference: SignalId,
}

/// A terminal of a run, with its amplitude and its delay, s.
#[derive(Debug, Clone, Copy)]
struct DriveSpec {
    terminal: Terminal,
    amplitude: f64,
    delay: f64,
}

/// A drive during a run: its source and its own signal, scaled and
/// delayed.
struct Driver {
    terminal: Terminal,
    /// Its excitation's, for messages.
    name: String,
    source: Source,
    waveform: Waveform,
    /// The amplitude, times −1 for a wave or port against the run's
    /// polarization.
    factor: f64,
    /// s.
    delay: f64,
    /// Whether it is a plane wave.
    wave: bool,
}

impl Driver {
    fn new(input: &SolverInput, problem: &Problem, drive: &DriveSpec) -> Result<Self, String> {
        let id = drive.terminal.source();
        let excitation = problem.excitation(drive.terminal)?;
        Ok(Self {
            terminal: drive.terminal,
            name: excitation.name.clone(),
            source: Source::new(
                &problem.grid,
                (&problem.elements, &problem.densities),
                id,
                &excitation.kind,
                drive.terminal.mode,
            )?,
            waveform: Waveform::of_model(input.project, problem.model, excitation.signal)?,
            factor: drive.amplitude,
            delay: drive.delay,
            wave: matches!(excitation.kind, ExcitationKind::PlaneWave { .. }),
        })
    }

    /// Its value at `time`: its signal `delay` later, times its factor, and
    /// 0 before the delay.
    fn at(&mut self, time: f64) -> Result<f64, String> {
        let time = time - self.delay;
        if time < 0.0 {
            return Ok(0.0);
        }
        Ok(self.factor * self.waveform.value(time)?)
    }

    /// Its value where a plane corrects H, at `time`; 0 without a plane.
    fn h_value(&mut self, time: f64) -> Result<f64, String> {
        match &self.source.plane {
            Some(plane) => {
                let lead = plane.lead;
                self.at(time + lead)
            }
            None => Ok(0.0),
        }
    }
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
        (elements, densities): (&Elements, &Densities),
        id: ExcitationCopy,
        kind: &ExcitationKind<ExpressionValue>,
        mode: usize,
    ) -> Result<Self, String> {
        let polarization_of = |modes: &[Mode<ExpressionValue>]| {
            let Mode::Tem { polarization, .. } = modes
                .get(mode)
                .ok_or_else(|| format!("the port has no mode {}", mode + 1))?
            else {
                return Err("1D ports have TEM modes only".into());
            };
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
                ..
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
                    density: None,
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
                    density: None,
                });
            }
            ExcitationKind::FieldSource {
                position,
                direction,
                ..
            } => {
                let z = constant(
                    position.z.as_ref().ok_or("a field source needs z")?,
                    "a field source's z",
                )?;
                let node = (grid.first..=grid.last)
                    .min_by(|&a, &b| (grid.x[a] - z).abs().total_cmp(&(grid.x[b] - z).abs()))
                    .ok_or("the grid has no nodes")?;
                if node == grid.first || node == grid.last {
                    return Err("a field source must lie inside the domain".into());
                }
                let forward = constant(&direction.theta, "the direction")?.cos() > 0.0;
                // Both sides of the plane are one plain medium, which the
                // incident wave crosses unchanged.
                let (before, after) = (grid.cells[node - 1], grid.cells[node]);
                if before.material != after.material || before.pec || before.metal {
                    return Err(
                        "a field source must lie inside one material, not on its face".into(),
                    );
                }
                let (cell, sign) = if forward {
                    (node - 1, 1.0)
                } else {
                    (node, -1.0)
                };
                return Ok(Self {
                    node,
                    amplitude: 1.0,
                    eta: after.eta(),
                    polarization: Polarization::new(0.0),
                    plane: Some(Plane {
                        cell,
                        direction: sign,
                        lead: grid.h[cell] / (2.0 * after.speed()),
                    }),
                    sheet: None,
                    ideal: None,
                    density: None,
                });
            }
            ExcitationKind::CurrentDensity { .. } => {
                let index = densities
                    .index(id)
                    .ok_or("a current density without its nodes")?;
                let density = &densities.list[index];
                return Ok(Self {
                    node: density.nodes[0].0,
                    amplitude: 0.0,
                    eta: 1.0,
                    polarization: Polarization::new(density.angle),
                    plane: None,
                    sheet: None,
                    ideal: Some((density.total, "A/m")),
                    density: Some(index),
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
            density: None,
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

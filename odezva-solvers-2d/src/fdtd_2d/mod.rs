//! The 2D time-domain solver: FDTD on a graded rectilinear Yee grid in the
//! x–z plane, nothing varying along y.
//!
//! The fields split into two systems, TE_y (E along y) and TM_y (E in the
//! plane), and a run steps only those its drives need ([`space`]). Each
//! component sees its material averaged over its dual cell, so curved
//! interfaces converge as the mesh refines. Open faces end in a
//! convolutional PML. Plane waves enter through a total-field/scattered-
//! field box fed by a 1D grid along their direction ([`source`]).
//!
//! Phase 1 of `book/src/design/fdtd-2d.md`: constant, isotropic materials
//! and perfect conductors, the four boundaries, plane waves, probes and
//! monitors. Outputs are recorded by [`crate::recording`], which samples
//! the fields through [`sampling`].

mod bloch;
mod diagnose;
mod edges;
mod fields;
mod general;
mod gpu;
mod grid;
mod medium;
mod modes;
mod port;
mod sampling;
mod source;
mod space;
mod surfaces;
#[cfg(test)]
mod tests;
mod walls;

use crate::{
    data::{
        capability::{
            Capabilities, CellShape, ExcitationType, MesherCapabilities, MesherInfo, OutputType,
            SignalType, SolverInfo,
        },
        domain::{Boundary, Dimension},
        excitation::{ExcitationKind, Terminal, plane_wave_vectors},
        field::Quantity,
        geometry::Axis,
        model::{Model, ModelExcitation},
        object::ShapeKind,
        setting::{SettingSpec, Settings},
        signal::SignalId,
    },
    expressions::engine::ExpressionValue,
    jobs::{
        Phase, Progress,
        results::{Array, DiagnosticResult, Results},
        solver::{Mesher, RunContext, Solver, SolverError, SolverInput},
    },
    recording::{self, Plan, Times, spectral},
    waveform::Waveform,
};
use bloch::{Bloch, Feed};
use edges::{EdgeRun, Edges};
use fields::Fields;
use general::General;
use grid::{End, Line, LineSettings, Target, fixed_mesh_lines, mesh_lines};
use medium::{C_0, EPS_0, MU_0, Materials};
use odezva_fdtd::{elements::Owner, stop};
use port::{PortIncident, PortSettings, Ports};
use sampling::{GridMesh, View};
use source::{Aux, Box2, Corrections, Incident, Part, Wave, matched_spacing};
use space::{Component, Space, SpaceSettings};
use std::{collections::HashMap, f64::consts::PI};

/// Steps between energy checks of the energy-decay criterion.
const ENERGY_INTERVAL: usize = 16;
/// Steps between progress reports.
const PROGRESS_INTERVAL: usize = 200;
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
    CHECK_SHARE.with(std::cell::Cell::get)
}
/// The time step as a share of the stable one.
const COURANT: f64 = 0.95;
/// Materials that vary in time are sampled over this many transits of the
/// domain's diagonal, after twice the longest signal, when the run stops on
/// energy decay.
const SAMPLED_TRANSITS: f64 = 50.0;

pub struct Fdtd2d;

impl Solver for Fdtd2d {
    fn info(&self) -> SolverInfo {
        use ExcitationType::*;
        use OutputType::*;
        use SignalType::*;

        SolverInfo {
            id: "fdtd_2d".into(),
            name: "2D FDTD".into(),
            version: env!("APP_VERSION").into(),
            description: "Finite differences in the time domain on a graded rectilinear grid in \
                the x–z plane, with materials averaged over each cell so curved interfaces \
                converge, and a convolutional PML."
                .into(),
            capabilities: Capabilities {
                dimensions: vec![Dimension::Two],
                time_varying_materials: true,
                space_varying_materials: true,
                booleans: true,
                sheets: true,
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
                conversion: false,
                lumped_elements: true,
                diodes: true,
                simultaneous: true,
                mesh_rules: false,
                fixed_mesh: true,
                boundaries: vec![
                    Boundary::Electric,
                    Boundary::Magnetic,
                    Boundary::Open,
                    Boundary::Periodic,
                ],
                shapes: vec![
                    ShapeKind::Box,
                    ShapeKind::Polygon,
                    ShapeKind::Path,
                    ShapeKind::Circle,
                    ShapeKind::Ellipse,
                    ShapeKind::Ring,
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
                    SurfaceMonitor,
                    Voltage,
                    Current,
                    SParameters,
                    PortSignals,
                    EnergyBalance,
                    FarField,
                ],
            },
            settings: settings(),
            diagnostics: [
                diagnose::specs(),
                recording::diagnostics()
                    .into_iter()
                    .filter(|spec| {
                        [recording::EXCITATION, recording::PORT_SIGNALS].contains(&spec.id.as_str())
                    })
                    .collect(),
            ]
            .concat(),
            mesher: Some(MESHER.into()),
            gpu: crate::data::capability::GpuUse::None,
            cores: crate::data::capability::CoreUse::All,
        }
    }

    fn mesher(&self) -> Option<std::sync::Arc<dyn Mesher>> {
        Some(std::sync::Arc::new(Rectilinear2d))
    }

    fn port_modes(
        &self,
        input: &SolverInput,
    ) -> Option<Result<DiagnosticResult<Array>, SolverError>> {
        let survey = || {
            let problem = Problem::new(input, false)?;
            port::survey(
                problem.model,
                &problem.space,
                &PortSettings {
                    mode_frequency: problem.mode_frequency,
                    samples: 1,
                    band: problem.band,
                    frequencies: &[],
                },
            )
        };
        Some(survey().map_err(SolverError::Failed))
    }

    fn run(
        &self,
        input: &SolverInput,
        context: &mut RunContext,
    ) -> Result<Results<Array>, SolverError> {
        solve(input, context, Device::Cpu)
    }
}

/// The 2D FDTD with its fields stepped on a GPU: the same grid, sources
/// and recording, for constant materials, perfect and conformal
/// conductors, every boundary, plane waves and waveguide ports.
pub struct Fdtd2dGpu;

impl Solver for Fdtd2dGpu {
    fn info(&self) -> SolverInfo {
        use ExcitationType::*;

        let mut info = Fdtd2d.info();
        info.id = "fdtd_2d_gpu".into();
        info.gpu = crate::data::capability::GpuUse::Shared;
        // Its host thread mostly waits on the GPU.
        info.cores = crate::data::capability::CoreUse::One;
        info.name = "2D FDTD (GPU)".into();
        info.description = "The 2D FDTD with its fields stepped on a GPU in single precision, \
            through Vulkan, Metal or DirectX 12; spectra and energies are summed in double \
            precision. For large grids of constant materials, conductors, plane waves and \
            waveguide ports."
            .into();
        let capabilities = &mut info.capabilities;
        capabilities.time_varying_materials = false;
        capabilities.space_varying_materials = false;
        capabilities.dispersion = false;
        capabilities.loss_tangent = false;
        capabilities.nonlinear_materials = false;
        capabilities.dispersion_tables = false;
        capabilities.lossy_metal = false;
        capabilities.touchstone_blocks = false;
        capabilities.circuits = false;
        capabilities.lumped_elements = false;
        capabilities.diodes = false;
        capabilities.excitations = vec![PlaneWave, WaveguidePort];
        info
    }

    fn mesher(&self) -> Option<std::sync::Arc<dyn Mesher>> {
        Some(std::sync::Arc::new(Rectilinear2d))
    }

    fn port_modes(
        &self,
        input: &SolverInput,
    ) -> Option<Result<DiagnosticResult<Array>, SolverError>> {
        Fdtd2d.port_modes(input)
    }

    fn run(
        &self,
        input: &SolverInput,
        context: &mut RunContext,
    ) -> Result<Results<Array>, SolverError> {
        solve(input, context, Device::Gpu)
    }
}

/// Where a run steps its fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Device {
    Cpu,
    Gpu,
}

fn solve(
    input: &SolverInput,
    context: &mut RunContext,
    device: Device,
) -> Result<Results<Array>, SolverError> {
    context.report(Progress::new(Phase::Meshing));
    let problem = Problem::new(input, true).map_err(SolverError::Failed)?;
    let mut results = Results::default();
    if input.wants(diagnose::MESH) {
        results.diagnostics.push(diagnose::mesh(
            &problem.space,
            &problem.materials,
            problem.max_frequency,
        ));
    }
    if input.wants(diagnose::MATERIALS) {
        results.diagnostics.push(
            diagnose::materials(input, &problem.space, &problem.materials)
                .map_err(SolverError::Failed)?,
        );
    }
    if input.wants(port::PORTS) && !problem.ports.modes.is_empty() {
        results
            .diagnostics
            .push(problem.ports.diagnostic(&problem.frequencies));
    }
    results.warnings.extend(problem.ports.warnings.clone());
    let axis = &problem.materials.axes[0];
    let mut ids = vec![crate::data::material::MaterialId(0); axis.list.len()];
    for (&id, &index) in &axis.ids {
        ids[index] = id;
    }
    let mut mesh = GridMesh::new(
        &problem.space,
        problem.frame,
        (&problem.ports, &problem.edges, problem.model),
        ids,
    )
    .with_background(problem.background())
    .with_materials(&problem.materials);
    let plan = Plan::new(input, &mut mesh, problem.frequencies.clone())
        .map_err(SolverError::Failed)?
        .balance_points(input.settings.integer("balance_points").max(1) as usize);
    let every = fourier_every(
        input.settings,
        problem.space.dt,
        plan.top_frequency(),
        problem.max_frequency,
    )
    .map_err(SolverError::Failed)?;
    let plan = plan.sampling_every(every);
    if let Some(diagnostic) = results
        .diagnostics
        .iter_mut()
        .find(|d| d.id == diagnose::MESH)
    {
        plan.describe_monitors(problem.space.dt, diagnostic);
    }
    let plans = match problem.together(input).map_err(SolverError::Failed)? {
        Some(together) => vec![together],
        None => {
            let selected = input.setup.setup.excitations().unwrap_or_default();
            problem
                .model
                .terminals(selected)
                .into_iter()
                .map(|terminal| problem.alone(terminal))
                .collect::<Result<_, String>>()
                .map_err(SolverError::Failed)?
        }
    };
    let mut columns = HashMap::new();
    for run_plan in &plans {
        let (run, diagnostics) = problem.step(input, &plan, &mesh, run_plan, context, device)?;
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

/// The id of the mesher the 2D FDTD meshes with.
const MESHER: &str = "rectilinear_2d";

/// Mesh lines along x and z through every object's edges and corners, as
/// fine as each material needs and graded between: what the 2D FDTD steps
/// on.
pub struct Rectilinear2d;

impl Mesher for Rectilinear2d {
    fn info(&self) -> MesherInfo {
        MesherInfo {
            id: MESHER.into(),
            name: "2D rectilinear".into(),
            version: env!("APP_VERSION").into(),
            description: "Lines along x and z through every object's bounding edges and polygon \
                corners, merged when closer than the minimum cell size. Cells are no longer than \
                the shortest wavelength in the materials an axis crosses there over the cells \
                per wavelength, and neighbors differ by at most the grading. The time step \
                follows from the cells and their materials."
                .into(),
            capabilities: MesherCapabilities {
                dimensions: vec![Dimension::Two],
                cells: CellShape::Rectilinear,
                graded: true,
                conforming: true,
            },
            settings: mesh_settings(),
        }
    }

    fn mesh(&self, input: &SolverInput) -> Result<DiagnosticResult<Array>, SolverError> {
        let problem = Problem::new(input, false).map_err(SolverError::Failed)?;
        let mut diagnostic =
            diagnose::mesh(&problem.space, &problem.materials, problem.max_frequency);
        let axis = &problem.materials.axes[0];
        let mut ids = vec![crate::data::material::MaterialId(0); axis.list.len()];
        for (&id, &index) in &axis.ids {
            ids[index] = id;
        }
        let mut mesh = GridMesh::new(
            &problem.space,
            problem.frame,
            (&problem.ports, &problem.edges, problem.model),
            ids,
        )
        .with_background(problem.background())
        .with_materials(&problem.materials);
        Plan::new(input, &mut mesh, problem.frequencies.clone())
            .map_err(SolverError::Failed)?
            .describe_monitors(problem.space.dt, &mut diagnostic);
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
        SettingSpec::number("max_grading", "Grading", Quantity::Dimensionless, 1.5)
            .min(1.0, false)
            .max(4.0, true)
            .grouped("Mesh")
            .described(
                "How much larger a cell may be than its neighbor: lines are added where fine \
                 cells meet coarse ones.",
            ),
        SettingSpec::integer("subpixel", "Subpixel samples", 8)
            .min(1.0, true)
            .max(32.0, true)
            .grouped("Mesh")
            .described(
                "Samples per axis over each cell where materials meet, to average them: curved \
                 and slanted interfaces then converge as the mesh refines. 1 takes the material \
                 at each field's point (staircasing).",
            ),
    ]
}

/// What a setup can set, in the order the GUI shows it.
fn settings() -> Vec<SettingSpec> {
    let mut settings = mesh_settings();
    settings.extend([
        SettingSpec::integer("pml_cells", "PML cells", 12)
            .min(4.0, true)
            .max(100.0, true)
            .grouped("Boundaries")
            .described("Cells of convolutional PML outside each open face."),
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
            "Stops earlier once the S-parameters and probe spectra, completed from the modes \
             their signals ring with, settle between two checks. Needs a linear, time-invariant \
             structure; field monitors and the energy balance keep what they had at the stop.",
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
        SettingSpec::integer("frequency_points", "Frequency points", 1001)
            .min(1.0, true)
            .max(1_000_000.0, true)
            .grouped("Results")
            .described(
                "Frequencies of probe spectra, spread evenly over the project's frequencies of \
                 interest.",
            ),
        SettingSpec::integer("balance_points", "Balance points", 101)
            .min(1.0, true)
            .max(1001.0, true)
            .grouped("Results")
            .described(
                "Most frequencies the energy balance is taken at, every k-th of the frequency \
                 points: each lossy point transforms at each of them.",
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
            "How often the running Fourier transforms of spectra and field monitors take a \
             sample. Automatic takes one per quarter period of the highest frequency in the run, \
             which loses nothing when the fields hold nothing above three times it.",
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
        SettingSpec::number(
            "port_mode_frequency",
            "Mode frequency",
            Quantity::Frequency,
            0.0,
        )
        .min(0.0, true)
        .grouped("Ports")
        .described(
            "Where ports solve the modes they launch, and number them by falling effective \
             index; 0 takes the middle of the frequencies of interest. It must lie within them.",
        ),
        SettingSpec::integer("port_mode_samples", "Mode samples", 5)
            .min(1.0, true)
            .max(16.0, true)
            .grouped("Ports")
            .described(
                "Frequencies across the band at which ports measure each mode with its profile \
                 there; the waves between interpolate them. 1 measures with the profile at the \
                 mode frequency alone.",
            ),
        SettingSpec::integer("threads", "Threads", 0)
            .min(0.0, true)
            .max(1024.0, true)
            .grouped("Performance")
            .described(
                "Threads the update uses; 0 picks by the grid: one per 16 384 points, at most \
                 half the hardware threads.",
            ),
    ]);
    settings
}

/// What automatic Fourier sampling resolves, as a multiple of the highest
/// frequency in the run: four samples per its period.
const AUTO_SAMPLES_PER_PERIOD: f64 = 4.0;

/// Every how many steps of `dt` the running transforms take a sample.
fn fourier_every(settings: &Settings, dt: f64, top: f64, highest: f64) -> Result<usize, String> {
    match settings.choice("fourier_sampling") {
        "auto" => {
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

/// The matched loss at the back of a Bloch-periodic run's PML, as a share
/// of the highest angular frequency per wavelength of the PML's thickness.
const PML_LOSS: f64 = 0.04;

/// Whether a plane wave of the model crosses periodic faces at an angle.
fn crosses_periodic_faces(model: &Model, ends: [[Boundary; 2]; 2]) -> bool {
    let periodic = ends.map(|ends| ends.contains(&Boundary::Periodic));
    model
        .excitations
        .iter()
        .filter_map(|excitation| {
            let ExcitationKind::PlaneWave {
                direction,
                polarization,
                ..
            } = &excitation.kind
            else {
                return None;
            };
            let (k, _) = plane_wave_vectors(
                constant(&direction.theta, "").ok()?,
                constant(&direction.phi, "").ok()?,
                constant(&polarization.angle, "").ok()?,
            );
            let along = |axis: usize| {
                if periodic[axis] {
                    [k[0], k[2]][axis]
                } else {
                    0.0
                }
            };
            Some(along(0).hypot(along(1)) > 1e-9)
        })
        .any(|crosses| crosses)
}

fn constant(value: &ExpressionValue, what: &str) -> Result<f64, String> {
    value
        .constant()
        .ok_or_else(|| format!("{what} has no constant value"))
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
    fn from_settings(settings: &Settings) -> Self {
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

/// What all runs share: the materials, the grid and the stop criterion.
struct Problem<'a> {
    model: &'a Model,
    materials: Materials,
    space: Space,
    stop: StopCriterion,
    /// That the mesh resolves, Hz.
    max_frequency: f64,
    /// The middle of the frequencies of interest, Hz: where plane waves'
    /// 1D grids match the 2D grid's phase velocity.
    center_frequency: f64,
    /// Of probe spectra, Hz.
    frequencies: Vec<f64>,
    /// The total-field box of plane waves.
    frame: Box2,
    ports: Ports,
    /// Lumped elements, discrete ports and sources.
    edges: Edges,
    /// Where ports solve the modes they launch, Hz.
    mode_frequency: f64,
    /// The frequencies of interest, Hz.
    band: (f64, f64),
}

impl<'a> Problem<'a> {
    /// The problem of a run; with `solve_ports` false, its ports' listed
    /// modes are left unsolved.
    fn new(input: &SolverInput<'a>, solve_ports: bool) -> Result<Self, String> {
        let model = input.model;
        let settings = input.settings;
        let stop = StopCriterion::from_settings(settings);
        let extent = model
            .domain
            .extent
            .clone()
            .ok_or("the domain has no extent")?;
        let along = |axis: Axis| {
            extent
                .along(axis)
                .map(|range| (range.start, range.end))
                .ok_or("a 2D domain needs an extent along x and z")
        };
        let (extent_x, extent_z) = (along(Axis::X)?, along(Axis::Z)?);

        let start = constant(
            &model.frequencies_of_interest.start,
            "the start of the frequencies of interest",
        )?;
        let end = constant(
            &model.frequencies_of_interest.end,
            "the end of the frequencies of interest",
        )?;
        // A part solving a slice of a split job's band meshes for the
        // whole band, as every part does.
        let mut max_frequency = end.max(model.mesh_frequency.unwrap_or(0.0));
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
        // Drives start late by their delays and phases.
        longest_signal += model
            .drive_delays(&input.setup.setup)?
            .into_iter()
            .fold(0.0, f64::max);
        if let Some(reach) = model.output_reach() {
            max_frequency = max_frequency.max(reach);
        }
        if max_frequency <= 0.0 {
            return Err("the highest frequency must be positive".into());
        }

        let duration = match stop {
            StopCriterion::Duration { time } => time,
            StopCriterion::EnergyDecay { .. } => {
                let diagonal = (extent_x.1 - extent_x.0).hypot(extent_z.1 - extent_z.0);
                2.0 * longest_signal + SAMPLED_TRANSITS * diagonal / C_0
            }
        };
        let materials = Materials::new(
            input,
            model,
            [extent_x.0, extent_z.0, extent_x.1, extent_z.1],
            duration,
            max_frequency,
        )?;
        let cells_per_wavelength = settings.number("cells_per_wavelength");
        let line_settings = LineSettings {
            min_cell_size: settings.number("min_cell_size"),
            max_grading: settings.number("max_grading"),
        };
        let size_for = |index: f64| C_0 / (max_frequency * index) / cells_per_wavelength;
        let background = &materials.media[materials.background];
        let mut edges = Edges::new(input, model)?;
        let edge_points = edges.breakpoints();
        let path_ends = crate::recording::path_ends(model);
        let lines = |axis: usize, (start, end): (f64, f64)| {
            // Element, port and monitor path ends must lie on lines: a
            // geometry breakpoint closer than the smallest cell gives way.
            let mut required = if axis == 0 {
                edge_points.0.clone()
            } else {
                edge_points.1.clone()
            };
            required.extend(
                path_ends
                    .iter()
                    .filter_map(|point| if axis == 0 { point.x } else { point.z }),
            );
            let mut breakpoints = Vec::new();
            breakpoints.extend(model.mask_planes.along(if axis == 0 { 0 } else { 2 }));
            let mut targets = vec![Target {
                start,
                end,
                size: if background.pec {
                    f64::INFINITY
                } else {
                    size_for(background.max_index)
                },
            }];
            for sheet in &materials.resistive {
                breakpoints.push(sheet.bounds[axis]);
                breakpoints.push(sheet.bounds[axis + 2]);
            }
            for (outline, bounds, material) in &materials.objects {
                breakpoints.push(bounds[axis]);
                breakpoints.push(bounds[axis + 2]);
                // A boolean's shapes' own edges and corners, too.
                for leaf in outline.leaves() {
                    let corners = leaf.corners();
                    if !corners.is_empty() {
                        breakpoints.extend(corners.iter().map(|point| point[axis]));
                    } else if leaf != outline {
                        let b = leaf.bounds();
                        let along = |p: &crate::data::geometry::Point<f64>| {
                            if axis == 0 { p.x } else { p.z }
                        };
                        breakpoints.extend(along(&b.min).into_iter().chain(along(&b.max)));
                    }
                }
                let medium = &materials.media[*material];
                if !medium.pec {
                    targets.push(Target {
                        start: bounds[axis].max(start),
                        end: bounds[axis + 2].min(end),
                        size: size_for(medium.max_index),
                    });
                }
            }
            // The plane's axes are x and z.
            let kept = input.mesh_lines.and_then(|kept| kept.axis(2 * axis));
            match kept {
                Some(kept) => {
                    let lines = (start, end);
                    fixed_mesh_lines(
                        lines,
                        kept,
                        &breakpoints,
                        &required,
                        &targets,
                        &line_settings,
                    )
                }
                None => mesh_lines(
                    (start, end),
                    &breakpoints,
                    &required,
                    &targets,
                    &line_settings,
                ),
            }
        };
        let lines_x = lines(0, extent_x)?;
        let lines_z = lines(1, extent_z)?;
        let boundaries = &model.domain.boundaries;
        let x_ends = [
            boundaries
                .x_min
                .ok_or("a 2D domain needs an x_min boundary")?,
            boundaries
                .x_max
                .ok_or("a 2D domain needs an x_max boundary")?,
        ];
        let z_ends = [boundaries.z_min, boundaries.z_max];
        let pml = settings.integer("pml_cells").max(1) as usize;
        let x = Line::new(&lines_x, x_ends.map(End::from), pml);
        let z = Line::new(&lines_z, z_ends.map(End::from), pml);
        let threads = match settings.integer("threads") {
            0 => None,
            n => Some(n.max(1) as usize),
        };
        let center_frequency = if end > start {
            (start + end) / 2.0
        } else {
            max_frequency / 2.0
        };
        let bloch = crosses_periodic_faces(model, [x_ends, z_ends]);
        let space_settings = SpaceSettings {
            subpixel: settings.integer("subpixel").max(1) as usize,
            threads,
            max_frequency,
            // The shift spares waves above a tenth of the lowest frequency
            // of interest, and bends evanescent ones away.
            pml_shift_frequency: if start > 0.0 {
                start / 10.0
            } else {
                max_frequency / 1000.0
            },
            // A Bloch-periodic run's fields that are evanescent along the
            // PML's normal, as guided modes below the cutoff are, would
            // slowly grow in it.
            pml_loss: if bloch { PML_LOSS } else { 0.0 },
        };
        let space = Space::new(input, x, z, &materials, &space_settings, COURANT, None)?;
        space.open_faces_plain(&materials)?;
        edges.attach(&space)?;
        let open = |end: End| end == End::Open;
        let frame = Box2::new(&space, [space.x.ends.map(open), space.z.ends.map(open)]);
        let frequencies =
            spectral::linspace(start, end, settings.integer("frequency_points") as usize);
        let mode_frequency = match settings.number("port_mode_frequency") {
            0.0 => center_frequency,
            chosen if chosen < start || chosen > end.max(start) => {
                return Err(format!(
                    "the port mode frequency, {} GHz, lies outside the frequencies of interest",
                    chosen / 1e9
                ));
            }
            chosen => chosen,
        };
        let band = (start, end.max(start));
        let ports = if solve_ports {
            Ports::new(
                model,
                &space,
                &PortSettings {
                    mode_frequency,
                    samples: settings.integer("port_mode_samples") as usize,
                    band,
                    frequencies: &frequencies,
                },
            )?
        } else {
            Ports::default()
        };
        Ok(Self {
            model,
            materials,
            stop,
            max_frequency,
            center_frequency,
            frequencies,
            frame,
            space,
            ports,
            edges,
            mode_frequency,
            band,
        })
    }

    fn excitation(
        &self,
        terminal: crate::data::excitation::Terminal,
    ) -> Result<&ModelExcitation, String> {
        self.model
            .excitation(terminal)
            .ok_or_else(|| format!("excitation {terminal} is not in the model"))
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

    /// A drive's plane wave, checked against the faces it enters through,
    /// or its port mode.
    fn driver(&self, input: &SolverInput, drive: &DriveSpec) -> Result<Driver, String> {
        let excitation = self.excitation(drive.terminal)?;
        let sheet = |incident| -> Result<Driver, String> {
            let sheet = self
                .edges
                .elements
                .list
                .iter()
                .position(|element| match element.owner {
                    Owner::Port(id) | Owner::Source(id) => id == excitation.source(),
                    _ => false,
                })
                .ok_or_else(|| format!("excitation '{}' has no edge", excitation.name))?;
            Ok(Driver {
                terminal: drive.terminal,
                name: excitation.name.clone(),
                launch: Launch::Sheet(sheet, incident),
                amplitude: 1.0,
                factor: drive.amplitude,
                delay: drive.delay,
                waveform: Waveform::of_model(input.project, self.model, excitation.signal)?,
                lead: 0.0,
            })
        };
        match &excitation.kind {
            ExcitationKind::DiscretePort { .. } => {
                let (_, resistance) = self
                    .edges
                    .elements
                    .port(excitation.source())
                    .ok_or_else(|| format!("discrete port '{}' has no edge", excitation.name))?;
                // V_s = 2√R at the signal's peak brings in a unit power wave.
                return sheet(recording::Incident::Wave {
                    amplitude: resistance.sqrt(),
                    eta: resistance,
                });
            }
            ExcitationKind::VoltageSource { voltage, .. } => {
                return sheet(recording::Incident::Source {
                    amplitude: constant(voltage, "the source's voltage")?,
                    unit: "V",
                });
            }
            ExcitationKind::CurrentSource { current, .. } => {
                return sheet(recording::Incident::Source {
                    amplitude: constant(current, "the source's current")?,
                    unit: "A",
                });
            }
            _ => {}
        }
        if let ExcitationKind::WaveguidePort { .. } = &excitation.kind {
            let index = self
                .ports
                .modes
                .iter()
                .position(|mode| mode.terminal == drive.terminal)
                .ok_or_else(|| {
                    format!(
                        "port '{}' has no mode {}",
                        excitation.name,
                        drive.terminal.mode + 1
                    )
                })?;
            return Ok(Driver {
                terminal: drive.terminal,
                name: excitation.name.clone(),
                launch: Launch::Port(index),
                amplitude: 1.0,
                factor: drive.amplitude,
                delay: drive.delay,
                waveform: Waveform::of_model(input.project, self.model, excitation.signal)?,
                lead: 0.0,
            });
        }
        let ExcitationKind::PlaneWave {
            direction,
            polarization,
            amplitude,
            ellipticity,
            ..
        } = &excitation.kind
        else {
            return Err(format!(
                "excitation '{}' is neither a plane wave nor a waveguide port, which the 2D FDTD \
                 does not support yet",
                excitation.name
            ));
        };
        if ellipticity
            .as_ref()
            .and_then(ExpressionValue::constant)
            .is_some_and(|value| value != 0.0)
        {
            return Err(format!(
                "plane wave '{}' is elliptical, which the 2D FDTD does not support yet",
                excitation.name
            ));
        }
        let (k, e) = plane_wave_vectors(
            constant(&direction.theta, "the direction")?,
            constant(&direction.phi, "the direction")?,
            constant(&polarization.angle, "the polarization")?,
        );
        if k[1].abs() > 1e-9 {
            return Err(format!(
                "plane wave '{}' leaves the x–z plane; its φ must be 0° or 180°",
                excitation.name
            ));
        }
        for (axis, along, line) in [("x", k[0], &self.space.x), ("z", k[2], &self.space.z)] {
            if along.abs() <= 1e-9 {
                continue;
            }
            // Across periodic faces the run is Bloch-periodic.
            if line.periodic() {
                continue;
            }
            let (side, face) = if along > 0.0 {
                (0, format!("{axis}_min"))
            } else {
                (1, format!("{axis}_max"))
            };
            if line.ends[side] != End::Open {
                return Err(format!(
                    "plane wave '{}' enters through the {face} face, which must be open",
                    excitation.name
                ));
            }
        }
        Ok(Driver {
            terminal: drive.terminal,
            name: excitation.name.clone(),
            launch: Launch::Plane(Wave::new(k, e)),
            amplitude: constant(amplitude, "the amplitude")?,
            factor: drive.amplitude,
            delay: drive.delay,
            waveform: Waveform::of_model(input.project, self.model, excitation.signal)?,
            lead: 0.0,
        })
    }

    /// The medium along the total-field box's edges, which plane waves
    /// enter through: (ε, μ), one for every point the corrections take.
    fn edge_medium(&self, corrections: &Corrections) -> Result<(f64, f64), String> {
        let mut found: Option<usize> = None;
        for tap in corrections.taps() {
            let material = self
                .materials
                .at(self.space.x.clamp(tap.x), self.space.z.clamp(tap.z));
            match found {
                None => found = Some(material),
                Some(other) if other != material => {
                    return Err(format!(
                        "plane waves enter through a box two cells inside the open faces, which \
                         crosses materials '{}' and '{}'; pad the open faces with one material, more than two cells deep",
                        self.materials.material(other).name,
                        self.materials.material(material).name
                    ));
                }
                Some(_) => {}
            }
        }
        let material =
            found.ok_or("a plane wave needs an open face to enter through; the domain has none")?;
        let medium = self.materials.material(material);
        if medium.pec {
            return Err(format!(
                "plane waves enter through material '{}', a conductor; pad the open faces with \
                 a dielectric",
                medium.name
            ));
        }
        if !self.materials.plain(material) {
            return Err(format!(
                "plane waves enter through material '{}', which must be constant, isotropic, \
                 linear and not dispersive there: pad the open faces with such a material, more \
                 than two cells deep",
                medium.name
            ));
        }
        let value = |property: &medium::Property| property.value(None, 0);
        Ok((value(&medium.eps_r) * EPS_0, value(&medium.mu_r) * MU_0))
    }

    /// The background's relative ε and μ, if constant and linear.
    fn background(&self) -> Option<(f64, f64)> {
        let index = self.materials.background;
        let medium = self.materials.material(index);
        (self.materials.plain(index) && !medium.pec)
            .then(|| (medium.eps_r.value(None, 0), medium.mu_r.value(None, 0)))
    }

    /// How a run whose plane waves cross periodic faces at an angle wraps,
    /// and the wavenumbers along x and z it keeps: the waves' at the
    /// center frequency. `None` when no wave crosses them at an angle.
    fn bloch(
        &self,
        waves: &[Wave],
        drivers: &[Driver],
        (eps, mu): (f64, f64),
        warnings: &mut Vec<String>,
    ) -> Result<Option<(Bloch, [f64; 2])>, String> {
        let space = &self.space;
        let periodic = [space.x.periodic(), space.z.periodic()];
        let speed = 1.0 / (eps * mu).sqrt();
        let k0 = 2.0 * PI * self.center_frequency / speed;
        let along = |wave: &Wave| {
            let direction = [wave.direction.0, wave.direction.1];
            [0, 1].map(|axis| {
                if periodic[axis] && direction[axis].abs() > 1e-9 {
                    k0 * direction[axis]
                } else {
                    0.0
                }
            })
        };
        let Some(k) = waves.first().map(along) else {
            return Ok(None);
        };
        if waves.iter().any(|wave| along(wave) != k) {
            return Err(
                "plane waves driven together across periodic faces must share their direction: \
                 a Bloch-periodic run keeps one wavenumber along the faces"
                    .into(),
            );
        }
        if k == [0.0; 2] {
            return Ok(None);
        }
        if drivers
            .iter()
            .any(|driver| matches!(driver.launch, Launch::Port(_)))
        {
            return Err(
                "waveguide ports cannot join a run whose plane wave crosses periodic faces at an \
                 angle: the 2D FDTD's ports take no Bloch phase yet"
                    .into(),
            );
        }
        if waves.iter().any(|wave| {
            let normal = if periodic[0] {
                wave.direction.1
            } else {
                wave.direction.0
            };
            normal.abs() < 1e-6
        }) {
            return Err("a plane wave may not run along the periodic faces".into());
        }
        // The angle follows the frequency: sin θ = k_t / k.
        let transverse = k[0].hypot(k[1]);
        let cutoff = transverse * speed / (2.0 * PI);
        let angle = |frequency: f64| {
            (transverse * speed / (2.0 * PI * frequency))
                .asin()
                .to_degrees()
        };
        let (start, end) = self.band;
        let center = angle(self.center_frequency);
        if start < cutoff {
            warnings.push(format!(
                "the plane wave keeps its wavenumber along the periodic faces, so below {:.4} GHz, \
                 where it would turn past 90°, it does not propagate",
                cutoff / 1e9
            ));
        } else if (angle(start) - center).abs() > 1.0 || (angle(end) - center).abs() > 1.0 {
            warnings.push(format!(
                "the plane wave keeps its wavenumber along the periodic faces, so its angle runs \
                 from {:.1}° at {:.4} GHz to {:.1}° at {:.4} GHz, {center:.1}° at the center; \
                 split the job by band to hold it closer",
                angle(start),
                start / 1e9,
                angle(end),
                end / 1e9
            ));
        }
        Ok(Some((Bloch::new(space, k), k)))
    }

    /// A Bloch-periodic run's plane wave: its 1D grid along the open axis.
    fn feed(&self, wave: Wave, k: [f64; 2], medium: (f64, f64), scale: f64) -> Feed {
        let space = &self.space;
        let normal = if space.x.periodic() { 1 } else { 0 };
        let (line, transverse, along) = if normal == 1 {
            (&space.z, &space.x, wave.direction.1)
        } else {
            (&space.x, &space.z, wave.direction.0)
        };
        let (face, side, delta) = if along > 0.0 {
            (line.nodes[line.first], 1.0, line.h[line.first])
        } else {
            (line.nodes[line.last], -1.0, line.h[line.last - 1])
        };
        let depth = line.nodes[line.last] - line.nodes[line.first];
        let period = transverse.nodes[transverse.last] - transverse.nodes[transverse.first];
        let cell = period / (transverse.last - transverse.first) as f64;
        // E_y in TE_y; the periodic axis's E in TM_y, which along z is −e.
        let shares = (wave.e[1], if normal == 1 { wave.e[0] } else { -wave.e[2] });
        Feed::new(
            normal,
            (face, side),
            depth,
            delta,
            (k[1 - normal], cell),
            shares,
            medium,
            space.dt,
            scale,
        )
    }

    /// The typical cell along each axis inside the extent: the median.
    fn typical_cells(&self) -> (f64, f64) {
        let median = |line: &Line| {
            let mut h: Vec<f64> = line.h[line.first..line.last].to_vec();
            h.sort_by(f64::total_cmp);
            h[h.len() / 2]
        };
        (median(&self.space.x), median(&self.space.z))
    }

    /// Steps one run to its stop.
    fn step<'p>(
        &self,
        input: &SolverInput,
        plan: &'p Plan<'p>,
        mesh: &GridMesh,
        run_plan: &RunPlan,
        context: &mut RunContext,
        device: Device,
    ) -> Result<(recording::Run, Vec<DiagnosticResult<Array>>), SolverError> {
        let failed = SolverError::Failed;
        let space = &self.space;
        let dt = space.dt;
        let mut drivers = run_plan
            .drives
            .iter()
            .map(|drive| self.driver(input, drive))
            .collect::<Result<Vec<_>, String>>()
            .map_err(failed)?;
        let waves: Vec<Wave> = drivers
            .iter()
            .filter_map(|driver| match driver.launch {
                Launch::Plane(wave) => Some(wave),
                Launch::Port(_) | Launch::Sheet(..) => None,
            })
            .collect();
        let (mut te, mut tm) = source::systems(&waves);
        for driver in &drivers {
            if let Launch::Sheet(sheet, _) = driver.launch {
                match self.edges.system(sheet) {
                    space::System::Te => te = true,
                    space::System::Tm => tm = true,
                }
            }
            if let Launch::Port(index) = driver.launch {
                match self.ports.modes[index].system {
                    crate::data::excitation::System::TeY => te = true,
                    crate::data::excitation::System::TmY => tm = true,
                }
            }
        }
        let mut fields = Fields::new(space, te, tm);
        let (corrections, (eps, mu)) = if waves.is_empty() {
            (Corrections::default(), (EPS_0, MU_0))
        } else {
            let corrections = Corrections::new(space, &fields, &self.frame);
            let medium = self.edge_medium(&corrections).map_err(failed)?;
            (corrections, medium)
        };
        let mut general = General::new(input, space, &self.materials, &fields).map_err(failed)?;
        let mut wall_state = space.walls.state();
        let mut warnings = Vec::new();
        let bloch = self
            .bloch(&waves, &drivers, (eps, mu), &mut warnings)
            .map_err(failed)?;
        if bloch.is_some() && !self.edges.is_empty() {
            return Err(failed(
                "elements, discrete ports and sources cannot take a Bloch-periodic run's \
                 complex field; drive the plane wave along the periodic faces' normal"
                    .into(),
            ));
        }
        let mut edge_run: Option<EdgeRun> = if self.edges.is_empty() {
            None
        } else {
            Some(self.edges.run(input, space).map_err(failed)?)
        };
        if bloch.is_some() && general.nonlinear() {
            return Err(failed(
                "a nonlinear material cannot take a Bloch-periodic run's complex field; drive \
                 the plane wave along the periodic faces' normal"
                    .into(),
            ));
        }
        let mut imaginary = match bloch {
            Some(_) => {
                fields.wraps = false;
                let mut fields = fields.clone();
                fields.wraps = false;
                let general =
                    General::new(input, space, &self.materials, &fields).map_err(failed)?;
                Some(Imaginary {
                    fields,
                    general,
                    walls: space.walls.state(),
                })
            }
            None => None,
        };
        if te && tm && general.nonlinear() {
            return Err(failed(
                "a nonlinear material's |E| would couple E along y with E in the plane, which \
                 the 2D FDTD steps apart: drive E along y or in the plane, not both"
                    .into(),
            ));
        }
        // The box's edges take the incident wave of a plain material, and
        // outside it the grid holds the scattered field alone.
        let sx = space.layout.sx;
        let outside = |component: Component, point: &odezva_fdtd::point::Point| {
            self.frame.has_edges()
                && !self
                    .frame
                    .total(component, point.index % sx, point.index / sx)
        };
        for component in Component::ALL {
            let points = general.points(component);
            let edge = corrections
                .targets()
                .filter(|&(target, _)| target == component)
                .find_map(|(_, index)| points.iter().find(|p| p.index == index));
            if let Some(point) = edge.or_else(|| points.iter().find(|p| outside(component, p))) {
                let (material, _) = point.sides[0];
                return Err(failed(format!(
                    "material '{}' reaches the box two cells inside the open faces that plane \
                     waves and ports enter through; varying, dispersive and nonlinear materials \
                     must stay inside it",
                    self.materials.material(material).name
                )));
            }
        }
        let speed = 1.0 / (eps * mu).sqrt();
        let eta = (mu / eps).sqrt();
        let cells = self.typical_cells();
        let mut incident = Vec::with_capacity(drivers.len());
        let mut launched = Vec::new();
        let mut launches = Vec::new();
        let mut slots = Vec::with_capacity(drivers.len());
        for driver in &mut drivers {
            let wave = match driver.launch {
                Launch::Plane(wave) => wave,
                Launch::Sheet(..) => {
                    slots.push(Slot::Sheet);
                    continue;
                }
                Launch::Port(index) => {
                    let (port, corrections) = PortIncident::new(
                        space,
                        &fields,
                        &self.ports,
                        &self.ports.modes[index],
                        driver.amplitude,
                    );
                    // The signal is the wave's value at the face.
                    driver.lead = port.aux.lead(0.0, port.speed);
                    slots.push(Slot::Port(launched.len()));
                    launched.push(port);
                    launches.push(corrections);
                    continue;
                }
            };
            if let Some((_, k)) = bloch {
                incident.push(Incident::Bloch(self.feed(
                    wave,
                    k,
                    (eps, mu),
                    driver.amplitude,
                )));
                slots.push(Slot::Plane(incident.len() - 1));
                continue;
            }
            let distances = corrections.taps().map(|tap| wave.distance(tap.x, tap.z));
            let (start, end) = distances.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), d| {
                (a.min(d), b.max(d))
            });
            // The signal is the wave's value where it reaches the extent.
            let (x, z) = (&space.x, &space.z);
            let reference = [x.first, x.last]
                .into_iter()
                .flat_map(|i| [z.first, z.last].map(|k| wave.distance(x.nodes[i], z.nodes[k])))
                .fold(f64::INFINITY, f64::min);
            let delta = matched_spacing(wave.direction, cells, dt, speed, self.center_frequency);
            let aux = Aux::new(start.min(reference), end, delta, (eps, mu), dt);
            driver.lead = aux.lead(reference, speed);
            slots.push(Slot::Plane(incident.len()));
            // The signal carries the drive's factor.
            incident.push(Incident::Line {
                wave,
                aux,
                scale: driver.amplitude,
            });
        }

        let mut reference =
            Waveform::of_model(input.project, self.model, run_plan.reference).map_err(failed)?;
        let time_unit = input.project.units().time;
        let (time_scale, time_symbol) = (time_unit.si_factor(), time_unit.symbol());
        let drives: Vec<_> = drivers
            .iter()
            .map(|driver| recording::Drive {
                terminal: driver.terminal,
                incident: match driver.launch {
                    Launch::Plane(_) => recording::Incident::Wave {
                        amplitude: driver.amplitude,
                        eta,
                    },
                    Launch::Sheet(_, incident) => incident,
                    // A unit power wave for a unit signal.
                    Launch::Port(index) => {
                        let eta = self.ports.modes[index].eta;
                        recording::Incident::Wave {
                            amplitude: eta.sqrt(),
                            eta,
                        }
                    }
                },
            })
            .collect();
        let step_aux =
            |incident: &mut [Incident], launched: &mut [PortIncident], values: &[f64]| {
                for (slot, value) in slots.iter().zip(values) {
                    match *slot {
                        Slot::Plane(k) => incident[k].step_e(*value),
                        Slot::Port(k) => launched[k].aux.step_e(*value),
                        Slot::Sheet => {}
                    }
                }
            };
        let terminal = run_plan.terminal;
        let mut run = plan.time_run(terminal, &drives, dt);
        let mut imaginary_run = imaginary
            .as_ref()
            .map(|_| plan.time_run(terminal, &drives, dt));
        let run_name = match terminal {
            Some(terminal) => format!(
                "excitation '{}' mode {}",
                drivers[0].name,
                terminal.mode + 1
            ),
            None => "the simultaneous run".to_owned(),
        };
        let extrapolation = match self.stop {
            StopCriterion::EnergyDecay {
                extrapolate: Some(db),
                ..
            } => {
                if bloch.is_some() {
                    warnings.push(format!(
                        "{run_name}: not extrapolated, since a Bloch-periodic run's signals are \
                         complex"
                    ));
                    None
                } else if self.model.nonlinear().is_empty() {
                    Some(10f64.powf(db / 20.0))
                } else {
                    warnings.push(format!(
                        "{run_name}: not extrapolated, since it has nonlinear materials or \
                         materials that vary in time"
                    ));
                    None
                }
            }
            _ => None,
        };
        if extrapolation.is_some() {
            run = run.extrapolating();
        }
        let mut energy_series = input
            .wants(diagnose::ENERGY)
            .then(diagnose::EnergySeries::default);

        let signal_end = drivers
            .iter()
            .map(|driver| driver.waveform.end() + driver.delay)
            .fold(0.0, f64::max);
        let slowest = self
            .materials
            .media
            .iter()
            .filter(|medium| !medium.pec)
            .map(|medium| medium.speed())
            .fold(f64::INFINITY, f64::min);
        let (x, z) = (&space.x, &space.z);
        let diagonal =
            (x.nodes[x.last] - x.nodes[x.first]).hypot(z.nodes[z.last] - z.nodes[z.first]);
        let transit = diagonal / slowest;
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

        let values = |drivers: &mut [Driver], time: f64, lead: bool| {
            drivers
                .iter_mut()
                .map(|driver| driver.at(time + if lead { driver.lead } else { 0.0 }))
                .collect::<Result<Vec<_>, String>>()
        };
        // The 1D grids start with their sources' first values.
        let first = values(&mut drivers, 0.0, true).map_err(failed)?;
        step_aux(&mut incident, &mut launched, &first);
        let mut now = values(&mut drivers, 0.0, false).map_err(failed)?;
        // Per drive, its sheet and the sheet's source at a drive value.
        let sheet_values = |edge_run: &Option<EdgeRun>, drivers: &[Driver], values: &[f64]| {
            drivers
                .iter()
                .zip(values)
                .map(|(driver, &value)| match (driver.launch, edge_run) {
                    (Launch::Sheet(sheet, _), Some(run)) => Some((sheet, run.source(sheet, value))),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let mut sheets_now = sheet_values(&edge_run, &drivers, &now);
        let first_signal = reference.value(0.0).map_err(failed)?;
        let first_times = Times {
            e: 0.0,
            h: -dt / 2.0,
        };
        run.step(
            &View {
                mesh,
                fields: &fields,
                incident: &incident,
                launched: &launched,
                general: &general,
                walls: &wall_state,
                part: Part::Real,
                edges: edge_run.as_ref(),
                sheets: &sheets_now,
            },
            first_times,
            first_signal,
            &now,
        );
        if let (Some(part), Some(run)) = (&imaginary, &mut imaginary_run) {
            run.step(
                &part.view(mesh, &incident, &launched),
                first_times,
                first_signal,
                &now,
            );
        }

        let mut gpu = match device {
            Device::Cpu => None,
            Device::Gpu => {
                let unsupported = if bloch.is_some() {
                    Some("Bloch-periodic runs")
                } else if edge_run.is_some() {
                    Some("elements, discrete ports and sources")
                } else if Component::ALL
                    .into_iter()
                    .any(|component| !general.points(component).is_empty())
                {
                    Some("materials that vary in time or are dispersive or nonlinear")
                } else {
                    None
                };
                if let Some(what) = unsupported {
                    return Err(failed(format!(
                        "{what} are not stepped on the GPU yet; run the setup with the 2D FDTD"
                    )));
                }
                let gpu =
                    gpu::GpuRun::new(space, &fields, &corrections, &launches, mesh, context.gpu())
                        .map_err(failed)?;
                tracing::info!("stepping on the GPU {}", gpu.adapter());
                Some(gpu)
            }
        };
        // The times of each of the recording's calls, as the loop gives them.
        let times_of = |call: usize| match call {
            0 => first_times,
            call => {
                let t = (call - 1) as f64 * dt;
                Times {
                    e: t + dt,
                    h: t + dt / 2.0,
                }
            }
        };
        // Starts a batch at `start`: the 1D grids' lead steps through it for
        // what their corrections add, and the recording says what it reads.
        let launch = |gpu: &mut gpu::GpuRun,
                      (incident, launched): &mut (Vec<Incident>, Vec<PortIncident>),
                      drivers: &mut [Driver],
                      run: &recording::TimeRun,
                      start: usize,
                      next_check: usize|
         -> Result<(), SolverError> {
            // A batch ends where the extrapolation checks, so the fields
            // are there if the run stops.
            let mut count = gpu::BATCH.min(steps - start);
            if extrapolation.is_some() && next_check > start {
                count = count.min(next_check - start);
            }
            let mut reads = Vec::with_capacity(count);
            let mut gathered = 0;
            let mut taps = Vec::new();
            for k in 0..count {
                taps.clear();
                run.reads(start + k + 1, &times_of, &mut taps);
                let step_reads = gpu.reads(&taps);
                if k > 0 && gathered + step_reads.len() > gpu.capacity() {
                    break;
                }
                gathered += step_reads.len();
                reads.push(step_reads);
            }
            let count = reads.len();
            let (jh, je) = gpu.targets();
            let mut deltas_h = vec![0f32; count * jh];
            let mut deltas_e = vec![0f32; count * je];
            let sources = (&corrections, launches.as_slice());
            for k in 0..count {
                let time = (start + k) as f64 * dt + dt;
                gpu.deltas(
                    false,
                    sources,
                    incident,
                    launched,
                    &mut deltas_h[k * jh..(k + 1) * jh],
                );
                for wave in incident.iter_mut() {
                    wave.step_h();
                }
                for port in launched.iter_mut() {
                    port.aux.step_h();
                }
                gpu.deltas(
                    true,
                    sources,
                    incident,
                    launched,
                    &mut deltas_e[k * je..(k + 1) * je],
                );
                let next = values(drivers, time, true).map_err(failed)?;
                step_aux(incident, launched, &next);
            }
            let energy: Vec<bool> = (start..start + count)
                .map(|m| m % ENERGY_INTERVAL == 0 || m + 1 == start + count)
                .collect();
            gpu.submit(start, reads, (&deltas_h, &deltas_e), &energy)
                .map_err(failed)
        };
        // The 1D grids as the next batch starts.
        let mut lead = (incident.clone(), launched.clone());
        // A plane wave has crossed the domain a transit after its drive.
        let waves = !incident.is_empty();
        let mut tracked = stop::Energy::new(signal_end, waves.then_some(signal_end + transit));
        let mut decayed = false;
        let mut taken = steps;
        // The spectra are first checked a few periods of the highest frequency
        // after the drives end, then after a quarter of the time since they
        // ended, with the checks kept to `check_share` of the run's
        // arithmetic at some 30 operations per point and step.
        let check_every = ((recording::CHECK_PERIODS / self.max_frequency) / dt)
            .ceil()
            .max(1.0) as usize;
        let step_work = 30.0 * (space.layout.sx * space.layout.sz) as f64;
        let drives_end = (signal_end / dt).ceil() as usize;
        let mut next_check = drives_end + check_every;
        let mut extrapolated = false;
        for n in 0..steps {
            let t = n as f64 * dt;
            if n % 16 == 0 {
                context.check()?;
            }
            let half = t + dt / 2.0;
            let time = t + dt;

            if let Some(gpu) = &mut gpu {
                if !gpu.holds(n) {
                    if !gpu.pending() {
                        launch(gpu, &mut lead, &mut drivers, &run, n, next_check)?;
                    }
                    // The next batch is queued before this one is waited
                    // for, so that the GPU steps on while this one is read
                    // back and recorded; but not past a check, which may
                    // stop the run.
                    let start = gpu.next_start();
                    if start < steps && (extrapolation.is_none() || next_check > start) {
                        launch(gpu, &mut lead, &mut drivers, &run, start, next_check)?;
                    }
                    gpu.collect().map_err(failed)?;
                }
                for wave in &mut incident {
                    wave.step_h();
                }
                for port in &mut launched {
                    port.aux.step_h();
                }
                gpu.refresh(n, &mut fields);
            } else {
                general
                    .half_step(space, &self.materials, half)
                    .map_err(failed)?;
                fields
                    .step_h(space, &mut general, &mut wall_state)
                    .map_err(failed)?;
                corrections.apply_h(&mut fields, &incident, Part::Real);
                for (corrections, port) in launches.iter().zip(&launched) {
                    corrections.apply_h(&mut fields, std::slice::from_ref(port), Part::Real);
                }
                if let Some(part) = &mut imaginary {
                    part.general
                        .half_step(space, &self.materials, half)
                        .map_err(failed)?;
                    part.fields
                        .step_h(space, &mut part.general, &mut part.walls)
                        .map_err(failed)?;
                    corrections.apply_h(&mut part.fields, &incident, Part::Imaginary);
                }
                for wave in &mut incident {
                    wave.step_h();
                }
                for port in &mut launched {
                    port.aux.step_h();
                }
                general
                    .whole_step(space, &self.materials, time)
                    .map_err(failed)?;
                if let (Some((bloch, _)), Some(part)) = (&bloch, &mut imaginary) {
                    bloch.wrap_h(space, &mut fields, &mut part.fields);
                    part.general
                        .whole_step(space, &self.materials, time)
                        .map_err(failed)?;
                    part.fields
                        .step_e(space, &mut part.general)
                        .map_err(failed)?;
                    corrections.apply_e(&mut part.fields, &incident, Part::Imaginary);
                }
                if let Some(edges) = &mut edge_run {
                    edges.keep(&fields);
                }
                fields.step_e(space, &mut general).map_err(failed)?;
                corrections.apply_e(&mut fields, &incident, Part::Real);
                for (corrections, port) in launches.iter().zip(&launched) {
                    corrections.apply_e(&mut fields, std::slice::from_ref(port), Part::Real);
                }
                if edge_run.is_some() {
                    let after = values(&mut drivers, time, false).map_err(failed)?;
                    let before = sheet_values(&edge_run, &drivers, &now);
                    let later = sheet_values(&edge_run, &drivers, &after);
                    let drive: Vec<_> = before
                        .into_iter()
                        .zip(later)
                        .filter_map(|(before, later)| Some((before?.0, before?.1, later?.1)))
                        .collect();
                    if let Some(edges) = &mut edge_run {
                        edges.step(dt, &mut fields, time, &drive).map_err(failed)?;
                    }
                }
                if let (Some((bloch, _)), Some(part)) = (&bloch, &mut imaginary) {
                    bloch.wrap_e(space, &mut fields, &mut part.fields);
                }
            }
            let next = values(&mut drivers, time, true).map_err(failed)?;
            step_aux(&mut incident, &mut launched, &next);

            now = values(&mut drivers, time, false).map_err(failed)?;
            sheets_now = sheet_values(&edge_run, &drivers, &now);
            let signal = reference.value(time).map_err(failed)?;
            run.step(
                &View {
                    mesh,
                    fields: &fields,
                    incident: &incident,
                    launched: &launched,
                    general: &general,
                    walls: &wall_state,
                    part: Part::Real,
                    edges: edge_run.as_ref(),
                    sheets: &sheets_now,
                },
                Times { e: time, h: half },
                signal,
                &now,
            );
            if let (Some(part), Some(run)) = (&imaginary, &mut imaginary_run) {
                run.step(
                    &part.view(mesh, &incident, &launched),
                    Times { e: time, h: half },
                    signal,
                    &now,
                );
            }

            // Always, for the warning about energy left at the end.
            if n % ENERGY_INTERVAL == 0 {
                let fields_energy = match &gpu {
                    Some(gpu) => gpu
                        .energy(n)
                        .expect("a batch sums the energy at the interval"),
                    None => fields.energy(space, &general),
                };
                let energy = fields_energy
                    + edge_run.as_ref().map_or(0.0, |edges| edges.energy(&fields))
                    + imaginary
                        .as_ref()
                        .map_or(0.0, |part| part.fields.energy(space, &part.general));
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
        let _ = now;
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
        let mut diagnostics = Vec::new();
        if let Some(series) = energy_series {
            let stop = match (decay, decayed) {
                (Some(_), true) => "the energy decayed",
                (Some(_), false) => "the time limit, before the energy decayed",
                (None, _) => "the duration",
            };
            diagnostics.push(series.finish(terminal, stop, taken));
        }
        let mut stored = match &gpu {
            // A batch sums the energy wherever a run may stop.
            Some(gpu) => taken
                .checked_sub(1)
                .and_then(|n| gpu.energy(n))
                .unwrap_or_default(),
            None => fields.energy(space, &general),
        };
        if let (Some(part), Some(other)) = (&imaginary, &imaginary_run) {
            stored += part.fields.energy(space, &part.general);
            run.join_imaginary(other);
        }
        let (mut modulation, mut dissipated) = (0.0, 0.0);
        if let Some(edges) = &edge_run {
            let books = edges.totals(&fields);
            stored += books.stored;
            modulation += books.modulation;
            dissipated += books.dissipated;
        }
        let mut recorded = run.finish(stored, modulation, dissipated);
        recorded.warnings.extend(warnings);
        Ok((recorded, diagnostics))
    }
}

/// The imaginary part of a Bloch-periodic run's field.
struct Imaginary {
    fields: Fields,
    general: General,
    walls: walls::WallState,
}

impl Imaginary {
    fn view<'a>(
        &'a self,
        mesh: &'a GridMesh<'a>,
        incident: &'a [Incident],
        launched: &'a [PortIncident],
    ) -> View<'a> {
        View {
            mesh,
            fields: &self.fields,
            incident,
            launched,
            general: &self.general,
            walls: &self.walls,
            part: Part::Imaginary,
            edges: None,
            sheets: &[],
        }
    }
}

/// What a run drives: one terminal alone, or several together.
struct RunPlan {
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

/// What a drive launches: a plane wave, or the port mode of
/// [`Ports::modes`] at an index.
#[derive(Debug, Clone, Copy)]
enum Launch {
    Plane(Wave),
    Port(usize),
    /// A discrete port's or a source's sheet among the elements, and what
    /// it brings in.
    Sheet(usize, recording::Incident),
}

/// Where a drive's 1D grid is: among the plane waves or the port modes.
#[derive(Debug, Clone, Copy)]
enum Slot {
    Plane(usize),
    Port(usize),
    /// An edge, which has none.
    Sheet,
}

/// A plane wave or port mode during a run, with its own signal, scaled and
/// delayed.
struct Driver {
    terminal: Terminal,
    name: String,
    launch: Launch,
    /// Peak E, V/m, of a plane wave; 1 for a port mode, whose unit is
    /// √W/m.
    amplitude: f64,
    factor: f64,
    /// s.
    delay: f64,
    waveform: Waveform,
    /// How much earlier its 1D grid's source runs than the wave reaches
    /// the box, s.
    lead: f64,
}

impl Driver {
    /// Its signal at `time`, `delay` later, times its factor, and 0 before
    /// the delay.
    fn at(&mut self, time: f64) -> Result<f64, String> {
        let time = time - self.delay;
        if time < 0.0 {
            return Ok(0.0);
        }
        Ok(self.factor * self.waveform.value(time)?)
    }
}

fn significant(value: f64, digits: i32) -> String {
    if value == 0.0 || !value.is_finite() {
        return format!("{value}");
    }
    let magnitude = value.abs().log10().floor() as i32;
    let decimals = (digits - 1 - magnitude).max(0) as usize;
    format!("{value:.decimals$}")
}

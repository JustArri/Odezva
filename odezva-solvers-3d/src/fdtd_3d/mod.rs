//! The 3D FDTD: Maxwell's equations by finite differences on a graded
//! rectilinear Yee grid in x, y and z (see `book/src/design/fdtd-3d.md`).
//!
//! Phase 1: constant materials averaged over each point's dual cell,
//! perfect conductors staircased, every boundary with a convolutional PML
//! on open faces, plane waves at any angle through a total-field box,
//! probes and field monitors, and the energy-decay and duration stops. The
//! fields are flat arrays stepped by loops over the grid, with coefficient
//! tables, as a GPU would step them.

mod bloch;
mod edges;
mod eigen;
mod ferrite;
mod fields;
mod general;
mod gpu;
mod medium;
mod modes;
mod oblique;
mod port;
mod sampling;
mod source;
mod space;
pub mod subgrid;
mod surfaces;
mod symmetry;
#[cfg(test)]
mod tests;
mod tilt;
mod walls;

use crate::{
    data::{
        capability::{
            Capabilities, CellShape, DiagnosticSpec, ExcitationType, MesherCapabilities,
            MesherInfo, OutputType, SignalType, SolverInfo,
        },
        domain::{Boundary, Dimension, Face},
        excitation::{ExcitationKind, Terminal, plane_wave_vectors},
        field::Quantity,
        geometry::Axis,
        model::Model,
        object::ShapeKind,
        output::OutputKind,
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
use bloch::{Bloch, BlochWave, Part};
use edges::{EdgeRun, Edges};
use fields::{Fields, Precision};
use general::General;
use medium::{C_0, Materials};
use odezva_fdtd::{
    elements::Owner,
    grid::{End, Line, LineSettings, Target, fixed_mesh_lines, mesh_lines},
    plane::{Aux, matched_spacing},
    stop,
};
use port::{PortIncident, PortSettings, Ports};
use sampling::{GridMesh, View};
use source::{Corrections, Frame, Incident, Prepared, Wave};
use space::{Space, SpaceSettings};
use std::{collections::HashMap, f64::consts::PI};

/// Steps between energy checks of the energy-decay criterion.
const ENERGY_INTERVAL: usize = 16;
/// Steps between progress reports.
const PROGRESS_INTERVAL: usize = 50;
/// A run never takes more steps than this.
const MAX_STEPS: usize = 20_000_000;
/// The time step as a share of the stable one.
const COURANT: f64 = 0.95;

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
/// The matched loss in a Bloch-periodic run's PML, as a share of its σ.
const PML_LOSS: f64 = 0.02;

/// Materials that vary in time are sampled over this many transits of the
/// domain's diagonal, after twice the longest signal, when the run stops on
/// energy decay.
const SAMPLED_TRANSITS: f64 = 50.0;
/// What automatic Fourier sampling resolves: four samples per period of
/// the highest frequency in the run.
const AUTO_SAMPLES_PER_PERIOD: f64 = 4.0;
/// The id of the mesher the 3D FDTD meshes with.
const MESHER: &str = "rectilinear_3d";
const MESH: &str = "mesh";

pub struct Fdtd3d;

impl Solver for Fdtd3d {
    fn info(&self) -> SolverInfo {
        use ExcitationType::*;
        use OutputType::*;
        use SignalType::*;

        SolverInfo {
            id: "fdtd_3d".into(),
            name: "3D FDTD".into(),
            version: env!("APP_VERSION").into(),
            description: "Finite differences in the time domain on a graded rectilinear grid in \
                x, y and z, with materials averaged over each cell and a convolutional PML. \
                Materials may vary in space and time, be dispersive or nonlinear; perfect \
                conductors and lossy metals with conformal walls, plane waves, waveguide ports, \
                probes and monitors."
                .into(),
            capabilities: Capabilities {
                dimensions: vec![Dimension::Three],
                time_varying_materials: true,
                space_varying_materials: true,
                booleans: true,
                sheets: true,
                wires: true,
                meshes: true,
                dispersion: true,
                loss_tangent: true,
                anisotropic_materials: true,
                lossy_metal: true,
                ferrites: true,
                nonlinear_materials: true,
                dispersion_tables: true,
                touchstone_blocks: true,
                multiport_blocks: true,
                circuits: true,
                output_bands: true,
                conversion: false,
                lumped_elements: true,
                diodes: true,
                simultaneous: true,
                mesh_rules: true,
                fixed_mesh: true,
                boundaries: vec![
                    Boundary::Electric,
                    Boundary::Magnetic,
                    Boundary::Open,
                    Boundary::Periodic,
                ],
                shapes: vec![
                    ShapeKind::Box,
                    ShapeKind::Sphere,
                    ShapeKind::Ellipsoid,
                    ShapeKind::Cylinder,
                    ShapeKind::Extrusion,
                    ShapeKind::Cone,
                    ShapeKind::Torus,
                    ShapeKind::Revolve,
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
                    PortSignals,
                    EnergyBalance,
                    FarField,
                    SurfaceMonitor,
                    Voltage,
                    Current,
                ],
            },
            settings: settings(),
            diagnostics: [
                vec![mesh_spec()],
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
        Some(std::sync::Arc::new(Rectilinear3d))
    }

    fn port_modes(
        &self,
        input: &SolverInput,
    ) -> Option<Result<DiagnosticResult<Array>, SolverError>> {
        Some(port_survey(input).map_err(SolverError::Failed))
    }

    fn run(
        &self,
        input: &SolverInput,
        context: &mut RunContext,
    ) -> Result<Results<Array>, SolverError> {
        solve(input, context, Device::Cpu)
    }
}

/// The 3D FDTD with its fields stepped on a GPU: the same grid, sources
/// and recording.
pub struct Fdtd3dGpu;

impl Solver for Fdtd3dGpu {
    fn info(&self) -> SolverInfo {
        let mut info = Fdtd3d.info();
        info.id = "fdtd_3d_gpu".into();
        info.name = "3D FDTD (GPU)".into();
        info.description = "The 3D FDTD with its fields stepped on a GPU in single precision, \
            through Vulkan, Metal or DirectX 12; spectra and energies are summed in double \
            precision. Materials may vary in space and time, be dispersive or nonlinear; \
            perfect conductors with conformal walls, lossy metals, plane waves at any angle, \
            Bloch-periodic cells among them, waveguide and \
            discrete ports, sources, lumped elements, diodes, circuits and Touchstone \
            blocks, probes and monitors."
            .into();
        info.capabilities.ferrites = false;
        // It steps in single precision on the GPU.
        info.settings
            .retain(|setting| setting.key != "precision" && setting.key != "subgrid_steps");
        // A run of a few hundred thousand cells keeps an RTX 3090 busy:
        // four runs sharing it took 48 s each where one alone took 29 s.
        info.gpu = crate::data::capability::GpuUse::Whole;
        // Its host thread mostly waits on the GPU.
        info.cores = crate::data::capability::CoreUse::One;
        info
    }

    fn mesher(&self) -> Option<std::sync::Arc<dyn Mesher>> {
        Some(std::sync::Arc::new(Rectilinear3d))
    }

    fn port_modes(
        &self,
        input: &SolverInput,
    ) -> Option<Result<DiagnosticResult<Array>, SolverError>> {
        Some(port_survey(input).map_err(SolverError::Failed))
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

/// The ports' modes at the mode frequency, without a run.
fn port_survey(input: &SolverInput) -> Result<DiagnosticResult<Array>, String> {
    let problem = Problem::new(input, false, false)?;
    let (mode_frequency, samples, band) = problem.port_settings;
    port::survey(
        problem.model,
        &problem.space,
        &PortSettings {
            mode_frequency,
            samples,
            band,
            frequencies: &[],
        },
    )
}

fn solve(
    input: &SolverInput,
    context: &mut RunContext,
    device: Device,
) -> Result<Results<Array>, SolverError> {
    context.report(Progress::new(Phase::Meshing));
    // The GPU opens while the grid is built.
    let choice = context.gpu().map(str::to_owned);
    let opening = matches!(device, Device::Gpu)
        .then(|| std::thread::spawn(move || gpu::open(choice.as_deref())));
    let problem = Problem::new(input, true, matches!(device, Device::Cpu));
    let opened = opening.map(|opening| {
        opening
            .join()
            .unwrap_or_else(|_| Err("opening the GPU failed".into()))
    });
    let problem = problem.map_err(SolverError::Failed)?;
    let mut results = Results::default();
    results.warnings.extend(problem.notes.clone());
    results.warnings.extend(problem.ports.warnings.clone());
    results.warnings.extend(problem.edges.notes.clone());
    for wire in &input.model.wires {
        let material = input.model.materials.iter().find(|m| m.id == wire.material);
        if let Some(material) = material
            && !wire.straight
            && matches!(
                material.kind,
                odezva_core::data::material::MaterialKind::LossyMetal(_)
            )
        {
            results.warnings.push(format!(
                "wire '{}' of lossy metal '{}' runs as a perfect conductor: its loss is left out; \
                 a straight wire takes it",
                wire.name, material.name
            ));
        }
    }
    if input.wants(MESH) {
        results.diagnostics.push(problem.mesh_diagnostic());
    }
    let mut mesh = GridMesh::new(
        &problem.space,
        problem.frame,
        (&problem.ports, &problem.edges, problem.model),
        problem.material_ids(),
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
    if let Some(diagnostic) = results.diagnostics.iter_mut().find(|d| d.id == MESH) {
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
    for (members, parting) in problem.groups(&plans) {
        let group: Vec<_> = members.iter().map(|&k| &plans[k]).collect();
        let runs = problem.step(
            input,
            &plan,
            &mesh,
            &group,
            parting.as_ref(),
            context,
            opened.as_ref(),
        )?;
        for run in runs {
            results.outputs.extend(run.outputs);
            results.diagnostics.extend(run.diagnostics);
            results.warnings.extend(run.warnings);
            if let Some((terminal, column)) = run.column {
                columns.insert(terminal, column);
            }
        }
    }
    results
        .outputs
        .extend(plan.finish(&columns).map_err(SolverError::Failed)?);
    Ok(results)
}

/// Mesh lines along x, y and z through every object's bounding faces, as
/// fine as each material needs and graded between.
pub struct Rectilinear3d;

impl Mesher for Rectilinear3d {
    fn info(&self) -> MesherInfo {
        MesherInfo {
            id: MESHER.into(),
            name: "3D rectilinear".into(),
            version: env!("APP_VERSION").into(),
            description: "Lines along x, y and z through every object's bounding faces, merged \
                when closer than the minimum cell size. Cells are no longer than the shortest \
                wavelength in the materials an axis crosses there over the cells per wavelength, \
                and neighbors differ by at most the grading. The time step follows from the \
                cells and their materials."
                .into(),
            capabilities: MesherCapabilities {
                dimensions: vec![Dimension::Three],
                cells: CellShape::Rectilinear,
                graded: true,
                conforming: true,
            },
            settings: mesh_settings(),
        }
    }

    fn mesh(&self, input: &SolverInput) -> Result<DiagnosticResult<Array>, SolverError> {
        // The mesh needs no port modes; it shows boxes where the setup's
        // solver builds them, on the CPU.
        let boxes = input.setup.setup.solver != Fdtd3dGpu.info().id;
        let problem = Problem::new(input, false, boxes).map_err(SolverError::Failed)?;
        let mut diagnostic = problem.mesh_diagnostic();
        let mut mesh = GridMesh::new(
            &problem.space,
            problem.frame,
            (&problem.ports, &problem.edges, problem.model),
            problem.material_ids(),
        )
        .with_background(problem.background())
        .with_materials(&problem.materials);
        Plan::new(input, &mut mesh, problem.frequencies.clone())
            .map_err(SolverError::Failed)?
            .describe_monitors(problem.space.dt, &mut diagnostic);
        Ok(diagnostic)
    }
}

fn mesh_spec() -> DiagnosticSpec {
    DiagnosticSpec::new(
        MESH,
        "Mesh",
        false,
        "small",
        "The mesh lines along x, y and z, cell sizes and the time step.",
    )
}

/// What each kind of model part a mesh rule ignores, in the materials'
/// order.
#[derive(Default, Clone)]
struct Ignored {
    objects: Vec<bool>,
    sheets: Vec<bool>,
    wires: Vec<bool>,
}

/// One mesh rule over the model's parts, in meters.
struct Rule {
    /// The boxes (x0, y0, z0, x1, y1, z1) it selects.
    boxes: Vec<[f64; 6]>,
    step: f64,
    /// Cells across each box; 0 for none.
    across: f64,
    edge: Option<f64>,
    buffer: f64,
}

/// How deep boxes may nest.
const BOX_DEPTH: usize = 3;

/// Meshes an axis over a span, features ignored as given, through the
/// required nodes, the whole axis (with its padding) or a part of it.
type MeshAxis<'a> =
    dyn Fn(usize, (f64, f64), &Ignored, &[f64], bool) -> Result<Vec<f64>, String> + 'a;

/// Meshes box `planned` at `depth` inside the lines of its parent, whose
/// cell is `near` (m): the parent's lines inside it are lines of its own,
/// meshed between with every feature but those `base` leaves out, and its
/// own compact features finer than its cell over `ratio` go to boxes
/// inside it, whose features it is then meshed without.
#[allow(clippy::too_many_arguments)]
fn mesh_box(
    planned: subgrid::cluster::Planned,
    parent: &[Line; 3],
    mesh_axis: &MeshAxis<'_>,
    base: &Ignored,
    materials: &medium::Materials,
    (near, ratio, margin): (f64, usize, f64),
    avoid: &[[f64; 3]],
    refused: &subgrid::cluster::Planned,
    depth: usize,
) -> Result<subgrid::cluster::Tree, String> {
    let mut shared: [Vec<f64>; 3] = Default::default();
    for (axis, (&(low, high), line)) in planned.span.iter().zip(parent).enumerate() {
        let tolerance = 1e-9 * (line.nodes[line.last] - line.nodes[line.first]);
        shared[axis] = line
            .nodes
            .iter()
            .copied()
            .filter(|&x| x > low - tolerance && x < high + tolerance)
            .collect();
        if shared[axis].len() < 2 {
            return Err("a box has no lines of its parent".into());
        }
    }
    let lines_with = |ignored: &Ignored, extra: &[Vec<f64>; 3]| -> Result<[Line; 3], String> {
        let mut lines = Vec::with_capacity(3);
        for axis in 0..3 {
            let span = (shared[axis][0], shared[axis][shared[axis].len() - 1]);
            let mut required = shared[axis].clone();
            required.extend(&extra[axis]);
            let nodes = mesh_axis(axis, span, ignored, &required, false)?;
            lines.push(Line::new(&nodes, [End::Electric; 2], 0));
        }
        Ok(lines.try_into().expect("three axes"))
    };
    let full = lines_with(base, &Default::default())?;
    let near = near / ratio as f64;
    let inside: [(f64, f64); 3] = std::array::from_fn(|a| {
        let nodes = &full[a].nodes;
        (
            nodes[2.min(nodes.len() - 1)],
            nodes[nodes.len().saturating_sub(3)],
        )
    });
    let children = if depth < BOX_DEPTH {
        subgrid::cluster::plan(
            materials,
            &full,
            near,
            ratio,
            margin,
            avoid,
            inside,
            Some(&planned),
            refused,
        )
    } else {
        Vec::new()
    };
    if children.is_empty() {
        return Ok(subgrid::cluster::Tree {
            planned,
            lines: full,
            children: Vec::new(),
        });
    }
    let mut ignored = base.clone();
    let mut faces: [Vec<f64>; 3] = Default::default();
    for child in &children {
        for &k in &child.objects {
            ignored.objects[k] = true;
        }
        for &k in &child.sheets {
            ignored.sheets[k] = true;
        }
        for &k in &child.wires {
            ignored.wires[k] = true;
        }
        for (axis, &(low, high)) in child.span.iter().enumerate() {
            faces[axis].extend([low, high]);
        }
    }
    let lines = lines_with(&ignored, &faces)?;
    let children = children
        .into_iter()
        .map(|child| {
            mesh_box(
                child,
                &lines,
                mesh_axis,
                base,
                materials,
                (near, ratio, margin),
                avoid,
                refused,
                depth + 1,
            )
        })
        .collect::<Result<_, _>>()?;
    Ok(subgrid::cluster::Tree {
        planned,
        lines,
        children,
    })
}

/// A setup's mesh rules over the model's parts.
struct MeshRules {
    rules: Vec<Rule>,
    ignored: Ignored,
}

impl MeshRules {
    fn new(
        rules: &[crate::data::setup::MeshRule<crate::expressions::engine::ExpressionValue>],
        materials: &medium::Materials,
    ) -> Result<Self, String> {
        let mut ignored = Ignored {
            objects: vec![false; materials.objects.len()],
            sheets: vec![false; materials.resistive.len()],
            wires: vec![false; materials.wires.len()],
        };
        let mut list = Vec::new();
        for (index, rule) in rules.iter().enumerate() {
            let value = |field: &Option<crate::expressions::engine::ExpressionValue>,
                         name: &str| {
                field
                    .as_ref()
                    .map(|value| {
                        value.constant().ok_or_else(|| {
                            format!("mesh rule {}'s {name} is not constant", index + 1)
                        })
                    })
                    .transpose()
            };
            let step = value(&rule.step, "step")?.unwrap_or(f64::INFINITY);
            let across = value(&rule.cells_across, "cells across")?.unwrap_or(0.0);
            let edge = value(&rule.edge_step, "edge step")?;
            let buffer = value(&rule.buffer, "buffer")?.unwrap_or(3.0);
            let mut boxes = Vec::new();
            for (object, nodes) in materials
                .objects
                .iter()
                .zip(&materials.object_nodes)
                .enumerate()
            {
                if nodes.1.iter().any(|id| rule.nodes.contains(id)) {
                    boxes.push(nodes.0.1);
                    ignored.objects[object] |= rule.ignore;
                }
            }
            for (sheet, sheet_ignored) in materials.resistive.iter().zip(&mut ignored.sheets) {
                if rule.nodes.contains(&sheet.id) {
                    boxes.push(sheet.bounds);
                    *sheet_ignored |= rule.ignore;
                }
            }
            for (wire, wire_ignored) in materials.wires.iter().zip(&mut ignored.wires) {
                if rule.nodes.contains(&wire.id) {
                    let pieces = wire.points.windows(2).map(|pair| (0, pair[0], pair[1]));
                    let pieces: Vec<_> = if wire.straight {
                        pieces.collect()
                    } else {
                        wire.runs.clone()
                    };
                    for (_, from, to) in &pieces {
                        boxes.push([
                            from[0].min(to[0]),
                            from[1].min(to[1]),
                            from[2].min(to[2]),
                            from[0].max(to[0]),
                            from[1].max(to[1]),
                            from[2].max(to[2]),
                        ]);
                    }
                    *wire_ignored |= rule.ignore;
                }
            }
            list.push(Rule {
                boxes,
                step,
                across,
                edge,
                buffer: buffer.max(0.0),
            });
        }
        Ok(Self {
            rules: list,
            ignored,
        })
    }

    /// The cells the rules ask for along `axis` within `range`: over each
    /// box, and around its faces.
    fn targets(&self, axis: usize, (start, end): (f64, f64)) -> Vec<Target> {
        let mut targets = Vec::new();
        let mut push = |low: f64, high: f64, size: f64| {
            let (low, high) = (low.max(start), high.min(end));
            if size.is_finite() && size > 0.0 && high >= low {
                targets.push(Target {
                    start: low,
                    end: high,
                    size,
                });
            }
        };
        for Rule {
            boxes,
            step,
            across,
            edge,
            buffer,
        } in &self.rules
        {
            for bounds in boxes {
                let (low, high) = (bounds[axis], bounds[axis + 3]);
                let mut size = *step;
                if *across > 0.0 && high > low {
                    size = size.min((high - low) / across);
                }
                push(low - buffer * size, high + buffer * size, size);
                if let Some(edge) = edge {
                    for face in [low, high] {
                        push(face - buffer * edge, face + buffer * edge, *edge);
                    }
                }
            }
        }
        targets
    }
}

/// The shapes an outline is made of, inside booleans and beveled ones.
/// An untransformed box without bevels: a slab along every axis.
fn is_slab(outline: &crate::data::shapes::Outline) -> bool {
    use crate::data::{
        shapes::{Outline, Solid},
        transform::Affine,
    };
    matches!(
        outline,
        Outline::Solid { solid: Solid::Box { bevels, .. }, inverse, .. }
            if *inverse == Affine::IDENTITY && bevels.iter().all(Option::is_none)
    )
}

/// Where `outline`'s straight sides that run along an axis lie along
/// `axis`.
fn axis_sides(outline: &crate::data::shapes::Outline, axis: usize) -> Vec<f64> {
    outline
        .straight_edges()
        .into_iter()
        .filter_map(|[p, q]| {
            let length = (0..3).map(|k| (p[k] - q[k]).powi(2)).sum::<f64>().sqrt();
            let level = |k: usize| (p[k] - q[k]).abs() <= 1e-9 * length.max(1e-12);
            (length > 0.0 && level(axis) && (0..3).filter(|&k| level(k)).count() == 2)
                .then_some(p[axis])
        })
        .collect()
}

fn shapes_within(outline: &crate::data::shapes::Outline) -> Vec<&crate::data::shapes::Outline> {
    use crate::data::shapes::Outline;
    match outline {
        Outline::Boolean { operands, .. } => operands.iter().flat_map(shapes_within).collect(),
        Outline::Beveled { inner, .. } => shapes_within(inner),
        _ => vec![outline],
    }
}

/// A curved solid's smallest radius as placed, and the direction it is
/// straight along, if any; `None` for a shape with no curved surface.
fn curvature(outline: &crate::data::shapes::Outline) -> Option<(f64, Option<[f64; 3]>)> {
    use crate::data::shapes::{Outline, Solid};
    // A wall's inner surface bends tighter than its child's by its depth,
    // an offset's by its distance; the smallest radius left counts.
    let moved = |inner: &Outline, by: f64| {
        curvature(inner).map(|(radius, straight)| {
            let moved = radius + by;
            (if moved > 0.0 { moved } else { radius }, straight)
        })
    };
    let (solid, map) = match outline {
        Outline::Solid { solid, map, .. } => (solid, map),
        Outline::Offset { inner, distance } => return moved(inner, *distance),
        Outline::Shell { inner, into, .. } => return moved(inner, -into),
        _ => return None,
    };
    let m = &map.matrix;
    let apply =
        |v: [f64; 3]| -> [f64; 3] { std::array::from_fn(|i| (0..3).map(|j| m[i][j] * v[j]).sum()) };
    let norm = |v: [f64; 3]| v.iter().map(|c| c * c).sum::<f64>().sqrt();
    let unit = |v: [f64; 3]| {
        let n = norm(v);
        (n > 0.0).then(|| v.map(|c| c / n))
    };
    // How much the map shrinks a length at most.
    let scale = (0..3)
        .map(|j| norm([m[0][j], m[1][j], m[2][j]]))
        .fold(f64::INFINITY, f64::min);
    let smallest = |radii: &[f64]| {
        radii
            .iter()
            .copied()
            .filter(|r| *r > 0.0 && r.is_finite())
            .fold(f64::INFINITY, f64::min)
    };
    let (radius, straight) = match solid {
        Solid::Ellipsoid { radii, .. } => (smallest(radii), None),
        Solid::Cylinder { start, end, radius } => (
            smallest(&[*radius]),
            unit(apply(std::array::from_fn(|i| end[i] - start[i]))),
        ),
        Solid::Cone { radii, .. } => (smallest(&[radii[0], radii[1]]), None),
        Solid::Torus { tube, .. } => (smallest(&[*tube]), None),
        Solid::Tube(tube) => (smallest(&[tube.radius]), None),
        // Its arcs at each end, the tightest.
        Solid::Loft(loft) => (smallest(&loft.arc_radii()), None),
        Solid::Extrusion {
            axis,
            profile,
            taper,
            ..
        } => {
            let semi = |axes: &[[f64; 2]; 2]| {
                (0..2)
                    .map(|j| (axes[0][j].powi(2) + axes[1][j].powi(2)).sqrt())
                    .fold(f64::INFINITY, f64::min)
            };
            let radius = match profile.as_ref() {
                Outline::Ellipse { axes, .. } => semi(axes),
                Outline::Ring {
                    axes, inner, outer, ..
                } => smallest(&[*inner, *outer]) * semi(axes),
                _ => return None,
            };
            let mut along = [0.0; 3];
            along[axis.index()] = 1.0;
            (
                radius,
                if *taper == 0.0 {
                    unit(apply(along))
                } else {
                    None
                },
            )
        }
        _ => return None,
    };
    (radius.is_finite() && scale.is_finite() && scale > 0.0).then_some((radius * scale, straight))
}

/// The mesher's settings, which the solver's start with.
fn mesh_settings() -> Vec<SettingSpec> {
    vec![
        SettingSpec::number(
            "cells_per_wavelength",
            "Cells per wavelength",
            Quantity::Dimensionless,
            15.0,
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
            .described("No cell is smaller than this; faces closer together are merged."),
        SettingSpec::number("max_grading", "Grading", Quantity::Dimensionless, 1.5)
            .min(1.0, false)
            .max(4.0, true)
            .grouped("Mesh")
            .described(
                "How much larger a cell may be than its neighbor: lines are added where fine \
                 cells meet coarse ones.",
            ),
        SettingSpec::number(
            "cells_per_radius",
            "Cells per radius",
            Quantity::Dimensionless,
            4.0,
        )
        .min(0.0, true)
        .grouped("Mesh")
        .described(
            "Cells across the smallest radius of each curved solid (sphere, cylinder, cone, \
                 torus, round extrusion), within its box and across its axis, so the curve is \
                 resolved. 0 leaves curves to the wavelength alone.",
        ),
        SettingSpec::number(
            "thin_cylinders",
            "Thin cylinders",
            Quantity::Dimensionless,
            0.3,
        )
        .min(0.0, true)
        .max(0.36, true)
        .grouped("Mesh")
        .described(
            "A straight metal cylinder along an axis, such as a via's barrel, whose radius is \
                 below this share of the cell its surroundings ask for runs as a thin wire: no \
                 fine cells across it, and the wire model gives it the inductance its radius \
                 sets. 0 meshes every cylinder.",
        ),
        SettingSpec::number("max_cell_far", "Far cells", Quantity::Dimensionless, 1.0)
            .min(1.0, true)
            .max(10.0, true)
            .grouped("Mesh")
            .described(
                "How many times larger cells may be outside the model's box (the padding) than \
                 inside it.",
            ),
        SettingSpec::number(
            "min_cell_fraction",
            "Minimum cell, relative",
            Quantity::Dimensionless,
            0.0,
        )
        .min(0.0, true)
        .grouped("Mesh")
        .described(
            "No cell smaller than the largest cell near the model divided by this; thinner \
             parts and gaps merge. 0 leaves only the minimum cell size.",
        ),
        SettingSpec::number(
            "edge_refinement",
            "Metal edge refinement",
            Quantity::Dimensionless,
            0.0,
        )
        .min(0.0, true)
        .grouped("Mesh")
        .described(
            "Cells around the faces and edges of conductors, sheets and wires are the \
                 largest cell near the model divided by this, where currents crowd. 0 is off.",
        ),
        SettingSpec::number(
            "edge_cells",
            "Cells around edges",
            Quantity::Dimensionless,
            3.0,
        )
        .min(0.0, true)
        .grouped("Mesh")
        .described("How many refined cells reach out on each side of a metal edge."),
        SettingSpec::number(
            "sheet_cells",
            "Cells beside sheets",
            Quantity::Dimensionless,
            2.0,
        )
        .min(0.0, true)
        .grouped("Mesh")
        .described(
            "Along a metal sheet's normal, or a flat conductor's, cells near it no larger \
                 than its narrowest width divided by this, so the fields beside a trace are \
                 resolved. 0 leaves them to the rest of the model.",
        ),
        SettingSpec::number("thin_layers", "Thin layers", Quantity::Dimensionless, 0.5)
            .min(0.0, true)
            .grouped("Mesh")
            .described(
                "A dielectric box thinner along an axis than this share of the cells around it \
                 gets no mesh lines of its own along it; the cells it crosses take its exact \
                 share of their volume, so a thin film or substrate does not shorten the time \
                 step. 0 meshes every layer.",
            ),
        SettingSpec::choice(
            "symmetry",
            "Symmetry",
            &[
                ("auto", "Auto: use mirror planes the model has"),
                ("off", "Off: run the whole domain"),
            ],
        )
        .grouped("Mesh")
        .described(
            "Along an axis whose two faces are alike, the mesher puts a line through the \
             domain's middle and mirrors the lines about it where the model mirrors, so that a \
             run may use the plane. Off meshes and runs the whole domain as it is.",
        ),
        SettingSpec::integer("subpixel", "Subpixel samples", 4)
            .min(1.0, true)
            .max(16.0, true)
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
        SettingSpec::choice(
            "subgrid",
            "Subgridding",
            &[
                ("auto", "Auto: a fine box where it saves enough"),
                ("on", "On: a fine box wherever the model allows it"),
                ("off", "Off: the fully fine mesh"),
            ],
        )
        .grouped("Subgridding")
        .described(
            "Auto steps the model's cells in a fine box inside a coarse grid, so that the lines \
             the model needs no longer run through the whole domain, and compact conductors in \
             finer boxes of their own, where that leaves under 70 % of the full mesh's points. \
             On does so wherever the model allows it. Where it does not (waveguide ports, \
             periodic faces, no room in the padding), or saves too little, the run notes why \
             and runs on the fully fine mesh.",
        ),
        SettingSpec::integer("subgrid_ratio", "Subgrid ratio", 3)
            .min(2.0, true)
            .max(5.0, true)
            .grouped("Subgridding")
            .described(
                "How many fine cells, at most, a coarse cell groups per axis, no larger than the \
                 background asks.",
            ),
        SettingSpec::number(
            "subgrid_margin",
            "Subgrid margin",
            Quantity::Dimensionless,
            2.0,
        )
        .min(0.0, true)
        .max(10.0, true)
        .grouped("Subgridding")
        .described("How far the fine box reaches past the model, in the background's cells."),
        SettingSpec::choice(
            "subgrid_steps",
            "Subgrid time steps",
            &[
                ("local", "Local: the coarse grid at its own"),
                ("shared", "Shared: both at the fine box's"),
            ],
        )
        .grouped("Subgridding")
        .described(
            "Local steps the coarse grid several of the fine box's steps at once, as its larger \
             cells allow, solving a small system on the box's surface each time and adding the \
             box's response to it, so that the energy is kept; the box then reaches a few more \
             of its cells past the model. It pays most where the coarse grid is large; on a \
             small one, shared steps can be faster.",
        ),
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
             structure; field monitors, far fields and the energy balance keep what they had at \
             the stop.",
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
        SettingSpec::integer("balance_points", "Balance points", 21)
            .min(1.0, true)
            .max(1001.0, true)
            .grouped("Results")
            .described(
                "Most frequencies the energy balance is taken at, every k-th of the frequency \
                 points. Each lossy point transforms at each of them, so a large lossy volume \
                 takes much memory per point.",
            ),
        SettingSpec::choice(
            "fourier_sampling",
            "Fourier sampling",
            &[
                ("auto", "Automatic"),
                ("every_step", "Every step"),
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
        SettingSpec::choice(
            "precision",
            "Precision",
            &[("double", "Double"), ("single", "Single")],
        )
        .grouped("Performance")
        .described(
            "The precision the fields are kept and stepped in. Single halves their memory and, \
             on large grids that the memory's bandwidth bounds, nearly halves the update's \
             time; its results differ from double's by some 10⁻⁵ of their largest values, as \
             the GPU's do. Spectra and energies are summed in double precision either way.",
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

/// Every how many steps of `dt` the running transforms take a sample.
/// Subgridding goes ahead only where the fine box's and the coarse grid's
/// points come to less than this share of the full mesh's.
const SUBGRID_SAVES: f64 = 0.7;

/// The fine box's cells kept past the model's margin, at least: room for
/// local steps' response, and for a plane wave's box (two cells in) or a
/// far field's (one).
/// Per axis and end, whether the domain's face is a `kind` face.
fn faces_of(model: &Model, kind: Boundary) -> [[bool; 2]; 3] {
    let b = &model.domain.boundaries;
    let is = |face: Option<Boundary>| face == Some(kind);
    [
        [is(b.x_min), is(b.x_max)],
        [is(b.y_min), is(b.y_max)],
        [is(Some(b.z_min)), is(Some(b.z_max))],
    ]
}

fn box_cells(settings: &Settings, model: &Model, ratio: usize) -> usize {
    let local = settings.has("subgrid_steps") && settings.choice("subgrid_steps") == "local";
    (if local { ratio + 3 } else { 0 }).max(if subgrid::surrounded(model) { 4 } else { 0 })
}

/// The subgrid ratio, 0 with subgridding off.
fn subgrid_ratio(settings: &Settings) -> usize {
    if settings.choice("subgrid") == "off" {
        0
    } else {
        settings.integer("subgrid_ratio").max(2) as usize
    }
}

fn fourier_every(settings: &Settings, dt: f64, top: f64, highest: f64) -> Result<usize, String> {
    match settings.choice("fourier_sampling") {
        "every_step" => Ok(1),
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
        _ => {
            let fastest = top.max(highest);
            Ok(((1.0 / (AUTO_SAMPLES_PER_PERIOD * fastest * dt)).floor() as usize).max(1))
        }
    }
}

/// Whether a plane wave of the model crosses periodic faces at an angle.
fn crosses_periodic_faces(model: &Model) -> bool {
    let boundaries = &model.domain.boundaries;
    let periodic = [
        [boundaries.x_min, boundaries.x_max],
        [boundaries.y_min, boundaries.y_max],
        [Some(boundaries.z_min), Some(boundaries.z_max)],
    ]
    .map(|ends| ends.contains(&Some(Boundary::Periodic)));
    model.excitations.iter().any(|excitation| {
        let ExcitationKind::PlaneWave {
            direction,
            polarization,
            ..
        } = &excitation.kind
        else {
            return false;
        };
        let (Ok(theta), Ok(phi), Ok(angle)) = (
            constant(&direction.theta, ""),
            constant(&direction.phi, ""),
            constant(&polarization.angle, ""),
        ) else {
            return false;
        };
        let (k, _) = plane_wave_vectors(theta, phi, angle);
        (0..3).any(|axis| periodic[axis] && k[axis].abs() > 1e-9)
    })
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
                time_limit: stop::time_limit(settings),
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
    /// Where plane waves' 1D grids match the 3D grid's phase velocity, Hz.
    center_frequency: f64,
    /// Of probe spectra, Hz.
    frequencies: Vec<f64>,
    frame: Frame,
    corrections: Corrections,
    ports: Ports,
    edges: Edges,
    /// What ports solve their modes at and over, Hz.
    port_settings: (f64, usize, (f64, f64)),
    /// With subgridding, the coarse grid around `space`, the fine box.
    outer: Option<subgrid::coupling::Outer>,
    /// Finer boxes inside `space` that hold geometry only.
    boxes: Vec<subgrid::boxes::Child>,
    /// What the grid mirrors through: a run whose drives all lie on a
    /// plane steps the half below it.
    planes: Vec<symmetry::Plane>,
    notes: Vec<String>,
}

/// One run: which terminal (or none, for the simultaneous run), its
/// drives, and the signal spectra are referred to.
struct RunPlan {
    terminal: Option<Terminal>,
    drives: Vec<DriveSpec>,
    reference: SignalId,
}

#[derive(Debug, Clone, Copy)]
struct DriveSpec {
    terminal: Terminal,
    amplitude: f64,
    delay: f64,
}

/// Where a driver's 1D grid is: a plane wave's in the run's incident
/// waves, a port's among its launched modes; an element's sheet has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Wave(usize),
    Port(usize),
    /// A Bloch-periodic run's plane wave, among its feeds.
    Bloch(usize),
    Sheet,
}

/// What a drive launches.
#[derive(Debug, Clone, Copy)]
enum Launch {
    Wave(Wave),
    /// A port's mode, by its index among the ports' modes.
    Port(usize),
    /// A discrete port's or a source's sheet among the elements', and what
    /// it brings in.
    Sheet(usize, recording::Incident),
}

/// A plane wave or port mode during a run, with its own signal, scaled and
/// delayed.
struct Driver {
    terminal: Terminal,
    name: String,
    launch: Launch,
    /// Peak E, V/m.
    amplitude: f64,
    factor: f64,
    /// s.
    delay: f64,
    waveform: Waveform,
    /// How much earlier its 1D grid's source runs than the wave reaches
    /// the extent, s.
    lead: f64,
}

impl Driver {
    fn at(&mut self, time: f64) -> Result<f64, String> {
        let time = time - self.delay;
        if time < 0.0 {
            return Ok(0.0);
        }
        Ok(self.factor * self.waveform.value(time)?)
    }
}

impl<'a> Problem<'a> {
    /// Each material's id, by its index.
    /// The background's relative ε and μ, if constant and linear.
    fn background(&self) -> Option<(f64, f64)> {
        let index = self.materials.background;
        self.materials.plain(index).then(|| {
            let values = self.materials.values[index][0];
            (values.eps * C_0 * C_0 * port::MU_0, values.mu / port::MU_0)
        })
    }

    fn material_ids(&self) -> Vec<crate::data::material::MaterialId> {
        let axis = &self.materials.axes[0];
        let mut ids = vec![crate::data::material::MaterialId(0); axis.list.len()];
        for (&id, &index) in &axis.ids {
            ids[index] = id;
        }
        ids
    }

    /// The problem of `input`, with its ports' modes solved if `ports`.
    /// `boxes`: compact features may go to boxes, which step on the CPU only.
    fn new(input: &SolverInput<'a>, ports: bool, boxes: bool) -> Result<Self, String> {
        let model = input.model;
        let settings = input.settings;
        let stop = StopCriterion::from_settings(settings);
        let extent = model
            .domain
            .extent
            .clone()
            .ok_or("the domain has no extent")?;
        let mut ranges: [(f64, f64); 3] = {
            let along = |axis: Axis| {
                extent
                    .along(axis)
                    .map(|range| (range.start, range.end))
                    .ok_or("a 3D domain needs an extent along x, y and z")
            };
            [along(Axis::X)?, along(Axis::Y)?, along(Axis::Z)?]
        };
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
        // Materials that vary in time are sampled over the run, or over
        // twice the longest signal and many transits when it stops on
        // energy decay.
        let duration = match stop {
            StopCriterion::Duration { time } => time,
            StopCriterion::EnergyDecay { .. } => {
                let diagonal = ranges
                    .iter()
                    .map(|(start, end)| (end - start).powi(2))
                    .sum::<f64>()
                    .sqrt();
                2.0 * longest_signal + SAMPLED_TRANSITS * diagonal / C_0
            }
        };
        let mut materials = Materials::new(
            input,
            model,
            [
                ranges[0].0,
                ranges[1].0,
                ranges[2].0,
                ranges[0].1,
                ranges[1].1,
                ranges[2].1,
            ],
            duration,
            max_frequency,
        )?;
        let cells_per_wavelength = settings.number("cells_per_wavelength");
        let cells_per_radius = settings.number("cells_per_radius");
        let max_cell_far = settings.number("max_cell_far").max(1.0);
        let min_cell_fraction = settings.number("min_cell_fraction");
        let edge_refinement = settings.number("edge_refinement");
        let edge_cells = settings.number("edge_cells").max(0.0);
        let thin_layers = settings.number("thin_layers").max(0.0);
        let sheet_cells = settings.number("sheet_cells").max(0.0);
        let mut edges = Edges::new(input, model)?;
        let path_ends = crate::recording::path_ends(model);
        let size_for = |index: f64| C_0 / (max_frequency * index) / cells_per_wavelength;
        let background = &materials.media[materials.background];
        // The largest cell near the model: the background's.
        let near = if background.pec {
            f64::INFINITY
        } else {
            size_for(background.max_index)
        };
        // With subgridding, an automatic face is padded at least as far as
        // the fine box's margin (or the cells it keeps for local steps and
        // a wave's or far field's box) and two coarse cells reach, and a
        // cell more.
        let ratio = subgrid_ratio(settings);
        if ratio > 1 && near.is_finite() {
            let kept = box_cells(settings, model, ratio);
            let wanted = (settings.number("subgrid_margin").max(0.0).max(kept as f64)
                + 2.0 * ratio as f64
                + 2.0)
                * near;
            let mut grown = false;
            // What an automatic face comes to, as the model padded it.
            let pad =
                crate::data::domain::auto_padding(crate::data::units::Interval { start, end });
            for &face in &model.domain.auto_padding {
                if pad >= wanted {
                    continue;
                }
                let (axis, high) = match face {
                    Face::XMin => (0, false),
                    Face::XMax => (0, true),
                    Face::YMin => (1, false),
                    Face::YMax => (1, true),
                    Face::ZMin => (2, false),
                    Face::ZMax => (2, true),
                };
                match high {
                    true => ranges[axis].1 += wanted - pad,
                    false => ranges[axis].0 -= wanted - pad,
                }
                grown = true;
            }
            if grown {
                materials = Materials::new(
                    input,
                    model,
                    [
                        ranges[0].0,
                        ranges[1].0,
                        ranges[2].0,
                        ranges[0].1,
                        ranges[1].1,
                        ranges[2].1,
                    ],
                    duration,
                    max_frequency,
                )?;
            }
        }
        let mut thin =
            materials.thin_cylinders(model, settings.number("thin_cylinders").max(0.0), |index| {
                size_for(index).min(near)
            });
        let mut min_cell_size = settings.number("min_cell_size");
        if min_cell_fraction > 0.0 && near.is_finite() {
            min_cell_size = min_cell_size.max(near / min_cell_fraction);
        }
        let line_settings = LineSettings {
            min_cell_size,
            max_grading: settings.number("max_grading"),
        };
        // The model's box: every object, sheet and wire.
        let model_box = {
            let mut b = [
                f64::INFINITY,
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ];
            let mut take = |lo: [f64; 3], hi: [f64; 3]| {
                for a in 0..3 {
                    b[a] = b[a].min(lo[a]);
                    b[a + 3] = b[a + 3].max(hi[a]);
                }
            };
            for (_, bounds, _) in &materials.objects {
                take(
                    [bounds[0], bounds[1], bounds[2]],
                    [bounds[3], bounds[4], bounds[5]],
                );
            }
            for sheet in &materials.resistive {
                let bounds = sheet.bounds;
                take(
                    [bounds[0], bounds[1], bounds[2]],
                    [bounds[3], bounds[4], bounds[5]],
                );
            }
            for medium::Wire { points, .. } in &materials.wires {
                for point in points {
                    take(*point, *point);
                }
            }
            b
        };
        let ratio = subgrid_ratio(settings);
        // What boxes must leave on the solver's grid: the parts' ends and
        // the outputs' points.
        let avoid: Vec<[f64; 3]> = edges
            .elements
            .list
            .iter()
            .flat_map(|element| std::iter::once(element.position).chain(element.end))
            .chain(path_ends.iter().filter_map(|p| Some([p.x?, p.y?, p.z?])))
            .chain(subgrid::output_points(model))
            .collect();
        // A box that cannot be coupled refuses its features to boxes, and
        // the model is meshed again with them on its parent.
        let mut refused = subgrid::cluster::Planned::default();
        let mut left_out: Vec<String> = Vec::new();
        let (mut space, outer, boxes, mut notes, center_frequency) = 'replan: loop {
            // A thin cylinder whose cells come out finer than a wire allows,
            // fine for something beside it, is meshed again as a solid. With
            // subgridding, compact features whose cells would be finer than
            // the grid's go to boxes, and the grid is meshed without them.
            let (lines, tree) = loop {
                let rules = MeshRules::new(&input.setup.setup.mesh_rules, &materials)?;
                // Where metal ends along an axis: conductors', sheets' and wires'
                // faces, which edge refinement surrounds.
                let metal_faces = |axis: usize, ignored: &Ignored| {
                    let mut faces = Vec::new();
                    for (index, (outline, bounds, material)) in materials.objects.iter().enumerate()
                    {
                        if !materials.media[*material].pec || ignored.objects[index] {
                            continue;
                        }
                        faces.extend([bounds[axis], bounds[axis + 3]]);
                        for leaf in shapes_within(outline) {
                            let b = leaf.bounds();
                            let along =
                                |p: &crate::data::geometry::Point<f64>| [p.x, p.y, p.z][axis];
                            faces.extend(along(&b.min).into_iter().chain(along(&b.max)));
                        }
                    }
                    for (sheet, &ignored) in materials.resistive.iter().zip(&ignored.sheets) {
                        if !ignored {
                            faces.extend([sheet.bounds[axis], sheet.bounds[axis + 3]]);
                        }
                    }
                    for (wire, &ignored) in materials.wires.iter().zip(&ignored.wires) {
                        for (_, from, to) in wire.runs.iter().filter(|_| !ignored) {
                            faces.extend([from[axis], to[axis]]);
                        }
                    }
                    faces
                };
                // Lines that mirror where the model may: both faces alike, not
                // periodic, symmetry not turned off, and the materials alike at
                // points of the model's box and their images; the lines' own
                // inputs are checked as they are made.
                let mirror_axis = |axis: usize| {
                    let faces = &model.domain.boundaries;
                    let ends = [
                        faces.x_min.zip(faces.x_max),
                        faces.y_min.zip(faces.y_max),
                        Some((faces.z_min, faces.z_max)),
                    ][axis];
                    if settings.choice("symmetry") != "auto"
                        || !ends.is_some_and(|(low, high)| low == high && low != Boundary::Periodic)
                    {
                        return false;
                    }
                    let middle = (ranges[axis].0 + ranges[axis].1) / 2.0;
                    let span = |a: usize| {
                        let (start, end) = ranges[a];
                        let low = model_box[a].max(start);
                        let high = model_box[a + 3].min(end);
                        if high > low {
                            (low, high)
                        } else {
                            (start, end)
                        }
                    };
                    const SAMPLES: usize = 17;
                    // Offsets no structure lines up with.
                    let at = |a: usize, k: usize| {
                        let (low, high) = span(a);
                        let fraction =
                            ((k as f64 + 0.5) / SAMPLES as f64 + 0.0137 * (a + 1) as f64) % 1.0;
                        low + fraction * (high - low)
                    };
                    (0..SAMPLES.pow(3)).all(|k| {
                        let point = [k % SAMPLES, k / SAMPLES % SAMPLES, k / SAMPLES / SAMPLES]
                            .iter()
                            .enumerate()
                            .map(|(a, &k)| at(a, k))
                            .collect::<Vec<_>>();
                        let point = [point[0], point[1], point[2]];
                        let mut image = point;
                        image[axis] = 2.0 * middle - point[axis];
                        materials.at(point) == materials.at(image)
                    })
                };
                let mesh_axis = |axis: usize,
                                 (start, end): (f64, f64),
                                 ignored: &Ignored,
                                 extra: &[f64],
                                 whole: bool| {
                    let mut breakpoints = Vec::new();
                    let (low, high) = (model_box[axis].max(start), model_box[axis + 3].min(end));
                    let mut targets = if max_cell_far > 1.0 && high > low {
                        // Coarser outside the model's box, as fine as the
                        // background asks inside it.
                        vec![
                            Target {
                                start,
                                end,
                                size: near * max_cell_far,
                            },
                            Target {
                                start: low,
                                end: high,
                                size: near,
                            },
                        ]
                    } else {
                        vec![Target {
                            start,
                            end,
                            size: near,
                        }]
                    };
                    if edge_refinement > 0.0 && near.is_finite() {
                        let step = near / edge_refinement;
                        let reach = edge_cells * step;
                        for face in metal_faces(axis, ignored) {
                            targets.push(Target {
                                start: (face - reach).max(start),
                                end: (face + reach).min(end),
                                size: step,
                            });
                        }
                    }
                    // Along a flat conductor's normal, cells near it as fine as
                    // its narrowest width asks: its fringing fields change over
                    // that distance, and no other line need come near its plane.
                    if sheet_cells > 0.0 {
                        let flat = materials
                            .resistive
                            .iter()
                            .zip(&ignored.sheets)
                            .filter(|&(sheet, &ignored)| !ignored && sheet.axis == axis)
                            .map(|(sheet, _)| sheet.bounds)
                            .chain(
                                materials
                                    .objects
                                    .iter()
                                    .zip(&ignored.objects)
                                    .filter(|&((_, _, material), &ignored)| {
                                        !ignored && materials.media[*material].pec
                                    })
                                    .map(|((_, bounds, _), _)| *bounds),
                            );
                        for b in flat {
                            let narrow = (0..3)
                                .filter(|&a| a != axis)
                                .map(|a| b[a + 3] - b[a])
                                .fold(f64::INFINITY, f64::min);
                            let thick = b[axis + 3] - b[axis];
                            if !(narrow.is_finite() && narrow > 0.0 && thick < narrow / sheet_cells)
                            {
                                continue;
                            }
                            let size = narrow / sheet_cells;
                            let reach = edge_cells.max(1.0) * size;
                            targets.push(Target {
                                start: (b[axis] - reach).max(start),
                                end: (b[axis + 3] + reach).min(end),
                                size,
                            });
                        }
                    }
                    targets.extend(rules.targets(axis, (start, end)));
                    // Element, port and monitor path ends must lie on lines: a
                    // geometry breakpoint closer than the smallest cell gives way.
                    let mut required = edges.breakpoints(axis);
                    required.extend(extra.iter().copied());
                    required.extend(
                        path_ends
                            .iter()
                            .filter_map(|point| [point.x, point.y, point.z][axis]),
                    );
                    breakpoints.extend(model.mask_planes.along(axis));
                    for (sheet, &ignored) in materials.resistive.iter().zip(&ignored.sheets) {
                        if !ignored {
                            breakpoints.push(sheet.bounds[axis]);
                            breakpoints.push(sheet.bounds[axis + 3]);
                        }
                    }
                    for (wire, &ignored) in materials.wires.iter().zip(&ignored.wires) {
                        for (_, from, to) in wire.runs.iter().filter(|_| !ignored) {
                            breakpoints.push(from[axis]);
                            breakpoints.push(to[axis]);
                        }
                    }
                    // Where straight wires join wires along the axes, at a node.
                    breakpoints.extend(oblique::junctions(&materials).iter().map(|p| p[axis]));
                    // Dielectric slabs, whose faces may give way if they are thin.
                    let mut slabs = Vec::new();
                    for (index, (outline, bounds, material)) in materials.objects.iter().enumerate()
                    {
                        if ignored.objects[index] {
                            continue;
                        }
                        if !materials.media[*material].pec && is_slab(outline) {
                            slabs.push((bounds[axis], bounds[axis + 3]));
                        } else {
                            breakpoints.push(bounds[axis]);
                            breakpoints.push(bounds[axis + 3]);
                        }
                        // A polygon's sides along the axes, too: past its bounds
                        // only they keep a strip's width or a notch's depth.
                        for leaf in shapes_within(outline) {
                            breakpoints.extend(axis_sides(leaf, axis));
                        }
                        // A boolean's shapes' own faces, too, beveled or not.
                        let shapes = shapes_within(outline);
                        if shapes.len() > 1 {
                            for leaf in shapes {
                                let b = leaf.bounds();
                                let along =
                                    |p: &crate::data::geometry::Point<f64>| [p.x, p.y, p.z][axis];
                                breakpoints.extend(along(&b.min).into_iter().chain(along(&b.max)));
                            }
                        }
                        if cells_per_radius > 0.0 {
                            for leaf in shapes_within(outline) {
                                let Some((radius, straight)) = curvature(leaf) else {
                                    continue;
                                };
                                // Along its axis a cylinder or a straight extrusion does not curve.
                                if straight.is_some_and(|direction| direction[axis].abs() > 0.99) {
                                    continue;
                                }
                                let b = leaf.bounds();
                                let along =
                                    |p: &crate::data::geometry::Point<f64>| [p.x, p.y, p.z][axis];
                                if let (Some(low), Some(high)) = (along(&b.min), along(&b.max)) {
                                    targets.push(Target {
                                        start: low.max(start),
                                        end: high.min(end),
                                        size: radius / cells_per_radius,
                                    });
                                }
                            }
                        }
                        let medium = &materials.media[*material];
                        if !medium.pec {
                            targets.push(Target {
                                start: bounds[axis].max(start),
                                end: bounds[axis + 3].min(end),
                                size: size_for(medium.max_index),
                            });
                        }
                    }
                    // A slab thinner than the cells around it gets no lines of its
                    // own: the cells it crosses average it exactly.
                    for (low, high) in slabs {
                        let around = odezva_fdtd::grid::allowed(
                            &targets,
                            &line_settings,
                            (low + high) / 2.0,
                        );
                        if high - low >= thin_layers * around {
                            breakpoints.extend([low, high]);
                        }
                    }
                    match input.mesh_lines.and_then(|kept| kept.axis(axis)) {
                        _ if !whole => mesh_lines(
                            (start, end),
                            &breakpoints,
                            &required,
                            &targets,
                            &line_settings,
                        ),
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
                        None if mirror_axis(axis)
                            && !edges.cross(axis, (start + end) / 2.0, 1e-9 * (end - start))
                            && odezva_fdtd::grid::mirrored(
                                (start, end),
                                &breakpoints,
                                &required,
                                &targets,
                            ) =>
                        {
                            odezva_fdtd::grid::mirrored_mesh_lines(
                                (start, end),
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
                let boundaries = &model.domain.boundaries;
                let ends = [
                    [boundaries.x_min, boundaries.x_max],
                    [boundaries.y_min, boundaries.y_max],
                    [Some(boundaries.z_min), Some(boundaries.z_max)],
                ];
                let pml = settings.integer("pml_cells").max(1) as usize;
                let mut axes = Vec::with_capacity(3);
                for (axis, [low, high]) in ends.into_iter().enumerate() {
                    let (Some(low), Some(high)) = (low, high) else {
                        return Err("a 3D domain needs a boundary on each of its six faces".into());
                    };
                    axes.push(Line::new(
                        &mesh_axis(axis, ranges[axis], &rules.ignored, &[], true)?,
                        [low, high].map(End::from),
                        pml,
                    ));
                }
                let lines: [Line; 3] = axes.try_into().expect("three axes");
                // The cells beside a wire's run on an axis across it, below
                // and above it.
                let beside = |b: usize, at: f64| -> Vec<f64> {
                    let line = &lines[b];
                    let Some(k) = (line.first..=line.last).min_by(|&p, &q| {
                        (line.nodes[p] - at)
                            .abs()
                            .total_cmp(&(line.nodes[q] - at).abs())
                    }) else {
                        return Vec::new();
                    };
                    [k.checked_sub(1), Some(k)]
                        .into_iter()
                        .flatten()
                        .filter_map(|cell| line.h.get(cell).copied())
                        .collect()
                };
                // Too thick for its cells, or cells across it more than 3:1
                // (past that the ring's weight drifts: Taniguchi, Baba, Nagaoka
                // and Ametani, 2008).
                let thick: Vec<usize> = thin
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| {
                        let wire = &item.wire;
                        wire.runs.iter().any(|&(a, from, _)| {
                            let cells: Vec<f64> = (0..3)
                                .filter(|&b| b != a)
                                .flat_map(|b| beside(b, from[b]))
                                .collect();
                            let (least, most) = cells
                                .iter()
                                .fold((f64::INFINITY, 0.0_f64), |(l, m), &h| (l.min(h), m.max(h)));
                            least < std::f64::consts::E * wire.radius || most > 3.0 * least
                        })
                    })
                    .map(|(k, _)| k)
                    .collect();
                if thick.is_empty() {
                    let inside: [(f64, f64); 3] = std::array::from_fn(|a| {
                        let line = &lines[a];
                        let two = |k: usize| line.nodes[k.min(line.nodes.len() - 1)];
                        (two(line.first + 2), line.nodes[line.last.saturating_sub(2)])
                    });
                    let planned = if boxes && ratio > 1 && input.mesh_lines.is_none() {
                        subgrid::cluster::plan(
                            &materials,
                            &lines,
                            near,
                            ratio,
                            settings.number("subgrid_margin").max(0.0),
                            &avoid,
                            inside,
                            None,
                            &refused,
                        )
                    } else {
                        Vec::new()
                    };
                    if planned.is_empty() {
                        break (lines, None);
                    }
                    let mut ignored = rules.ignored.clone();
                    for planned in &planned {
                        for &k in &planned.objects {
                            ignored.objects[k] = true;
                        }
                        for &k in &planned.sheets {
                            ignored.sheets[k] = true;
                        }
                        for &k in &planned.wires {
                            ignored.wires[k] = true;
                        }
                    }
                    let mut grid = Vec::with_capacity(3);
                    for (axis, [low, high]) in ends.into_iter().enumerate() {
                        let (Some(low), Some(high)) = (low, high) else {
                            unreachable!("checked above");
                        };
                        let faces: Vec<f64> = planned
                            .iter()
                            .flat_map(|planned| [planned.span[axis].0, planned.span[axis].1])
                            .collect();
                        grid.push(Line::new(
                            &mesh_axis(axis, ranges[axis], &ignored, &faces, true)?,
                            [low, high].map(End::from),
                            pml,
                        ));
                    }
                    let grid: [Line; 3] = grid.try_into().expect("three axes");
                    let margin = settings.number("subgrid_margin").max(0.0);
                    let mut boxes = Vec::with_capacity(planned.len());
                    for planned in planned {
                        boxes.push(mesh_box(
                            planned,
                            &grid,
                            &mesh_axis,
                            &rules.ignored,
                            &materials,
                            (near, ratio, margin),
                            &avoid,
                            &refused,
                            1,
                        )?);
                    }
                    break (lines, Some((grid, boxes)));
                }
                materials.thicken(&mut thin, &thick);
            };
            let local = (ratio > 1
                && settings.has("subgrid_steps")
                && settings.choice("subgrid_steps") == "local")
                .then_some(ratio);
            let mut notes = Vec::new();
            if let Some(first) = thin.first().map(|item| &item.wire.name) {
                notes.push(match thin.len() {
                1 => format!(
                    "'{first}' runs as a thin wire, its radius small against the cells around it"
                ),
                n => format!(
                    "{n} metal cylinders, '{first}' among them, run as thin wires, their radii \
                     small against the cells around them"
                ),
            });
            }
            let center_frequency = if end > start {
                (start + end) / 2.0
            } else {
                max_frequency / 2.0
            };
            let full_lines = lines;
            let mut planned = tree;
            let notes_before = notes.len();
            // With boxes the grid is meshed without their features; boxes that
            // do not couple leave them to the fully fine grid.
            let (space, outer, boxes) = loop {
                let lines = match &planned {
                    Some((grid, _)) => grid.clone(),
                    None => full_lines.clone(),
                };
                let boxed = if ratio > 1 {
                    // What the coarse grid does not carry leaves the model on
                    // the full mesh, with a note, as any other reason does.
                    let faces = subgrid::faces(model);
                    let carried = subgrid::refuse(model, &materials);
                    let mut reach = subgrid::reach(model, &materials, &edges, &path_ends);
                    // The boxes keep two of the fine box's cells from its faces.
                    for tree in planned.iter().flat_map(|(_, boxes)| boxes) {
                        for (a, (low, high)) in tree.planned.span.iter().enumerate() {
                            reach[a].0 = reach[a].0.min(low - 2.0 * near);
                            reach[a].1 = reach[a].1.max(high + 2.0 * near);
                        }
                    }
                    let margin = settings.number("subgrid_margin").max(0.0) * near;
                    // Dielectrics may lie outside the box: the coarse cells near
                    // the model as fine as the densest asks.
                    let around = &materials.media[materials.background];
                    let index = materials
                        .objects
                        .iter()
                        .map(|(_, _, material)| &materials.media[*material])
                        .filter(|medium| !medium.pec)
                        .map(|medium| (medium.eps * medium.mu / (around.eps * around.mu)).sqrt())
                        .fold(1.0, f64::max);
                    match carried
                        .and_then(|()| {
                            subgrid::boxed(
                                &lines,
                                reach,
                                faces,
                                faces_of(model, Boundary::Electric),
                                faces_of(model, Boundary::Open),
                                margin,
                                box_cells(settings, model, ratio),
                                (near / index, near * max_cell_far),
                                ratio,
                                &line_settings,
                            )
                        })
                        .and_then(|boxed| {
                            // Subgridding pays only where it saves points: the
                            // coupling and the coarse grid cost steps too.
                            let points = |lines: &[Line; 3]| -> usize {
                                lines.iter().map(|line| line.nodes.len()).product()
                            };
                            let (full, sub) =
                                (points(&lines), points(&boxed.fine) + points(&boxed.coarse));
                            if settings.choice("subgrid") == "on"
                                || (sub as f64) < SUBGRID_SAVES * full as f64
                            {
                                Ok(boxed)
                            } else {
                                Err(format!(
                                    "a fine box and coarse grid of {sub} points would save too \
                                 little against the full mesh's {full}"
                                ))
                            }
                        }) {
                        Ok(boxed) => Some(boxed),
                        Err(why) => {
                            notes.push(format!("not subgridded: {why}"));
                            None
                        }
                    }
                } else {
                    None
                };
                let (lines, coarse_lines) = match boxed {
                    Some(boxed) => (
                        boxed.fine,
                        Some((boxed.coarse, boxed.origin, boxed.extent, boxed.reaches)),
                    ),
                    None => (lines, None),
                };
                let threads = match settings.integer("threads") {
                    0 => None,
                    n => Some(n.max(1) as usize),
                };
                let space_settings = SpaceSettings {
                    subpixel: settings.integer("subpixel").max(1) as usize,
                    threads,
                    pml_shift_frequency: if start > 0.0 {
                        start / 10.0
                    } else {
                        max_frequency / 1000.0
                    },
                    max_frequency,
                    center_frequency,
                    lossy: input
                        .model
                        .outputs
                        .iter()
                        .any(|output| matches!(output.kind, OutputKind::EnergyBalance {})),
                    // A Bloch-periodic run's fields that are evanescent along
                    // the normal grow in a CPML alone.
                    pml_loss: if crosses_periodic_faces(model) {
                        PML_LOSS
                    } else {
                        0.0
                    },
                    joints: edges
                        .elements
                        .list
                        .iter()
                        .flat_map(|element| std::iter::once(element.position).chain(element.end))
                        .collect(),
                    devices: edges
                        .elements
                        .list
                        .iter()
                        .filter_map(|element| Some((element.position, element.end?)))
                        .collect(),
                };
                let built = match &planned {
                    Some((_, boxes)) => subgrid::grids(
                        input,
                        lines,
                        boxes.clone(),
                        &mut materials,
                        &space_settings,
                        (COURANT, local.is_some()),
                    ),
                    None => Space::new(input, lines, &materials, &space_settings, COURANT)
                        .map(|space| (space, Vec::new()))
                        .map_err(subgrid::Refusal::from),
                };
                let (mut space, boxes) = match built {
                    Err(refusal) if planned.is_some() => match refusal.planned {
                        Some(left) => {
                            left_out.push(format!("left on its parent grid: {}", refusal.why));
                            refused.objects.extend(left.objects);
                            refused.sheets.extend(left.sheets);
                            refused.wires.extend(left.wires);
                            continue 'replan;
                        }
                        None => {
                            notes.truncate(notes_before);
                            notes.push(format!("no boxes: {}", refusal.why));
                            planned = None;
                            continue;
                        }
                    },
                    built => built.map_err(|refusal| refusal.why)?,
                };
                if !boxes.is_empty() {
                    let count: usize = boxes.iter().map(subgrid::boxes::Child::count).sum();
                    let depth = boxes
                        .iter()
                        .map(subgrid::boxes::Child::depth)
                        .max()
                        .unwrap_or(1);
                    let note = format!(
                        "boxed: {count} box{}{} of {} points in a grid of {}{}",
                        if count == 1 { "" } else { "es" },
                        if depth > 1 {
                            format!(" in {depth} levels")
                        } else {
                            String::new()
                        },
                        boxes
                            .iter()
                            .map(subgrid::boxes::Child::points)
                            .sum::<usize>(),
                        space.points(),
                        {
                            let mut most: Vec<usize> = Vec::new();
                            for child in &boxes {
                                for (k, n) in child.steps().into_iter().enumerate() {
                                    match most.get_mut(k) {
                                        Some(m) => *m = (*m).max(n),
                                        None => most.push(n),
                                    }
                                }
                            }
                            if most.iter().all(|&n| n == 1) {
                                String::new()
                            } else {
                                format!(
                                    ", up to {} steps per parent step",
                                    most.iter()
                                        .map(usize::to_string)
                                        .collect::<Vec<_>>()
                                        .join(", then ")
                                )
                            }
                        }
                    );
                    tracing::info!("{note}");
                    notes.push(note);
                }
                space.boxed = coarse_lines.is_some();
                let outer = match coarse_lines {
                    Some((coarse, origin, extent, reaches)) => {
                        // Local time steps do not take the PML's stretched
                        // terms on the surface yet.
                        let (outer, local_note) = subgrid::outer(
                            input,
                            &space,
                            coarse,
                            (origin, extent),
                            &mut materials,
                            &space_settings,
                            (local.filter(|_| !reaches), COURANT),
                        )?;
                        let local_note = match local.is_some() && reaches {
                            true => Some(
                                "no local time steps: the fine box reaches the domain's faces"
                                    .to_owned(),
                            ),
                            false => local_note,
                        };
                        let note = format!(
                            "subgridded: a fine box of {} points in a coarse grid of {}",
                            space.points(),
                            outer.points()
                        );
                        tracing::info!("{note}; {}", outer.describe());
                        notes.push(note);
                        if let Some(local_note) = local_note {
                            tracing::info!("{local_note}");
                            notes.push(local_note);
                        }
                        Some(outer)
                    }
                    None => None,
                };
                break (space, outer, boxes);
            };
            notes.splice(0..0, left_out.iter().cloned());
            break 'replan (space, outer, boxes, notes, center_frequency);
        };
        edges.attach(&mut space, &materials)?;
        let frame = Frame::new(&space);
        let corrections = Corrections::new(&space, &frame);
        let frequencies =
            spectral::linspace(start, end, settings.integer("frequency_points") as usize);
        let mode_frequency = match settings.number("port_mode_frequency") {
            0.0 => center_frequency,
            frequency => frequency,
        };
        if model
            .excitations
            .iter()
            .any(|excitation| matches!(excitation.kind, ExcitationKind::WaveguidePort { .. }))
            && !(start..=end).contains(&mode_frequency)
        {
            return Err(format!(
                "the ports' mode frequency, {:.6} GHz, lies outside the frequencies of interest",
                mode_frequency / 1e9
            ));
        }
        let planes = if ports
            && settings.choice("symmetry") == "auto"
            && outer.is_none()
            && boxes.is_empty()
        {
            let (planes, why) = symmetry::planes(&space, &edges);
            notes.extend(why);
            planes
        } else {
            Vec::new()
        };
        let samples = settings.integer("port_mode_samples").max(1) as usize;
        let ports = if ports {
            Ports::new(
                model,
                &space,
                &PortSettings {
                    mode_frequency,
                    samples,
                    band: (start, end),
                    frequencies: &frequencies,
                },
            )?
        } else {
            Ports::default()
        };
        Ok(Self {
            model,
            materials,
            space,
            stop,
            max_frequency,
            center_frequency,
            frequencies,
            frame,
            corrections,
            ports,
            edges,
            port_settings: (mode_frequency, samples, (start, end)),
            outer,
            boxes,
            planes,
            notes,
        })
    }

    fn mesh_diagnostic(&self) -> DiagnosticResult<Array> {
        let lines = &self.space.lines;
        let smallest = |h: &[f64]| h.iter().copied().fold(f64::INFINITY, f64::min);
        let courant = self.space.dt
            * C_0
            * lines
                .iter()
                .map(|line| smallest(&line.h).powi(-2))
                .sum::<f64>()
                .sqrt();
        let mut diagnostic = DiagnosticResult::new(MESH, "Mesh", None)
            .number("dt", self.space.dt, "s")
            .number("courant", courant, "")
            .number("nodes", self.space.points() as f64, "")
            .number(
                "cells",
                lines.iter().map(|line| line.h.len()).product::<usize>() as f64,
                "",
            )
            .number("max_frequency", self.max_frequency, "Hz");
        let (fewest, worst) = self.resolution();
        diagnostic = diagnostic.number("fewest_cells_per_wavelength", fewest, "");
        for (axis, name) in ["x", "y", "z"].into_iter().enumerate() {
            let line = &lines[axis];
            let centers: Vec<f64> = (0..line.h.len()).map(|c| line.center(c)).collect();
            diagnostic = diagnostic
                .number(&format!("lines_{name}"), line.len() as f64, "")
                .number(&format!("extent_{name}_start"), line.nodes[line.first], "m")
                .number(&format!("extent_{name}_end"), line.nodes[line.last], "m")
                .array(name, Array::real("m", line.nodes.clone()), &[])
                .array(&format!("cell_{name}"), Array::real("m", centers), &[])
                .array(
                    &format!("cell_size_{name}"),
                    Array::real("m", line.h.clone()),
                    &[&format!("cell_{name}")],
                )
                .array(
                    &format!("cells_per_wavelength_{name}"),
                    Array::real("", worst[axis].clone()),
                    &[&format!("cell_{name}")],
                );
        }
        diagnostic = diagnostic.array(
            "cell_materials",
            Array::real("", self.cell_materials()),
            &[],
        );
        // With subgridding, the coarse grid around this one: its lines and
        // the extent its PMLs sit outside of.
        if let Some(outer) = &self.outer {
            let lines = &outer.space.lines;
            diagnostic = diagnostic.number(
                "coarse_cells",
                lines.iter().map(|line| line.h.len()).product::<usize>() as f64,
                "",
            );
            for (axis, name) in ["x", "y", "z"].into_iter().enumerate() {
                let line = &lines[axis];
                diagnostic = diagnostic
                    .number(
                        &format!("coarse_extent_{name}_start"),
                        line.nodes[line.first],
                        "m",
                    )
                    .number(
                        &format!("coarse_extent_{name}_end"),
                        line.nodes[line.last],
                        "m",
                    )
                    .array(
                        &format!("coarse_{name}"),
                        Array::real("m", line.nodes.clone()),
                        &[],
                    );
            }
        }
        // The boxes inside this grid, parents before their boxes: per box
        // its level (1 inside this grid) and its line counts along x, y and
        // z; its lines, and its cells' materials as in `cell_materials`,
        // one box after another.
        let mut levels = Vec::new();
        let mut lines: [Vec<f64>; 3] = Default::default();
        let mut cells = Vec::new();
        let mut stack: Vec<(&subgrid::boxes::Child, usize)> =
            self.boxes.iter().rev().map(|child| (child, 1)).collect();
        while let Some((child, level)) = stack.pop() {
            levels.push(level as f64);
            for (axis, line) in child.space.lines.iter().enumerate() {
                levels.push(line.nodes.len() as f64);
                lines[axis].extend(&line.nodes);
            }
            cells.extend(self.cell_materials_on(&child.space.lines));
            stack.extend(child.children.iter().rev().map(|c| (c, level + 1)));
        }
        if !levels.is_empty() {
            diagnostic = diagnostic
                .number(
                    "box_points",
                    self.boxes
                        .iter()
                        .map(subgrid::boxes::Child::points)
                        .sum::<usize>() as f64,
                    "",
                )
                .array("boxes", Array::real("", levels), &[])
                .array("box_materials", Array::real("", cells), &[]);
            for (axis, name) in ["x", "y", "z"].into_iter().enumerate() {
                diagnostic = diagnostic.array(
                    &format!("box_{name}"),
                    Array::real("m", std::mem::take(&mut lines[axis])),
                    &[],
                );
            }
        }
        diagnostic
    }

    /// The material of each cell, at its center, by id: runs of cells,
    /// x fastest, then y, then z, as pairs of id and count.
    fn cell_materials(&self) -> Vec<f64> {
        self.cell_materials_on(&self.space.lines)
    }

    /// As `cell_materials`, on the cells of `lines`.
    fn cell_materials_on(&self, lines: &[Line; 3]) -> Vec<f64> {
        let materials = &self.materials;
        let ids = self.material_ids();
        let [cx, cy, cz] = [0, 1, 2].map(|a| lines[a].h.len());
        let threads = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(cz.max(1));
        let slabs = cz.div_ceil(threads.max(1)).max(1);
        let parts: Vec<Vec<(f64, f64)>> = std::thread::scope(|scope| {
            (0..cz)
                .step_by(slabs)
                .map(|start| {
                    let ids = &ids;
                    scope.spawn(move || {
                        let mut runs: Vec<(f64, f64)> = Vec::new();
                        for k in start..(start + slabs).min(cz) {
                            for j in 0..cy {
                                for i in 0..cx {
                                    let at = [
                                        lines[0].center(i),
                                        lines[1].center(j),
                                        lines[2].center(k),
                                    ];
                                    let id = ids[materials.at(at)].0 as f64;
                                    match runs.last_mut() {
                                        Some((last, count)) if *last == id => *count += 1.0,
                                        _ => runs.push((id, 1.0)),
                                    }
                                }
                            }
                        }
                        runs
                    })
                })
                .collect::<Vec<_>>()
                .into_iter()
                .map(|handle| handle.join().expect("a cell materials thread"))
                .collect()
        });
        let mut runs: Vec<(f64, f64)> = Vec::new();
        for (id, count) in parts.into_iter().flatten() {
            match runs.last_mut() {
                Some((last, total)) if *last == id => *total += count,
                _ => runs.push((id, count)),
            }
        }
        runs.into_iter()
            .flat_map(|(id, count)| [id, count])
            .collect()
    }

    /// How well the mesh resolves the shortest wavelength at the highest
    /// frequency: the fewest cells per wavelength of any cell inside the
    /// extent, across its longest side in its own material, and along each
    /// axis the fewest of each slab of cells across it. A perfect conductor
    /// carries no wave: its cells count vacuum's value and for no minimum.
    fn resolution(&self) -> (f64, [Vec<f64>; 3]) {
        let lines = &self.space.lines;
        let materials = &self.materials;
        let [cx, cy, cz] = [0, 1, 2].map(|a| lines[a].h.len());
        let centers = [0, 1, 2].map(|a| {
            (0..lines[a].h.len())
                .map(|c| lines[a].center(c))
                .collect::<Vec<_>>()
        });
        let inside = |a: usize, c: usize| (lines[a].first..lines[a].last).contains(&c);
        let threads = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(cx.max(1));
        let slabs = cx.div_ceil(threads.max(1)).max(1);
        // Per thread: the fewest of each x, y and z slab it saw.
        let parts: Vec<[Vec<f64>; 3]> = std::thread::scope(|scope| {
            (0..cx)
                .step_by(slabs)
                .map(|start| {
                    let centers = &centers;
                    scope.spawn(move || {
                        let mut worst = [
                            vec![f64::INFINITY; cx],
                            vec![f64::INFINITY; cy],
                            vec![f64::INFINITY; cz],
                        ];
                        for i in start..(start + slabs).min(cx) {
                            for j in 0..cy {
                                for k in 0..cz {
                                    let at = [centers[0][i], centers[1][j], centers[2][k]];
                                    let medium = &materials.media[materials.at(at)];
                                    let wave = !medium.pec && medium.max_index > 0.0;
                                    if !wave || !(inside(0, i) && inside(1, j) && inside(2, k)) {
                                        continue;
                                    }
                                    let side = lines[0].h[i].max(lines[1].h[j]).max(lines[2].h[k]);
                                    let value =
                                        C_0 / (self.max_frequency * medium.max_index) / side;
                                    for (axis, c) in [i, j, k].into_iter().enumerate() {
                                        worst[axis][c] = worst[axis][c].min(value);
                                    }
                                }
                            }
                        }
                        worst
                    })
                })
                .collect::<Vec<_>>()
                .into_iter()
                .map(|handle| handle.join().expect("a resolution thread"))
                .collect()
        });
        let mut worst = [
            vec![f64::INFINITY; cx],
            vec![f64::INFINITY; cy],
            vec![f64::INFINITY; cz],
        ];
        for part in parts {
            for axis in 0..3 {
                for (w, p) in worst[axis].iter_mut().zip(&part[axis]) {
                    *w = w.min(*p);
                }
            }
        }
        let fewest = worst[0].iter().copied().fold(f64::INFINITY, f64::min);
        // Slabs with no wave in them (all conductor, or in the PML) count
        // as fine; JSON carries no infinity.
        for values in &mut worst {
            for value in values.iter_mut().filter(|v| v.is_infinite()) {
                *value = f64::MAX;
            }
        }
        (if fewest.is_finite() { fewest } else { 0.0 }, worst)
    }

    fn excitation(
        &self,
        terminal: crate::data::excitation::Terminal,
    ) -> Result<&crate::data::model::ModelExcitation, String> {
        self.model
            .excitation(terminal)
            .ok_or_else(|| format!("excitation {terminal} is not in the model"))
    }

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

    /// The planes a run steps below, each with its part's parity: those
    /// every drive mirrors through. A discrete port's or a source's sheet
    /// lying on a plane drives the even part; a waveguide port's mode
    /// whose port the plane cuts drives the part its own shape has, even
    /// or odd. Bloch-periodic runs, ferrites and, on a GPU, nonlinear
    /// materials step the whole grid.
    fn mirror(
        &self,
        drivers: &[Driver],
        gpu: bool,
        bloch: bool,
        general: &General,
    ) -> Option<symmetry::Mirror> {
        if self.planes.is_empty()
            || (gpu && general.nonlinear())
            || bloch
            || general.ferrite_points() > 0
            || drivers.is_empty()
        {
            return None;
        }
        #[cfg(test)]
        if tests::WHOLE.get() {
            return None;
        }
        let parity = |plane: &symmetry::Plane, driver: &Driver| match driver.launch {
            Launch::Sheet(sheet, _) => {
                let element = &self.edges.elements.list[sheet];
                let on = |at: f64| {
                    let line = &self.space.lines[plane.axis];
                    let length = line.nodes[line.nodes.len() - 1] - line.nodes[0];
                    (at - plane.at).abs() <= 1e-9 * length
                };
                (on(element.position[plane.axis])
                    && element.end.is_some_and(|end| on(end[plane.axis])))
                .then_some(1.0)
            }
            Launch::Port(k) => {
                let mode = &self.ports.modes[k];
                mode.parity(&self.ports.planes[mode.plane], plane.axis, plane.p)
            }
            Launch::Wave(_) => None,
        };
        let planes: Vec<_> = self
            .planes
            .iter()
            .filter_map(|plane| {
                let first = parity(plane, &drivers[0])?;
                drivers[1..]
                    .iter()
                    .all(|driver| parity(plane, driver) == Some(first))
                    .then_some((*plane, first))
            })
            .collect();
        (!planes.is_empty()).then(|| symmetry::Mirror::new(planes, self.space.layout))
    }

    /// Groups the runs: runs of single discrete ports, or of single
    /// waveguide modes, that mirror each other step together as mirror
    /// parts, the rest alone. A port's images take the same signal; a
    /// linear model is needed.
    fn groups(&self, plans: &[RunPlan]) -> Vec<(Vec<usize>, Option<Parting>)> {
        let alone = |k: usize| (vec![k], None);
        #[cfg(test)]
        if tests::ALONE.get() {
            return (0..plans.len()).map(alone).collect();
        }
        if self.planes.is_empty()
            || !self.model.nonlinear().is_empty()
            || self.edges.elements.nonlinear()
        {
            return (0..plans.len()).map(alone).collect();
        }
        // Each run's port sheet or mode and signal, where it drives one
        // alone.
        let ports: Vec<Option<(Image, SignalId)>> = plans
            .iter()
            .map(|plan| {
                let [drive] = plan.drives.as_slice() else {
                    return None;
                };
                plan.terminal?;
                if drive.amplitude != 1.0 || drive.delay != 0.0 {
                    return None;
                }
                let excitation = self.excitation(drive.terminal).ok()?;
                let image = match excitation.kind {
                    ExcitationKind::DiscretePort { .. } => Image::Sheet(
                        self.edges.elements.list.iter().position(|element| {
                            matches!(element.owner, Owner::Port(id) if id == excitation.source())
                        })?,
                    ),
                    ExcitationKind::WaveguidePort { .. } => Image::Mode(
                        self.ports
                            .modes
                            .iter()
                            .position(|mode| mode.terminal == drive.terminal)?,
                    ),
                    _ => return None,
                };
                Some((image, plan.reference))
            })
            .collect();
        // The parity of the field `image` drives where `plane` leaves it
        // where it is, if it does.
        let on = |image: Image, plane: &symmetry::Plane| match image {
            Image::Sheet(sheet) => {
                let element = &self.edges.elements.list[sheet];
                let line = &self.space.lines[plane.axis];
                let length = line.nodes[line.nodes.len() - 1] - line.nodes[0];
                let near = |at: f64| (at - plane.at).abs() <= 1e-9 * length;
                (near(element.position[plane.axis])
                    && element.end.is_some_and(|end| near(end[plane.axis])))
                .then_some(1.0)
            }
            Image::Mode(k) => {
                let mode = &self.ports.modes[k];
                mode.parity(&self.ports.planes[mode.plane], plane.axis, plane.p)
            }
        };
        // The image of `image` through `plane`, with its sign.
        let reflect = |image: Image, plane: symmetry::Plane| -> Option<(Image, f64)> {
            match image {
                Image::Sheet(sheet) => symmetry::image(&self.space, &self.edges, plane, sheet)
                    .map(|(to, turn)| (Image::Sheet(to), turn)),
                Image::Mode(k) => {
                    let mode = &self.ports.modes[k];
                    let from = &self.ports.planes[mode.plane];
                    self.ports
                        .modes
                        .iter()
                        .enumerate()
                        .filter(|&(j, _)| j != k)
                        .find_map(|(j, other)| {
                            let to = &self.ports.planes[other.plane];
                            mode.image(from, other, to, plane.axis, plane.p)
                                .map(|sign| (Image::Mode(j), sign))
                        })
                }
            }
        };
        // The images of `image` through every subset of `planes`.
        let images = |image: Image, planes: &[symmetry::Plane]| -> Option<Vec<(Image, f64)>> {
            let mut images = vec![(image, 1.0)];
            for image in 1..1usize << planes.len() {
                let bit = image.trailing_zeros() as usize;
                let (from, turn) = images[image & !(1 << bit)];
                let (to, more) = reflect(from, planes[bit])?;
                images.push((to, turn * more));
            }
            Some(images)
        };
        let mut taken = vec![false; plans.len()];
        let mut groups = Vec::new();
        for k in 0..plans.len() {
            if taken[k] {
                continue;
            }
            taken[k] = true;
            let Some((image, signal)) = ports[k] else {
                groups.push(alone(k));
                continue;
            };
            let off: Vec<_> = self
                .planes
                .iter()
                .filter(|plane| on(image, plane).is_none())
                .copied()
                .collect();
            let Some(all) = images(image, &off) else {
                groups.push(alone(k));
                continue;
            };
            // The other runs whose ports are images of this one.
            let mut members = vec![(k, 0)];
            for j in k + 1..plans.len() {
                if taken[j] {
                    continue;
                }
                if let Some((other, other_signal)) = ports[j]
                    && other_signal == signal
                    && let Some(image) = (1..all.len()).find(|&image| all[image].0 == other)
                {
                    members.push((j, image));
                }
            }
            if members.len() < 2 {
                groups.push(alone(k));
                continue;
            }
            // Only the planes the images are reflected through.
            let used = members.iter().fold(0, |used, &(_, image)| used | image);
            let kept: Vec<usize> = (0..off.len()).filter(|bit| used >> bit & 1 == 1).collect();
            let remap = |image: usize| {
                kept.iter()
                    .enumerate()
                    .fold(0, |sum, (to, &from)| sum | ((image >> from & 1) << to))
            };
            let planes: Vec<_> = kept.iter().map(|&bit| off[bit]).collect();
            let Some(images) = images(image, &planes) else {
                groups.push(alone(k));
                continue;
            };
            for &(j, _) in &members {
                taken[j] = true;
            }
            groups.push((
                members.iter().map(|&(j, _)| j).collect(),
                Some(Parting {
                    on: self
                        .planes
                        .iter()
                        .filter_map(|plane| Some((*plane, on(image, plane)?)))
                        .collect(),
                    off: planes,
                    images,
                    members: members.iter().map(|&(_, image)| remap(image)).collect(),
                }),
            ));
        }
        groups
    }

    /// A drive's plane wave, checked against the faces it enters through,
    /// or port mode.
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
        if let ExcitationKind::WaveguidePort { .. } = excitation.kind {
            let index = self
                .ports
                .modes
                .iter()
                .position(|mode| mode.terminal == drive.terminal)
                .ok_or_else(|| format!("port '{}' has no such mode", excitation.name))?;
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
                "excitation '{}' is not a plane wave, a port or a source, which the 3D FDTD does \
                 not support yet",
                excitation.name
            ));
        };
        if ellipticity
            .as_ref()
            .and_then(ExpressionValue::constant)
            .is_some_and(|value| value != 0.0)
        {
            return Err(format!(
                "plane wave '{}' is elliptical, which the 3D FDTD does not support yet",
                excitation.name
            ));
        }
        let (k, e) = plane_wave_vectors(
            constant(&direction.theta, "the direction")?,
            constant(&direction.phi, "the direction")?,
            constant(&polarization.angle, "the polarization")?,
        );
        for (axis, name) in ["x", "y", "z"].into_iter().enumerate() {
            let along = k[axis];
            if along.abs() <= 1e-9 {
                continue;
            }
            // The domain's faces: with subgridding, the coarse grid's.
            let line = &self
                .outer
                .as_ref()
                .map_or(&self.space.lines, |outer| &outer.space.lines)[axis];
            // Across periodic faces the run is Bloch-periodic.
            if line.periodic() {
                continue;
            }
            let (side, face) = if along > 0.0 {
                (0, format!("{name}_min"))
            } else {
                (1, format!("{name}_max"))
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
            launch: Launch::Wave(Wave::new(k, e)),
            amplitude: constant(amplitude, "the amplitude")?,
            factor: drive.amplitude,
            delay: drive.delay,
            waveform: Waveform::of_model(input.project, self.model, excitation.signal)?,
            lead: 0.0,
        })
    }

    /// The background's ε and μ, which plane waves travel in, checked
    /// against the box they enter through.
    fn check_waves(&self) -> Result<(f64, f64), String> {
        if !self.materials.plain(self.materials.background) {
            return Err(format!(
                "plane waves travel in the background, '{}', which must be constant, linear, \
                 not dispersive and the same along every axis",
                self.materials.names[self.materials.background]
            ));
        }
        let background = self.materials.values[self.materials.background][0];
        // The box's faces must lie in the background, which the 1D grids
        // carry.
        if let Some(at) = self
            .corrections
            .positions()
            .find(|&at| self.materials.at(at) != self.materials.background)
        {
            let material = self.materials.at(at);
            return Err(format!(
                "plane waves enter through a box two cells inside the open faces, which crosses \
                 material '{}' near ({:.4e}, {:.4e}, {:.4e}) m; pad the open faces with the \
                 background, more than two cells deep",
                self.materials.names[material], at[0], at[1], at[2]
            ));
        }
        Ok((background.eps, background.mu))
    }

    /// How a run whose plane waves cross periodic faces at an angle wraps,
    /// the wavenumbers (x, y, z) it keeps along them, the waves' at the
    /// center frequency, and the open axis the waves enter by. `None` when
    /// no wave crosses them at an angle.
    fn bloch(
        &self,
        drivers: &[Driver],
        (eps, mu): (f64, f64),
        warnings: &mut Vec<String>,
    ) -> Result<Option<(Bloch, [f64; 3], usize)>, String> {
        let lines = &self.space.lines;
        let speed = 1.0 / (eps * mu).sqrt();
        let k0 = 2.0 * PI * self.center_frequency / speed;
        let along = |wave: &Wave| {
            std::array::from_fn::<f64, 3, _>(|axis| {
                if lines[axis].periodic() && wave.direction[axis].abs() > 1e-9 {
                    k0 * wave.direction[axis]
                } else {
                    0.0
                }
            })
        };
        let waves: Vec<Wave> = drivers
            .iter()
            .filter_map(|driver| match driver.launch {
                Launch::Wave(wave) => Some(wave),
                _ => None,
            })
            .collect();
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
        if k == [0.0; 3] {
            return Ok(None);
        }
        if drivers
            .iter()
            .any(|driver| matches!(driver.launch, Launch::Port(_)))
        {
            return Err(
                "waveguide ports cannot join a run whose plane wave crosses periodic faces at an \
                 angle: the 3D FDTD's ports take no Bloch phase yet"
                    .into(),
            );
        }
        if !self.edges.is_empty() {
            return Err(
                "elements, discrete ports and sources cannot take a Bloch-periodic run's complex \
                 field; drive the plane wave along the periodic faces' normal"
                    .into(),
            );
        }
        if !self.model.nonlinear().is_empty() {
            return Err(
                "a nonlinear material cannot take a Bloch-periodic run's complex field; drive \
                 the plane wave along the periodic faces' normal"
                    .into(),
            );
        }
        let open: Vec<usize> = (0..3)
            .filter(|&axis| lines[axis].ends.contains(&End::Open))
            .collect();
        let [normal] = open[..] else {
            return Err(
                "a plane wave that crosses periodic faces at an angle enters through one pair of \
                 open faces: the other faces must be periodic or walls"
                    .into(),
            );
        };
        if waves.iter().any(|wave| wave.direction[normal].abs() < 1e-6) {
            return Err("a plane wave may not run along the periodic faces".into());
        }
        // The angle follows the frequency: sin θ = k_t / k.
        let transverse = k.iter().map(|k| k * k).sum::<f64>().sqrt();
        let cutoff = transverse * speed / (2.0 * PI);
        let angle = |frequency: f64| {
            (transverse * speed / (2.0 * PI * frequency))
                .asin()
                .to_degrees()
        };
        let (start, end) = (
            self.frequencies[0],
            self.frequencies[self.frequencies.len() - 1],
        );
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
        Ok(Some((Bloch::new(&self.space, k), k, normal)))
    }

    /// Steps one run to its stop and records it.
    fn step(
        &self,
        input: &SolverInput,
        plan: &Plan,
        mesh: &GridMesh,
        // The runs stepped together: one, or the runs of excitations that
        // mirror each other, answered by `parting`'s mirror parts.
        group: &[&RunPlan],
        parting: Option<&Parting>,
        context: &mut RunContext,
        // The GPU to step on, opened or why not; none on the CPU.
        opened: Option<&Result<gpu::Opened, String>>,
    ) -> Result<Vec<recording::Run>, SolverError> {
        let failed = SolverError::Failed;
        let run_plan = group[0];
        let space = &self.space;
        let dt = space.dt;
        let mut drivers = run_plan
            .drives
            .iter()
            .map(|drive| self.driver(input, drive))
            .collect::<Result<Vec<_>, String>>()
            .map_err(failed)?;
        // The first run's own drivers; mirror parts of waveguide modes
        // drive every image's mode too, each with a driver of its own on
        // the first's signal.
        let own = drivers.len();
        if let Some(parting) = parting {
            for &(image, _) in &parting.images[1..] {
                let Image::Mode(j) = image else { continue };
                let first = run_plan.drives[0];
                let spec = DriveSpec {
                    terminal: self.ports.modes[j].terminal,
                    ..first
                };
                let mut driver = self.driver(input, &spec).map_err(failed)?;
                let signal = self.excitation(first.terminal).map_err(failed)?.signal;
                driver.waveform =
                    Waveform::of_model(input.project, self.model, signal).map_err(failed)?;
                drivers.push(driver);
            }
        }
        let waves = drivers
            .iter()
            .any(|driver| matches!(driver.launch, Launch::Wave(_)));
        let (eps, mu) = if waves {
            self.check_waves().map_err(failed)?
        } else {
            (1.0 / (C_0 * C_0 * port::MU_0), port::MU_0)
        };
        let speed = 1.0 / (eps * mu).sqrt();
        let eta = (mu / eps).sqrt();
        let mut warnings = Vec::new();
        let bloch = self
            .bloch(&drivers, (eps, mu), &mut warnings)
            .map_err(failed)?;
        let mut bloch_waves: Vec<BlochWave> = Vec::new();
        let lines = &space.lines;
        // The cells the waves cross: each axis' mean inside the extent.
        let cells: [f64; 3] = std::array::from_fn(|axis| {
            let line = &lines[axis];
            (line.nodes[line.last] - line.nodes[line.first]) / (line.last - line.first) as f64
        });
        // The extent's corners, the coarse grid's around a fine box, so that
        // a wave's timing does not hang on the box.
        let extent = self
            .outer
            .as_ref()
            .map_or(lines, |outer| &outer.space.lines);
        let corners: Vec<[f64; 3]> = (0..8)
            .map(|corner| {
                std::array::from_fn(|axis| {
                    let line = &extent[axis];
                    if corner >> axis & 1 == 0 {
                        line.nodes[line.first]
                    } else {
                        line.nodes[line.last]
                    }
                })
            })
            .collect();
        let mut incident = Vec::with_capacity(drivers.len());
        let mut launched: Vec<PortIncident> = Vec::new();
        // Per driver: its plane wave's place in `incident` or its port's in
        // `launched`.
        let mut slots = Vec::with_capacity(drivers.len());
        for driver in &mut drivers {
            let wave = match driver.launch {
                Launch::Wave(wave) => wave,
                Launch::Sheet(..) => {
                    slots.push(Slot::Sheet);
                    continue;
                }
                Launch::Port(index) => {
                    let port = PortIncident::new(space, &self.ports, &self.ports.modes[index], 1.0);
                    // The signal is the wave's value at the face.
                    driver.lead = port.aux.lead(port.start, port.speed);
                    slots.push(Slot::Port(launched.len()));
                    launched.push(port);
                    continue;
                }
            };
            if let Some((_, k, normal)) = bloch {
                slots.push(Slot::Bloch(bloch_waves.len()));
                bloch_waves.push(BlochWave::new(
                    space,
                    normal,
                    (wave.direction, wave.e),
                    k,
                    (eps, mu),
                    driver.amplitude,
                ));
                continue;
            }
            slots.push(Slot::Wave(incident.len()));
            let (low, high) = self
                .corrections
                .positions()
                .map(|at| wave.distance(at))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), d| {
                    (a.min(d), b.max(d))
                });
            // The signal is the wave's value where it reaches the extent;
            // the 1D grid reaches the far corner too, which samples read.
            let corner_distances = corners.iter().map(|&corner| wave.distance(corner));
            let reference = corner_distances.clone().fold(f64::INFINITY, f64::min);
            let far = corner_distances.fold(f64::NEG_INFINITY, f64::max);
            let (low, high) = (low.min(reference), high.max(far));
            let delta = matched_spacing(wave.direction, cells, dt, speed, self.center_frequency);
            let aux = Aux::new(low, high, delta, (eps, mu), dt);
            driver.lead = aux.lead(reference, speed);
            incident.push(Incident {
                wave,
                aux,
                scale: driver.amplitude,
            });
        }
        let corrections = (
            Prepared::new(&self.corrections.h, &incident),
            Prepared::new(&self.corrections.e, &incident),
        );

        // Per run of the group: its drives, and per drive the sheet it
        // drives, if one.
        let mut members = Vec::with_capacity(group.len());
        for (k, member) in group.iter().enumerate() {
            let own_list = match k {
                0 => None,
                _ => Some(
                    member
                        .drives
                        .iter()
                        .map(|drive| self.driver(input, drive))
                        .collect::<Result<Vec<_>, String>>()
                        .map_err(failed)?,
                ),
            };
            let list = own_list.as_deref().unwrap_or(&drivers[..own]);
            let drives: Vec<_> = list
                .iter()
                .map(|driver| recording::Drive {
                    terminal: driver.terminal,
                    incident: match driver.launch {
                        Launch::Wave(_) => recording::Incident::Wave {
                            amplitude: driver.amplitude,
                            eta,
                        },
                        // A unit power wave for a unit signal.
                        Launch::Sheet(_, incident) => incident,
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
            let sheets: Vec<Option<usize>> = list
                .iter()
                .map(|driver| match driver.launch {
                    Launch::Sheet(sheet, _) => Some(sheet),
                    _ => None,
                })
                .collect();
            let name = match member.terminal {
                Some(_) => format!("excitation '{}'", list[0].name),
                None => "the simultaneous run".to_owned(),
            };
            members.push(Member {
                terminal: member.terminal,
                drives,
                sheets,
                name,
            });
        }
        let mut reference =
            Waveform::of_model(input.project, self.model, run_plan.reference).map_err(failed)?;
        let mut runs: Vec<_> = members
            .iter()
            .map(|member| plan.time_run(member.terminal, &member.drives, dt))
            .collect();
        let mut imaginary_run =
            bloch.map(|_| plan.time_run(run_plan.terminal, &members[0].drives, dt));
        let run_name = members[0].name.clone();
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
            runs = runs
                .into_iter()
                .map(recording::TimeRun::extrapolating)
                .collect();
        }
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
        let domain = self
            .outer
            .as_ref()
            .map_or(lines, |outer| &outer.space.lines);
        let diagonal = (0..3)
            .map(|axis| {
                let line = &domain[axis];
                (line.nodes[line.last] - line.nodes[line.first]).powi(2)
            })
            .sum::<f64>()
            .sqrt();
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
        let step_e = |incident: &mut [Incident],
                      launched: &mut [PortIncident],
                      feeds: &mut [BlochWave],
                      values: &[f64]| {
            for (slot, &value) in slots.iter().zip(values) {
                match *slot {
                    Slot::Wave(k) => incident[k].aux.step_e(value),
                    Slot::Port(k) => launched[k].aux.step_e(value),
                    Slot::Bloch(k) => feeds[k].feed.step_e(value),
                    Slot::Sheet => {}
                }
            }
        };
        let first = values(&mut drivers, 0.0, true).map_err(failed)?;
        step_e(&mut incident, &mut launched, &mut bloch_waves, &first);
        let mut now = values(&mut drivers, 0.0, false).map_err(failed)?;
        // A GPU's run keeps the fields it reads back in double precision.
        let precision = match opened.is_none() && input.settings.choice("precision") == "single" {
            true => Precision::Single,
            false => Precision::Double,
        };
        let general = General::new(input, space, &self.materials).map_err(failed)?;
        if general.ferrite_points() > 0 && opened.is_some() {
            return Err(failed("ferrites step on the CPU only".into()));
        }
        if parting.is_some()
            && (bloch.is_some() || general.nonlinear() || general.ferrite_points() > 0)
        {
            // Mirror parts add up only where the field is linear.
            let mut runs = Vec::with_capacity(group.len());
            for member in group {
                runs.extend(self.step(input, plan, mesh, &[*member], None, context, opened)?);
            }
            return Ok(runs);
        }
        // Each part's mirror, and per run of the group what each part
        // counts for in it.
        let (mirrors, weights): (Vec<_>, Vec<Vec<f64>>) = match parting {
            Some(parting) => {
                let parts = parting.parts();
                let mirrors = (0..parts)
                    .map(|odd| Some(std::sync::Arc::new(parting.mirror(odd, space.layout))))
                    .collect();
                let weights = parting
                    .members
                    .iter()
                    .map(|&image| {
                        (0..parts)
                            .map(|odd| parting.images[image].1 * parting.character(odd, image))
                            .collect()
                    })
                    .collect();
                (mirrors, weights)
            }
            None => (
                vec![
                    self.mirror(&drivers, opened.is_some(), bloch.is_some(), &general)
                        .map(std::sync::Arc::new),
                ],
                vec![vec![1.0]],
            ),
        };
        match (parting, &mirrors[0]) {
            (Some(parting), _) => {
                let names: Vec<_> = members.iter().map(|member| member.name.as_str()).collect();
                let planes = parting.mirror(0, space.layout);
                warnings.push(format!(
                    "{} stepped together as {} mirror parts of {} of the grid each: they \
                     mirror through {}",
                    names.join(" and "),
                    mirrors.len(),
                    match parting.on.len() + parting.off.len() {
                        1 => "a half",
                        2 => "a quarter",
                        _ => "an eighth",
                    },
                    planes.describe(1e-3, "mm").replace(" (magnetic wall)", "")
                ));
            }
            (None, Some(mirror)) => {
                warnings.push(format!(
                    "{run_name} stepped half the grid or less: it mirrors through {}",
                    mirror.describe(1e-3, "mm")
                ));
            }
            (None, None) => {}
        }
        let mut parts = Vec::with_capacity(mirrors.len());
        let mut general = Some(general);
        for (odd, mirror) in mirrors.iter().enumerate() {
            let mut fields = Fields::new(space, precision);
            fields.set_mirror(mirror.clone());
            let general = match general.take() {
                Some(general) => general,
                None => General::new(input, space, &self.materials).map_err(failed)?,
            };
            let edges = if self.edges.is_empty() {
                None
            } else {
                Some(self.edges.run(input, space).map_err(failed)?)
            };
            // The sheets it drives: per driver, its sheet and its share of
            // the driver's source.
            let share = |parting: &Parting, image: usize| {
                parting.images[image].1 * parting.character(odd, image) / parting.parts() as f64
            };
            let feeds = match parting {
                Some(parting) => parting
                    .images
                    .iter()
                    .enumerate()
                    .filter_map(|(image, &(drives, _))| match drives {
                        Image::Sheet(sheet) => Some((0, sheet, share(parting, image))),
                        Image::Mode(_) => None,
                    })
                    .collect(),
                None => drivers
                    .iter()
                    .enumerate()
                    .filter_map(|(k, driver)| match driver.launch {
                        Launch::Sheet(sheet, _) => Some((k, sheet, 1.0)),
                        _ => None,
                    })
                    .collect(),
            };
            // Its share of each launched mode: a mode group's images'
            // in turn, else all of each.
            let launches = match parting {
                Some(parting) if matches!(parting.images[0].0, Image::Mode(_)) => (0..launched
                    .len())
                    .map(|image| share(parting, image))
                    .collect(),
                _ => vec![1.0; launched.len()],
            };
            parts.push(PartState {
                fields,
                general,
                walls: space.walls.state(),
                edges,
                feeds,
                launches,
                gpu: None,
                planner: None,
                prepared: None,
            });
        }
        let mut outer_run = match &self.outer {
            Some(outer) if opened.is_none() => Some(outer.run(
                General::new(input, &outer.space, &self.materials).map_err(failed)?,
                space,
                precision,
            )),
            _ => None,
        };
        if !self.boxes.is_empty() && opened.is_some() {
            return Err(failed("boxes step on the CPU only yet".into()));
        }
        let mut box_runs = self
            .boxes
            .iter()
            .map(|child| {
                child.run(&mut |space: &Space| General::new(input, space, &self.materials))
            })
            .collect::<Result<Vec<_>, String>>()
            .map_err(failed)?;
        let box_energy = |runs: &[subgrid::boxes::ChildRun]| -> f64 {
            self.boxes
                .iter()
                .zip(runs)
                .map(|(child, run)| child.energy(run))
                .sum()
        };
        let outer_energy = |run: &Option<subgrid::coupling::OuterRun>| match (&self.outer, run) {
            (Some(outer), Some(run)) => outer.energy(run),
            _ => 0.0,
        };
        // A Bloch-periodic run's imaginary part, stepped beside the real.
        let mut imaginary = match bloch {
            Some(_) => Some(Imaginary {
                fields: Fields::new(space, precision),
                general: General::new(input, space, &self.materials).map_err(failed)?,
                walls: space.walls.state(),
            }),
            None => None,
        };
        // A part's sheet drives over a step: each fed sheet with its
        // source before and after it.
        let part_drive =
            |part: &PartState, before: &[f64], after: &[f64]| -> Vec<(usize, f64, f64)> {
                match &part.edges {
                    None => Vec::new(),
                    Some(edges) => part
                        .feeds
                        .iter()
                        .map(|&(driver, sheet, share)| {
                            (
                                sheet,
                                share * edges.source(sheet, before[driver]),
                                share * edges.source(sheet, after[driver]),
                            )
                        })
                        .collect(),
                }
            };
        // Per run of the group, per drive, its sheet and the sheet's
        // source at a drive value, as the recording reads them.
        let member_sheets =
            |parts: &[PartState], values: &[f64]| -> Vec<Vec<Option<(usize, f64)>>> {
                members
                    .iter()
                    .map(|member| {
                        member
                            .sheets
                            .iter()
                            .zip(values)
                            .map(|(sheet, &value)| {
                                let sheet = (*sheet)?;
                                Some((sheet, parts[0].edges.as_ref()?.source(sheet, value)))
                            })
                            .collect()
                    })
                    .collect()
            };
        let mut sheets_now = member_sheets(&parts, &now);
        let size = space.layout.size();
        if waves
            && space.walls.list.iter().any(|wall| {
                let target = wall.component.index() * size + wall.index;
                self.corrections.h.iter().any(|c| c.target == target)
            })
        {
            return Err(failed(
                "a conductor's wall cuts the plane waves' box; keep conductors more than two \
                 cells inside the open faces"
                    .into(),
            ));
        }
        // Records a step in every run of the group, each reading the
        // parts' sum it is.
        let mut reads = sampling::PartReads::default();
        let record = |runs: &mut [recording::TimeRun],
                      reads: &mut sampling::PartReads,
                      parts: &[PartState],
                      sheets: &[Vec<Option<(usize, f64)>>],
                      incident: &[Incident],
                      bloch_waves: &[BlochWave],
                      times: Times,
                      signal: f64,
                      now: &[f64]| {
            let base = &parts[0];
            let view = |sheets, mix| View {
                mesh,
                fields: &base.fields,
                incident,
                bloch: bloch_waves,
                part: Part::Real,
                general: &base.general,
                walls: &base.walls,
                edges: base.edges.as_ref(),
                sheets,
                mix,
            };
            if parts.len() == 1 {
                for (run, sheets) in runs.iter_mut().zip(sheets) {
                    run.step(&view(sheets, None), times, signal, now);
                }
                return;
            }
            // Each part alone, read once for every run.
            let alone: Vec<_> = parts
                .iter()
                .map(|part| View {
                    mesh,
                    fields: &part.fields,
                    incident,
                    bloch: bloch_waves,
                    part: Part::Real,
                    general: &part.general,
                    walls: &part.walls,
                    edges: part.edges.as_ref(),
                    sheets: &[],
                    mix: None,
                })
                .collect();
            reads.next_step();
            for (k, run) in runs.iter_mut().enumerate() {
                let mix: Vec<_> = weights[k]
                    .iter()
                    .zip(parts)
                    .map(|(&weight, part)| (weight, part.view()))
                    .collect();
                run.step(
                    &sampling::Mixed {
                        view: View {
                            mesh,
                            fields: &base.fields,
                            incident,
                            bloch: bloch_waves,
                            part: Part::Real,
                            general: &base.general,
                            walls: &base.walls,
                            edges: base.edges.as_ref(),
                            sheets: &sheets[k],
                            mix: Some(&mix),
                        },
                        parts: &alone,
                        weights: &weights[k],
                        reads,
                    },
                    times,
                    signal,
                    now,
                );
            }
        };
        let first_times = Times {
            e: 0.0,
            h: -dt / 2.0,
        };
        let first_signal = reference.value(0.0).map_err(failed)?;
        record(
            &mut runs,
            &mut reads,
            &parts,
            &sheets_now,
            &incident,
            &bloch_waves,
            first_times,
            first_signal,
            &now,
        );
        if let (Some(part), Some(other)) = (&imaginary, &mut imaginary_run) {
            other.step(
                &part.view(mesh, &bloch_waves, &sheets_now[0]),
                first_times,
                first_signal,
                &now,
            );
        }

        // Mirror parts that do not fit the GPU together step their runs
        // alone.
        let mut crowded = None;
        if let Some(opened) = opened {
            let opened = opened.as_ref().map_err(|error| failed(error.clone()))?;
            for (part, mirror) in parts.iter_mut().zip(&mirrors) {
                // The sheets' maps at the first step, which hold for every
                // step where their values do not vary.
                let lumped = match &part.edges {
                    None => gpu::Lumped {
                        sheets: Vec::new(),
                        first: Vec::new(),
                        varies: Vec::new(),
                    },
                    Some(edges) => {
                        let first = edges
                            .planner(input)
                            .and_then(|mut planner| planner.affine(dt, dt, &[]))
                            .map_err(failed)?;
                        let elements = &self.edges.elements;
                        gpu::Lumped {
                            sheets: edges.gpu_sheets(size),
                            varies: (0..first.len()).map(|k| elements.varies(k)).collect(),
                            first,
                        }
                    }
                };
                // Its share of each launched mode, in the corrections'
                // factors.
                let shared: Vec<_> = launched
                    .iter()
                    .zip(&part.launches)
                    .map(|(port, &share)| port.shared(share))
                    .collect();
                let made = gpu::Gpu::new(
                    opened,
                    space,
                    &self.corrections,
                    &incident,
                    &shared,
                    &slots,
                    Some(mesh),
                    &part.general,
                    &lumped,
                    bloch.as_ref().map(|(bloch, ..)| (bloch, &bloch_waves[..])),
                    mirror.as_deref(),
                );
                let mut gpu = match made {
                    Ok(gpu) => gpu,
                    Err(error) if parting.is_some() => {
                        crowded = Some(error);
                        break;
                    }
                    Err(error) => return Err(failed(error)),
                };
                if let Some(outer) = &self.outer {
                    let general =
                        General::new(input, &outer.space, &self.materials).map_err(failed)?;
                    let coarse = gpu::Gpu::new(
                        opened,
                        &outer.space,
                        &Corrections::default(),
                        &[],
                        &[],
                        &[],
                        None,
                        &general,
                        &gpu::Lumped {
                            sheets: Vec::new(),
                            first: Vec::new(),
                            varies: Vec::new(),
                        },
                        None,
                        None,
                    )
                    .map_err(failed)?;
                    gpu.attach(coarse, outer.gpu_lists()).map_err(failed)?;
                }
                // On a GPU, the elements' steps planned ahead, batch by
                // batch.
                part.planner = match &part.edges {
                    Some(edges) => Some(edges.planner(input).map_err(failed)?),
                    None => None,
                };
                tracing::info!("stepping on the GPU {}", gpu.adapter);
                part.gpu = Some(gpu);
            }
        }
        if let Some(error) = crowded {
            tracing::info!(
                "the mirror parts do not fit the GPU together ({error}); stepping alone"
            );
            drop(parts);
            let mut runs = Vec::with_capacity(group.len());
            for member in group {
                runs.extend(self.step(input, plan, mesh, &[*member], None, context, opened)?);
            }
            return Ok(runs);
        }
        let on_gpu = parts[0].gpu.is_some();
        let times_of = |call: usize| Times {
            e: call as f64 * dt,
            h: call as f64 * dt - dt / 2.0,
        };
        // Starts a batch at `start`, with the sources' drives through it
        // and what the recording reads after each step.
        let materials = &self.materials;
        let wall_losses = mesh.wall_losses();
        let wire_losses = mesh.wire_losses();
        // On a GPU, a Bloch-periodic run's feeds stepped ahead, batch by
        // batch, for the samples its corrections read.
        let mut ahead = bloch_waves.clone();
        let launch = |gpu: &mut gpu::Gpu,
                      drivers: &mut [Driver],
                      general: &mut General,
                      planner: &mut Option<odezva_fdtd::elements::Run>,
                      feeds: &[(usize, usize, f64)],
                      solved: &[f64],
                      ahead: &mut [BlochWave],
                      run: &recording::TimeRun,
                      imaginary: Option<&recording::TimeRun>,
                      start: usize,
                      next_check: usize|
         -> Result<(gpu::Prepared, Vec<f32>), SolverError> {
            // A batch ends where the extrapolation checks, so the fields
            // and their energy are there if the run stops.
            // A diode or a circuit is solved on the CPU after each step.
            let mut count = if gpu.sync() { 1 } else { gpu::BATCH }.min(steps - start);
            if extrapolation.is_some() && next_check > start {
                count = count.min(next_check - start);
            }
            let mut reads = Vec::with_capacity(count);
            let mut gathered = 0;
            let mut taps = Vec::new();
            for k in 0..count {
                // Per field set, the real part's run's reads, then the
                // imaginary part's.
                let mut step_reads = Vec::new();
                for part in std::iter::once(run).chain(imaginary) {
                    taps.clear();
                    part.reads(start + k + 1, &times_of, &mut taps);
                    step_reads.push(gpu.reads(&taps));
                }
                let size: usize = step_reads.iter().map(Vec::len).sum();
                if k > 0 && gathered + size > gpu.capacity() {
                    break;
                }
                gathered += size;
                reads.extend(step_reads);
            }
            let count = reads.len() / gpu.parts();
            // Per step the waves' drives, then the general points' values
            // that change in time, evaluated as the CPU's step does: H's
            // half a step before E's.
            let mut drives = Vec::with_capacity(count * (gpu.waves() + gpu.values()));
            for k in 0..count {
                let time = (start + k + 1) as f64 * dt;
                let next = values(drivers, time, true).map_err(failed)?;
                drives.extend(next.iter().map(|&value| value as f32));
                if gpu.values() > 0 {
                    general
                        .half_step(space, materials, time - dt / 2.0)
                        .map_err(failed)?;
                    let mut magnetic = Vec::new();
                    general.values(false, &mut magnetic);
                    general.whole_step(space, materials, time).map_err(failed)?;
                    general.values(true, &mut drives);
                    drives.extend(magnetic);
                }
                if let Some(planner) = planner {
                    // The sheets' sources before and after the step, as
                    // the CPU's step takes them.
                    let before = values(drivers, time - dt, false).map_err(failed)?;
                    let after = values(drivers, time, false).map_err(failed)?;
                    let drive: Vec<_> = feeds
                        .iter()
                        .map(|&(driver, sheet, share)| {
                            (
                                sheet,
                                share * planner.source(sheet, before[driver]),
                                share * planner.source(sheet, after[driver]),
                            )
                        })
                        .collect();
                    let affines = planner.affine(dt, time, &drive).map_err(failed)?;
                    gpu.sheet_drives(&affines, solved, &mut drives);
                }
                if gpu.parts() > 1 {
                    // The feeds as the H corrections read them, then as
                    // the E corrections do, after their H step.
                    gpu.bloch_samples(ahead, false, &mut drives);
                    for wave in ahead.iter_mut() {
                        wave.feed.step_h();
                    }
                    gpu.bloch_samples(ahead, true, &mut drives);
                    step_e(&mut [], &mut [], ahead, &next);
                }
            }
            let energy: Vec<bool> = (start..start + count)
                .map(|m| m % ENERGY_INTERVAL == 0 || m + 1 == start + count)
                .collect();
            let batch = gpu.prepare(start, reads, &energy).map_err(failed)?;
            Ok((batch, drives))
        };
        // A plane wave has crossed the domain a transit after its drive.
        let waves = !incident.is_empty() || !bloch_waves.is_empty();
        let mut tracked = stop::Energy::new(signal_end, waves.then_some(signal_end + transit));
        let mut last_energy = 0.0;
        let mut decayed = false;
        // The spectra are first checked a few periods of the highest frequency
        // after the drives end, then after a quarter of the time since they
        // ended, with the checks kept to `check_share` of the run's
        // arithmetic at some 60 operations per point and step.
        let check_every = ((recording::CHECK_PERIODS / self.max_frequency) / dt)
            .ceil()
            .max(1.0) as usize;
        let step_work = 60.0 * space.layout.size() as f64;
        let drives_end = (signal_end / dt).ceil() as usize;
        let mut next_check = drives_end + check_every;
        let mut extrapolated = false;
        let time_unit = input.project.units().time;
        let (time_scale, time_symbol) = (time_unit.si_factor(), time_unit.symbol());
        let stepping = std::time::Instant::now();
        // Where a GPU run's time goes: preparing batches, waiting for
        // them, and the CPU's own work each step.
        let (mut preparing, mut waiting) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
        let mut stepped = 0;
        // The energy the domain and its elements hold now, every part's.
        let energy_now = |parts: &[PartState],
                          n: usize,
                          outer_run: &Option<subgrid::coupling::OuterRun>,
                          imaginary: &Option<Imaginary>| {
            parts
                .iter()
                .map(|part| {
                    let field = match &part.gpu {
                        Some(gpu) => gpu
                            .energy(n)
                            .expect("a batch sums the energy at each check"),
                        None => part.fields.energy(space, &part.general),
                    };
                    field + part.edges.as_ref().map_or(0.0, |edges| edges.energy(&part.fields))
                })
                .sum::<f64>()
                + outer_energy(outer_run)
                // The GPU's energy holds both parts.
                + imaginary
                    .as_ref()
                    .filter(|_| !on_gpu)
                    .map_or(0.0, |part| part.fields.energy(space, &part.general))
        };
        for n in 0..steps {
            stepped = n + 1;
            let time = (n + 1) as f64 * dt;
            if n % 64 == 0 {
                context.check()?;
            }
            if on_gpu {
                let after = values(&mut drivers, time, false).map_err(failed)?;
                for (index, part) in parts.iter_mut().enumerate() {
                    let PartState {
                        fields,
                        general,
                        walls,
                        edges,
                        feeds,
                        gpu,
                        planner,
                        prepared,
                        ..
                    } = part;
                    let gpu = gpu.as_mut().expect("every part steps on the GPU");
                    if !gpu.holds(n) {
                        // Each diode's and circuit's sheet E as the last
                        // replay solved it, which the next step starts from.
                        let solved = edges
                            .as_ref()
                            .map_or(Vec::new(), |edges| edges.sheets(fields));
                        let started = std::time::Instant::now();
                        if !gpu.pending() {
                            let (batch, mut drives) = match prepared.take() {
                                Some(next) => next,
                                None => launch(
                                    gpu,
                                    &mut drivers,
                                    general,
                                    planner,
                                    feeds,
                                    &solved,
                                    &mut ahead,
                                    &runs[0],
                                    imaginary_run.as_ref(),
                                    n,
                                    next_check,
                                )?,
                            };
                            gpu.put_solved(&mut drives, &solved);
                            gpu.send(batch, &drives);
                        }
                        // The next batch is queued before this one is waited
                        // for, so that the GPU steps on while this one is read
                        // back and recorded; but not past a check, which may
                        // stop the run. Where the CPU solves between steps it
                        // is only prepared, and sent with what the CPU solved.
                        let start = gpu.next_start();
                        if start < steps && (extrapolation.is_none() || next_check > start) {
                            let next = launch(
                                gpu,
                                &mut drivers,
                                general,
                                planner,
                                feeds,
                                &solved,
                                &mut ahead,
                                &runs[0],
                                imaginary_run.as_ref(),
                                start,
                                next_check,
                            )?;
                            if gpu.sync() {
                                *prepared = Some(next);
                            } else {
                                gpu.send(next.0, &next.1);
                            }
                        }
                        let collecting = std::time::Instant::now();
                        preparing += collecting - started;
                        gpu.collect().map_err(failed)?;
                        waiting += collecting.elapsed();
                    }
                    // The sheets' E before the step is what the last replay
                    // left, before the gathered values replace it.
                    if let Some(edges) = edges {
                        edges.keep(fields);
                    }
                    gpu.refresh(n, 0, fields.doubles_mut());
                    for (pair, &k) in gpu.surface_losses(n, 0).chunks(2).zip(&wall_losses) {
                        walls.middle[k] = pair[0] as f64;
                        walls.field[k] = pair[1] as f64;
                    }
                    for (pair, &k) in gpu.wire_losses(n, 0).chunks(2).zip(&wire_losses) {
                        fields.wires.middle[k] = pair[0] as f64;
                        fields.wires.field[k] = pair[1] as f64;
                    }
                    if index == 0
                        && let Some(part) = &mut imaginary
                    {
                        gpu.refresh(n, 1, part.fields.doubles_mut());
                        for (pair, &k) in gpu.surface_losses(n, 1).chunks(2).zip(&wall_losses) {
                            part.walls.middle[k] = pair[0] as f64;
                            part.walls.field[k] = pair[1] as f64;
                        }
                        for (pair, &k) in gpu.wire_losses(n, 1).chunks(2).zip(&wire_losses) {
                            part.fields.wires.middle[k] = pair[0] as f64;
                            part.fields.wires.field[k] = pair[1] as f64;
                        }
                    }
                    // The elements' engine replays the GPU's step from the E
                    // the update left, for their books and the recording.
                    if let Some(edges) = edges {
                        edges.set_free(fields, gpu.sheet_free(n));
                    }
                }
                for wave in &mut incident {
                    wave.aux.step_h();
                }
                for port in &mut launched {
                    port.aux.step_h();
                }
                for wave in &mut bloch_waves {
                    wave.feed.step_h();
                }
                for part in &mut parts {
                    let drive = part_drive(part, &now, &after);
                    if let Some(edges) = &mut part.edges {
                        edges
                            .step(dt, &mut part.fields, time, &drive)
                            .map_err(failed)?;
                    }
                }
            } else {
                let after = values(&mut drivers, time, false).map_err(failed)?;
                for (index, part) in parts.iter_mut().enumerate() {
                    let base = index == 0;
                    let PartState {
                        fields,
                        general,
                        walls,
                        launches,
                        ..
                    } = &mut *part;
                    if let (Some(outer), Some(run)) = (&self.outer, &mut outer_run) {
                        outer.begin(run, fields, n).map_err(failed)?;
                    }
                    general
                        .half_step(space, &self.materials, time - dt / 2.0)
                        .map_err(failed)?;
                    fields
                        .update_h(space, general, walls, |fields| {
                            corrections.0.apply(fields, &incident);
                            Corrections::apply_bloch(
                                &self.corrections.h,
                                fields,
                                &bloch_waves,
                                Part::Real,
                            );
                            for (port, &share) in launched.iter().zip(&*launches) {
                                port.apply_h(fields, share);
                            }
                        })
                        .map_err(failed)?;
                    if let (Some(outer), Some(run)) = (&self.outer, &mut outer_run) {
                        outer.step_h(run, fields).map_err(failed)?;
                    }
                    // Boxes take no mirror parts: they step with the first.
                    if base {
                        for (child, run) in self.boxes.iter().zip(&mut box_runs) {
                            child.step_h(run, fields).map_err(failed)?;
                        }
                    }
                    if base && let (Some((bloch, ..)), Some(part)) = (&bloch, &mut imaginary) {
                        part.general
                            .half_step(space, &self.materials, time - dt / 2.0)
                            .map_err(failed)?;
                        part.fields
                            .update_h(space, &mut part.general, &mut part.walls, |fields| {
                                Corrections::apply_bloch(
                                    &self.corrections.h,
                                    fields,
                                    &bloch_waves,
                                    Part::Imaginary,
                                );
                            })
                            .map_err(failed)?;
                        bloch.wrap_h(space, fields, &mut part.fields);
                    }
                }
                for wave in &mut incident {
                    wave.aux.step_h();
                }
                for wave in &mut bloch_waves {
                    wave.feed.step_h();
                }
                for port in &mut launched {
                    port.aux.step_h();
                }
                for (index, part) in parts.iter_mut().enumerate() {
                    let base = index == 0;
                    let drive = part_drive(part, &now, &after);
                    let PartState {
                        fields,
                        general,
                        edges,
                        launches,
                        ..
                    } = &mut *part;
                    general
                        .whole_step(space, &self.materials, time)
                        .map_err(failed)?;
                    if let Some(edges) = edges.as_mut() {
                        edges.keep(fields);
                    }
                    if base {
                        for (child, run) in self.boxes.iter().zip(&mut box_runs) {
                            child.before_e(run, fields);
                        }
                    }
                    fields
                        .update_e(space, general, |fields| {
                            corrections.1.apply(fields, &incident);
                            Corrections::apply_bloch(
                                &self.corrections.e,
                                fields,
                                &bloch_waves,
                                Part::Real,
                            );
                            for (port, &share) in launched.iter().zip(&*launches) {
                                port.apply_e(fields, share);
                            }
                        })
                        .map_err(failed)?;
                    if let (Some(outer), Some(run)) = (&self.outer, &mut outer_run) {
                        outer.step_e(run, space, fields, n).map_err(failed)?;
                    }
                    if base {
                        for (child, run) in self.boxes.iter().zip(&mut box_runs) {
                            child.step_e(run, fields).map_err(failed)?;
                        }
                    }
                    if base && let (Some((bloch, ..)), Some(part)) = (&bloch, &mut imaginary) {
                        part.general
                            .whole_step(space, &self.materials, time)
                            .map_err(failed)?;
                        part.fields
                            .update_e(space, &mut part.general, |fields| {
                                Corrections::apply_bloch(
                                    &self.corrections.e,
                                    fields,
                                    &bloch_waves,
                                    Part::Imaginary,
                                );
                            })
                            .map_err(failed)?;
                        bloch.wrap_e(space, fields, &mut part.fields);
                    }
                    if let Some(edges) = edges.as_mut() {
                        edges.step(dt, fields, time, &drive).map_err(failed)?;
                    }
                }
            }
            let next = values(&mut drivers, time, true).map_err(failed)?;
            step_e(&mut incident, &mut launched, &mut bloch_waves, &next);
            now = values(&mut drivers, time, false).map_err(failed)?;
            sheets_now = member_sheets(&parts, &now);
            let times = Times {
                e: time,
                h: time - dt / 2.0,
            };
            let signal = reference.value(time).map_err(failed)?;
            record(
                &mut runs,
                &mut reads,
                &parts,
                &sheets_now,
                &incident,
                &bloch_waves,
                times,
                signal,
                &now,
            );
            if let (Some(part), Some(other)) = (&imaginary, &mut imaginary_run) {
                other.step(
                    &part.view(mesh, &bloch_waves, &sheets_now[0]),
                    times,
                    signal,
                    &now,
                );
            }
            if n % ENERGY_INTERVAL == 0 || n + 1 == steps {
                let energy = energy_now(&parts, n, &outer_run, &imaginary) + box_energy(&box_runs);
                if !energy.is_finite() {
                    return Err(failed(format!(
                        "{run_name}: the fields diverged at t = {:.4} {time_symbol}",
                        time / time_scale
                    )));
                }
                last_energy = energy;
                tracked.record(time, energy);
                if let Some(level) = decay
                    && tracked.decayed(time, level)
                {
                    decayed = true;
                    break;
                }
            }
            if let Some(level) = extrapolation
                && n + 1 >= next_check
            {
                let work: f64 = runs.iter().map(recording::TimeRun::check_work).sum();
                let affordable = (work / check_share() / step_work).ceil() as usize;
                let since = n + 1 - drives_end;
                if since < affordable {
                    next_check = drives_end + affordable;
                } else if runs.iter_mut().all(|run| run.settled(signal_end, level)) {
                    extrapolated = true;
                    // The energy where it stopped, for the balance.
                    last_energy = energy_now(&parts, n, &outer_run, &None) + box_energy(&box_runs);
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
                let shown = |seconds: f64| format!("{:.4} {time_symbol}", seconds / time_scale);
                context.report(Progress {
                    phase: Phase::Solving,
                    fraction: fraction.map(|fraction| fraction.min(1.0)),
                    terminal: run_plan.terminal,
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
        let elapsed = stepping.elapsed();
        if on_gpu {
            let own = elapsed.saturating_sub(preparing + waiting);
            tracing::info!(
                "stepped {stepped} steps in {:.2} s, {:.0} M cell updates/s: \
                 preparing batches {:.2} s, waiting for the GPU {:.2} s, the CPU's steps {:.2} s",
                elapsed.as_secs_f64(),
                (stepped * space.layout.size() * parts.len()) as f64 / elapsed.as_secs_f64() / 1e6,
                preparing.as_secs_f64(),
                waiting.as_secs_f64(),
                own.as_secs_f64(),
            );
        } else {
            tracing::info!("stepped in {:.2} s", elapsed.as_secs_f64());
        }
        for part in &parts {
            if let Some(report) = part.gpu.as_ref().and_then(gpu::Gpu::profile_report) {
                tracing::info!("{report}");
            }
        }
        let mut notes: Vec<Vec<String>> = vec![Vec::new(); runs.len()];
        if extrapolated {
            for ((run, member), notes) in runs.iter_mut().zip(&members).zip(&mut notes) {
                for warning in run.extrapolate(signal_end) {
                    notes.push(format!("{}: {warning}", member.name));
                }
            }
        } else if !decayed {
            let ended = match decay {
                Some(_) => stop::Ended::TimeLimit,
                None => stop::Ended::Duration,
            };
            if let Some(warning) = stop::leftover(tracked.db(), ended, tracked.reference()) {
                for (member, notes) in members.iter().zip(&mut notes) {
                    notes.push(format!("{}: {warning}", member.name));
                }
            }
        }
        context.report(Progress {
            terminal: run_plan.terminal,
            ..Progress::new(Phase::PostProcessing)
        });
        // The last check was at the last step taken.
        let (mut modulation, mut dissipated) = (0.0, 0.0);
        for part in &parts {
            if let Some(edges) = &part.edges {
                let books = edges.totals(&part.fields);
                modulation += books.modulation;
                dissipated += books.dissipated;
            }
        }
        if let (Some(other), Some(run)) = (&imaginary_run, runs.first_mut()) {
            run.join_imaginary(other);
        }
        let mut recorded = Vec::with_capacity(runs.len());
        for (k, (run, notes)) in runs.into_iter().zip(notes).enumerate() {
            let mut result = run.finish(last_energy, modulation, dissipated);
            if k == 0 {
                result.warnings.extend(std::mem::take(&mut warnings));
            }
            result.warnings.extend(notes);
            recorded.push(result);
        }
        Ok(recorded)
    }
}

/// Runs of excitations whose ports mirror each other, stepped together as
/// the parts of the field the planes split it into.
///
/// A port's field splits through the planes it lies off into parts, even
/// or odd through each: `2^off` of them, each stepped below the planes,
/// the port and its images driving it with shares of the source. A port's
/// own run is the parts' sum; its image's the sum with each odd part's
/// sign, so the parts answer every image's run at once.
#[derive(Debug, Clone)]
struct Parting {
    /// The planes that leave the port where it is, each with the parity
    /// every part has there: a discrete port lying on it is even, a mode
    /// it cuts as its shape is.
    on: Vec<(symmetry::Plane, f64)>,
    /// The planes it lies off, each a bit of a part's or an image's index.
    off: Vec<symmetry::Plane>,
    /// Per image, by the planes it is reflected through: its port's sheet
    /// or mode, and 1 where it drives the mirrored way, −1 where it drives
    /// back.
    images: Vec<(Image, f64)>,
    /// Per run of the group, the image its port is.
    members: Vec<usize>,
}

/// What a mirror part's image drives: a discrete port's sheet, or a
/// waveguide port's mode among the ports' modes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Image {
    Sheet(usize),
    Mode(usize),
}

impl Parting {
    fn parts(&self) -> usize {
        1 << self.off.len()
    }

    /// The sign the image `image` takes in part `odd`, whose bits are the
    /// planes it is odd through.
    fn character(&self, odd: usize, image: usize) -> f64 {
        match (odd & image).count_ones() % 2 {
            0 => 1.0,
            _ => -1.0,
        }
    }

    fn mirror(&self, odd: usize, layout: space::Layout) -> symmetry::Mirror {
        let planes = self
            .on
            .iter()
            .copied()
            .chain(
                self.off
                    .iter()
                    .enumerate()
                    .map(|(bit, &plane)| (plane, if odd >> bit & 1 == 1 { -1.0 } else { 1.0 })),
            )
            .collect();
        symmetry::Mirror::new(planes, layout)
    }
}

/// A run of a group, as its recording sees it.
struct Member {
    terminal: Option<Terminal>,
    drives: Vec<recording::Drive>,
    /// Per drive, the sheet it drives, if one.
    sheets: Vec<Option<usize>>,
    name: String,
}

/// A part of a run's field and everything stepping it: the whole field's
/// only part, or a mirror part.
struct PartState<'a> {
    fields: Fields,
    general: General,
    walls: walls::WallState,
    edges: Option<EdgeRun<'a>>,
    /// The sheets it drives: per drive, its driver, sheet and share.
    feeds: Vec<(usize, usize, f64)>,
    /// Per launched mode, its share.
    launches: Vec<f64>,
    gpu: Option<gpu::Gpu>,
    /// On a GPU, the elements' steps planned ahead, batch by batch.
    planner: Option<odezva_fdtd::elements::Run<'a>>,
    /// In a run that solves diodes or circuits between steps, the next
    /// step prepared while the GPU takes this one.
    prepared: Option<(gpu::Prepared, Vec<f32>)>,
}

impl PartState<'_> {
    fn view(&self) -> sampling::PartRef<'_> {
        sampling::PartRef {
            fields: &self.fields,
            general: &self.general,
            walls: &self.walls,
            edges: self.edges.as_ref(),
        }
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
        bloch: &'a [BlochWave],
        sheets: &'a [Option<(usize, f64)>],
    ) -> View<'a> {
        View {
            mesh,
            fields: &self.fields,
            incident: &[],
            bloch,
            part: Part::Imaginary,
            general: &self.general,
            walls: &self.walls,
            edges: None,
            sheets,
            mix: None,
        }
    }
}

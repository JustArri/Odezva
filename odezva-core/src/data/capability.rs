//! What solvers are and what they support.
//!
//! The project format knows no solvers: a setup names one by id and keeps
//! its settings. Each solver the job service hosts describes itself in a
//! [`SolverInfo`]: what it supports ([`Capabilities`]) and which settings it
//! takes ([`SettingSpec`]), and which diagnostics of its own runs it can
//! give ([`DiagnosticSpec`]). The job service checks every job against it, so
//! a project can be valid in general but not runnable with a particular
//! solver.

use crate::data::{
    domain::{Boundary, Dimension},
    excitation::ExcitationKind,
    object::ShapeKind,
    output::{OutputKind, Sampling},
    setting::SettingSpec,
    signal::SignalKind,
};
use serde::{Deserialize, Serialize};

/// What a solver supports.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub dimensions: Vec<Dimension>,
    /// Material properties that use `$t`.
    pub time_varying_materials: bool,
    /// Material properties that use `$x`, `$y` or `$z`.
    pub space_varying_materials: bool,
    /// Debye, Lorentz and Drude terms.
    pub dispersion: bool,
    /// Loss tangents, by the wideband model or its Debye terms.
    pub loss_tangent: bool,
    /// Diagonal anisotropy: per-axis bulk properties.
    #[serde(default)]
    pub anisotropic_materials: bool,
    /// Magnetized ferrites: the gyrotropic permeability of the Polder
    /// tensor.
    #[serde(default)]
    pub ferrites: bool,
    /// Lossy metal, by its surface impedance.
    #[serde(default)]
    pub lossy_metal: bool,
    /// Second-order and Kerr nonlinear materials.
    #[serde(default)]
    pub nonlinear_materials: bool,
    /// Dispersion tables, by their fitted poles.
    #[serde(default)]
    pub dispersion_tables: bool,
    /// Touchstone blocks, by their fitted admittance.
    #[serde(default)]
    pub touchstone_blocks: bool,
    /// Touchstone blocks of more than one port, a path per port.
    #[serde(default)]
    pub multiport_blocks: bool,
    /// Circuit elements: netlists of R, L, C, couplings, sources,
    /// controlled sources and diodes.
    #[serde(default)]
    pub circuits: bool,
    /// Absolute spectra over an output's own band.
    #[serde(default)]
    pub output_bands: bool,
    /// Conversion functions and matrices of periodically modulated runs.
    #[serde(default)]
    pub conversion: bool,
    /// Lumped elements, their values constant or varying in time.
    #[serde(default)]
    pub lumped_elements: bool,
    /// Diode elements, by the SPICE level-1 model.
    #[serde(default)]
    pub diodes: bool,
    /// Setups that solve excitations together in one run.
    #[serde(default)]
    pub simultaneous: bool,
    /// Setups' mesh rules: local refinement over selected geometry.
    #[serde(default)]
    pub mesh_rules: bool,
    /// Jobs given mesh lines to keep (`JobSpec::mesh_lines`): an
    /// optimization's points meshed as its start point was.
    #[serde(default)]
    pub fixed_mesh: bool,
    pub boundaries: Vec<Boundary>,
    /// Booleans of the geometry tree: unions, subtractions and
    /// intersections of shapes.
    #[serde(default)]
    pub booleans: bool,
    /// Sheet nodes: conducting surfaces of no thickness on the grid.
    #[serde(default)]
    pub sheets: bool,
    /// Wire nodes: conductors thinner than the cells, by their radius.
    #[serde(default)]
    pub wires: bool,
    /// Mesh nodes: solids bounded by triangle meshes.
    #[serde(default)]
    pub meshes: bool,
    /// Shape types; absent means boxes only.
    #[serde(default = "boxes")]
    pub shapes: Vec<ShapeKind>,
    pub excitations: Vec<ExcitationType>,
    pub signals: Vec<SignalType>,
    pub outputs: Vec<OutputType>,
}

fn boxes() -> Vec<ShapeKind> {
    vec![ShapeKind::Box]
}

/// A solver as it describes itself.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SolverInfo {
    /// Stable identifier, such as `fdtd_1d`; setups name their solver by it.
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub capabilities: Capabilities,

    /// The settings a setup gives it, in the order to show them.
    pub settings: Vec<SettingSpec>,

    /// What it can tell about its own runs, for setups to ask for.
    #[serde(default)]
    pub diagnostics: Vec<DiagnosticSpec>,

    /// The id of the mesher it discretizes the structure with, if it has
    /// one; its settings are among the solver's.
    #[serde(default)]
    pub mesher: Option<String>,

    /// Whether its runs step on a GPU, and whether they fill it.
    #[serde(default, skip_serializing_if = "GpuUse::is_none")]
    pub gpu: GpuUse,

    /// How many CPU cores its runs keep busy, for a job service to run no
    /// more at once than its machine has.
    #[serde(default, skip_serializing_if = "CoreUse::is_all")]
    pub cores: CoreUse,
}

/// How many CPU cores a solver's runs keep busy.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoreUse {
    /// Every core of the machine: they parallelize over all.
    #[default]
    All,
    /// One: they run on one thread, or mostly wait on a GPU.
    One,
}

impl CoreUse {
    pub fn is_all(&self) -> bool {
        *self == Self::All
    }
}

/// How a solver's runs use a GPU, for a job service to schedule them.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuUse {
    /// They run on the CPU.
    #[default]
    None,
    /// They leave the GPU idle between their many small dispatches, so
    /// several runs share one well.
    Shared,
    /// One run fills the GPU, and runs that share it are slower in all: a
    /// job service runs one at a time on each GPU.
    Whole,
}

impl GpuUse {
    pub fn is_none(&self) -> bool {
        *self == Self::None
    }
}

/// A mesher as it describes itself: what discretizes a structure for one or
/// more solvers.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MesherInfo {
    /// Stable identifier, such as `rectilinear_1d`; solvers name their
    /// mesher by it.
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub capabilities: MesherCapabilities,

    /// The settings a setup gives it, in the order to show them. A solver
    /// that meshes with it lists them among its own.
    pub settings: Vec<SettingSpec>,
}

/// What a mesher can do.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MesherCapabilities {
    pub dimensions: Vec<Dimension>,
    pub cells: CellShape,
    /// Cells of different sizes, each region as fine as its material needs.
    pub graded: bool,
    /// Object edges fall on mesh nodes rather than inside cells.
    pub conforming: bool,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellShape {
    /// Intervals, rectangles or bricks on lines along the axes.
    Rectilinear,
    Tetrahedral,
}

/// Data a solver can give about its own runs beyond the outputs: its mesh,
/// how a run converged, signals it computes and normally discards.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticSpec {
    /// Stable identifier, such as `energy`; setups ask for it by it.
    pub id: String,
    pub name: String,
    pub description: String,

    /// One result per run (excitation mode) rather than one per job.
    pub per_terminal: bool,

    /// What asking for it costs, such as "one value per step".
    pub cost: String,
}

impl DiagnosticSpec {
    pub fn new(id: &str, name: &str, per_terminal: bool, cost: &str, description: &str) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            description: description.into(),
            per_terminal,
            cost: cost.into(),
        }
    }
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExcitationType {
    PlaneWave,
    #[serde(alias = "port")]
    WaveguidePort,
    DiscretePort,
    VoltageSource,
    CurrentSource,
    CurrentDensity,
    FieldSource,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalType {
    Gaussian,
    ModulatedGaussian,
    GaussianPulse,
    Ricker,
    ToneBurst,
    Sine,
    Expression,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputType {
    FieldProbe,
    /// A field monitor at one frequency.
    FieldMonitorFrequency,
    /// A field monitor at sampled times.
    FieldMonitorTimes,
    /// A monitor on conductors' surfaces: surface current or charge, at a
    /// frequency or over time.
    SurfaceMonitor,
    /// ∫E·dl along a path of edges.
    Voltage,
    /// ∮H·dl around a rectangle.
    Current,
    SParameters,
    EnergyBalance,
    PortSignals,
    FarField,
}

impl<F> ExcitationKind<F> {
    pub fn kind_type(&self) -> ExcitationType {
        match self {
            ExcitationKind::PlaneWave { .. } => ExcitationType::PlaneWave,
            ExcitationKind::WaveguidePort { .. } => ExcitationType::WaveguidePort,
            ExcitationKind::DiscretePort { .. } => ExcitationType::DiscretePort,
            ExcitationKind::VoltageSource { .. } => ExcitationType::VoltageSource,
            ExcitationKind::CurrentSource { .. } => ExcitationType::CurrentSource,
            ExcitationKind::CurrentDensity { .. } => ExcitationType::CurrentDensity,
            ExcitationKind::FieldSource { .. } => ExcitationType::FieldSource,
        }
    }
}

impl<F> SignalKind<F> {
    pub fn kind_type(&self) -> SignalType {
        match self {
            SignalKind::Gaussian => SignalType::Gaussian,
            SignalKind::ModulatedGaussian { .. } => SignalType::ModulatedGaussian,
            SignalKind::GaussianPulse { .. } => SignalType::GaussianPulse,
            SignalKind::Ricker { .. } => SignalType::Ricker,
            SignalKind::ToneBurst { .. } => SignalType::ToneBurst,
            SignalKind::Sine { .. } => SignalType::Sine,
            SignalKind::Expression { .. } => SignalType::Expression,
        }
    }
}

impl<F> OutputKind<F> {
    pub fn kind_type(&self) -> OutputType {
        match self {
            OutputKind::FieldProbe { .. } => OutputType::FieldProbe,
            OutputKind::FieldMonitor { field, .. } if field.is_surface() => {
                OutputType::SurfaceMonitor
            }
            OutputKind::FieldMonitor {
                at: Sampling::Frequency { .. },
                ..
            } => OutputType::FieldMonitorFrequency,
            OutputKind::FieldMonitor {
                at: Sampling::Times { .. },
                ..
            } => OutputType::FieldMonitorTimes,
            OutputKind::Voltage { .. } => OutputType::Voltage,
            OutputKind::Current { .. } => OutputType::Current,
            OutputKind::SParameters { .. } => OutputType::SParameters,
            OutputKind::EnergyBalance {} => OutputType::EnergyBalance,
            OutputKind::PortSignals { .. } => OutputType::PortSignals,
            OutputKind::FarField { .. } => OutputType::FarField,
        }
    }
}

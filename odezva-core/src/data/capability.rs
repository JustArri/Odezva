//! What each solver kind supports.
//!
//! The model check runs the general checks once, then checks each setup
//! against its solver's capabilities, so a project can be valid in general
//! but not runnable with a particular solver.

use crate::data::{
    domain::{Boundary, Dimension},
    excitation::ExcitationKind,
    output::{OutputKind, Sampling},
    signal::SignalKind,
};
use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SolverKind {
    TimeDomain,
    FrequencyDomain,
}

impl SolverKind {
    pub const ALL: [SolverKind; 2] = [SolverKind::TimeDomain, SolverKind::FrequencyDomain];

    pub fn name(self) -> &'static str {
        match self {
            SolverKind::TimeDomain => "the time-domain solver",
            SolverKind::FrequencyDomain => "the frequency-domain solver",
        }
    }

    pub fn capabilities(self) -> Capabilities {
        use ExcitationType::*;
        use OutputType::*;
        use SignalType::*;

        let boundaries = vec![
            Boundary::Electric,
            Boundary::Magnetic,
            Boundary::Open,
            Boundary::Periodic,
        ];
        match self {
            SolverKind::TimeDomain => Capabilities {
                dimensions: vec![Dimension::One],
                time_varying_materials: true,
                space_varying_materials: true,
                dispersion: true,
                boundaries,
                excitations: vec![PlaneWave, Port],
                signals: vec![Gaussian, ModulatedGaussian, Expression],
                outputs: vec![
                    FieldProbe,
                    FieldMonitorFrequency,
                    FieldMonitorTimes,
                    SParameters,
                ],
            },
            // A frequency-domain solver works at fixed frequencies: nothing may
            // change in time, and signals matter only through their band.
            SolverKind::FrequencyDomain => Capabilities {
                dimensions: vec![Dimension::One],
                time_varying_materials: false,
                space_varying_materials: true,
                dispersion: true,
                boundaries,
                excitations: vec![PlaneWave, Port],
                signals: vec![Gaussian, ModulatedGaussian],
                outputs: vec![FieldProbe, FieldMonitorFrequency, SParameters],
            },
        }
    }
}

/// What a solver kind supports.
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
    pub boundaries: Vec<Boundary>,
    pub excitations: Vec<ExcitationType>,
    pub signals: Vec<SignalType>,
    pub outputs: Vec<OutputType>,
}

/// A solver kind with what it supports.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolverInfo {
    pub kind: SolverKind,
    pub capabilities: Capabilities,
}

impl SolverInfo {
    pub fn all() -> Vec<SolverInfo> {
        SolverKind::ALL
            .into_iter()
            .map(|kind| SolverInfo {
                kind,
                capabilities: kind.capabilities(),
            })
            .collect()
    }
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExcitationType {
    PlaneWave,
    Port,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalType {
    Gaussian,
    ModulatedGaussian,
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
    SParameters,
}

impl<F> ExcitationKind<F> {
    pub fn kind_type(&self) -> ExcitationType {
        match self {
            ExcitationKind::PlaneWave { .. } => ExcitationType::PlaneWave,
            ExcitationKind::Port { .. } => ExcitationType::Port,
        }
    }
}

impl<F> SignalKind<F> {
    pub fn kind_type(&self) -> SignalType {
        match self {
            SignalKind::Gaussian => SignalType::Gaussian,
            SignalKind::ModulatedGaussian { .. } => SignalType::ModulatedGaussian,
            SignalKind::Expression { .. } => SignalType::Expression,
        }
    }
}

impl<F> OutputKind<F> {
    pub fn kind_type(&self) -> OutputType {
        match self {
            OutputKind::FieldProbe { .. } => OutputType::FieldProbe,
            OutputKind::FieldMonitor {
                at: Sampling::Frequency { .. },
                ..
            } => OutputType::FieldMonitorFrequency,
            OutputKind::FieldMonitor {
                at: Sampling::Times { .. },
                ..
            } => OutputType::FieldMonitorTimes,
            OutputKind::SParameters { .. } => OutputType::SParameters,
        }
    }
}

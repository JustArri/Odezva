//! Outputs: the physical results a solver should produce.
//!
//! A probe records a field at one point; a monitor records a field over the
//! domain, or a region of it, at a frequency or at sampled times; S-parameters come from
//! the project's ports. Each solver produces what it supports (see the
//! capability checks of simulation setups).

use crate::{
    data::{
        anchors::{Placing, PlacingPatch, Spot},
        collection::{Collection, Entity, entity_id},
        domain::Dimension,
        excitation::ExcitationId,
        field::{
            ExprField, ExprInfo, FieldSet, FieldSpec, Quantity, check_fields, create_fields,
            delete_fields, field_ids, field_infos, field_specs, replace_fields,
        },
        geometry::{Point, Region},
        project::ProjectError,
    },
    expressions::{
        ExpressionId,
        engine::{ChangeSet, Engine},
    },
    jobs::packed::Encoding,
};
use serde::{Deserialize, Serialize};

entity_id!(OutputId);

/// `None`, without the `Default` bound `#[serde(default)]` puts on `F`.
fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

fn none<T>() -> Option<T> {
    None
}

/// The field a probe records.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeField {
    /// Electric field, V/m.
    E,
    /// Magnetic field, A/m.
    H,
}

/// A Cartesian component.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Component {
    X,
    Y,
    Z,
}

/// The quantity a monitor records.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonitorField {
    E,
    H,
    /// The Poynting vector, W/m².
    PowerFlow,
    /// Conduction current density, A/m².
    CurrentDensity,
    /// ½ E·D over time, ¼ Re(E·D*) averaged at a frequency, J/m³: D holds
    /// the polarization of dispersion terms too.
    ElectricEnergyDensity,
    /// ½ H·B over time, ¼ Re(H·B*) averaged at a frequency, J/m³.
    MagneticEnergyDensity,
    /// ½ Re(J·E* + J_m·H*) averaged at a frequency, W/m³: J = σE + jωP the
    /// conduction and polarization currents, J_m the magnetic ones, so every
    /// loss counts. Over time σE² + σ_m H², the conduction losses only: a
    /// polarization gives back part of what it takes within a period.
    PowerLossDensity,
    /// J_s = n × H on conductors' surfaces, A/m: n out of the conductor,
    /// H just outside it. On a surface grid.
    SurfaceCurrent,
    /// ρ_s = n · D on conductors' surfaces, C/m². On a surface grid.
    SurfaceCharge,
}

impl MonitorField {
    /// The SI unit of the recorded quantity.
    pub fn unit(self) -> &'static str {
        match self {
            MonitorField::E => "V/m",
            MonitorField::H => "A/m",
            MonitorField::PowerFlow => "W/m^2",
            MonitorField::CurrentDensity => "A/m^2",
            MonitorField::ElectricEnergyDensity | MonitorField::MagneticEnergyDensity => "J/m^3",
            MonitorField::PowerLossDensity => "W/m^3",
            MonitorField::SurfaceCurrent => "A/m",
            MonitorField::SurfaceCharge => "C/m^2",
        }
    }

    /// Whether it is a scalar, not a vector.
    pub fn is_scalar(self) -> bool {
        matches!(
            self,
            MonitorField::ElectricEnergyDensity
                | MonitorField::MagneticEnergyDensity
                | MonitorField::PowerLossDensity
                | MonitorField::SurfaceCharge
        )
    }

    /// Whether it is quadratic in the fields, so runs cannot be summed into
    /// it.
    pub fn is_quadratic(self) -> bool {
        matches!(
            self,
            MonitorField::PowerFlow
                | MonitorField::ElectricEnergyDensity
                | MonitorField::MagneticEnergyDensity
                | MonitorField::PowerLossDensity
        )
    }

    /// Whether it lives on conductors' surfaces rather than in the volume.
    pub fn is_surface(self) -> bool {
        matches!(
            self,
            MonitorField::SurfaceCurrent | MonitorField::SurfaceCharge
        )
    }
}

/// When a monitor records.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Sampling<F> {
    /// The field's phasor at one frequency.
    Frequency { frequency: F },
    /// Snapshots from `start` up to `end`, or until the run stops when
    /// `end` is absent or `null`, on the solver's own steps: one every
    /// `every` steps, or, without it, as many as the solver picks from the
    /// frequencies of interest.
    Times {
        start: F,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        end: Option<F>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        every: Option<F>,
    },
}

/// A band of frequencies, Hz: `start` not negative, below `end`.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Band<F> {
    pub start: F,
    pub end: F,
}

/// The orders of a conversion, whole numbers from `min` to `max`.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Orders {
    pub min: i32,
    pub max: i32,
}

/// The largest order a conversion may ask for, either way.
pub const MAX_ORDER: i32 = 64;

impl Orders {
    /// Every order, ascending.
    pub fn all(self) -> impl Iterator<Item = i32> {
        self.min..=self.max
    }

    /// Whether `min ≤ max` and both are within [`MAX_ORDER`].
    pub fn is_valid(self) -> bool {
        self.min <= self.max && self.min >= -MAX_ORDER && self.max <= MAX_ORDER
    }

    /// The largest order either way.
    pub fn reach(self) -> i32 {
        self.min.abs().max(self.max.abs())
    }
}

/// How a periodically modulated run's result is split into orders: input
/// at f leaves at f + n·`modulation_frequency`.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Conversion<F> {
    pub modulation_frequency: F,
    pub orders: Orders,
}

/// What an output records. `F` is the field type: sources in requests,
/// fields in saved projects, values in the model.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OutputKind<F> {
    /// One field component at one point; `position` is z in 1D.
    /// With `band`, the absolute spectrum over it too; with `conversion`,
    /// the conversion functions of its orders.
    FieldProbe {
        field: ProbeField,
        component: Component,
        position: Point<F>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        band: Option<Band<F>>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        conversion: Option<Conversion<F>>,
    },
    /// A field over `region` of the domain; absent or `null`, all of it.
    /// Its values are stored with `precision` (default `single`).
    FieldMonitor {
        field: MonitorField,
        at: Sampling<F>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        region: Option<Region<F>>,
        #[serde(default, skip_serializing_if = "is_default")]
        precision: Encoding,
    },
    /// The voltage ∫E·dl along the grid's edges from `position` to `end`,
    /// along x, then y, then z: the voltage of `position` over `end` in a
    /// static field. In 2D both lie in the x–z plane. A time signal with
    /// `band` and `conversion` as a probe's.
    Voltage {
        position: Point<F>,
        end: Point<F>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        band: Option<Band<F>>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        conversion: Option<Conversion<F>>,
    },
    /// The total current ∮H·dl around `region`'s rectangle, along the axis
    /// it is flat in (3D) or along y (2D), counterclockwise seen from that
    /// axis' positive side. A time signal with `band` and `conversion` as
    /// a probe's.
    Current {
        region: Region<F>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        band: Option<Band<F>>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        conversion: Option<Conversion<F>>,
    },
    /// S-parameters between ports; `ports` absent or `null` means every
    /// port. With `conversion`, the conversion matrix of its orders too.
    SParameters {
        #[serde(default)]
        ports: Option<Vec<ExcitationId>>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        conversion: Option<Conversion<F>>,
    },
    /// Where each run's power goes: to the ports, out through open faces
    /// and into lossy materials.
    EnergyBalance {},
    /// The incident and outgoing power waves of port modes over time, and
    /// their absolute spectra over `band` (absent: the frequencies of
    /// interest). `ports` absent or `null` means every port.
    PortSignals {
        #[serde(default)]
        ports: Option<Vec<ExcitationId>>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        band: Option<Band<F>>,
    },
    /// The far field at `frequency`, transformed from a closed surface
    /// around the structure: just inside the open faces, or `region`'s
    /// faces. Its pattern is taken every `step` (absent: 5°) in θ and φ;
    /// in 2D over the angle θ in the x–z plane, from z towards x.
    FarField {
        frequency: F,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        region: Option<Region<F>>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        step: Option<F>,
    },
}

/// A far field's pattern step: at most 90°.
pub static PATTERN_STEP: FieldSpec = FieldSpec::constant("step", Quantity::Angle).positive();
pub static FAR_FIELD_FREQUENCY: FieldSpec =
    FieldSpec::constant("frequency", Quantity::Frequency).positive();

pub static FREQUENCY: FieldSpec = FieldSpec::constant("frequency", Quantity::Frequency).positive();
pub static START: FieldSpec = FieldSpec::constant("start", Quantity::Time).non_negative();
pub static END: FieldSpec = FieldSpec::constant("end", Quantity::Time).non_negative();
pub static EVERY: FieldSpec = FieldSpec::constant("every", Quantity::Dimensionless).count();
pub static BAND_START: FieldSpec = FieldSpec::constant("start", Quantity::Frequency).non_negative();
pub static BAND_END: FieldSpec = FieldSpec::constant("end", Quantity::Frequency).positive();
pub static MODULATION_FREQUENCY: FieldSpec =
    FieldSpec::constant("modulation_frequency", Quantity::Frequency).positive();

impl<F> FieldSet<F> for Band<F> {
    type With<G> = Band<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        [(&BAND_START, &self.start), (&BAND_END, &self.end)]
            .into_iter()
            .map(|(spec, field)| (format!("band.{}", spec.name), spec, field))
            .collect()
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Band<G> {
        Band {
            start: f(&BAND_START, self.start),
            end: f(&BAND_END, self.end),
        }
    }
}

impl<F> FieldSet<F> for Conversion<F> {
    type With<G> = Conversion<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        vec![(
            "conversion.modulation_frequency".into(),
            &MODULATION_FREQUENCY,
            &self.modulation_frequency,
        )]
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Conversion<G> {
        Conversion {
            modulation_frequency: f(&MODULATION_FREQUENCY, self.modulation_frequency),
            orders: self.orders,
        }
    }
}

impl<F> FieldSet<F> for Sampling<F> {
    type With<G> = Sampling<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        let fields: Vec<(&'static FieldSpec, &F)> = match self {
            Sampling::Frequency { frequency } => vec![(&FREQUENCY, frequency)],
            Sampling::Times { start, end, every } => {
                let mut fields = vec![(&START, start)];
                fields.extend(end.iter().map(|end| (&END, end)));
                fields.extend(every.iter().map(|every| (&EVERY, every)));
                fields
            }
        };
        fields
            .into_iter()
            .map(|(spec, field)| (format!("at.{}", spec.name), spec, field))
            .collect()
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Sampling<G> {
        match self {
            Sampling::Frequency { frequency } => Sampling::Frequency {
                frequency: f(&FREQUENCY, frequency),
            },
            Sampling::Times { start, end, every } => Sampling::Times {
                start: f(&START, start),
                end: end.map(|end| f(&END, end)),
                every: every.map(|every| f(&EVERY, every)),
            },
        }
    }
}

impl<F> FieldSet<F> for OutputKind<F> {
    type With<G> = OutputKind<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        match self {
            OutputKind::FieldProbe {
                position,
                band,
                conversion,
                ..
            } => {
                let mut fields = position.prefixed_fields("position.");
                if let Some(band) = band {
                    fields.extend(band.fields());
                }
                if let Some(conversion) = conversion {
                    fields.extend(conversion.fields());
                }
                fields
            }
            OutputKind::Voltage {
                position,
                end,
                band,
                conversion,
            } => {
                let mut fields = position.prefixed_fields("position.");
                fields.extend(end.prefixed_fields("end."));
                fields.extend(band.iter().flat_map(FieldSet::fields));
                fields.extend(conversion.iter().flat_map(FieldSet::fields));
                fields
            }
            OutputKind::Current {
                region,
                band,
                conversion,
            } => {
                let mut fields = region.prefixed_fields("region.");
                fields.extend(band.iter().flat_map(FieldSet::fields));
                fields.extend(conversion.iter().flat_map(FieldSet::fields));
                fields
            }
            OutputKind::FieldMonitor { at, region, .. } => {
                let mut fields = at.fields();
                if let Some(region) = region {
                    fields.extend(region.prefixed_fields("region."));
                }
                fields
            }
            OutputKind::SParameters { conversion, .. } => conversion
                .as_ref()
                .map(FieldSet::fields)
                .unwrap_or_default(),
            OutputKind::EnergyBalance {} => Vec::new(),
            OutputKind::PortSignals { band, .. } => {
                band.as_ref().map(FieldSet::fields).unwrap_or_default()
            }
            OutputKind::FarField {
                frequency,
                region,
                step,
            } => {
                let mut fields = vec![(
                    FAR_FIELD_FREQUENCY.name.to_owned(),
                    &FAR_FIELD_FREQUENCY,
                    frequency,
                )];
                if let Some(region) = region {
                    fields.extend(region.prefixed_fields("region."));
                }
                fields.extend(
                    step.iter()
                        .map(|step| (PATTERN_STEP.name.to_owned(), &PATTERN_STEP, step)),
                );
                fields
            }
        }
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> OutputKind<G> {
        match self {
            OutputKind::FieldProbe {
                field,
                component,
                position,
                band,
                conversion,
            } => OutputKind::FieldProbe {
                field,
                component,
                position: position.map(f),
                band: band.map(|band| band.map(f)),
                conversion: conversion.map(|conversion| conversion.map(f)),
            },
            OutputKind::Voltage {
                position,
                end,
                band,
                conversion,
            } => OutputKind::Voltage {
                position: position.map(f),
                end: end.map(f),
                band: band.map(|band| band.map(f)),
                conversion: conversion.map(|conversion| conversion.map(f)),
            },
            OutputKind::Current {
                region,
                band,
                conversion,
            } => OutputKind::Current {
                region: region.map(f),
                band: band.map(|band| band.map(f)),
                conversion: conversion.map(|conversion| conversion.map(f)),
            },
            OutputKind::FieldMonitor {
                field,
                at,
                region,
                precision,
            } => OutputKind::FieldMonitor {
                field,
                at: at.map(f),
                region: region.map(|region| region.map(f)),
                precision,
            },
            OutputKind::SParameters { ports, conversion } => OutputKind::SParameters {
                ports,
                conversion: conversion.map(|conversion| conversion.map(f)),
            },
            OutputKind::EnergyBalance {} => OutputKind::EnergyBalance {},
            OutputKind::PortSignals { ports, band } => OutputKind::PortSignals {
                ports,
                band: band.map(|band| band.map(f)),
            },
            OutputKind::FarField {
                frequency,
                region,
                step,
            } => OutputKind::FarField {
                frequency: f(&FAR_FIELD_FREQUENCY, frequency),
                region: region.map(|region| region.map(f)),
                step: step.map(|step| f(&PATTERN_STEP, step)),
            },
        }
    }
}

impl<F> OutputKind<F> {
    /// Every point and box it gives, with the axes each has once placed.
    pub fn spots(&mut self, dimension: Dimension) -> Vec<Spot<'_, F>> {
        let all = dimension.axes().to_vec();
        let point = |path: &str, point| Spot::Point {
            path: path.into(),
            point,
            axes: all.clone(),
        };
        let region = |region| Spot::Region {
            path: "region".into(),
            region,
            axes: all.clone(),
        };
        match self {
            OutputKind::FieldProbe { position, .. } => vec![point("position", position)],
            OutputKind::Voltage { position, end, .. } => {
                vec![point("position", position), point("end", end)]
            }
            OutputKind::Current { region: r, .. } => vec![region(r)],
            OutputKind::FieldMonitor { region: r, .. } | OutputKind::FarField { region: r, .. } => {
                r.as_mut().map(region).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    /// A voltage's two ends, which may span a gap.
    pub fn ends_mut(&mut self) -> Option<(&mut Point<F>, Option<&mut Point<F>>)> {
        match self {
            OutputKind::Voltage { position, end, .. } => Some((position, Some(end))),
            _ => None,
        }
    }

    /// Its band and conversion, if it has them.
    pub fn spectral(&self) -> (Option<&Band<F>>, Option<&Conversion<F>>) {
        match self {
            OutputKind::FieldProbe {
                band, conversion, ..
            }
            | OutputKind::Voltage {
                band, conversion, ..
            }
            | OutputKind::Current {
                band, conversion, ..
            } => (band.as_ref(), conversion.as_ref()),
            OutputKind::SParameters { conversion, .. } => (None, conversion.as_ref()),
            OutputKind::PortSignals { band, .. } => (band.as_ref(), None),
            OutputKind::FieldMonitor { .. }
            | OutputKind::EnergyBalance {}
            | OutputKind::FarField { .. } => (None, None),
        }
    }

    /// Checks that positions give exactly the axes of `dimension`.
    pub fn check_axes(&self, dimension: Dimension) -> Result<(), ProjectError> {
        match self {
            OutputKind::FieldProbe { position, .. } => position
                .check_axes(dimension, "position")
                .map_err(ProjectError::DimensionMismatch),
            OutputKind::Voltage { position, end, .. } => position
                .check_axes(dimension, "position")
                .and_then(|()| end.check_axes(dimension, "end"))
                .map_err(ProjectError::DimensionMismatch),
            OutputKind::Current { region, .. } => region
                .check_axes(dimension, "region")
                .map_err(ProjectError::DimensionMismatch),
            OutputKind::FieldMonitor {
                region: Some(region),
                ..
            }
            | OutputKind::FarField {
                region: Some(region),
                ..
            } => region
                .check_axes(dimension, "region")
                .map_err(ProjectError::DimensionMismatch),
            OutputKind::FieldMonitor { .. }
            | OutputKind::SParameters { .. }
            | OutputKind::EnergyBalance {}
            | OutputKind::PortSignals { .. }
            | OutputKind::FarField { .. } => Ok(()),
        }
    }

    /// The excitations this output refers to.
    pub fn excitations(&self) -> &[ExcitationId] {
        match self {
            OutputKind::SParameters {
                ports: Some(ports), ..
            }
            | OutputKind::PortSignals {
                ports: Some(ports), ..
            } => ports,
            _ => &[],
        }
    }
}

/// A new output.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputInput {
    pub name: String,
    pub kind: OutputKind<String>,
    #[serde(flatten)]
    pub placing: Placing,
}

/// Changes to an output; absent fields are kept.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OutputPatch {
    pub name: Option<String>,
    pub kind: Option<OutputKind<String>>,
    #[serde(flatten)]
    pub placing: PlacingPatch,
}

/// An output as clients see it, with its fields in project units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputInfo {
    pub id: OutputId,
    pub name: String,
    pub kind: OutputKind<ExprInfo>,
    #[serde(flatten)]
    pub placing: Placing,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Output {
    name: String,
    kind: OutputKind<ExprField>,
    #[serde(flatten)]
    placing: Placing,
}

impl Entity for Output {
    const KIND: &'static str = "output";

    fn name(&self) -> &str {
        &self.name
    }
}

impl Output {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn kind(&self) -> &OutputKind<ExprField> {
        &self.kind
    }

    pub fn placing(&self) -> &Placing {
        &self.placing
    }

    pub(crate) fn placing_mut(&mut self) -> &mut Placing {
        &mut self.placing
    }

    fn info(&self, id: OutputId, engine: &Engine) -> OutputInfo {
        OutputInfo {
            id,
            name: self.name.clone(),
            kind: field_infos(&self.kind, engine),
            placing: self.placing.clone(),
        }
    }
}

/// The project's outputs. Excitation references are checked by the project.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Outputs {
    pub(crate) items: Collection<OutputId, Output>,
}

#[cfg(feature = "openapi")]
crate::data::collection::collection_schema!(Outputs, Output);

impl Outputs {
    pub fn get(&self, id: OutputId) -> Option<&Output> {
        self.items.get(id)
    }

    /// Every output, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (OutputId, &Output)> {
        self.items.iter()
    }

    pub fn infos(&self, engine: &Engine) -> Vec<OutputInfo> {
        self.iter()
            .map(|(id, output)| output.info(id, engine))
            .collect()
    }

    pub fn info(&self, id: OutputId, engine: &Engine) -> Option<OutputInfo> {
        Some(self.get(id)?.info(id, engine))
    }

    /// Names of the outputs that list `excitation`, in id order.
    pub fn using_excitation(&self, excitation: ExcitationId) -> Vec<String> {
        self.iter()
            .filter(|(_, output)| output.kind.excitations().contains(&excitation))
            .map(|(_, output)| output.name.clone())
            .collect()
    }

    pub fn create(
        &mut self,
        input: OutputInput,
        dimension: Dimension,
        engine: &mut Engine,
    ) -> Result<(OutputId, ChangeSet), ProjectError> {
        let name = self.items.check_name(&input.name, None)?;
        input.kind.check_axes(dimension)?;
        let (kind, changes) = create_fields(input.kind, engine)?;
        let id = self.items.push(Output {
            name,
            kind,
            placing: input.placing,
        });
        Ok((id, changes))
    }

    /// Applies a patch, all of it or nothing.
    pub fn update(
        &mut self,
        id: OutputId,
        patch: OutputPatch,
        dimension: Dimension,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        if !self.items.contains(id) {
            return Err(ProjectError::OutputNotFound(id));
        }
        let name = patch
            .name
            .map(|name| self.items.check_name(&name, Some(id)))
            .transpose()?;
        if let Some(kind) = &patch.kind {
            kind.check_axes(dimension)?;
            check_fields(kind)?;
        }

        let output = self.items.get_mut(id).expect("checked");
        if let Some(name) = name {
            output.name = name;
        }
        output.placing = patch.placing.applied(&output.placing);
        Ok(match patch.kind {
            Some(kind) => replace_fields(&mut output.kind, kind, engine)?,
            None => ChangeSet::default(),
        })
    }

    pub fn delete(&mut self, id: OutputId, engine: &mut Engine) -> Result<ChangeSet, ProjectError> {
        let output = self
            .items
            .remove(id)
            .ok_or(ProjectError::OutputNotFound(id))?;
        Ok(delete_fields(&output.kind, engine))
    }

    pub(crate) fn expression_ids(&self) -> impl Iterator<Item = ExpressionId> + '_ {
        self.iter().flat_map(|(_, output)| field_ids(&output.kind))
    }

    /// Each expression with the output that owns it: `output 'name'`.
    pub(crate) fn expression_owners(&self) -> impl Iterator<Item = (ExpressionId, String)> + '_ {
        self.iter().flat_map(|(_, output)| {
            let owner = format!("output '{}'", output.name);
            field_ids(&output.kind)
                .into_iter()
                .map(move |id| (id, owner.clone()))
        })
    }

    /// Every field with its spec.
    pub(crate) fn field_specs(&self) -> impl Iterator<Item = (ExprField, &'static FieldSpec)> + '_ {
        self.iter()
            .flat_map(|(_, output)| field_specs(&output.kind))
    }

    /// Checks loaded outputs: valid unique names and positions in the axes
    /// of `dimension`. Excitation references are checked by the project.
    pub(crate) fn validate(&self, dimension: Dimension) -> Result<(), String> {
        self.items.validate_names()?;
        for (_, output) in self.iter() {
            output
                .kind
                .check_axes(dimension)
                .map_err(|error| format!("output '{}': {error}", output.name))?;
        }
        Ok(())
    }
}

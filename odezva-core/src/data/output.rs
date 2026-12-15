//! Outputs: the physical results a solver should produce.
//!
//! A probe records a field at one point; a monitor records a field over the
//! domain, or a region of it, at a frequency or at sampled times; S-parameters come from
//! the project's ports. Each solver produces what it supports (see the
//! capability checks of simulation setups).

use crate::{
    data::{
        collection::{Collection, Entity, entity_id},
        domain::Dimension,
        excitation::ExcitationId,
        field::{
            ExprField, ExprInfo, FieldSet, FieldSpec, Quantity, check_fields, create_fields,
            delete_fields, field_ids, field_infos, replace_fields,
        },
        geometry::{Point, Region},
        project::ProjectError,
    },
    expressions::{
        ExpressionId,
        engine::{ChangeSet, Engine},
    },
};
use serde::{Deserialize, Serialize};

entity_id!(OutputId);

/// `None`, without the `Default` bound `#[serde(default)]` puts on `F`.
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
}

impl MonitorField {
    /// The SI unit of the recorded quantity.
    pub fn unit(self) -> &'static str {
        match self {
            MonitorField::E => "V/m",
            MonitorField::H => "A/m",
            MonitorField::PowerFlow => "W/m^2",
            MonitorField::CurrentDensity => "A/m^2",
        }
    }
}

/// When a monitor records.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Sampling<F> {
    /// The field's phasor at one frequency.
    Frequency { frequency: F },
    /// Snapshots at `start`, `start + step`, … up to `end`, or until the
    /// run stops when `end` is absent or `null`.
    Times {
        start: F,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        end: Option<F>,
        step: F,
    },
}

/// What an output records. `F` is the field type: sources in requests,
/// fields in saved projects, values in the model.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OutputKind<F> {
    /// One field component at one point; `position` is z in 1D.
    FieldProbe {
        field: ProbeField,
        component: Component,
        position: Point<F>,
    },
    /// A field over `region` of the domain; absent or `null`, all of it.
    FieldMonitor {
        field: MonitorField,
        at: Sampling<F>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        region: Option<Region<F>>,
    },
    /// S-parameters between ports; `ports` absent or `null` means every
    /// port.
    SParameters {
        #[serde(default)]
        ports: Option<Vec<ExcitationId>>,
    },
    /// Where each run's power goes: to the ports, out through open faces
    /// and into lossy materials.
    EnergyBalance {},
}

pub static FREQUENCY: FieldSpec = FieldSpec::constant("frequency", Quantity::Frequency).positive();
pub static START: FieldSpec = FieldSpec::constant("start", Quantity::Time).non_negative();
pub static END: FieldSpec = FieldSpec::constant("end", Quantity::Time).non_negative();
pub static STEP: FieldSpec = FieldSpec::constant("step", Quantity::Time).positive();

impl<F> FieldSet<F> for Sampling<F> {
    type With<G> = Sampling<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        let fields: Vec<(&'static FieldSpec, &F)> = match self {
            Sampling::Frequency { frequency } => vec![(&FREQUENCY, frequency)],
            Sampling::Times { start, end, step } => {
                let mut fields = vec![(&START, start)];
                fields.extend(end.iter().map(|end| (&END, end)));
                fields.push((&STEP, step));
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
            Sampling::Times { start, end, step } => Sampling::Times {
                start: f(&START, start),
                end: end.map(|end| f(&END, end)),
                step: f(&STEP, step),
            },
        }
    }
}

impl<F> FieldSet<F> for OutputKind<F> {
    type With<G> = OutputKind<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        match self {
            OutputKind::FieldProbe { position, .. } => position.prefixed_fields("position."),
            OutputKind::FieldMonitor { at, region, .. } => {
                let mut fields = at.fields();
                if let Some(region) = region {
                    fields.extend(region.prefixed_fields("region."));
                }
                fields
            }
            OutputKind::SParameters { .. } | OutputKind::EnergyBalance {} => Vec::new(),
        }
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> OutputKind<G> {
        match self {
            OutputKind::FieldProbe {
                field,
                component,
                position,
            } => OutputKind::FieldProbe {
                field,
                component,
                position: position.map(f),
            },
            OutputKind::FieldMonitor { field, at, region } => OutputKind::FieldMonitor {
                field,
                at: at.map(f),
                region: region.map(|region| region.map(f)),
            },
            OutputKind::SParameters { ports } => OutputKind::SParameters { ports },
            OutputKind::EnergyBalance {} => OutputKind::EnergyBalance {},
        }
    }
}

impl<F> OutputKind<F> {
    /// Checks that positions give exactly the axes of `dimension`.
    pub fn check_axes(&self, dimension: Dimension) -> Result<(), ProjectError> {
        match self {
            OutputKind::FieldProbe { position, .. } => position
                .check_axes(dimension, "position")
                .map_err(ProjectError::DimensionMismatch),
            OutputKind::FieldMonitor {
                region: Some(region),
                ..
            } => region
                .check_axes(dimension, "region")
                .map_err(ProjectError::DimensionMismatch),
            OutputKind::FieldMonitor { .. }
            | OutputKind::SParameters { .. }
            | OutputKind::EnergyBalance {} => Ok(()),
        }
    }

    /// The excitations this output refers to.
    pub fn excitations(&self) -> &[ExcitationId] {
        match self {
            OutputKind::SParameters { ports: Some(ports) } => ports,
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
}

/// Changes to an output; absent fields are kept.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OutputPatch {
    pub name: Option<String>,
    pub kind: Option<OutputKind<String>>,
}

/// An output as clients see it, with its fields in project units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputInfo {
    pub id: OutputId,
    pub name: String,
    pub kind: OutputKind<ExprInfo>,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Output {
    name: String,
    kind: OutputKind<ExprField>,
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

    fn info(&self, id: OutputId, engine: &Engine) -> OutputInfo {
        OutputInfo {
            id,
            name: self.name.clone(),
            kind: field_infos(&self.kind, engine),
        }
    }
}

/// The project's outputs. Excitation references are checked by the project.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Outputs {
    items: Collection<OutputId, Output>,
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
        let id = self.items.push(Output { name, kind });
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

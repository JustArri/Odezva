//! Excitations: where and how a signal drives the fields.
//!
//! An excitation refers to a signal and says how it enters the domain: as a
//! plane wave or through a port. In 1D a port sits on the z-min or z-max face
//! and carries the single TEM mode. Ports define S-parameters.

use crate::{
    data::{
        collection::{Collection, Entity, entity_id},
        domain::Face,
        field::{
            ExprField, ExprInfo, FieldSet, FieldSpec, Quantity, check_fields, create_fields,
            delete_fields, field_ids, field_infos, replace_fields,
        },
        project::ProjectError,
        signal::SignalId,
    },
    expressions::{
        ExpressionId,
        engine::{ChangeSet, Engine},
    },
};
use serde::{Deserialize, Serialize};

entity_id!(ExcitationId);

/// Direction a 1D plane wave travels in.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    PlusZ,
    MinusZ,
}

/// Direction of the electric field of a 1D plane wave or port mode.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Polarization {
    #[default]
    X,
    Y,
}

/// How an excitation drives the fields. `F` is the field type: sources in
/// requests, fields in saved projects, values in the model.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ExcitationKind<F> {
    /// A plane wave entering the domain; `amplitude` is its peak electric
    /// field in V/m.
    PlaneWave {
        direction: Direction,
        polarization: Polarization,
        amplitude: F,
    },
    /// A port on a domain face, driving its TEM mode of `polarization`
    /// (x when absent) with the signal. A port receives only waves of its
    /// own polarization, so two ports on one face with different
    /// polarizations make a dual-polarized port. S-parameters are referred
    /// to `reference_impedance` (Ω); absent means the port's own line
    /// impedance, which in 1D is the wave impedance of the medium at the
    /// face.
    Port {
        face: Face,
        #[serde(default)]
        polarization: Polarization,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        reference_impedance: Option<F>,
    },
}

/// `None`, without the `Default` bound `#[serde(default)]` puts on `F`.
fn none<T>() -> Option<T> {
    None
}

pub static AMPLITUDE: FieldSpec = FieldSpec::constant("amplitude", Quantity::ElectricField);
pub static REFERENCE_IMPEDANCE: FieldSpec =
    FieldSpec::constant("reference_impedance", Quantity::Impedance).positive();

impl<F> FieldSet<F> for ExcitationKind<F> {
    type With<G> = ExcitationKind<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        match self {
            ExcitationKind::PlaneWave { amplitude, .. } => {
                vec![("amplitude".to_owned(), &AMPLITUDE, amplitude)]
            }
            ExcitationKind::Port {
                reference_impedance,
                ..
            } => reference_impedance
                .iter()
                .map(|value| {
                    (
                        "reference_impedance".to_owned(),
                        &REFERENCE_IMPEDANCE,
                        value,
                    )
                })
                .collect(),
        }
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> ExcitationKind<G> {
        match self {
            ExcitationKind::PlaneWave {
                direction,
                polarization,
                amplitude,
            } => ExcitationKind::PlaneWave {
                direction,
                polarization,
                amplitude: f(&AMPLITUDE, amplitude),
            },
            ExcitationKind::Port {
                face,
                polarization,
                reference_impedance,
            } => ExcitationKind::Port {
                face,
                polarization,
                reference_impedance: reference_impedance
                    .map(|value| f(&REFERENCE_IMPEDANCE, value)),
            },
        }
    }
}

impl ExcitationKind<String> {
    /// An x-polarized port on `face`, referred to its own line impedance.
    pub fn port(face: Face) -> Self {
        ExcitationKind::Port {
            face,
            polarization: Polarization::X,
            reference_impedance: None,
        }
    }
}

/// A new excitation.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExcitationInput {
    pub name: String,
    /// Defaults to the built-in Gaussian signal.
    #[serde(default)]
    pub signal: Option<SignalId>,
    pub kind: ExcitationKind<String>,
}

/// Changes to an excitation; absent fields are kept.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ExcitationPatch {
    pub name: Option<String>,
    pub signal: Option<SignalId>,
    pub kind: Option<ExcitationKind<String>>,
}

/// An excitation as clients see it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExcitationInfo {
    pub id: ExcitationId,
    pub name: String,
    pub signal: SignalId,
    pub kind: ExcitationKind<ExprInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Excitation {
    name: String,
    signal: SignalId,
    kind: ExcitationKind<ExprField>,
}

impl Entity for Excitation {
    const KIND: &'static str = "excitation";

    fn name(&self) -> &str {
        &self.name
    }
}

impl Excitation {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn signal(&self) -> SignalId {
        self.signal
    }

    pub fn kind(&self) -> &ExcitationKind<ExprField> {
        &self.kind
    }

    fn info(&self, id: ExcitationId, engine: &Engine) -> ExcitationInfo {
        ExcitationInfo {
            id,
            name: self.name.clone(),
            signal: self.signal,
            kind: field_infos(&self.kind, engine),
        }
    }
}

/// The project's excitations. Signal references are checked by the project.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Excitations {
    items: Collection<ExcitationId, Excitation>,
}

impl Excitations {
    pub fn get(&self, id: ExcitationId) -> Option<&Excitation> {
        self.items.get(id)
    }

    /// Every excitation, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (ExcitationId, &Excitation)> {
        self.items.iter()
    }

    pub fn infos(&self, engine: &Engine) -> Vec<ExcitationInfo> {
        self.iter()
            .map(|(id, excitation)| excitation.info(id, engine))
            .collect()
    }

    pub fn info(&self, id: ExcitationId, engine: &Engine) -> Option<ExcitationInfo> {
        Some(self.get(id)?.info(id, engine))
    }

    /// Names of the excitations driven by `signal`, in id order.
    pub fn using_signal(&self, signal: SignalId) -> Vec<String> {
        self.iter()
            .filter(|(_, excitation)| excitation.signal == signal)
            .map(|(_, excitation)| excitation.name.clone())
            .collect()
    }

    /// Creates an excitation driven by `signal`, which the caller has checked.
    pub fn create(
        &mut self,
        name: &str,
        signal: SignalId,
        kind: ExcitationKind<String>,
        engine: &mut Engine,
    ) -> Result<(ExcitationId, ChangeSet), ProjectError> {
        let name = self.items.check_name(name, None)?;
        let (kind, changes) = create_fields(kind, engine)?;
        let id = self.items.push(Excitation { name, signal, kind });
        Ok((id, changes))
    }

    /// Applies a patch, all of it or nothing. The caller checks the signal.
    pub fn update(
        &mut self,
        id: ExcitationId,
        patch: ExcitationPatch,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        if !self.items.contains(id) {
            return Err(ProjectError::ExcitationNotFound(id));
        }
        let name = patch
            .name
            .map(|name| self.items.check_name(&name, Some(id)))
            .transpose()?;
        if let Some(kind) = &patch.kind {
            check_fields(kind)?;
        }

        let excitation = self.items.get_mut(id).expect("checked");
        if let Some(name) = name {
            excitation.name = name;
        }
        if let Some(signal) = patch.signal {
            excitation.signal = signal;
        }
        Ok(match patch.kind {
            Some(kind) => replace_fields(&mut excitation.kind, kind, engine)?,
            None => ChangeSet::default(),
        })
    }

    pub fn delete(
        &mut self,
        id: ExcitationId,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        let excitation = self
            .items
            .remove(id)
            .ok_or(ProjectError::ExcitationNotFound(id))?;
        Ok(delete_fields(&excitation.kind, engine))
    }

    pub(crate) fn expression_ids(&self) -> impl Iterator<Item = ExpressionId> + '_ {
        self.iter()
            .flat_map(|(_, excitation)| field_ids(&excitation.kind))
    }

    /// Checks loaded excitations: valid unique names. Signal references are
    /// checked by the project.
    pub(crate) fn validate(&self) -> Result<(), String> {
        self.items.validate_names()
    }
}

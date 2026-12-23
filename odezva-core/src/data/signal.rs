//! Signals: the waveforms excitations refer to.
//!
//! Signals are a library, so several excitations can share one. The waveform
//! expression is the one field besides material properties that may vary: it
//! may use `$t`. Every project has a built-in Gaussian signal covering the
//! project's frequencies of interest.

use crate::{
    data::{
        collection::{Collection, Entity, entity_id},
        field::{
            ExprField, ExprInfo, FieldSet, FieldSpec, Quantity, check_fields, create_fields,
            delete_fields, field_ids, field_infos, field_specs, replace_fields,
        },
        project::ProjectError,
    },
    expressions::{
        ExpressionId,
        engine::{ChangeSet, Engine, VariableDependencies},
    },
};
use serde::{Deserialize, Serialize};

entity_id!(SignalId);

/// What a signal is. `F` is the field type: sources in requests, fields in
/// saved projects, values in the model. Signals are unit-free; excitations
/// scale them.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SignalKind<F> {
    /// A Gaussian pulse whose spectrum covers the project's frequencies of
    /// interest.
    Gaussian,
    /// A Gaussian-modulated sine with the given center frequency and
    /// bandwidth.
    ModulatedGaussian { center: F, bandwidth: F },
    /// A Gaussian pulse without a carrier, from 0 Hz to `max_frequency`.
    GaussianPulse { max_frequency: F },
    /// The second derivative of a Gaussian (the Ricker or "Mexican hat"
    /// wavelet): no DC, its spectrum peaking at `peak`.
    Ricker { peak: F },
    /// `cycles` periods of a sine at `frequency` under a Hann window.
    ToneBurst { frequency: F, cycles: F },
    /// A sine at `frequency` lasting `duration`, switched on and off over
    /// `ramp` each.
    Sine { frequency: F, ramp: F, duration: F },
    /// Any waveform: an expression of `$t`, lasting `duration`.
    Expression { waveform: F, duration: F },
}

pub static CENTER: FieldSpec = FieldSpec::constant("center", Quantity::Frequency).positive();
pub static BANDWIDTH: FieldSpec = FieldSpec::constant("bandwidth", Quantity::Frequency).positive();
pub static MAX_FREQUENCY: FieldSpec =
    FieldSpec::constant("max_frequency", Quantity::Frequency).positive();
pub static PEAK: FieldSpec = FieldSpec::constant("peak", Quantity::Frequency).positive();
pub static FREQUENCY: FieldSpec = FieldSpec::constant("frequency", Quantity::Frequency).positive();
pub static CYCLES: FieldSpec = FieldSpec::constant("cycles", Quantity::Dimensionless).positive();
pub static RAMP: FieldSpec = FieldSpec::constant("ramp", Quantity::Time).positive();
pub static WAVEFORM: FieldSpec = FieldSpec::varying(
    "waveform",
    Quantity::Dimensionless,
    VariableDependencies::TIME,
);
pub static DURATION: FieldSpec = FieldSpec::constant("duration", Quantity::Time).positive();

impl<F> FieldSet<F> for SignalKind<F> {
    type With<G> = SignalKind<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        let fields: Vec<(&'static FieldSpec, &F)> = match self {
            SignalKind::Gaussian => Vec::new(),
            SignalKind::ModulatedGaussian { center, bandwidth } => {
                vec![(&CENTER, center), (&BANDWIDTH, bandwidth)]
            }
            SignalKind::GaussianPulse { max_frequency } => vec![(&MAX_FREQUENCY, max_frequency)],
            SignalKind::Ricker { peak } => vec![(&PEAK, peak)],
            SignalKind::ToneBurst { frequency, cycles } => {
                vec![(&FREQUENCY, frequency), (&CYCLES, cycles)]
            }
            SignalKind::Sine {
                frequency,
                ramp,
                duration,
            } => vec![
                (&FREQUENCY, frequency),
                (&RAMP, ramp),
                (&DURATION, duration),
            ],
            SignalKind::Expression { waveform, duration } => {
                vec![(&WAVEFORM, waveform), (&DURATION, duration)]
            }
        };
        fields
            .into_iter()
            .map(|(spec, field)| (spec.name.to_owned(), spec, field))
            .collect()
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> SignalKind<G> {
        match self {
            SignalKind::Gaussian => SignalKind::Gaussian,
            SignalKind::ModulatedGaussian { center, bandwidth } => SignalKind::ModulatedGaussian {
                center: f(&CENTER, center),
                bandwidth: f(&BANDWIDTH, bandwidth),
            },
            SignalKind::GaussianPulse { max_frequency } => SignalKind::GaussianPulse {
                max_frequency: f(&MAX_FREQUENCY, max_frequency),
            },
            SignalKind::Ricker { peak } => SignalKind::Ricker {
                peak: f(&PEAK, peak),
            },
            SignalKind::ToneBurst { frequency, cycles } => SignalKind::ToneBurst {
                frequency: f(&FREQUENCY, frequency),
                cycles: f(&CYCLES, cycles),
            },
            SignalKind::Sine {
                frequency,
                ramp,
                duration,
            } => SignalKind::Sine {
                frequency: f(&FREQUENCY, frequency),
                ramp: f(&RAMP, ramp),
                duration: f(&DURATION, duration),
            },
            SignalKind::Expression { waveform, duration } => SignalKind::Expression {
                waveform: f(&WAVEFORM, waveform),
                duration: f(&DURATION, duration),
            },
        }
    }
}

/// A new signal.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalInput {
    pub name: String,
    pub kind: SignalKind<String>,
}

/// Changes to a signal; absent fields are kept. The built-in signal accepts
/// only `name`.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SignalPatch {
    pub name: Option<String>,
    pub kind: Option<SignalKind<String>>,
}

/// A signal as clients see it, with its fields in project units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalInfo {
    pub id: SignalId,
    pub name: String,
    /// Whether this is the project's built-in signal, which cannot be
    /// deleted or changed in kind.
    pub builtin: bool,
    pub kind: SignalKind<ExprInfo>,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Signal {
    name: String,
    builtin: bool,
    kind: SignalKind<ExprField>,
}

impl Entity for Signal {
    const KIND: &'static str = "signal";

    fn name(&self) -> &str {
        &self.name
    }
}

impl Signal {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn kind(&self) -> &SignalKind<ExprField> {
        &self.kind
    }

    fn info(&self, id: SignalId, engine: &Engine) -> SignalInfo {
        SignalInfo {
            id,
            name: self.name.clone(),
            builtin: self.builtin,
            kind: field_infos(&self.kind, engine),
        }
    }
}

/// The signal library. Ids are stable; names are unique.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Signals {
    pub(crate) items: Collection<SignalId, Signal>,
}

#[cfg(feature = "openapi")]
crate::data::collection::collection_schema!(Signals, Signal);

impl Signals {
    /// A library with the built-in Gaussian signal (id 0).
    pub fn with_builtin() -> Self {
        let mut signals = Self::default();
        signals.items.push(Signal {
            name: "Gaussian".to_owned(),
            builtin: true,
            kind: SignalKind::Gaussian,
        });
        signals
    }

    pub fn builtin(&self) -> SignalId {
        self.iter()
            .find(|(_, signal)| signal.builtin)
            .map(|(id, _)| id)
            .expect("projects have a built-in signal")
    }

    pub fn get(&self, id: SignalId) -> Option<&Signal> {
        self.items.get(id)
    }

    pub fn contains(&self, id: SignalId) -> bool {
        self.items.contains(id)
    }

    /// Every signal, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (SignalId, &Signal)> {
        self.items.iter()
    }

    pub fn infos(&self, engine: &Engine) -> Vec<SignalInfo> {
        self.iter()
            .map(|(id, signal)| signal.info(id, engine))
            .collect()
    }

    pub fn info(&self, id: SignalId, engine: &Engine) -> Option<SignalInfo> {
        Some(self.get(id)?.info(id, engine))
    }

    pub fn create(
        &mut self,
        input: SignalInput,
        engine: &mut Engine,
    ) -> Result<(SignalId, ChangeSet), ProjectError> {
        let name = self.items.check_name(&input.name, None)?;
        let (kind, changes) = create_fields(input.kind, engine)?;
        let id = self.items.push(Signal {
            name,
            builtin: false,
            kind,
        });
        Ok((id, changes))
    }

    /// Applies a patch, all of it or nothing.
    pub fn update(
        &mut self,
        id: SignalId,
        patch: SignalPatch,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        let signal = self.get(id).ok_or(ProjectError::SignalNotFound(id))?;
        if signal.builtin && patch.kind.is_some() {
            return Err(ProjectError::Builtin {
                entity: format!("signal '{}'", signal.name),
                action: "changed in kind",
            });
        }
        let name = patch
            .name
            .map(|name| self.items.check_name(&name, Some(id)))
            .transpose()?;
        if let Some(kind) = &patch.kind {
            check_fields(kind)?;
        }

        let signal = self.items.get_mut(id).expect("checked");
        if let Some(name) = name {
            signal.name = name;
        }
        Ok(match patch.kind {
            Some(kind) => replace_fields(&mut signal.kind, kind, engine)?,
            None => ChangeSet::default(),
        })
    }

    /// Deletes a signal. The caller checks that nothing uses it.
    pub fn delete(&mut self, id: SignalId, engine: &mut Engine) -> Result<ChangeSet, ProjectError> {
        let signal = self.get(id).ok_or(ProjectError::SignalNotFound(id))?;
        if signal.builtin {
            return Err(ProjectError::Builtin {
                entity: format!("signal '{}'", signal.name),
                action: "deleted",
            });
        }
        let signal = self.items.remove(id).expect("checked");
        Ok(delete_fields(&signal.kind, engine))
    }

    pub(crate) fn expression_ids(&self) -> impl Iterator<Item = ExpressionId> + '_ {
        self.iter().flat_map(|(_, signal)| field_ids(&signal.kind))
    }

    /// Each expression with the signal that owns it: `signal 'name'`.
    pub(crate) fn expression_owners(&self) -> impl Iterator<Item = (ExpressionId, String)> + '_ {
        self.iter().flat_map(|(_, signal)| {
            let owner = format!("signal '{}'", signal.name);
            field_ids(&signal.kind)
                .into_iter()
                .map(move |id| (id, owner.clone()))
        })
    }

    /// Every field with its spec.
    pub(crate) fn field_specs(&self) -> impl Iterator<Item = (ExprField, &'static FieldSpec)> + '_ {
        self.iter()
            .flat_map(|(_, signal)| field_specs(&signal.kind))
    }

    /// Checks a loaded library: valid unique names and exactly one built-in
    /// Gaussian signal.
    pub(crate) fn validate(&self) -> Result<(), String> {
        self.items.validate_names()?;
        let builtins: Vec<_> = self.iter().filter(|(_, signal)| signal.builtin).collect();
        match builtins[..] {
            [(_, signal)] if matches!(signal.kind, SignalKind::Gaussian) => Ok(()),
            [_] => Err("the built-in signal must be a Gaussian".into()),
            _ => Err(format!(
                "a project needs exactly one built-in signal, not {}",
                builtins.len()
            )),
        }
    }
}

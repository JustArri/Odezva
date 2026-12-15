//! Simulation setups: solver settings, kept apart from the project model.
//!
//! A project holds any number of setups, for example a coarse and a fine
//! run of one solver, or two solvers for comparison. A setup names its
//! solver by id and keeps that solver's settings by name. Which settings
//! exist, what they mean and what values they take is the solver's own
//! business ([`SettingSpec`](crate::data::capability::SettingSpec)): the
//! project only keeps them, as constant expressions in project units or as
//! chosen options, and the job service checks them against its solver.

use crate::{
    data::{
        collection::{Collection, Entity, entity_id},
        excitation::ExcitationId,
        field::{
            ExprField, ExprInfo, FieldSet, FieldSpec, Quantity, check_fields, create_fields,
            delete_fields, field_ids, field_infos, replace_fields,
        },
        project::ProjectError,
    },
    expressions::{
        ExpressionId,
        engine::{ChangeSet, Engine},
    },
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

entity_id!(SetupId);

/// One solver's settings. `F` is the field type: sources in requests,
/// fields in saved projects, values in the model.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SolverSetup<F> {
    /// The solver's id, such as `fdtd_1d`.
    pub solver: String,

    /// Settings by key. A setting the solver has but the setup leaves out
    /// takes the solver's default.
    #[serde(default = "BTreeMap::new")]
    pub settings: BTreeMap<String, SettingValue<F>>,

    /// The excitations the run uses; absent or `null` means all of them.
    #[serde(default)]
    pub excitations: Option<Vec<ExcitationId>>,

    /// The solver's diagnostics to produce, by id; none when absent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<String>,
}

/// A setting's value: a constant expression in project units, or one of
/// the setting's options.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SettingValue<F> {
    Choice { choice: String },
    Expression(F),
}

/// Every numeric setting. The project does not know a setting's quantity,
/// so values stay in project units; the job service converts them with the
/// quantity its solver declares.
pub static SETTING: FieldSpec = FieldSpec::constant("setting", Quantity::Dimensionless);

impl<F> FieldSet<F> for SolverSetup<F> {
    type With<G> = SolverSetup<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        self.settings
            .iter()
            .filter_map(|(key, value)| match value {
                SettingValue::Expression(field) => {
                    Some((format!("settings.{key}"), &SETTING, field))
                }
                SettingValue::Choice { .. } => None,
            })
            .collect()
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> SolverSetup<G> {
        SolverSetup {
            solver: self.solver,
            settings: self
                .settings
                .into_iter()
                .map(|(key, value)| {
                    let value = match value {
                        SettingValue::Expression(field) => {
                            SettingValue::Expression(f(&SETTING, field))
                        }
                        SettingValue::Choice { choice } => SettingValue::Choice { choice },
                    };
                    (key, value)
                })
                .collect(),
            excitations: self.excitations,
            diagnostics: self.diagnostics,
        }
    }
}

impl<F> SolverSetup<F> {
    /// The excitations the setup lists, or `None` for all of them.
    pub fn excitations(&self) -> Option<&[ExcitationId]> {
        self.excitations.as_deref()
    }

    pub(crate) fn excitations_mut(&mut self) -> &mut Option<Vec<ExcitationId>> {
        &mut self.excitations
    }

    /// Checks what a project can check without knowing the solver: a solver
    /// id, setting keys and diagnostic ids that are identifiers.
    pub fn check_names(&self) -> Result<(), ProjectError> {
        if !is_key(&self.solver) {
            return Err(ProjectError::InvalidSetup(format!(
                "'{}' is not a solver id: use lowercase letters, digits and underscores",
                self.solver
            )));
        }
        if let Some(key) = self.settings.keys().find(|key| !is_key(key)) {
            return Err(ProjectError::InvalidSetup(format!(
                "'{key}' is not a setting key: use lowercase letters, digits and underscores"
            )));
        }
        match self.diagnostics.iter().find(|id| !is_key(id)) {
            Some(id) => Err(ProjectError::InvalidSetup(format!(
                "'{id}' is not a diagnostic id: use lowercase letters, digits and underscores"
            ))),
            None => Ok(()),
        }
    }
}

impl SolverSetup<String> {
    /// A setup for `solver` with every setting at its default and all
    /// excitations.
    pub fn new(solver: &str) -> Self {
        Self {
            solver: solver.to_owned(),
            settings: BTreeMap::new(),
            excitations: None,
            diagnostics: Vec::new(),
        }
    }

    /// The same setup also asking for the diagnostic `id`.
    pub fn with_diagnostic(mut self, id: &str) -> Self {
        self.diagnostics.push(id.to_owned());
        self
    }

    /// The same setup with the expression `source` for setting `key`.
    pub fn with(mut self, key: &str, source: &str) -> Self {
        self.settings
            .insert(key.to_owned(), SettingValue::Expression(source.to_owned()));
        self
    }

    /// The same setup with option `choice` for setting `key`.
    pub fn with_choice(mut self, key: &str, choice: &str) -> Self {
        self.settings.insert(
            key.to_owned(),
            SettingValue::Choice {
                choice: choice.to_owned(),
            },
        );
        self
    }
}

fn is_key(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|first| first.is_ascii_lowercase())
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// A new setup.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetupInput {
    pub name: String,
    pub setup: SolverSetup<String>,
}

/// Changes to a setup; absent fields are kept.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SetupPatch {
    pub name: Option<String>,
    pub setup: Option<SolverSetup<String>>,
}

/// A setup as clients see it, with its fields in project units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetupInfo {
    pub id: SetupId,
    pub name: String,
    pub setup: SolverSetup<ExprInfo>,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Setup {
    name: String,
    setup: SolverSetup<ExprField>,
}

impl Entity for Setup {
    const KIND: &'static str = "setup";

    fn name(&self) -> &str {
        &self.name
    }
}

impl Setup {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn setup(&self) -> &SolverSetup<ExprField> {
        &self.setup
    }

    fn info(&self, id: SetupId, engine: &Engine) -> SetupInfo {
        SetupInfo {
            id,
            name: self.name.clone(),
            setup: field_infos(&self.setup, engine),
        }
    }
}

/// The project's setups. Excitation references are checked by the project.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Setups {
    items: Collection<SetupId, Setup>,
}

#[cfg(feature = "openapi")]
crate::data::collection::collection_schema!(Setups, Setup);

impl Setups {
    pub fn get(&self, id: SetupId) -> Option<&Setup> {
        self.items.get(id)
    }

    /// Every setup, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (SetupId, &Setup)> {
        self.items.iter()
    }

    pub fn infos(&self, engine: &Engine) -> Vec<SetupInfo> {
        self.iter()
            .map(|(id, setup)| setup.info(id, engine))
            .collect()
    }

    pub fn info(&self, id: SetupId, engine: &Engine) -> Option<SetupInfo> {
        Some(self.get(id)?.info(id, engine))
    }

    /// Names of the setups that list `excitation`, in id order.
    pub fn using_excitation(&self, excitation: ExcitationId) -> Vec<String> {
        self.iter()
            .filter(|(_, setup)| {
                setup
                    .setup
                    .excitations()
                    .is_some_and(|list| list.contains(&excitation))
            })
            .map(|(_, setup)| setup.name.clone())
            .collect()
    }

    pub fn create(
        &mut self,
        input: SetupInput,
        engine: &mut Engine,
    ) -> Result<(SetupId, ChangeSet), ProjectError> {
        let name = self.items.check_name(&input.name, None)?;
        input.setup.check_names()?;
        let (setup, changes) = create_fields(input.setup, engine)?;
        let id = self.items.push(Setup { name, setup });
        Ok((id, changes))
    }

    /// Applies a patch, all of it or nothing.
    pub fn update(
        &mut self,
        id: SetupId,
        patch: SetupPatch,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        if !self.items.contains(id) {
            return Err(ProjectError::SetupNotFound(id));
        }
        let name = patch
            .name
            .map(|name| self.items.check_name(&name, Some(id)))
            .transpose()?;
        if let Some(setup) = &patch.setup {
            setup.check_names()?;
            check_fields(setup)?;
        }

        let entity = self.items.get_mut(id).expect("checked");
        if let Some(name) = name {
            entity.name = name;
        }
        Ok(match patch.setup {
            Some(setup) => replace_fields(&mut entity.setup, setup, engine)?,
            None => ChangeSet::default(),
        })
    }

    pub fn delete(&mut self, id: SetupId, engine: &mut Engine) -> Result<ChangeSet, ProjectError> {
        let setup = self
            .items
            .remove(id)
            .ok_or(ProjectError::SetupNotFound(id))?;
        Ok(delete_fields(&setup.setup, engine))
    }

    pub(crate) fn expression_ids(&self) -> impl Iterator<Item = ExpressionId> + '_ {
        self.iter().flat_map(|(_, setup)| field_ids(&setup.setup))
    }

    /// Checks loaded setups: valid unique names. Excitation references are
    /// checked by the project.
    pub(crate) fn validate(&self) -> Result<(), String> {
        self.items.validate_names()?;
        for (_, setup) in self.iter() {
            setup
                .setup
                .check_names()
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

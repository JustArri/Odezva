//! Simulation setups: solver settings, kept apart from the project model.
//!
//! A project holds any number of setups, for example a coarse and a fine
//! time-domain run, or time and frequency domain for comparison. Each setup
//! names one solver kind; the model checks it against that solver's
//! [`Capabilities`](crate::data::capability::Capabilities).

use crate::{
    data::{
        capability::SolverKind,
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

entity_id!(SetupId);

/// How finely to mesh the domain.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mesh<F> {
    /// Cells per shortest wavelength in the frequency range, in each
    /// material.
    pub cells_per_wavelength: F,
    /// No cell is smaller than this length.
    pub min_cell_size: F,
}

/// When a time-domain run stops.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StopCriterion<F> {
    /// When the energy in the domain has decayed by `level_db` (negative)
    /// from its peak.
    EnergyDecay { level_db: F },
    /// After a fixed simulated time.
    Duration { time: F },
}

/// One solver's settings. `F` is the field type: sources in requests,
/// fields in saved projects, values in the model. `excitations` lists the
/// excitations the run uses; absent or `null` means all of them.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "solver", rename_all = "snake_case")]
pub enum SolverSetup<F> {
    TimeDomain {
        mesh: Mesh<F>,
        stop: StopCriterion<F>,
        #[serde(default)]
        excitations: Option<Vec<ExcitationId>>,
    },
    /// Solves at `points` frequencies spread evenly over the project
    /// frequency range.
    FrequencyDomain {
        mesh: Mesh<F>,
        points: F,
        #[serde(default)]
        excitations: Option<Vec<ExcitationId>>,
    },
}

pub static CELLS_PER_WAVELENGTH: FieldSpec =
    FieldSpec::constant("cells_per_wavelength", Quantity::Dimensionless).positive();
pub static MIN_CELL_SIZE: FieldSpec =
    FieldSpec::constant("min_cell_size", Quantity::Length).positive();
pub static LEVEL_DB: FieldSpec =
    FieldSpec::constant("level_db", Quantity::Dimensionless).negative();
pub static TIME: FieldSpec = FieldSpec::constant("time", Quantity::Time).positive();
pub static POINTS: FieldSpec = FieldSpec::constant("points", Quantity::Dimensionless).count();

impl<F> Mesh<F> {
    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        vec![
            (
                "mesh.cells_per_wavelength".to_owned(),
                &CELLS_PER_WAVELENGTH,
                &self.cells_per_wavelength,
            ),
            (
                "mesh.min_cell_size".to_owned(),
                &MIN_CELL_SIZE,
                &self.min_cell_size,
            ),
        ]
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Mesh<G> {
        Mesh {
            cells_per_wavelength: f(&CELLS_PER_WAVELENGTH, self.cells_per_wavelength),
            min_cell_size: f(&MIN_CELL_SIZE, self.min_cell_size),
        }
    }
}

impl<F> FieldSet<F> for SolverSetup<F> {
    type With<G> = SolverSetup<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        match self {
            SolverSetup::TimeDomain { mesh, stop, .. } => {
                let mut fields = mesh.fields();
                fields.push(match stop {
                    StopCriterion::EnergyDecay { level_db } => {
                        ("stop.level_db".to_owned(), &LEVEL_DB, level_db)
                    }
                    StopCriterion::Duration { time } => ("stop.time".to_owned(), &TIME, time),
                });
                fields
            }
            SolverSetup::FrequencyDomain { mesh, points, .. } => {
                let mut fields = mesh.fields();
                fields.push(("points".to_owned(), &POINTS, points));
                fields
            }
        }
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> SolverSetup<G> {
        match self {
            SolverSetup::TimeDomain {
                mesh,
                stop,
                excitations,
            } => SolverSetup::TimeDomain {
                mesh: mesh.map(f),
                stop: match stop {
                    StopCriterion::EnergyDecay { level_db } => StopCriterion::EnergyDecay {
                        level_db: f(&LEVEL_DB, level_db),
                    },
                    StopCriterion::Duration { time } => StopCriterion::Duration {
                        time: f(&TIME, time),
                    },
                },
                excitations,
            },
            SolverSetup::FrequencyDomain {
                mesh,
                points,
                excitations,
            } => SolverSetup::FrequencyDomain {
                mesh: mesh.map(f),
                points: f(&POINTS, points),
                excitations,
            },
        }
    }
}

impl<F> SolverSetup<F> {
    pub fn kind(&self) -> SolverKind {
        match self {
            SolverSetup::TimeDomain { .. } => SolverKind::TimeDomain,
            SolverSetup::FrequencyDomain { .. } => SolverKind::FrequencyDomain,
        }
    }

    /// The excitations the setup lists, or `None` for all of them.
    pub fn excitations(&self) -> Option<&[ExcitationId]> {
        match self {
            SolverSetup::TimeDomain { excitations, .. }
            | SolverSetup::FrequencyDomain { excitations, .. } => excitations.as_deref(),
        }
    }

    pub(crate) fn excitations_mut(&mut self) -> &mut Option<Vec<ExcitationId>> {
        match self {
            SolverSetup::TimeDomain { excitations, .. }
            | SolverSetup::FrequencyDomain { excitations, .. } => excitations,
        }
    }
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
        self.items.validate_names()
    }
}

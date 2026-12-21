//! Optimizations: parameter values sought by running a setup at points an
//! algorithm or a client chooses, each scored by goals. See
//! `book/src/design/optimization.md`.

use super::{
    collection::{Collection, Entity, entity_id},
    project::ProjectError,
    setup::SetupId,
};
use crate::jobs::{goals::Goal, optimize::Algorithm};
use serde::{Deserialize, Serialize};

entity_id!(OptimizationId);

/// The most points an optimization may run.
pub const MAX_BUDGET: usize = 100_000;

/// Points sought for a setup, within parameters' bounds, scored by goals.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Optimization {
    pub name: String,
    /// The setup each point runs.
    pub setup: SetupId,
    /// The parameters it varies, each once; with masks, perhaps none.
    #[serde(default)]
    pub parameters: Vec<OptimizedParameter>,
    /// The masks it varies, each once: every free cell, from the mask's
    /// value in the project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub masks: Vec<OptimizedMask>,
    /// What scores a point; frequencies in the project's unit. With none,
    /// the client tells each point's cost.
    #[serde(default)]
    pub goals: Vec<Goal>,
    #[serde(default)]
    pub algorithm: Algorithm,
    #[serde(default)]
    pub drive: Drive,
    /// Points the algorithm runs at once: CMA-ES's population, by default
    /// 4 + 3 ln n. Nelder–Mead runs one at a time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch: Option<usize>,
    /// The most points it runs.
    #[serde(default = "default_budget")]
    pub budget: usize,
    /// The size, as a fraction of the bounds, below which the algorithm
    /// has converged and stops.
    #[serde(default = "default_tolerance")]
    pub tolerance: f64,
    /// A setup that reruns the best points, whose results correct the
    /// others' and alone choose the best.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify: Option<Verify>,
    /// Meshes every point through the start point's mesh lines, adding
    /// only those what it moves needs, so points differ by geometry rather
    /// than by mesh; for solvers that can (`fixed_mesh`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fixed_mesh: bool,
}

/// How an optimization verifies its best points on a setup it trusts
/// more, such as a finer mesh.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Verify {
    pub setup: SetupId,
    /// The best points of each batch it reruns, if they beat the best
    /// verified.
    #[serde(default = "default_verify_count")]
    pub count: usize,
}

/// The most points of a batch an optimization verifies.
pub const MAX_VERIFY_COUNT: usize = 100;

fn default_verify_count() -> usize {
    1
}

fn default_budget() -> usize {
    100
}

fn default_tolerance() -> f64 {
    1e-3
}

/// A parameter an optimization varies, as a number between bounds.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptimizedParameter {
    /// The parameter's name.
    pub parameter: String,
    pub min: f64,
    pub max: f64,
    /// Where the algorithm starts; by default the middle of the bounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<f64>,
}

/// A mask an optimization varies.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptimizedMask {
    /// The mask's name.
    pub mask: String,
}

/// Who chooses the points.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Drive {
    /// The algorithm, alone, until the budget or convergence.
    #[default]
    Auto,
    /// The algorithm proposes each batch, which waits for approval and may
    /// be changed before it runs.
    Assisted,
    /// The client, through the study's `evaluate` and `tell`; no
    /// algorithm.
    External,
}

impl Entity for Optimization {
    const KIND: &'static str = "optimization";

    fn name(&self) -> &str {
        &self.name
    }
}

impl Optimization {
    /// Checks what it holds on its own: the bounds, budget, batch,
    /// tolerance and weights.
    pub fn check(&self) -> Result<(), String> {
        if self.parameters.is_empty() && self.masks.is_empty() {
            return Err("an optimization varies at least one parameter or mask".into());
        }
        for (index, varied) in self.masks.iter().enumerate() {
            if self.masks[..index]
                .iter()
                .any(|other| other.mask == varied.mask)
                || self
                    .parameters
                    .iter()
                    .any(|parameter| parameter.parameter == varied.mask)
            {
                return Err(format!("`{}` is varied twice", varied.mask));
            }
        }
        for (index, parameter) in self.parameters.iter().enumerate() {
            let name = &parameter.parameter;
            if self.parameters[..index]
                .iter()
                .any(|other| &other.parameter == name)
            {
                return Err(format!("`{name}` is varied twice"));
            }
            if !(parameter.min.is_finite() && parameter.max.is_finite())
                || parameter.min >= parameter.max
            {
                return Err(format!("`{name}` needs finite bounds, `min` below `max`"));
            }
            if parameter
                .start
                .is_some_and(|start| !(parameter.min..=parameter.max).contains(&start))
            {
                return Err(format!("`{name}` starts outside its bounds"));
            }
        }
        if self.budget == 0 || self.budget > MAX_BUDGET {
            return Err(format!("the budget must be from 1 to {MAX_BUDGET} points"));
        }
        if self.batch.is_some_and(|batch| !(2..=1000).contains(&batch)) {
            return Err("a batch must be from 2 to 1000 points".into());
        }
        if !(self.tolerance.is_finite() && self.tolerance > 0.0) {
            return Err("the tolerance must be a number above 0".into());
        }
        if let Some(verify) = &self.verify {
            if !(1..=MAX_VERIFY_COUNT).contains(&verify.count) {
                return Err(format!(
                    "it verifies from 1 to {MAX_VERIFY_COUNT} points of a batch"
                ));
            }
            if verify.setup == self.setup {
                return Err("it verifies on a setup other than its own".into());
            }
        }
        if let Some(goal) = self
            .goals
            .iter()
            .find(|goal| !goal.weight.is_finite() || goal.weight < 0.0)
        {
            return Err(format!(
                "a weight of {} is not a finite number ≥ 0",
                goal.weight
            ));
        }
        Ok(())
    }
}

/// An optimization as clients see it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OptimizationInfo {
    pub id: OptimizationId,
    #[serde(flatten)]
    pub optimization: Optimization,
}

/// Fields to change on an optimization; absent fields are kept.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptimizationPatch {
    pub name: Option<String>,
    pub setup: Option<SetupId>,
    pub parameters: Option<Vec<OptimizedParameter>>,
    pub masks: Option<Vec<OptimizedMask>>,
    pub goals: Option<Vec<Goal>>,
    pub algorithm: Option<Algorithm>,
    pub drive: Option<Drive>,
    /// `null` returns to the default.
    #[serde(default, with = "patch_option")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<usize>))]
    pub batch: Option<Option<usize>>,
    pub budget: Option<usize>,
    pub tolerance: Option<f64>,
    /// `null` stops verifying.
    #[serde(default, with = "patch_option")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<Verify>))]
    pub verify: Option<Option<Verify>>,
    pub fixed_mesh: Option<bool>,
}

/// An optional field of a patch: absent keeps it, `null` clears it.
mod patch_option {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer, T: Serialize>(
        value: &Option<Option<T>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(inner) => inner.serialize(serializer),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
        deserializer: D,
    ) -> Result<Option<Option<T>>, D::Error> {
        Option::<T>::deserialize(deserializer).map(Some)
    }
}

/// The project's optimizations. Their setups and parameters are checked by
/// the project.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Optimizations {
    pub(crate) items: Collection<OptimizationId, Optimization>,
}

#[cfg(feature = "openapi")]
crate::data::collection::collection_schema!(Optimizations, Optimization);

impl Optimizations {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn get(&self, id: OptimizationId) -> Option<&Optimization> {
        self.items.get(id)
    }

    /// Every optimization, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (OptimizationId, &Optimization)> {
        self.items.iter()
    }

    pub fn info(&self, id: OptimizationId) -> Option<OptimizationInfo> {
        Some(OptimizationInfo {
            id,
            optimization: self.get(id)?.clone(),
        })
    }

    pub fn infos(&self) -> Vec<OptimizationInfo> {
        self.items
            .ids()
            .into_iter()
            .filter_map(|id| self.info(id))
            .collect()
    }

    /// Names of the optimizations that run `setup`.
    pub fn using_setup(&self, setup: SetupId) -> Vec<String> {
        self.iter()
            .filter(|(_, optimization)| {
                optimization.setup == setup
                    || optimization
                        .verify
                        .as_ref()
                        .is_some_and(|verify| verify.setup == setup)
            })
            .map(|(_, optimization)| format!("optimization '{}'", optimization.name))
            .collect()
    }

    /// Names of the optimizations that vary `parameter`, or the mask of
    /// that name.
    pub fn using_parameter(&self, parameter: &str) -> Vec<String> {
        self.iter()
            .filter(|(_, optimization)| {
                optimization
                    .parameters
                    .iter()
                    .any(|varied| varied.parameter == parameter)
                    || optimization
                        .masks
                        .iter()
                        .any(|varied| varied.mask == parameter)
            })
            .map(|(_, optimization)| format!("optimization '{}'", optimization.name))
            .collect()
    }

    /// A parameter renamed from `old` to `new`, in every optimization.
    pub(crate) fn rename_parameter(&mut self, old: &str, new: &str) {
        for id in self.items.ids() {
            let optimization = self.items.get_mut(id).expect("listed optimization");
            for varied in &mut optimization.parameters {
                if varied.parameter == old {
                    varied.parameter = new.to_owned();
                }
            }
            for varied in &mut optimization.masks {
                if varied.mask == old {
                    varied.mask = new.to_owned();
                }
            }
        }
    }

    pub(crate) fn create(
        &mut self,
        mut optimization: Optimization,
    ) -> Result<OptimizationId, ProjectError> {
        optimization.name = self.items.check_name(&optimization.name, None)?;
        optimization
            .check()
            .map_err(ProjectError::InvalidOptimization)?;
        Ok(self.items.push(optimization))
    }

    /// The optimization with `patch` applied, checked, not stored.
    pub(crate) fn patched(
        &self,
        id: OptimizationId,
        patch: OptimizationPatch,
    ) -> Result<Optimization, ProjectError> {
        let mut optimization = self
            .items
            .get(id)
            .ok_or(ProjectError::OptimizationNotFound(id))?
            .clone();
        if let Some(name) = patch.name {
            optimization.name = self.items.check_name(&name, Some(id))?;
        }
        if let Some(setup) = patch.setup {
            optimization.setup = setup;
        }
        if let Some(parameters) = patch.parameters {
            optimization.parameters = parameters;
        }
        if let Some(masks) = patch.masks {
            optimization.masks = masks;
        }
        if let Some(goals) = patch.goals {
            optimization.goals = goals;
        }
        if let Some(algorithm) = patch.algorithm {
            optimization.algorithm = algorithm;
        }
        if let Some(drive) = patch.drive {
            optimization.drive = drive;
        }
        if let Some(batch) = patch.batch {
            optimization.batch = batch;
        }
        if let Some(budget) = patch.budget {
            optimization.budget = budget;
        }
        if let Some(tolerance) = patch.tolerance {
            optimization.tolerance = tolerance;
        }
        if let Some(verify) = patch.verify {
            optimization.verify = verify;
        }
        if let Some(fixed_mesh) = patch.fixed_mesh {
            optimization.fixed_mesh = fixed_mesh;
        }
        optimization
            .check()
            .map_err(ProjectError::InvalidOptimization)?;
        Ok(optimization)
    }

    pub(crate) fn replace(&mut self, id: OptimizationId, optimization: Optimization) {
        *self.items.get_mut(id).expect("checked by `patched`") = optimization;
    }

    pub(crate) fn delete(&mut self, id: OptimizationId) -> Result<(), ProjectError> {
        self.items
            .remove(id)
            .map(|_| ())
            .ok_or(ProjectError::OptimizationNotFound(id))
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        self.items.validate_names()?;
        for (_, optimization) in self.iter() {
            optimization
                .check()
                .map_err(|error| format!("optimization '{}': {error}", optimization.name))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn optimization() -> Optimization {
        serde_json::from_str(
            r#"{"name": "o", "setup": 0,
                "parameters": [{"parameter": "w", "min": 1, "max": 3}]}"#,
        )
        .unwrap()
    }

    #[test]
    fn an_optimization_takes_defaults_and_checks_its_bounds() {
        let plain = optimization();
        assert_eq!(
            (plain.algorithm, plain.drive, plain.budget),
            (Algorithm::NelderMead, Drive::Auto, 100)
        );
        assert!(plain.check().is_ok());
        let broken = |change: fn(&mut Optimization)| {
            let mut optimization = optimization();
            change(&mut optimization);
            optimization.check().is_err()
        };
        assert!(broken(|o| o.parameters.clear()));
        assert!(broken(|o| o.parameters[0].max = 1.0));
        assert!(broken(|o| o.parameters[0].start = Some(5.0)));
        assert!(broken(|o| {
            let again = o.parameters[0].clone();
            o.parameters.push(again);
        }));
        assert!(broken(|o| o.budget = 0));
        assert!(broken(|o| o.batch = Some(1)));
        assert!(broken(|o| o.tolerance = 0.0));
        assert!(broken(|o| {
            o.verify = Some(Verify {
                setup: o.setup,
                count: 1,
            })
        }));
        assert!(broken(|o| {
            o.verify = Some(Verify {
                setup: SetupId(1),
                count: 0,
            })
        }));
    }

    #[test]
    fn a_patch_clears_the_batch_with_null() {
        let patch: OptimizationPatch = serde_json::from_str(r#"{"batch": null}"#).unwrap();
        assert_eq!(patch.batch, Some(None));
        let patch: OptimizationPatch = serde_json::from_str(r#"{"budget": 5}"#).unwrap();
        assert_eq!((patch.batch, patch.budget), (None, Some(5)));
    }
}

//! Studies: the record of an optimization's evaluations, each a point of
//! parameter values run as a job and scored by goals or by its client.
//! See `book/src/design/optimization.md`.

use crate::{
    data::{
        field::Quantity,
        optimization::{Drive, Optimization, OptimizationId, OptimizedParameter},
        project::{Project, ProjectId},
    },
    jobs::{
        JobId, JobSpec, ParameterValue, SubmitError,
        goals::{self, Goal, GoalReport, Measure, Told, targets_only},
        optimize::Algorithm,
    },
};
use serde::{Deserialize, Serialize};

/// A study to start: the setup's job, the goals in SI units, and how its
/// points are found.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Serialize, Deserialize)]
pub struct StudySpec {
    /// The setup's job, without `excitations`, `band` or `values`: each
    /// point runs it with its own values.
    pub spec: JobSpec,
    /// What scores each point, frequencies in Hz. With none, the client
    /// tells every point's cost.
    #[serde(default)]
    pub goals: Vec<Goal>,
    /// The most points it takes; it finishes once they have run.
    #[serde(default)]
    pub budget: Option<usize>,
    /// An algorithm that chooses the points; without one, the client does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<Search>,
    /// A job that reruns the best points, whose results correct the
    /// others' and alone choose the best.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify: Option<VerifySpec>,
    /// Meshes every point through the start point's mesh lines, adding
    /// only those what the point moves needs, so points differ by their
    /// geometry, not by a new mesh; for solvers with the `fixed_mesh`
    /// capability. The start is the search's, or the project's values.
    /// Verify runs mesh as usual.
    #[serde(default)]
    pub fixed_mesh: bool,
    /// The project's optimization it runs: a label its job keeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optimization: Option<OptimizationId>,
}

/// How a study verifies its best points.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Serialize, Deserialize)]
pub struct VerifySpec {
    /// The setup's job, without `excitations`, `band` or `values`.
    pub spec: JobSpec,
    /// The best points of each batch it reruns, if they beat the best
    /// verified.
    #[serde(default = "one")]
    pub count: usize,
}

fn one() -> usize {
    1
}

/// An algorithm's search of a study.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Search {
    pub algorithm: Algorithm,
    /// The parameters it varies, between their bounds.
    pub parameters: Vec<OptimizedParameter>,
    /// The masks it varies, after the parameters: one coordinate per free
    /// cell.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub masks: Vec<SearchedMask>,
    /// CMA-ES's population; by default 4 + 3 ln n.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch: Option<usize>,
    /// The size, as a fraction of the bounds, below which it stops.
    pub tolerance: f64,
    /// Each batch waits for approval, and may be changed, before it runs.
    #[serde(default)]
    pub assisted: bool,
    /// Its random numbers' seed.
    #[serde(default)]
    pub seed: u64,
}

/// A mask a search varies, every free cell a coordinate.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchedMask {
    pub mask: String,
    pub levels: u32,
    /// Where it starts: one character per free cell, as the mask's value.
    pub start: String,
}

impl SearchedMask {
    fn free(&self) -> usize {
        self.start.chars().count()
    }
}

impl Search {
    /// The coordinates of its points: the parameters', then the masks'
    /// cells.
    pub fn dimension(&self) -> usize {
        self.parameters.len() + self.masks.iter().map(SearchedMask::free).sum::<usize>()
    }

    /// Each coordinate's states: `None` for a parameter's, a mask's levels
    /// for its cells'.
    pub fn levels(&self) -> Vec<Option<u32>> {
        let mut levels = vec![None; self.parameters.len()];
        for mask in &self.masks {
            levels.extend(std::iter::repeat_n(Some(mask.levels), mask.free()));
        }
        levels
    }

    /// A point of the unit box as parameter and mask values.
    pub fn values(&self, point: &[f64]) -> Vec<ParameterValue> {
        let mut values: Vec<ParameterValue> = self
            .parameters
            .iter()
            .zip(point)
            .map(|(parameter, u)| ParameterValue {
                parameter: parameter.parameter.clone(),
                value: format!("{}", parameter.min + u * (parameter.max - parameter.min)),
            })
            .collect();
        let mut cells = point.iter().skip(self.parameters.len());
        for mask in &self.masks {
            let value = (&mut cells)
                .take(mask.free())
                .map(|&t| {
                    crate::data::mask::state_char(crate::jobs::optimize::coordinate_state(
                        t,
                        mask.levels,
                    ))
                })
                .collect();
            values.push(ParameterValue {
                parameter: mask.mask.clone(),
                value,
            });
        }
        values
    }

    /// Values as a point of the unit box; `None` unless they give every
    /// varied parameter a number and every mask a value of its size
    /// (others they give are left out).
    pub fn point(&self, values: &[ParameterValue]) -> Option<Vec<f64>> {
        let find = |name: &str| values.iter().find(|value| value.parameter == name);
        let mut point: Vec<f64> = self
            .parameters
            .iter()
            .map(|parameter| {
                let number: f64 = find(&parameter.parameter)?.value.trim().parse().ok()?;
                Some((number - parameter.min) / (parameter.max - parameter.min))
            })
            .collect::<Option<_>>()?;
        for mask in &self.masks {
            let cells: Vec<f64> = find(&mask.mask)?
                .value
                .chars()
                .filter(|c| !c.is_whitespace())
                .map(|c| {
                    let state = c.to_digit(crate::data::mask::MAX_LEVELS)?;
                    (state < mask.levels)
                        .then(|| crate::jobs::optimize::state_coordinate(state, mask.levels))
                })
                .collect::<Option<_>>()?;
            if cells.len() != mask.free() {
                return None;
            }
            point.extend(cells);
        }
        Some(point)
    }

    /// The start in the unit box: each parameter's own, or its middle,
    /// and each mask's.
    pub fn start(&self) -> Vec<f64> {
        let mut start: Vec<f64> = self
            .parameters
            .iter()
            .map(|parameter| {
                parameter.start.map_or(0.5, |start| {
                    (start - parameter.min) / (parameter.max - parameter.min)
                })
            })
            .collect();
        for mask in &self.masks {
            start.extend(mask.start.chars().map(|c| {
                let state = c.to_digit(crate::data::mask::MAX_LEVELS).unwrap_or(0);
                crate::jobs::optimize::state_coordinate(state.min(mask.levels - 1), mask.levels)
            }));
        }
        start
    }
}

impl StudySpec {
    /// A snapshot of `project` for running optimization `id`, its goals'
    /// frequencies in Hz. Rejected unless its setup can run as the
    /// project is.
    pub fn new(
        project: &Project,
        id: OptimizationId,
        project_id: Option<ProjectId>,
    ) -> Result<Self, SubmitError> {
        let optimization = project
            .definition()
            .optimizations
            .get(id)
            .ok_or(SubmitError::OptimizationNotFound(id))?;
        // Expressions are evaluated at each point; one that fails with the
        // project's own values would fail there too.
        for (index, goal) in optimization.goals.iter().enumerate() {
            goal.evaluated(project)
                .map_err(|message| SubmitError::Goal { index, message })?;
        }
        Ok(Self {
            spec: JobSpec::new(project, optimization.setup, project_id)?,
            goals: Self::goals(project, optimization),
            budget: Some(optimization.budget),
            search: Self::search(project, optimization),
            verify: match &optimization.verify {
                Some(verify) => Some(VerifySpec {
                    spec: JobSpec::new(project, verify.setup, project_id)?,
                    count: verify.count,
                }),
                None => None,
            },
            fixed_mesh: optimization.fixed_mesh,
            optimization: Some(id),
        })
    }

    /// `optimization`'s goals with their frequencies in Hz.
    pub fn goals(project: &Project, optimization: &Optimization) -> Vec<Goal> {
        let scale = project.units().si_factor(Quantity::Frequency);
        optimization
            .goals
            .iter()
            .map(|goal| goal.in_hertz(scale))
            .collect()
    }

    /// How `optimization`'s algorithm searches, unless the client drives.
    /// Its masks start at their values in `project`.
    pub fn search(project: &Project, optimization: &Optimization) -> Option<Search> {
        match optimization.drive {
            Drive::External => None,
            drive => Some(Search {
                algorithm: optimization.algorithm,
                parameters: optimization.parameters.clone(),
                masks: optimization
                    .masks
                    .iter()
                    .filter_map(|varied| {
                        let (_, mask) = project.definition().masks.by_name(&varied.mask)?;
                        Some(SearchedMask {
                            mask: mask.name.clone(),
                            levels: mask.levels,
                            start: mask.value.clone(),
                        })
                    })
                    .collect(),
                batch: optimization.batch,
                tolerance: optimization.tolerance,
                assisted: drive == Drive::Assisted,
                seed: 0,
            }),
        }
    }
}

/// A study's evaluations, in the order they were asked for.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Study {
    /// What scores each point; with none, every point waits for its cost
    /// to be told.
    pub goals: Vec<Goal>,
    /// The most evaluations it takes; it ends once they have all ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<usize>,
    /// Closed: it takes no more points, and ends once those running have.
    #[serde(default)]
    pub closed: bool,
    pub evaluations: Vec<Evaluation>,
    /// The evaluation with the lowest cost so far.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub best: Option<usize>,
    /// The algorithm choosing its points, if one does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<Search>,
    /// In assisted search: the batch the algorithm proposes, waiting for
    /// approval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal: Option<Vec<Vec<ParameterValue>>>,
    /// The algorithm has closed in on a minimum and asks for no more.
    #[serde(default)]
    pub converged: bool,
    /// How many best points of each batch it verifies; none without
    /// verifying.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify: Option<usize>,
    /// A point met every goal, verified where the study verifies, and the
    /// study took no more.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub met: bool,
    /// Why it took no more points, once it stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<Stop>,
}

/// Why a study took no more points.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Stop {
    /// Its budget's points have all been asked for.
    Budget,
    /// The search's next batch needed more points than the budget left.
    Batch { needed: usize, room: usize },
    /// The search shrank below its tolerance.
    Converged,
    /// A point met every goal.
    Met,
    /// Closed by a client.
    Closed,
    /// The search's points could not run.
    Failed { error: String },
    /// Its job service stopped.
    Interrupted,
}

/// One point of a study.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Evaluation {
    pub values: Vec<ParameterValue>,
    /// The point's job.
    pub job: JobId,
    /// The job service that runs it, if not the study's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    pub state: EvaluationState,
    /// Values the client told for `told` measures.
    #[serde(default, skip_serializing_if = "Told::is_empty")]
    pub told: Told,
    /// The goals measured on its results.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<GoalReport>,
    /// The goals' cost, or the one the client told. A failed point has
    /// none; an algorithm takes it as infinite.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    /// The algorithm proposed it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub proposed: bool,
    /// The client told the cost, which the goals no longer set.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cost_told: bool,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The verified point whose fine − coarse difference corrected its
    /// goals; `cost` is then the corrected one, `report` the measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corrected_by: Option<usize>,
    /// Its rerun on the verify setup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified: Option<Verified>,
}

/// A point rerun on a study's verify setup.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Verified {
    pub job: JobId,
    /// The job service that runs it, if not the study's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    /// `queued`, `running`, `done` or `failed`.
    pub state: EvaluationState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<GoalReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EvaluationState {
    Queued,
    Running,
    /// Its job finished, and it waits for the client: the values of
    /// these `told` measures, or with no goals, its cost.
    Waiting {
        told: Vec<String>,
        #[serde(default)]
        cost: bool,
    },
    /// Scored.
    Done,
    /// Its job did not finish, or its goals could not be measured.
    Failed,
    /// Its job was cancelled before it finished. It does not count
    /// against the budget.
    Cancelled,
}

impl EvaluationState {
    /// Whether its job has ended.
    pub fn ran(&self) -> bool {
        !matches!(self, EvaluationState::Queued | EvaluationState::Running)
    }
}

impl Study {
    pub fn new(goals: Vec<Goal>, budget: Option<usize>, search: Option<Search>) -> Self {
        Self {
            goals,
            budget,
            closed: false,
            evaluations: Vec::new(),
            best: None,
            search,
            proposal: None,
            converged: false,
            verify: None,
            met: false,
            stopped: None,
        }
    }

    /// The `told` measures the goals name that `told` lacks.
    pub fn missing(goals: &[Goal], told: &Told) -> Vec<String> {
        let mut missing: Vec<String> = goals
            .iter()
            .filter_map(|goal| match &goal.measure {
                Measure::Told { name } if !told.contains_key(name) => Some(name.clone()),
                _ => None,
            })
            .collect();
        missing.sort();
        missing.dedup();
        missing
    }

    /// How many more points it takes.
    pub fn room(&self) -> usize {
        if self.closed {
            return 0;
        }
        let taken = self
            .evaluations
            .iter()
            .filter(|evaluation| evaluation.state != EvaluationState::Cancelled)
            .count();
        self.budget
            .map_or(usize::MAX, |budget| budget.saturating_sub(taken))
    }

    /// Whether it is over: no more points, and every one has run, its
    /// verification too.
    pub fn over(&self) -> bool {
        self.room() == 0
            && self.evaluations.iter().all(|evaluation| {
                evaluation.state.ran()
                    && evaluation
                        .verified
                        .as_ref()
                        .is_none_or(|verified| verified.state.ran())
            })
    }

    /// A point's cost as it counts for the best: its own, or where the
    /// study verifies, its verified one.
    pub fn ranked_cost(&self, evaluation: &Evaluation) -> Option<f64> {
        match self.verify {
            Some(_) => evaluation.verified.as_ref()?.cost,
            None => evaluation.cost,
        }
    }

    /// Finds the evaluation with the lowest cost, verified where the study
    /// verifies.
    pub fn rank(&mut self) {
        self.best = self
            .evaluations
            .iter()
            .enumerate()
            .filter_map(|(index, evaluation)| Some((index, self.ranked_cost(evaluation)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(index, _)| index);
    }

    /// Whether its best point meets every goal, all of them targets, by
    /// its goals and not by a told cost.
    pub fn best_meets_goals(&self) -> bool {
        let Some(best) = self.best.map(|best| &self.evaluations[best]) else {
            return false;
        };
        targets_only(&self.goals) && !best.cost_told && self.ranked_cost(best) == Some(0.0)
    }

    /// The points verified and scored there.
    pub fn verified(&self) -> Vec<usize> {
        self.evaluations
            .iter()
            .enumerate()
            .filter(|(_, evaluation)| {
                evaluation.report.is_some()
                    && evaluation
                        .verified
                        .as_ref()
                        .is_some_and(|verified| verified.report.is_some())
            })
            .map(|(index, _)| index)
            .collect()
    }

    /// `evaluation`'s cost corrected by the nearest verified point's
    /// fine − coarse difference, where there is one.
    pub fn correct(&self, evaluation: &mut Evaluation) {
        let Some(raw) = &evaluation.report else {
            return;
        };
        let Some(index) = self.nearest(&evaluation.values, &self.verified()) else {
            return;
        };
        let source = &self.evaluations[index];
        let (Some(coarse), Some(fine)) = (
            &source.report,
            source
                .verified
                .as_ref()
                .and_then(|verified| verified.report.as_ref()),
        ) else {
            return;
        };
        if let Some(corrected) = goals::corrected(&self.goals, raw, coarse, fine) {
            evaluation.cost = Some(corrected.cost);
            evaluation.corrected_by = Some(index);
        }
    }

    /// The verified point nearest `point` in `search`'s unit box, or with
    /// no search the last verified; among `verified`.
    pub fn nearest(&self, point: &[ParameterValue], verified: &[usize]) -> Option<usize> {
        let Some(search) = &self.search else {
            return verified.last().copied();
        };
        let here = search.point(point)?;
        verified
            .iter()
            .filter_map(|&index| {
                let there = search.point(&self.evaluations[index].values)?;
                let distance: f64 = here.iter().zip(&there).map(|(a, b)| (a - b).powi(2)).sum();
                Some((index, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(index, _)| index)
    }
}

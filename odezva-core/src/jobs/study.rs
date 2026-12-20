//! Studies: the record of an optimization's evaluations, each a point of
//! parameter values run as a job and scored by goals or by its client.
//! See `book/src/design/optimization.md`.

use crate::jobs::{
    JobId, ParameterValue,
    goals::{Goal, GoalReport, Measure, Told},
};
use serde::{Deserialize, Serialize};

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
    /// The client told the cost, which the goals no longer set.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cost_told: bool,
    /// Why it failed.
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
}

impl EvaluationState {
    /// Whether its job has ended.
    pub fn ran(&self) -> bool {
        !matches!(self, EvaluationState::Queued | EvaluationState::Running)
    }
}

impl Study {
    pub fn new(goals: Vec<Goal>, budget: Option<usize>) -> Self {
        Self {
            goals,
            budget,
            closed: false,
            evaluations: Vec::new(),
            best: None,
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
        self.budget.map_or(usize::MAX, |budget| {
            budget.saturating_sub(self.evaluations.len())
        })
    }

    /// Whether it is over: no more points, and every one has run.
    pub fn over(&self) -> bool {
        self.room() == 0
            && self
                .evaluations
                .iter()
                .all(|evaluation| evaluation.state.ran())
    }

    /// Finds the evaluation with the lowest cost.
    pub fn rank(&mut self) {
        self.best = self
            .evaluations
            .iter()
            .enumerate()
            .filter_map(|(index, evaluation)| Some((index, evaluation.cost?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(index, _)| index);
    }
}

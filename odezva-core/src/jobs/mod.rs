//! Jobs: running one setup of a project on a worker.
//!
//! A job is created from the project as it is when submitted ([`JobSpec`]),
//! so it never changes afterwards. Workers need this module only, without the
//! HTTP server. See `docs/project-model.md`, "Jobs, workers and results".

pub mod npy;
pub mod results;
pub mod solver;
pub mod store;
pub mod test_solver;

#[cfg(test)]
mod tests;

use crate::data::{
    capability::SolverKind,
    excitation::ExcitationId,
    model::{Model, ModelIssue},
    project::{Project, ProjectId},
    setup::SetupId,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct JobId(uuid::Uuid);

impl JobId {
    pub fn random() -> Self {
        Self(uuid::Uuid::new_v4())
    }

    pub fn parse(text: &str) -> Option<Self> {
        uuid::Uuid::parse_str(text).ok().map(Self)
    }
}

impl std::fmt::Display for JobId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Everything a worker needs: the project in its saved form, and the setup
/// to run. Loading it validates the project, as loading a file does.
#[derive(Debug, Serialize, Deserialize)]
pub struct JobSpec {
    pub project: Project,
    pub setup: SetupId,
}

impl JobSpec {
    /// A snapshot of `project` for running `setup`. Rejected unless the
    /// model, built from the current definition, can run the setup.
    pub fn new(project: &Project, setup: SetupId) -> Result<Self, SubmitError> {
        let model = Model::build(1, project.definition());
        check_runnable(&model, setup)?;
        // The saved form is the snapshot; a round trip also validates it.
        let snapshot = serde_json::to_value(project)
            .and_then(serde_json::from_value)
            .map_err(|error| SubmitError::Snapshot(error.to_string()))?;
        Ok(Self {
            project: snapshot,
            setup,
        })
    }

    /// Builds the snapshot's model and checks the setup again.
    pub fn model(&self) -> Result<Model, SubmitError> {
        let model = Model::build(1, self.project.definition());
        check_runnable(&model, self.setup)?;
        Ok(model)
    }
}

fn check_runnable(model: &Model, setup: SetupId) -> Result<(), SubmitError> {
    let report = model
        .setup_issues
        .iter()
        .find(|report| report.setup == setup)
        .ok_or(SubmitError::SetupNotFound(setup))?;
    if model.can_run(setup) {
        return Ok(());
    }
    Err(SubmitError::NotRunnable {
        issues: model.issues.iter().chain(&report.issues).cloned().collect(),
    })
}

#[derive(Debug, thiserror::Error)]
pub enum SubmitError {
    #[error("setup {0} not found")]
    SetupNotFound(SetupId),

    /// The model has issues, in general or for this setup.
    #[error("the setup cannot run: {}", summary(issues))]
    NotRunnable { issues: Vec<ModelIssue> },

    #[error("the project could not be copied: {0}")]
    Snapshot(String),
}

fn summary(issues: &[ModelIssue]) -> String {
    let first = issues.first().map_or("", |issue| issue.message.as_str());
    match issues.len() {
        0 | 1 => first.to_owned(),
        count => format!("{first} (and {} more)", count - 1),
    }
}

/// A job as clients see it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub id: JobId,
    pub project: ProjectId,
    pub project_name: String,
    pub setup: SetupId,
    pub setup_name: String,
    pub solver: SolverKind,
    /// The project's [`Project::fingerprint`] when the job was submitted.
    /// The job is outdated while the project's fingerprint differs.
    pub fingerprint: String,
    pub submitted_at: DateTime<Utc>,
    pub state: JobState,
}

impl Job {
    /// A queued job for `spec`, which [`JobSpec::new`] made from `project`.
    pub fn queued(project_id: ProjectId, project: &Project, spec: &JobSpec) -> Self {
        let setup = project
            .definition()
            .setups
            .get(spec.setup)
            .expect("the spec checked the setup");
        Self {
            id: JobId::random(),
            project: project_id,
            project_name: project.name().to_owned(),
            setup: spec.setup,
            setup_name: setup.name().to_owned(),
            solver: setup.setup().kind(),
            fingerprint: project.fingerprint(),
            submitted_at: Utc::now(),
            state: JobState::Queued,
        }
    }

    /// A job that has ended, with or without results.
    pub fn is_finished(&self) -> bool {
        matches!(
            self.state,
            JobState::Finished { .. } | JobState::Failed { .. } | JobState::Cancelled { .. }
        )
    }
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running {
        started_at: DateTime<Utc>,
        progress: Progress,
    },
    /// Ended with results.
    Finished {
        started_at: DateTime<Utc>,
        finished_at: DateTime<Utc>,
    },
    Failed {
        finished_at: DateTime<Utc>,
        error: String,
    },
    /// Ended without results.
    Cancelled {
        finished_at: DateTime<Utc>,
    },
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Preparing,
    Meshing,
    Solving,
    PostProcessing,
}

/// How far a running job is.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Progress {
    pub phase: Phase,
    /// 0 to 1, when the solver can estimate it.
    pub fraction: Option<f64>,
    /// The excitation being solved.
    pub excitation: Option<ExcitationId>,
    /// "t = 1.2 ns, energy −23 dB", …
    pub message: String,
}

impl Progress {
    pub fn new(phase: Phase) -> Self {
        Self {
            phase,
            fraction: None,
            excitation: None,
            message: String::new(),
        }
    }
}

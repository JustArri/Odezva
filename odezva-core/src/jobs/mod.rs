//! Jobs as the editor and the job service share them: what is submitted
//! ([`JobSpec`]), what a job looks like, and its results. Running jobs is
//! `odezva-runtime`'s. See `book/src/design/project-model.md`, "Services".

pub mod bands;
pub mod network;
pub mod npy;
pub mod packed;
pub mod resonances;
pub mod results;
pub mod touchstone;
pub mod vtk;

use crate::{
    data::{
        excitation::{ExcitationId, Terminal},
        model::{IssueCode, IssueTarget, Model, ModelIssue},
        project::{Project, ProjectId},
        setup::{Drive, SettingValue, SetupId, SetupInput, Simultaneous, SolverSetup},
        signal::SignalId,
        units::Interval,
    },
    expressions::engine::ExpressionValue,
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
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Serialize, Deserialize)]
pub struct JobSpec {
    /// A project in its saved form, as in a project file.
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub project: Project,

    pub setup: SetupId,

    /// The id the project has in its editor, so clients can find its jobs;
    /// only a label to the job service.
    #[serde(default)]
    pub project_id: Option<ProjectId>,

    /// The excitations this job runs, some of those its setup runs one at
    /// a time: a part of a split job. Every port stays in the model, driven
    /// or not. Absent, all the setup runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excitations: Option<Vec<ExcitationId>>,

    /// For a part, the split job it is a part of, perhaps on another job
    /// service; a label, like `project_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part_of: Option<JobId>,

    /// For a part of a split job, the slice of its frequencies the part
    /// solves alone. Absent, all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band: Option<BandSlice>,
}

impl JobSpec {
    /// A snapshot of `project` for running `setup`. Rejected unless the
    /// model, built from the current definition, can run the setup.
    pub fn new(
        project: &Project,
        setup: SetupId,
        project_id: Option<ProjectId>,
    ) -> Result<Self, SubmitError> {
        let model = Model::build_for(1, project.definition(), setup);
        check_runnable(&model, setup)?;
        // The saved form is the snapshot; a round trip also validates it.
        let snapshot = serde_json::to_value(project)
            .and_then(serde_json::from_value)
            .map_err(|error| SubmitError::Snapshot(error.to_string()))?;
        Ok(Self {
            project: snapshot,
            setup,
            project_id,
            excitations: None,
            part_of: None,
            band: None,
        })
    }

    /// A copy of this spec running only `excitations`: a part of it.
    pub fn part(&self, excitations: Vec<ExcitationId>) -> Result<Self, SubmitError> {
        Ok(Self {
            project: serde_json::to_value(&self.project)
                .and_then(serde_json::from_value)
                .map_err(|error| SubmitError::Snapshot(error.to_string()))?,
            setup: self.setup,
            project_id: self.project_id,
            excitations: Some(excitations),
            part_of: None,
            band: None,
        })
    }

    /// The part of this job that runs every excitation over `band`.
    pub fn band_part(&self, band: BandSlice) -> Result<Self, SubmitError> {
        Ok(Self {
            excitations: None,
            band: Some(band),
            ..self.part(Vec::new())?
        })
    }

    /// The excitations the job runs one at a time, in order; none when its
    /// setup solves them together.
    pub fn runs(&self, model: &Model) -> Vec<ExcitationId> {
        model
            .setups
            .iter()
            .find(|entry| entry.id == self.setup)
            .filter(|entry| entry.setup.simultaneous().is_none())
            .and_then(|entry| entry.setup.excitations())
            .unwrap_or_default()
            .to_vec()
    }

    /// Builds the model the setup runs on, unchecked: without what it
    /// leaves out, and running only this part's excitations.
    pub fn build_model(&self) -> Model {
        let mut model = Model::build_for(1, self.project.definition(), self.setup);
        self.narrow(&mut model);
        model
    }

    /// Builds the model the setup runs on and checks the setup again, and
    /// that a part's excitations are some the setup runs.
    pub fn model(&self) -> Result<Model, SubmitError> {
        let mut model = Model::build_for(1, self.project.definition(), self.setup);
        check_runnable(&model, self.setup)?;
        let issues = self.part_issues(&model);
        if !issues.is_empty() {
            return Err(SubmitError::NotRunnable { issues });
        }
        self.narrow(&mut model);
        Ok(model)
    }

    /// What is wrong with a part's excitations: none, or listed twice, or
    /// not run by the setup, or a setup that solves them together.
    fn part_issues(&self, model: &Model) -> Vec<ModelIssue> {
        let Some(part) = &self.excitations else {
            return Vec::new();
        };
        let issue = |field: String, code, message: String| ModelIssue {
            target: IssueTarget::Setup { id: self.setup },
            field: Some(field),
            code,
            message,
        };
        let Some(setup) = model.setups.iter().find(|entry| entry.id == self.setup) else {
            return Vec::new();
        };
        if setup.setup.simultaneous().is_some() {
            return vec![issue(
                "excitations".into(),
                IssueCode::Conflict,
                "the setup solves its excitations together, in one run, so it has no runs to \
                 split"
                    .into(),
            )];
        }
        if part.is_empty() {
            return vec![issue(
                "excitations".into(),
                IssueCode::InvalidReference,
                "a part runs at least one excitation".into(),
            )];
        }
        let runs = setup.setup.excitations().unwrap_or_default();
        let mut issues = Vec::new();
        for (index, id) in part.iter().enumerate() {
            if part[..index].contains(id) {
                issues.push(issue(
                    format!("excitations[{index}]"),
                    IssueCode::Conflict,
                    format!("excitation {id} is listed twice"),
                ));
            } else if !runs.contains(id) {
                issues.push(issue(
                    format!("excitations[{index}]"),
                    IssueCode::InvalidReference,
                    format!("the setup does not run excitation {id}"),
                ));
            }
        }
        issues
    }

    /// Keeps of the setup's runs those of this part, in the setup's order.
    fn narrow(&self, model: &mut Model) {
        if let Some(band) = self.band {
            let value = |value: f64| ExpressionValue::Value { value };
            model.frequencies_of_interest = Interval::new(value(band.start), value(band.end));
            model.mesh_frequency = Some(band.mesh_frequency);
            if let Some(setup) = model.setups.iter_mut().find(|entry| entry.id == self.setup) {
                setup.setup.settings.insert(
                    "frequency_points".into(),
                    SettingValue::Expression(value(band.points as f64)),
                );
            }
        }
        let Some(part) = &self.excitations else {
            return;
        };
        if let Some(setup) = model.setups.iter_mut().find(|entry| entry.id == self.setup)
            && setup.setup.simultaneous().is_none()
            && let Some(runs) = setup.setup.excitations_mut()
        {
            runs.retain(|id| part.contains(id));
        }
    }

    /// The model of the snapshot with `combination`'s drives as a joint
    /// setup of their own, and that setup's id, so its amplitudes and
    /// delays are evaluated and checked like a joint run's. Rejected when
    /// the drives have issues, when the job's setup solved its excitations
    /// together or not every driven terminal, or when the structure is not
    /// linear and time-invariant.
    pub fn combination_model(
        &self,
        combination: &Combination,
    ) -> Result<(Model, SetupId), SubmitError> {
        let source = self
            .project
            .definition()
            .setups
            .get(self.setup)
            .ok_or(SubmitError::SetupNotFound(self.setup))?
            .setup();
        // A copy through the saved form, as snapshots are taken.
        let mut project: Project = serde_json::to_value(&self.project)
            .and_then(serde_json::from_value)
            .map_err(|error| SubmitError::Snapshot(error.to_string()))?;
        let mut setup = SolverSetup::new(&source.solver);
        setup.disabled = source.disabled.clone();
        setup.simultaneous = Some(Simultaneous {
            drives: combination.drives.clone(),
            reference_signal: combination.reference_signal,
            phase_frequency: combination.phase_frequency.clone(),
        });
        let target = IssueTarget::Setup { id: self.setup };
        let issue = |field: String, code, message: String| ModelIssue {
            target,
            field: Some(field),
            code,
            message,
        };
        let id = project
            .create_setup(SetupInput {
                name: format!("{} combined", project.revision()),
                setup,
            })
            .map_err(|error| SubmitError::NotRunnable {
                issues: vec![issue(
                    "drives".into(),
                    IssueCode::InvalidReference,
                    error.to_string(),
                )],
            })?;
        let model = Model::build_for(1, project.definition(), id);
        let mut issues: Vec<ModelIssue> = model
            .setup_issues
            .iter()
            .filter(|report| report.setup == id)
            .flat_map(|report| &report.issues)
            .filter_map(|found| {
                let field = found.field.as_deref()?.strip_prefix("simultaneous.")?;
                let message = found.message.replace("simultaneous.", "");
                Some(issue(field.to_owned(), found.code, message))
            })
            .collect();
        if source.simultaneous.is_some() {
            issues.push(issue(
                "source".into(),
                IssueCode::Conflict,
                "the job solved its excitations together, so it has no run per terminal to \
                 combine"
                    .into(),
            ));
        }
        // The model's setups list every excitation they run.
        let selected = model
            .setups
            .iter()
            .find(|entry| entry.id == self.setup)
            .and_then(|entry| entry.setup.excitations())
            .unwrap_or_default();
        let selected: Vec<ExcitationId> = selected
            .iter()
            .copied()
            .filter(|id| {
                self.excitations
                    .as_ref()
                    .is_none_or(|part| part.contains(id))
            })
            .collect();
        let solved = model.terminals(&selected);
        for (index, drive) in combination.drives.iter().enumerate() {
            if !solved.contains(&drive.terminal()) {
                issues.push(issue(
                    format!("drives[{index}]"),
                    IssueCode::InvalidReference,
                    format!(
                        "the job did not solve excitation {} mode {}",
                        drive.excitation,
                        drive.mode + 1
                    ),
                ));
            }
        }
        issues.extend(model.nonlinear());
        if !issues.is_empty() {
            return Err(SubmitError::NotRunnable { issues });
        }
        Ok((model, id))
    }
}

/// A job that combines another job's runs linearly instead of solving:
/// each drive's run scaled by its amplitude and delayed, as if the drives
/// had been solved together. The drives are written as a joint setup's
/// are, in the project's units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Combination {
    /// The job whose runs are combined.
    pub source: JobId,
    /// At least one, each a terminal the job solved, once.
    pub drives: Vec<Drive<String>>,
    /// The signal spectra are divided by; by default the first drive's
    /// excitation's signal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_signal: Option<SignalId>,
    /// Where the drives' phases are taken; by default the middle of the
    /// frequencies of interest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase_frequency: Option<String>,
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
        issues: model
            .general_issues(report)
            .iter()
            .chain(&report.issues)
            .cloned()
            .collect(),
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
    pub project: Option<ProjectId>,
    pub project_name: String,
    pub setup: SetupId,
    pub setup_name: String,
    /// The id of the solver the setup names.
    pub solver: String,
    /// The project's [`Project::fingerprint`] when the job was submitted.
    /// The job is outdated while the project's fingerprint differs.
    pub fingerprint: String,
    pub submitted_at: DateTime<Utc>,
    pub state: JobState,
    /// For a job that combines another's runs instead of solving.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combination: Option<Combination>,
    /// For a part of a split job: the excitations it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excitations: Option<Vec<ExcitationId>>,
    /// For a split job: its parts, which run its excitations between them
    /// and whose results it joins. It runs no solver itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<Vec<Part>>,
    /// For a part of a split job: the split job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part_of: Option<JobId>,

    /// For a part of a split job: the slice of its frequencies it solves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band: Option<BandSlice>,
}

/// What a split job divides among its parts.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitBy {
    /// The setup's excitations: each part runs some of them.
    #[default]
    Runs,
    /// The frequencies: each part runs every excitation over a slice of
    /// them.
    Band,
}

/// A slice of a split job's frequencies, which one part solves as if they
/// were the frequencies of interest: its excitations' default pulses and
/// a Bloch-periodic run's wavenumber follow it. The mesh stays the whole
/// job's, so that every part meshes alike.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BandSlice {
    /// Hz: its first and last frequency points.
    pub start: f64,
    pub end: f64,
    /// Its frequency points, `start` to `end`, for a solver that takes
    /// `frequency_points`.
    pub points: usize,
    /// Hz: the highest frequency of interest of the whole job, which the
    /// mesh resolves.
    pub mesh_frequency: f64,
}

/// A part of a split job.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    /// The part's job.
    pub job: JobId,
    /// The excitations it runs.
    pub excitations: Vec<ExcitationId>,
    /// The slice of the frequencies it solves, in a split by band.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band: Option<BandSlice>,
    /// The job service that runs it, if not the split job's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
}

impl Job {
    /// A queued job for `spec`; fails when the spec has no such setup.
    pub fn queued(spec: &JobSpec) -> Result<Self, SubmitError> {
        let project = &spec.project;
        let setup = project
            .definition()
            .setups
            .get(spec.setup)
            .ok_or(SubmitError::SetupNotFound(spec.setup))?;
        Ok(Self {
            id: JobId::random(),
            project: spec.project_id,
            project_name: project.name().to_owned(),
            setup: spec.setup,
            setup_name: setup.name().to_owned(),
            solver: setup.setup().solver.clone(),
            fingerprint: project.fingerprint(),
            submitted_at: Utc::now(),
            state: JobState::Queued,
            combination: None,
            excitations: spec.excitations.clone(),
            parts: None,
            part_of: spec.part_of,
            band: spec.band,
        })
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
    /// The terminal being solved.
    pub terminal: Option<Terminal>,
    /// "t = 1.2 ns, energy −23 dB", …
    pub message: String,
}

impl Progress {
    pub fn new(phase: Phase) -> Self {
        Self {
            phase,
            fraction: None,
            terminal: None,
            message: String::new(),
        }
    }
}

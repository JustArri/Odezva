//! Studies: an optimization's points, each run as a job when its client or
//! algorithm asks, scored by the study's goals once it finishes, and kept
//! in the study's record. The study is a group job whose parts grow; a
//! thread follows them as a split job's are. See
//! `book/src/design/optimization.md`.

use super::{
    FOLLOW_INTERVAL, JobManager, JobsError, Part, REMOTE_INTERVAL, Service, UNREACHABLE,
    interrupted_state,
};
use crate::{
    events::{Notification, StudyEvaluation},
    jobs::{
        Job, JobId, JobSpec, JobState, MeshLines, ParameterValue, Phase, Progress,
        goals::{Goal, GoalReport, Told},
        optimize::Optimizer,
        solver::check_supported,
        study::{
            Evaluation, EvaluationState, Search, Stop, Study, StudySpec, Verified, VerifySpec,
        },
    },
};
use chrono::Utc;
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

/// The most points one request evaluates.
const MAX_BATCH: usize = 1000;

/// A running study: its record, and what its points need.
pub(crate) struct OpenStudy {
    study: Study,
    /// The study's job spec, which each point's values change.
    spec: JobSpec,
    /// The workers points go to, in turn.
    slots: Vec<Service>,
    /// The algorithm choosing points, if one does.
    optimizer: Option<Box<dyn Optimizer>>,
    /// The evaluations of the algorithm's batch, running or waiting.
    batch: Vec<usize>,
    /// Points of the batch that were dropped before they ran: they count
    /// as failed.
    dropped: Vec<Vec<f64>>,
    /// Evaluations the algorithm has learned from.
    observed: HashSet<usize>,
    /// The verify setup's job spec and the workers its runs go to.
    verify: Option<(JobSpec, Vec<Service>)>,
    /// Scored evaluations weighed for verifying.
    considered: HashSet<usize>,
}

impl OpenStudy {
    /// Whether it is over: its record is, and where it verifies, every
    /// scored point has been weighed for verifying.
    fn over(&self) -> bool {
        self.study.over()
            && (self.verify.is_none()
                || self.study.met
                || self
                    .study
                    .evaluations
                    .iter()
                    .enumerate()
                    .all(|(index, evaluation)| {
                        evaluation.state != EvaluationState::Done
                            || evaluation.cost_told
                            || evaluation.verified.is_some()
                            || self.considered.contains(&index)
                    }))
    }
}

/// The scored points of `study` not yet weighed for verifying, outside
/// the `batch` that runs.
fn candidates(study: &Study, batch: &[usize], considered: &HashSet<usize>) -> Vec<usize> {
    let evaluations = &study.evaluations;
    (0..evaluations.len())
        .filter(|index| {
            let evaluation = &evaluations[*index];
            evaluation.state == EvaluationState::Done
                && evaluation.cost.is_some()
                && !evaluation.cost_told
                && evaluation.verified.is_none()
                && !batch.contains(index)
                && !considered.contains(index)
        })
        .collect()
}

/// Which run of a point.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Run {
    Point,
    Verify,
}

/// The goals of a point run on another job service, measured there.
#[derive(Serialize)]
struct GoalsBody<'a> {
    goals: &'a [Goal],
    told: &'a Told,
}

impl JobManager {
    /// Starts a study of its spec's job, whose points are scored by its
    /// goals and run on the workers of `services` in turn (`here`, or
    /// other job services' addresses; by default this service alone). It
    /// takes points until its budget, until it is closed, or until its
    /// algorithm, if it has one, has converged; and returns its job,
    /// running.
    pub fn study(&self, request: &StudySpec, services: &[String]) -> Result<Job, JobsError> {
        let failed = |message: String| JobsError::Split(message);
        let (spec, goals, budget) = (&request.spec, request.goals.clone(), request.budget);
        if let Some(search) = &request.search {
            if search.dimension() == 0 {
                return Err(failed(
                    "a search varies at least one parameter or mask cell".into(),
                ));
            }
            for searched in &search.masks {
                let name = &searched.mask;
                let masks = spec.project.masks();
                let Some(mask) = masks.iter().find(|info| info.mask.name == *name) else {
                    return Err(failed(format!("there is no mask `{name}`")));
                };
                if mask.mask.levels != searched.levels
                    || mask.free != searched.start.chars().count()
                {
                    return Err(failed(format!(
                        "mask `{name}` has {} levels and {} free cells; the search's differ",
                        mask.mask.levels, mask.free
                    )));
                }
            }
            for parameter in &search.parameters {
                let name = &parameter.parameter;
                if spec.project.expressions().parameter_id(name).is_none() {
                    return Err(failed(format!("there is no parameter `{name}`")));
                }
                if !(parameter.min.is_finite() && parameter.max.is_finite())
                    || parameter.min >= parameter.max
                {
                    return Err(failed(format!(
                        "`{name}` needs finite bounds, `min` below `max`"
                    )));
                }
            }
            if !(search.tolerance.is_finite() && search.tolerance > 0.0) {
                return Err(failed("the tolerance must be a number above 0".into()));
            }
            if search
                .batch
                .is_some_and(|batch| !(2..=MAX_BATCH).contains(&batch))
            {
                return Err(failed(format!(
                    "a batch must be from 2 to {MAX_BATCH} points"
                )));
            }
        }
        if spec.excitations.is_some() || spec.band.is_some() || spec.values.is_some() {
            return Err(failed(
                "a study runs its setup's whole job at each point; leave out the spec's \
                 `excitations`, `band` and `values`"
                    .into(),
            ));
        }
        if budget == Some(0) {
            return Err(failed("a budget of 0 points runs nothing".into()));
        }
        if let (Some(search), Some(budget)) = (&request.search, budget) {
            let first = search
                .algorithm
                .first_batch(search.dimension(), search.batch);
            if budget < first {
                return Err(failed(format!(
                    "a budget of {budget} points cannot run the search's first batch of \
                     {first}; raise the budget to at least {first}"
                )));
            }
        }
        let verify = match &request.verify {
            None => None,
            Some(verify) => {
                if !(1..=MAX_BATCH).contains(&verify.count) {
                    return Err(failed(format!(
                        "it verifies from 1 to {MAX_BATCH} points of a batch"
                    )));
                }
                if goals.is_empty() {
                    return Err(failed("a study verifies by its goals; it has none".into()));
                }
                Some(self.verify_on(&verify.spec, services)?)
            }
        };
        if let Some(goal) = goals
            .iter()
            .find(|goal| !goal.weight.is_finite() || goal.weight < 0.0)
        {
            return Err(failed(format!(
                "a weight of {} is not a finite number ≥ 0",
                goal.weight
            )));
        }
        let model = spec.model()?;
        let mut job = Job::queued(spec)?;
        let solver = self
            .infos
            .iter()
            .find(|info| info.id == job.solver)
            .ok_or_else(|| JobsError::NoSolver(job.solver.clone()))?;
        check_supported(&model, spec.setup, solver)?;
        let slots = self.slots(services, solver)?;
        let mut spec = spec.clone_spec();
        if request.fixed_mesh {
            if !solver.capabilities.fixed_mesh {
                return Err(failed(format!("{} cannot keep a mesh fixed", solver.name)));
            }
            spec.mesh_lines = Some(self.start_mesh(&spec, request.search.as_ref())?);
        }
        let spec = &spec;

        job.study = true;
        job.optimization = request.optimization;
        job.parts = Some(Vec::new());
        job.state = JobState::Running {
            started_at: Utc::now(),
            progress: Progress {
                message: "waiting for points".into(),
                ..Progress::new(Phase::Solving)
            },
        };
        let mut study = Study::new(goals, budget, request.search.clone());
        study.verify = request.verify.as_ref().map(|verify| verify.count);
        let optimizer = request.search.as_ref().map(|search| {
            search.algorithm.start(
                search.start(),
                search.levels(),
                search.batch,
                search.tolerance,
                search.seed,
            )
        });
        self.store.create(&job, spec)?;
        if let Some(verify) = &request.verify {
            self.store.save_verify_spec(job.id, &verify.spec)?;
        }
        self.store.save_services(job.id, services)?;
        self.store.save_study(job.id, &study)?;
        let open = OpenStudy {
            study,
            spec: spec.clone_spec(),
            slots,
            optimizer,
            batch: Vec::new(),
            dropped: Vec::new(),
            observed: HashSet::new(),
            verify,
            considered: HashSet::new(),
        };
        self.open_study(job, open, true)
    }

    /// Study `old` again from the start: its snapshot, goals, budget,
    /// search, verify setup and fixed mesh, on its job services.
    pub(crate) fn rerun_study(&self, old: &Job) -> Result<Job, JobsError> {
        let id = old.id;
        let study = self.store.study(id)?;
        let mut spec = self.store.spec(id)?;
        let fixed_mesh = spec.mesh_lines.take().is_some();
        let verify = match (study.verify, self.store.verify_spec(id)?) {
            (Some(count), Some(spec)) => Some(VerifySpec { spec, count }),
            _ => None,
        };
        let services = self.store.services(id)?;
        let request = StudySpec {
            spec,
            goals: study.goals,
            budget: study.budget,
            search: study.search,
            verify,
            fixed_mesh,
            optimization: old.optimization,
        };
        self.study(&request, &services)
    }

    /// The mesh lines of `spec` at the search's start, or as it is.
    fn start_mesh(&self, spec: &JobSpec, search: Option<&Search>) -> Result<MeshLines, JobsError> {
        let mut start = spec.clone_spec();
        if let Some(search) = search {
            start.values = Some(search.values(&search.start()));
        }
        let mesh = self.mesh(&start)?;
        let axis = |name: &str| {
            mesh.arrays
                .get(name)
                .and_then(|array| array.array.data.real_values())
                .map(|values| values.into_owned())
                .unwrap_or_default()
        };
        let lines = MeshLines {
            x: axis("x"),
            y: axis("y"),
            z: axis("z"),
        };
        if (0..3).all(|index| lines.axis(index).is_none()) {
            return Err(JobsError::Split(
                "the solver's mesher gives no mesh lines to keep".into(),
            ));
        }
        Ok(lines)
    }

    /// The verify spec `fine` checked, with the workers of `services` its
    /// runs go to.
    fn verify_on(
        &self,
        fine: &JobSpec,
        services: &[String],
    ) -> Result<(JobSpec, Vec<Service>), JobsError> {
        if fine.excitations.is_some() || fine.band.is_some() || fine.values.is_some() {
            return Err(JobsError::Split(
                "the verify spec runs its setup's whole job; leave out its \
                 `excitations`, `band` and `values`"
                    .into(),
            ));
        }
        let job = Job::queued(fine)?;
        let solver = self
            .infos
            .iter()
            .find(|info| info.id == job.solver)
            .ok_or_else(|| JobsError::NoSolver(job.solver.clone()))?;
        check_supported(&fine.model()?, fine.setup, solver)?;
        Ok((fine.clone_spec(), self.slots(services, solver)?))
    }

    /// Continues study `id`, which was cancelled, on the workers of
    /// `services`, by default those it ran on: its record goes on where it stopped, points cut off by
    /// the cancel not counted against its budget, and its algorithm, if
    /// it has one, starts over from its best point. Returns its job,
    /// running.
    pub fn continue_study(&self, id: JobId, services: &[String]) -> Result<Job, JobsError> {
        let failed = |message: &str| JobsError::Split(message.into());
        let mut job = self.study_job(id)?;
        if !matches!(job.state, JobState::Cancelled { .. }) {
            return Err(failed("only a cancelled study continues"));
        }
        let spec = self.store.spec(id)?;
        let mut study = self.store.study(id)?;
        let services = match services {
            [] => &self.store.services(id)?,
            given => given,
        };
        let verify = match (study.verify, self.store.verify_spec(id)?) {
            (None, _) => None,
            (Some(_), Some(fine)) => Some(self.verify_on(&fine, services)?),
            (Some(_), None) => return Err(failed("the study's verify spec is not kept")),
        };
        let solver = self
            .infos
            .iter()
            .find(|info| info.id == job.solver)
            .ok_or_else(|| JobsError::NoSolver(job.solver.clone()))?;
        check_supported(&spec.model()?, spec.setup, solver)?;
        let slots = self.slots(services, solver)?;

        study.closed = false;
        study.converged = false;
        study.stopped = None;
        study.proposal = None;
        for evaluation in &mut study.evaluations {
            if evaluation
                .verified
                .as_ref()
                .is_some_and(|verified| verified.state != EvaluationState::Done)
            {
                evaluation.verified = None;
            }
        }
        if study.room() == 0 {
            return Err(failed("the study's budget has run"));
        }
        let optimizer = study.search.as_ref().map(|search| {
            let best = study.best.or_else(|| {
                (0..study.evaluations.len())
                    .filter(|&index| study.evaluations[index].cost.is_some())
                    .min_by(|&a, &b| {
                        let cost = |index: usize| study.evaluations[index].cost.unwrap();
                        cost(a).total_cmp(&cost(b))
                    })
            });
            let start = best
                .and_then(|index| search.point(&study.evaluations[index].values))
                .unwrap_or_else(|| search.start());
            // Another seed, so a random search does not repeat itself.
            let seed = search.seed.wrapping_add(study.evaluations.len() as u64);
            search
                .algorithm
                .start(start, search.levels(), search.batch, search.tolerance, seed)
        });
        job.state = JobState::Running {
            started_at: Utc::now(),
            progress: Progress {
                message: "continuing".into(),
                ..Progress::new(Phase::Solving)
            },
        };
        self.store.save_study(id, &study)?;
        let open = OpenStudy {
            observed: (0..study.evaluations.len()).collect(),
            study,
            spec,
            slots,
            optimizer,
            batch: Vec::new(),
            dropped: Vec::new(),
            verify,
            considered: HashSet::new(),
        };
        self.open_study(job, open, false)
    }

    /// Opens study `job`, running, and follows it on its own thread. A
    /// `new` one is dropped from the store if the service is stopping.
    fn open_study(&self, job: Job, open: OpenStudy, new: bool) -> Result<Job, JobsError> {
        let failed = |message: String| JobsError::Split(message);
        let manager = self
            .me
            .upgrade()
            .ok_or_else(|| failed("the job service is stopping".into()))?;
        let cancel = Arc::new(AtomicBool::new(false));
        // A study's thread takes the studies' lock, then the queue's, to
        // queue its points: never the other way round here.
        {
            let mut studies = self.studies.lock().unwrap();
            if studies.contains_key(&job.id) {
                return Err(failed(format!("study {} is running", job.id)));
            }
            studies.insert(job.id, open);
        }
        {
            let mut queue = self.queue.lock().unwrap();
            let refused = if queue.active.contains_key(&job.id) {
                Some((format!("study {} is running", job.id), false))
            } else if queue.stopping {
                Some(("the job service is stopping".to_string(), new))
            } else {
                queue.active.insert(
                    job.id,
                    super::Active {
                        job: job.clone(),
                        cancel: cancel.clone(),
                        gpu: None,
                        running: None,
                    },
                );
                None
            };
            drop(queue);
            if let Some((message, delete)) = refused {
                self.studies.lock().unwrap().remove(&job.id);
                if delete {
                    let _ = self.store.delete(job.id);
                }
                return Err(failed(message));
            }
        }
        self.save_and_publish(&job);
        let id = job.id;
        let handle = std::thread::Builder::new()
            .name(format!("study-{id}"))
            .spawn(move || manager.follow_study(id, cancel))
            .expect("failed to start a study's thread");
        self.coordinators.lock().unwrap().push(handle);
        Ok(job)
    }

    /// Runs `points` in study `id`, each a job with its parameter values;
    /// every point's values are checked before any runs. Returns the
    /// study's record with them. An algorithm learns from them too.
    pub fn evaluate(
        &self,
        id: JobId,
        points: Vec<Vec<ParameterValue>>,
    ) -> Result<Study, JobsError> {
        let mut studies = self.studies.lock().unwrap();
        let Some(open) = studies.get_mut(&id) else {
            drop(studies);
            return Err(self.not_open(id));
        };
        let first = open.study.evaluations.len();
        let parts = self.queue_points(id, open, points, false)?;
        let study = open.study.clone();
        drop(studies);
        self.queued(id, first, parts, &study);
        Ok(study)
    }

    /// Runs the batch study `id`'s algorithm proposed, as `points` changed
    /// it, or as proposed: points in place of proposed ones stand for them,
    /// proposed points left out count as failed, and points beyond them
    /// run as the client's own. Returns the record.
    pub fn approve(
        &self,
        id: JobId,
        points: Option<Vec<Vec<ParameterValue>>>,
    ) -> Result<Study, JobsError> {
        let failed = |message: String| JobsError::Split(message);
        let mut studies = self.studies.lock().unwrap();
        let Some(open) = studies.get_mut(&id) else {
            drop(studies);
            return Err(self.not_open(id));
        };
        let Some(proposal) = open.study.proposal.clone() else {
            return Err(failed("the study proposes no batch to approve".into()));
        };
        let points = points.unwrap_or_else(|| proposal.clone());
        let first = open.study.evaluations.len();
        let parts = match points.is_empty() {
            true => Vec::new(),
            false => self.queue_points(id, open, points.clone(), true)?,
        };
        let search = open.study.search.clone().expect("a proposal has a search");
        let kept = points.len().min(proposal.len());
        open.batch = (first..first + kept).collect();
        open.dropped = proposal[kept..]
            .iter()
            .filter_map(|values| search.point(values))
            .collect();
        for evaluation in &mut open.study.evaluations[first + kept..first + points.len()] {
            evaluation.proposed = false;
        }
        open.study.proposal = None;
        let study = open.study.clone();
        drop(studies);
        if let Err(error) = self.store.save_study(id, &study) {
            tracing::error!("saving study {id} failed: {error}");
        }
        self.queued(id, first, parts, &study);
        Ok(study)
    }

    /// Queues `points` as study `id`'s next evaluations, after checking
    /// them all: its parts.
    fn queue_points(
        &self,
        id: JobId,
        open: &mut OpenStudy,
        points: Vec<Vec<ParameterValue>>,
        proposed: bool,
    ) -> Result<Vec<Part>, JobsError> {
        let failed = |message: String| JobsError::Split(message);
        if points.is_empty() || points.len() > MAX_BATCH {
            return Err(failed(format!(
                "evaluate from 1 to {MAX_BATCH} points at once"
            )));
        }
        let room = open.study.room();
        if points.len() > room {
            return Err(failed(match open.study.closed {
                true => "the study is closed".into(),
                false => format!("the study's budget leaves room for {room} more points"),
            }));
        }
        let first = open.study.evaluations.len();
        let mut specs = Vec::with_capacity(points.len());
        for (offset, values) in points.into_iter().enumerate() {
            let mut spec = open.spec.clone_spec();
            spec.values = Some(values);
            spec.part_of = Some(id);
            spec.project()
                .map_err(|error| failed(format!("point {}: {error}", first + offset)))?;
            specs.push(spec);
        }
        let runs = open.spec.runs(&open.spec.model()?);
        let mut parts = Vec::with_capacity(specs.len());
        for spec in specs {
            let slot = &open.slots[open.study.evaluations.len() % open.slots.len()];
            let (job, service) = self.queue_part(&spec, slot)?;
            let values = spec.values.unwrap_or_default();
            open.study.evaluations.push(Evaluation {
                values: values.clone(),
                job,
                service: service.clone(),
                state: EvaluationState::Queued,
                told: Told::new(),
                report: None,
                cost: None,
                proposed,
                cost_told: false,
                error: None,
                corrected_by: None,
                verified: None,
            });
            parts.push(Part {
                job,
                excitations: runs.clone(),
                band: None,
                service,
                values: Some(values),
            });
        }
        if let Err(error) = self.store.save_study(id, &open.study) {
            tracing::error!("saving study {id} failed: {error}");
        }
        Ok(parts)
    }

    /// Adds newly queued points to study `id`'s job and says so.
    fn queued(&self, id: JobId, first: usize, parts: Vec<Part>, study: &Study) {
        let job = {
            let mut queue = self.queue.lock().unwrap();
            queue.active.get_mut(&id).map(|active| {
                active.job.parts.get_or_insert_default().extend(parts);
                active.job.clone()
            })
        };
        if let Some(job) = job {
            self.save_and_publish(&job);
        }
        for index in first..study.evaluations.len() {
            self.publish_evaluation(id, index, study);
        }
    }

    /// Lets study `id`'s algorithm learn from points that have been
    /// scored or have failed, and ask for its next batch once it is told
    /// the last: run at once, or proposed for approval. It closes the study
    /// once it has converged, or when the budget cannot take its batch.
    fn drive(&self, id: JobId) {
        let mut studies = self.studies.lock().unwrap();
        let Some(open) = studies.get_mut(&id) else {
            return;
        };
        let (Some(optimizer), Some(search)) = (open.optimizer.as_mut(), open.study.search.clone())
        else {
            return;
        };
        let settled = |evaluation: &Evaluation| {
            matches!(
                evaluation.state,
                EvaluationState::Done | EvaluationState::Failed | EvaluationState::Cancelled
            )
        };
        let cost = |evaluation: &Evaluation| evaluation.cost.unwrap_or(f64::INFINITY);
        let evaluations = &open.study.evaluations;
        // A batch whose points were all dropped is told at once.
        let told = !open.batch.is_empty() || !open.dropped.is_empty();
        if told && open.batch.iter().all(|&i| settled(&evaluations[i])) {
            let mut told: Vec<(Vec<f64>, f64)> = Vec::new();
            for &index in &open.batch {
                let evaluation = &evaluations[index];
                if let Some(point) = search.point(&evaluation.values) {
                    told.push((point, cost(evaluation)));
                }
            }
            told.extend(open.dropped.drain(..).map(|point| (point, f64::INFINITY)));
            optimizer.tell(told);
            open.observed.extend(open.batch.drain(..));
        }
        for (index, evaluation) in evaluations.iter().enumerate() {
            if settled(evaluation)
                && !open.batch.contains(&index)
                && open.observed.insert(index)
                && let Some(point) = search.point(&evaluation.values)
            {
                optimizer.observe(&point, cost(evaluation));
            }
        }
        // The batch's best are queued for verifying first, ahead of the
        // next batch, so their corrections come in time for it.
        if !open.batch.is_empty()
            || !open.dropped.is_empty()
            || open.study.proposal.is_some()
            || open.study.closed
            || (open.verify.is_some()
                && !open.study.met
                && !candidates(&open.study, &open.batch, &open.considered).is_empty())
        {
            return;
        }
        let close = |open: &mut OpenStudy, stop: Stop| {
            open.study.closed = true;
            open.study.converged = stop == Stop::Converged;
            open.study.stopped = Some(stop);
        };
        if optimizer.converged() {
            close(open, Stop::Converged);
        } else {
            let points = optimizer.ask();
            if points.is_empty() {
                return;
            }
            let room = open.study.room();
            if points.len() > room {
                let stop = match room {
                    0 => Stop::Budget,
                    room => Stop::Batch {
                        needed: points.len(),
                        room,
                    },
                };
                close(open, stop);
            } else {
                let values: Vec<_> = points.iter().map(|point| search.values(point)).collect();
                if search.assisted {
                    open.study.proposal = Some(values);
                } else {
                    let first = open.study.evaluations.len();
                    match self.queue_points(id, open, values, true) {
                        Ok(parts) => {
                            open.batch = (first..open.study.evaluations.len()).collect();
                            let study = open.study.clone();
                            drop(studies);
                            self.queued(id, first, parts, &study);
                            return;
                        }
                        // Points it cannot run end its search.
                        Err(error) => {
                            tracing::warn!("study {id}'s algorithm stopped: {error}");
                            close(
                                open,
                                Stop::Failed {
                                    error: error.to_string(),
                                },
                            );
                        }
                    }
                }
            }
        }
        let study = open.study.clone();
        drop(studies);
        if let Err(error) = self.store.save_study(id, &study) {
            tracing::error!("saving study {id} failed: {error}");
        }
    }

    /// Tells study `id` about evaluation `index`: values of its `told`
    /// measures, and or its whole cost, which then stands for its goals'.
    /// A point that waits for them is scored. Works on an ended study's
    /// record too. Returns the evaluation.
    pub fn tell(
        &self,
        id: JobId,
        index: usize,
        told: Told,
        cost: Option<f64>,
    ) -> Result<Evaluation, JobsError> {
        let failed = |message: String| JobsError::Split(message);
        if let Some((name, value)) = told.iter().find(|(_, value)| !value.is_finite()) {
            return Err(failed(format!("'{name}' is {value}, not a finite number")));
        }
        if cost.is_some_and(|cost| !cost.is_finite()) {
            return Err(failed("a cost must be a finite number".into()));
        }
        let change = |study: &mut Study| -> Result<Evaluation, JobsError> {
            let count = study.evaluations.len();
            let evaluation = study
                .evaluations
                .get_mut(index)
                .ok_or_else(|| failed(format!("the study has {count} evaluations")))?;
            match &evaluation.state {
                EvaluationState::Queued | EvaluationState::Running => {
                    return Err(failed(format!("evaluation {index} has not run yet")));
                }
                EvaluationState::Failed | EvaluationState::Cancelled => {
                    return Err(failed(format!(
                        "evaluation {index} did not finish: {}",
                        evaluation.error.as_deref().unwrap_or("")
                    )));
                }
                _ => {}
            }
            evaluation.told.extend(told.clone());
            if let Some(cost) = cost {
                evaluation.cost = Some(cost);
                evaluation.cost_told = true;
            }
            Ok(evaluation.clone())
        };
        let open = {
            let mut studies = self.studies.lock().unwrap();
            match studies.get_mut(&id) {
                Some(open) => Some((change(&mut open.study)?, open.study.goals.clone())),
                None => None,
            }
        };
        if let Some((evaluation, goals)) = open {
            let scored = self.score(&goals, evaluation);
            return Ok(self.put_scored(id, index, scored));
        }
        // An ended study: its record alone.
        self.study_job(id)?;
        let mut study = self.store.study(id)?;
        let evaluation = change(&mut study)?;
        let mut scored = self.score(&study.goals, evaluation);
        settle_values(&study, &mut scored, false);
        study.evaluations[index] = scored.clone();
        study.rank();
        self.store.save_study(id, &study)?;
        self.publish_evaluation(id, index, &study);
        Ok(scored)
    }

    /// Closes study `id`: it takes no more points, drops a batch waiting
    /// for approval, and finishes once those it has have run.
    pub fn close_study(&self, id: JobId) -> Result<Study, JobsError> {
        let mut studies = self.studies.lock().unwrap();
        let Some(open) = studies.get_mut(&id) else {
            drop(studies);
            return Err(self.not_open(id));
        };
        open.study.closed = true;
        open.study.stopped.get_or_insert(Stop::Closed);
        open.study.proposal = None;
        self.store.save_study(id, &open.study)?;
        Ok(open.study.clone())
    }

    /// Study `id`'s record.
    pub fn study_record(&self, id: JobId) -> Result<Study, JobsError> {
        if let Some(open) = self.studies.lock().unwrap().get(&id) {
            return Ok(open.study.clone());
        }
        self.study_job(id)?;
        Ok(self.store.study(id)?)
    }

    /// Job `id`, which must be a study.
    fn study_job(&self, id: JobId) -> Result<Job, JobsError> {
        let job = self.job(id)?;
        match job.study {
            true => Ok(job),
            false => Err(JobsError::NotStudy(id)),
        }
    }

    /// Why study `id` takes no points: not a study, or ended.
    fn not_open(&self, id: JobId) -> JobsError {
        match self.study_job(id) {
            Ok(_) => JobsError::Ended(id),
            Err(error) => error,
        }
    }

    /// `evaluation` scored, once its job has finished: by a told cost, by
    /// its goals, or waiting for what the client must tell.
    fn score(&self, goals: &[Goal], mut evaluation: Evaluation) -> Evaluation {
        if evaluation.cost_told {
            evaluation.state = EvaluationState::Done;
            return evaluation;
        }
        let missing = Study::missing(goals, &evaluation.told);
        if !missing.is_empty() || goals.is_empty() {
            evaluation.state = EvaluationState::Waiting {
                told: missing,
                cost: goals.is_empty(),
            };
            return evaluation;
        }
        let measured: Result<GoalReport, String> = match &evaluation.service {
            None => self
                .store
                .goals(evaluation.job, None, goals, &evaluation.told)
                .map_err(|error| error.to_string()),
            Some(service) => self.peers.post(
                &format!("{service}/api/jobs/{}/goals", evaluation.job),
                &GoalsBody {
                    goals,
                    told: &evaluation.told,
                },
                200,
            ),
        };
        match measured {
            Ok(report) => {
                evaluation.cost = Some(report.cost);
                evaluation.report = Some(report);
                evaluation.state = EvaluationState::Done;
            }
            Err(error) => {
                evaluation.error = Some(format!("measuring its goals failed: {error}"));
                evaluation.state = EvaluationState::Failed;
            }
        }
        evaluation
    }

    /// Changes evaluation `index` of open study `id`, then saves and
    /// publishes the record.
    fn update(&self, id: JobId, index: usize, change: impl FnOnce(&mut Evaluation)) {
        self.update_study(id, index, |study| change(&mut study.evaluations[index]));
    }

    /// Puts evaluation `index` of open study `id` as scored, its goals
    /// corrected by the nearest verified point where the study verifies.
    /// Returns it.
    fn put_scored(&self, id: JobId, index: usize, mut scored: Evaluation) -> Evaluation {
        let mut put = scored.clone();
        self.update_study(id, index, |study| {
            settle_values(study, &mut scored, true);
            study.evaluations[index] = scored;
            put = study.evaluations[index].clone();
        });
        put
    }

    /// Changes open study `id` about its evaluation `index`, then saves
    /// and publishes the record.
    fn update_study(&self, id: JobId, index: usize, change: impl FnOnce(&mut Study)) {
        let study = {
            let mut studies = self.studies.lock().unwrap();
            let Some(open) = studies.get_mut(&id) else {
                return;
            };
            change(&mut open.study);
            open.study.rank();
            open.study.clone()
        };
        if let Err(error) = self.store.save_study(id, &study) {
            tracing::error!("saving study {id} failed: {error}");
        }
        self.publish_evaluation(id, index, &study);
    }

    /// Scores evaluation `index` of open study `id`, whose `run` has
    /// finished: the point, or its verification.
    fn scored(&self, id: JobId, index: usize, run: Run) {
        let found = {
            let studies = self.studies.lock().unwrap();
            studies.get(&id).map(|open| {
                (
                    open.study.goals.clone(),
                    open.study.evaluations[index].clone(),
                )
            })
        };
        let Some((goals, evaluation)) = found else {
            return;
        };
        match run {
            Run::Point => {
                self.put_scored(id, index, self.score(&goals, evaluation));
            }
            Run::Verify => {
                let Some(verified) = evaluation.verified.clone() else {
                    return;
                };
                let fine = self.score(
                    &goals,
                    Evaluation {
                        job: verified.job,
                        service: verified.service,
                        cost: None,
                        cost_told: false,
                        report: None,
                        error: None,
                        ..evaluation
                    },
                );
                self.update(id, index, |evaluation| {
                    if let Some(verified) = &mut evaluation.verified {
                        verified.state = fine.state;
                        verified.report = fine.report;
                        verified.cost = fine.cost;
                        verified.error = fine.error;
                    }
                });
            }
        }
    }

    /// Closes open study `id` once its best point meets every goal: a
    /// cost of 0 that nothing can better.
    fn close_if_met(&self, id: JobId) {
        let study = {
            let mut studies = self.studies.lock().unwrap();
            let Some(open) = studies.get_mut(&id) else {
                return;
            };
            if open.study.met || !open.study.best_meets_goals() {
                return;
            }
            open.study.met = true;
            open.study.closed = true;
            open.study.stopped = Some(Stop::Met);
            open.study.proposal = None;
            open.study.clone()
        };
        if let Err(error) = self.store.save_study(id, &study) {
            tracing::error!("saving study {id} failed: {error}");
        }
    }

    /// Reruns on the verify setup the best points of open study `id` that
    /// have been scored since it last looked, up to its count, if they
    /// beat the best verified (the first, whatever its cost). Points not
    /// chosen drop their goals' values.
    fn verify_best(&self, id: JobId) {
        let mut studies = self.studies.lock().unwrap();
        let Some(open) = studies.get_mut(&id) else {
            return;
        };
        let Some((spec, slots)) = &open.verify else {
            return;
        };
        if open.study.met {
            return;
        }
        let mut candidates = candidates(&open.study, &open.batch, &open.considered);
        let evaluations = &open.study.evaluations;
        if candidates.is_empty() {
            return;
        }
        let cost = |index: &usize| evaluations[*index].cost.unwrap_or(f64::INFINITY);
        candidates.sort_by(|a, b| cost(a).total_cmp(&cost(b)));
        let started = evaluations
            .iter()
            .any(|evaluation| evaluation.verified.is_some());
        let bar = evaluations
            .iter()
            .filter_map(|evaluation| evaluation.verified.as_ref()?.cost)
            .fold(f64::INFINITY, f64::min);
        let chosen: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|index| !started || cost(index) < bar)
            .take(open.study.verify.unwrap_or(1))
            .collect();
        let runs = match chosen.is_empty() {
            true => Vec::new(),
            false => match spec.model() {
                Ok(model) => spec.runs(&model),
                Err(error) => {
                    tracing::warn!("study {id} cannot verify: {error}");
                    return;
                }
            },
        };
        let mut verifications = evaluations
            .iter()
            .filter(|evaluation| evaluation.verified.is_some())
            .count();
        let mut parts = Vec::new();
        for &index in &chosen {
            let values = open.study.evaluations[index].values.clone();
            let mut fine = spec.clone_spec();
            fine.values = Some(values.clone());
            fine.part_of = Some(id);
            match self.queue_part(&fine, &slots[verifications % slots.len()]) {
                Ok((job, service)) => {
                    verifications += 1;
                    open.study.evaluations[index].verified = Some(Verified {
                        job,
                        service: service.clone(),
                        state: EvaluationState::Queued,
                        report: None,
                        cost: None,
                        error: None,
                    });
                    parts.push(Part {
                        job,
                        excitations: runs.clone(),
                        band: None,
                        service,
                        values: Some(values),
                    });
                }
                Err(error) => tracing::warn!("study {id} could not verify point {index}: {error}"),
            }
        }
        for &index in &candidates {
            open.considered.insert(index);
            if open.study.evaluations[index].verified.is_none() {
                strip(open.study.evaluations[index].report.as_mut());
            }
        }
        let study = open.study.clone();
        drop(studies);
        if let Err(error) = self.store.save_study(id, &study) {
            tracing::error!("saving study {id} failed: {error}");
        }
        if !parts.is_empty() {
            let job = {
                let mut queue = self.queue.lock().unwrap();
                queue.active.get_mut(&id).map(|active| {
                    active.job.parts.get_or_insert_default().extend(parts);
                    active.job.clone()
                })
            };
            if let Some(job) = job {
                self.save_and_publish(&job);
            }
        }
        for index in chosen {
            self.publish_evaluation(id, index, &study);
        }
    }

    fn publish_evaluation(&self, id: JobId, index: usize, study: &Study) {
        let _ = self
            .notifications
            .send(Arc::new(Notification::StudyEvaluation(Box::new(
                StudyEvaluation {
                    job_id: id,
                    index,
                    evaluation: study.evaluations[index].clone(),
                    best: study.best,
                },
            ))));
    }

    /// Follows a study's points as they are added: scores each once its
    /// job finishes, fails it when its job does not. The study finishes
    /// once it is over (closed or at its budget, every point run), and is
    /// cancelled with its running points.
    fn follow_study(&self, id: JobId, cancel: Arc<AtomicBool>) {
        let Ok(mut job) = self.job(id) else {
            return;
        };
        let JobState::Running { started_at, .. } = job.state else {
            return;
        };
        // When each run on another service was last asked about, and last
        // answered.
        let mut asked: HashMap<(usize, Run), Instant> = HashMap::new();
        let mut answered: HashMap<(usize, Run), Instant> = HashMap::new();
        let mut published = String::new();
        let state = loop {
            let pending: Vec<(usize, Run, Part, EvaluationState)> = {
                let studies = self.studies.lock().unwrap();
                let Some(open) = studies.get(&id) else {
                    return;
                };
                let part = |job, service: &Option<String>| Part {
                    job,
                    excitations: Vec::new(),
                    band: None,
                    service: service.clone(),
                    values: None,
                };
                let mut pending = Vec::new();
                for (index, evaluation) in open.study.evaluations.iter().enumerate() {
                    if !evaluation.state.ran() {
                        let run = part(evaluation.job, &evaluation.service);
                        pending.push((index, Run::Point, run, evaluation.state.clone()));
                    }
                    if let Some(verified) = &evaluation.verified
                        && !verified.state.ran()
                    {
                        let run = part(verified.job, &verified.service);
                        pending.push((index, Run::Verify, run, verified.state.clone()));
                    }
                }
                pending
            };
            let cancelled = cancel.load(Ordering::Relaxed);
            if !cancelled {
                self.close_if_met(id);
                self.drive(id);
                self.verify_best(id);
            }
            for (index, run, part, state) in &pending {
                let key = (*index, *run);
                if part.service.is_some()
                    && asked
                        .get(&key)
                        .is_some_and(|at| at.elapsed() < REMOTE_INTERVAL)
                {
                    continue;
                }
                asked.insert(key, Instant::now());
                let set_state = |state: EvaluationState, why: Option<String>| {
                    self.update(id, *index, |evaluation| match run {
                        Run::Point => {
                            evaluation.state = state;
                            evaluation.error = why;
                        }
                        Run::Verify => {
                            if let Some(verified) = &mut evaluation.verified {
                                verified.state = state;
                                verified.error = why;
                            }
                        }
                    })
                };
                let fail = |why: String| set_state(EvaluationState::Failed, Some(why));
                match self.part_job(part) {
                    Ok(Some(job)) => {
                        answered.insert(key, Instant::now());
                        match job.state {
                            JobState::Queued => {}
                            JobState::Running { .. } => {
                                if *state == EvaluationState::Queued {
                                    set_state(EvaluationState::Running, None);
                                }
                            }
                            JobState::Finished { .. } => self.scored(id, *index, *run),
                            JobState::Failed { error, .. } => fail(format!("failed: {error}")),
                            JobState::Cancelled { .. } => {
                                set_state(EvaluationState::Cancelled, Some("was cancelled".into()))
                            }
                        }
                    }
                    Ok(None) => fail("was deleted".into()),
                    Err(error) => {
                        let since = *answered.entry(key).or_insert_with(Instant::now);
                        if since.elapsed() >= UNREACHABLE {
                            fail(format!("could not be followed for a minute: {error}"));
                        }
                    }
                }
            }

            if cancelled {
                for (_, _, part, _) in &pending {
                    self.cancel_part(part);
                }
                if pending.is_empty() {
                    break match self.queue.lock().unwrap().stopping {
                        true => interrupted_state(),
                        false => JobState::Cancelled {
                            finished_at: Utc::now(),
                        },
                    };
                }
            } else {
                let (over, message, record) = {
                    let mut studies = self.studies.lock().unwrap();
                    let Some(open) = studies.get_mut(&id) else {
                        return;
                    };
                    let over = open.over();
                    // Over without being closed: every point its budget
                    // allows was asked for.
                    let budget = over && open.study.stopped.is_none();
                    if budget {
                        open.study.stopped = Some(Stop::Budget);
                    }
                    (
                        over,
                        summary(&open.study),
                        budget.then(|| open.study.clone()),
                    )
                };
                if let Some(study) = record
                    && let Err(error) = self.store.save_study(id, &study)
                {
                    tracing::warn!("study {id}'s record was not saved: {error}");
                }
                if over {
                    break JobState::Finished {
                        started_at,
                        finished_at: Utc::now(),
                    };
                }
                if message != published {
                    self.progress(
                        id,
                        &Progress {
                            message: message.clone(),
                            ..Progress::new(Phase::Solving)
                        },
                    );
                    published = message;
                }
            }
            std::thread::sleep(FOLLOW_INTERVAL);
        };

        let open = self.studies.lock().unwrap().remove(&id);
        if let Some(open) = open
            && let Err(error) = self.store.save_study(id, &open.study)
        {
            tracing::error!("saving study {id} failed: {error}");
        }
        if let Some(active) = self.queue.lock().unwrap().active.get(&id) {
            job = active.job.clone();
        }
        job.state = state;
        self.save(&job);
        self.queue.lock().unwrap().active.remove(&id);
        self.publish_job(&job);
    }
}

/// `scored`'s goals as the study keeps them: where it verifies, its cost
/// corrected (when `correct`); where it does not, without their values.
fn settle_values(study: &Study, scored: &mut Evaluation, correct: bool) {
    match study.verify {
        None => strip(scored.report.as_mut()),
        Some(_) => {
            if correct && scored.state == EvaluationState::Done && !scored.cost_told {
                study.correct(scored);
            }
        }
    }
}

/// `report` without its goals' values.
fn strip(report: Option<&mut GoalReport>) {
    for goal in report.into_iter().flat_map(|report| &mut report.goals) {
        goal.values = Vec::new();
    }
}

/// A study's progress: its points by state, and the best cost.
fn summary(study: &Study) -> String {
    let count = |wanted: fn(&EvaluationState) -> bool| {
        study
            .evaluations
            .iter()
            .filter(|evaluation| wanted(&evaluation.state))
            .count()
    };
    let scored = count(|state| matches!(state, EvaluationState::Done));
    let running = count(|state| !state.ran());
    let mut message = match study.evaluations.len() {
        0 => "waiting for points".to_owned(),
        n => format!("{scored} of {n} points scored, {running} running"),
    };
    let verified = study
        .evaluations
        .iter()
        .filter(|evaluation| evaluation.verified.is_some())
        .count();
    if verified > 0 {
        message.push_str(&format!("; {verified} verified"));
    }
    if let Some(cost) = study
        .best
        .and_then(|best| study.ranked_cost(&study.evaluations[best]))
    {
        let verified = if study.verify.is_some() {
            " verified"
        } else {
            ""
        };
        message.push_str(&format!(";{verified} best cost {cost:.4}"));
    }
    if study.met {
        message.push_str("; every goal met");
    }
    if let Some(proposal) = &study.proposal {
        message.push_str(&format!(
            "; {} proposed points wait for approval",
            proposal.len()
        ));
    }
    if study.converged {
        message.push_str("; converged");
    }
    message
}

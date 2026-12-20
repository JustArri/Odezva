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
        Job, JobId, JobSpec, JobState, ParameterValue, Phase, Progress,
        goals::{Goal, GoalReport, Told},
        optimize::Optimizer,
        solver::check_supported,
        study::{Evaluation, EvaluationState, Study, StudySpec},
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
            if search.parameters.is_empty() {
                return Err(failed("a search varies at least one parameter".into()));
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
        let manager = self
            .me
            .upgrade()
            .ok_or_else(|| failed("the job service is stopping".into()))?;

        job.study = true;
        job.parts = Some(Vec::new());
        job.state = JobState::Running {
            started_at: Utc::now(),
            progress: Progress {
                message: "waiting for points".into(),
                ..Progress::new(Phase::Solving)
            },
        };
        let study = Study::new(goals, budget, request.search.clone());
        let optimizer = request.search.as_ref().map(|search| {
            search
                .algorithm
                .start(search.start(), search.batch, search.tolerance, search.seed)
        });
        self.store.create(&job, spec)?;
        self.store.save_study(job.id, &study)?;
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut queue = self.queue.lock().unwrap();
            if queue.stopping {
                drop(queue);
                let _ = self.store.delete(job.id);
                return Err(failed("the job service is stopping".into()));
            }
            queue.active.insert(
                job.id,
                super::Active {
                    job: job.clone(),
                    cancel: cancel.clone(),
                },
            );
            self.studies.lock().unwrap().insert(
                job.id,
                OpenStudy {
                    study,
                    spec: spec.clone_spec(),
                    slots,
                    optimizer,
                    batch: Vec::new(),
                    dropped: Vec::new(),
                    observed: HashSet::new(),
                },
            );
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
                EvaluationState::Done | EvaluationState::Failed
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
        if !open.batch.is_empty()
            || !open.dropped.is_empty()
            || open.study.proposal.is_some()
            || open.study.closed
        {
            return;
        }
        let close = |open: &mut OpenStudy, converged: bool| {
            open.study.closed = true;
            open.study.converged = converged;
        };
        if optimizer.converged() {
            close(open, true);
        } else {
            let points = optimizer.ask();
            if points.is_empty() {
                return;
            }
            if points.len() > open.study.room() {
                close(open, false);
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
                            close(open, false);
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
                EvaluationState::Failed => {
                    return Err(failed(format!(
                        "evaluation {index} failed: {}",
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
            self.update(id, index, |entry| *entry = scored.clone());
            return Ok(scored);
        }
        // An ended study: its record alone.
        self.study_job(id)?;
        let mut study = self.store.study(id)?;
        let evaluation = change(&mut study)?;
        let scored = self.score(&study.goals, evaluation);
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
        let study = {
            let mut studies = self.studies.lock().unwrap();
            let Some(open) = studies.get_mut(&id) else {
                return;
            };
            change(&mut open.study.evaluations[index]);
            open.study.rank();
            open.study.clone()
        };
        if let Err(error) = self.store.save_study(id, &study) {
            tracing::error!("saving study {id} failed: {error}");
        }
        self.publish_evaluation(id, index, &study);
    }

    fn publish_evaluation(&self, id: JobId, index: usize, study: &Study) {
        let _ = self
            .notifications
            .send(Arc::new(Notification::StudyEvaluation(StudyEvaluation {
                job_id: id,
                index,
                evaluation: study.evaluations[index].clone(),
                best: study.best,
            })));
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
        // When each point on another service was last asked about, and
        // last answered.
        let mut asked: HashMap<usize, Instant> = HashMap::new();
        let mut answered: HashMap<usize, Instant> = HashMap::new();
        let mut published = String::new();
        let state = loop {
            let pending: Vec<(usize, Part, EvaluationState)> = {
                let studies = self.studies.lock().unwrap();
                let Some(open) = studies.get(&id) else {
                    return;
                };
                open.study
                    .evaluations
                    .iter()
                    .enumerate()
                    .filter(|(_, evaluation)| !evaluation.state.ran())
                    .map(|(index, evaluation)| {
                        let part = Part {
                            job: evaluation.job,
                            excitations: Vec::new(),
                            band: None,
                            service: evaluation.service.clone(),
                            values: None,
                        };
                        (index, part, evaluation.state.clone())
                    })
                    .collect()
            };
            let cancelled = cancel.load(Ordering::Relaxed);
            if !cancelled {
                self.drive(id);
            }
            for (index, part, state) in &pending {
                if part.service.is_some()
                    && asked
                        .get(index)
                        .is_some_and(|at| at.elapsed() < REMOTE_INTERVAL)
                {
                    continue;
                }
                asked.insert(*index, Instant::now());
                let fail = |why: String| {
                    self.update(id, *index, |evaluation| {
                        evaluation.state = EvaluationState::Failed;
                        evaluation.error = Some(why);
                    })
                };
                match self.part_job(part) {
                    Ok(Some(point)) => {
                        answered.insert(*index, Instant::now());
                        match point.state {
                            JobState::Queued => {}
                            JobState::Running { .. } => {
                                if *state == EvaluationState::Queued {
                                    self.update(id, *index, |evaluation| {
                                        evaluation.state = EvaluationState::Running;
                                    });
                                }
                            }
                            JobState::Finished { .. } => {
                                let found = {
                                    let studies = self.studies.lock().unwrap();
                                    studies.get(&id).map(|open| {
                                        (
                                            open.study.goals.clone(),
                                            open.study.evaluations[*index].clone(),
                                        )
                                    })
                                };
                                if let Some((goals, evaluation)) = found {
                                    let scored = self.score(&goals, evaluation);
                                    self.update(id, *index, |evaluation| *evaluation = scored);
                                }
                            }
                            JobState::Failed { error, .. } => fail(format!("failed: {error}")),
                            JobState::Cancelled { .. } => fail("was cancelled".into()),
                        }
                    }
                    Ok(None) => fail("was deleted".into()),
                    Err(error) => {
                        let since = *answered.entry(*index).or_insert_with(Instant::now);
                        if since.elapsed() >= UNREACHABLE {
                            fail(format!("could not be followed for a minute: {error}"));
                        }
                    }
                }
            }

            if cancelled {
                for (_, part, _) in &pending {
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
                let (over, message) = {
                    let studies = self.studies.lock().unwrap();
                    let Some(open) = studies.get(&id) else {
                        return;
                    };
                    (open.study.over(), summary(&open.study))
                };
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
    if let Some(cost) = study.best.and_then(|best| study.evaluations[best].cost) {
        message.push_str(&format!("; best cost {cost:.4}"));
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

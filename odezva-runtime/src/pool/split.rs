//! Split jobs: one job's runs divided into parts, each a job of its own
//! on this job service or another, followed by a thread that joins their
//! results once all have finished. See `book/src/design/split-jobs.md`.

use super::{Active, JobManager, JobsError, PROGRESS_INTERVAL, interrupted_state};
use crate::{
    jobs::{
        BandSlice, Job, JobId, JobSpec, JobState, Part, Phase, Progress, SplitBy,
        bands::{join_bands, joins_by_band, single_frequency},
        network::join_columns,
        npy,
        results::{Array, ArrayRef, Dtype, Location, OutputData, OutputResult, Results, SMatrix},
        solver::check_supported,
        store::{Owner, StoreError, dataset_url},
    },
    peers::base,
};
use chrono::Utc;
use odezva_core::data::{capability::SolverInfo, excitation::ExcitationId};
use serde::Deserialize;
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub(super) mod adapt;
pub(super) mod study;
mod sweep;

/// Bytes: by default, a part's arrays up to 1 MB are copied into its split
/// job.
pub(super) const COPY_LIMIT: u64 = 1 << 20;

/// How often a split job looks at its parts here.
const FOLLOW_INTERVAL: Duration = Duration::from_millis(20);

/// How often it asks another job service about a part there.
const REMOTE_INTERVAL: Duration = Duration::from_secs(1);

/// How long another job service may not answer before its part counts as
/// failed.
const UNREACHABLE: Duration = Duration::from_secs(60);

/// What a split job needs of another job service's status.
#[derive(Deserialize)]
struct PeerStatus {
    version: String,
    instance: String,
    workers: usize,
}

/// Where a part runs: here, or on the job service at an address.
#[derive(Clone, PartialEq)]
enum Service {
    Here,
    At(String),
}

/// What a split job knows of a part.
enum Seen {
    Job(Box<Job>),
    /// Gone, or not answering for too long: why.
    Lost(String),
}

impl JobManager {
    /// Sets the size up to which a part's arrays are copied into its split
    /// job, in bytes.
    pub fn set_copy_limit(&self, bytes: u64) {
        self.copy_limit.store(bytes, Ordering::Relaxed);
    }

    /// Splits the job of `spec` into parts, each running some of its
    /// setup's excitations, or by `band` every excitation over a slice of
    /// its frequencies, and starts following them. The parts go to the
    /// workers of `services` in turn (`here`, or other job services'
    /// addresses; by default this service alone), at most `parts` of them,
    /// and never more parts than excitations, or than half the frequency
    /// points.
    pub fn split(
        &self,
        spec: &JobSpec,
        parts: Option<usize>,
        services: &[String],
        by: SplitBy,
    ) -> Result<Job, JobsError> {
        if spec.excitations.is_some() || spec.band.is_some() {
            return Err(JobsError::Split(
                "a split job runs every excitation of its setup over all its frequencies; leave \
                 out `excitations` and `band`"
                    .into(),
            ));
        }
        if parts == Some(0) {
            return Err(JobsError::Split("a split job has at least one part".into()));
        }
        let model = spec.model()?;
        let job = Job::queued(spec)?;
        let solver = self
            .infos
            .iter()
            .find(|info| info.id == job.solver)
            .ok_or_else(|| JobsError::NoSolver(job.solver.clone()))?;
        let settings = check_supported(&model, spec.setup, solver)?;
        let runs = spec.runs(&model);
        if by == SplitBy::Runs && runs.is_empty() {
            return Err(JobsError::Split(
                "the setup solves its excitations together, in one run, so it has no runs to \
                 split"
                    .into(),
            ));
        }
        let failed = |message: String| JobsError::Split(message);
        // A split by band divides the frequency points: the whole job's
        // n points from start to end, each part a run of them.
        let points = match by {
            SplitBy::Runs => 0,
            SplitBy::Band => {
                if !settings.has("frequency_points") {
                    return Err(failed(format!(
                        "{} takes no frequency points, so its band cannot be split",
                        solver.name
                    )));
                }
                settings.integer("frequency_points").max(0) as usize
            }
        };
        let band = model
            .frequencies_of_interest
            .start
            .constant()
            .zip(model.frequencies_of_interest.end.constant());
        if by == SplitBy::Band {
            match band {
                Some((start, end)) if end > start && points >= 2 => {}
                Some(_) => {
                    return Err(failed(
                        "a band split needs frequencies of interest wider than one point and at \
                         least two frequency points"
                            .into(),
                    ));
                }
                None => {
                    return Err(failed(
                        "a band split needs frequencies of interest that do not vary".into(),
                    ));
                }
            }
        }
        let slots = self.slots(services, solver)?;
        let most = match by {
            SplitBy::Runs => runs.len(),
            SplitBy::Band => points / 2,
        };
        let count = parts.unwrap_or(slots.len()).min(slots.len()).clamp(1, most);
        let pieces: Vec<(Vec<ExcitationId>, Option<BandSlice>)> = match (by, band) {
            (SplitBy::Band, Some((start, end))) => slices(start, end, points, count)
                .into_iter()
                .map(|slice| (runs.clone(), Some(slice)))
                .collect(),
            _ => divide(&runs, count)
                .into_iter()
                .map(|excitations| (excitations, None))
                .collect(),
        };
        let manager = self
            .me
            .upgrade()
            .ok_or_else(|| JobsError::Split("the job service is stopping".into()))?;

        self.store.create(&job, spec)?;
        let mut submitted: Vec<Part> = Vec::new();
        for ((excitations, band), service) in pieces.into_iter().zip(slots) {
            match self.submit_part(spec, job.id, excitations, band, &service) {
                Ok(part) => submitted.push(part),
                Err(error) => {
                    self.abandon(job.id, &submitted);
                    return Err(error);
                }
            }
        }
        self.start_group(job, submitted, manager)
    }

    /// Starts following a group job's submitted parts on a thread of its
    /// own.
    fn start_group(
        &self,
        mut job: Job,
        submitted: Vec<Part>,
        manager: Arc<JobManager>,
    ) -> Result<Job, JobsError> {
        job.parts = Some(submitted.clone());
        job.state = JobState::Running {
            started_at: Utc::now(),
            progress: progress(0, &submitted, 0.0),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut queue = self.queue.lock().unwrap();
            if queue.stopping {
                drop(queue);
                self.abandon(job.id, &submitted);
                return Err(JobsError::Split("the job service is stopping".into()));
            }
            queue.active.insert(
                job.id,
                Active {
                    job: job.clone(),
                    cancel: cancel.clone(),
                    gpu: None,
                    running: None,
                },
            );
        }
        self.save_and_publish(&job);
        let id = job.id;
        let handle = std::thread::Builder::new()
            .name(format!("split-{id}"))
            .spawn(move || manager.follow(id, cancel))
            .expect("failed to start a split job's thread");
        self.coordinators.lock().unwrap().push(handle);
        Ok(job)
    }

    /// The workers parts go to, one slot each, the services taking turns:
    /// first every service's first worker, then their second, and so on.
    /// Each other service must answer, be of this version and have the
    /// setup's solver as this one has it, so its parts mesh alike.
    fn slots(&self, services: &[String], solver: &SolverInfo) -> Result<Vec<Service>, JobsError> {
        let failed = JobsError::Split;
        let mut found: Vec<(Service, usize)> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        let here = |found: &mut Vec<(Service, usize)>| {
            if found.iter().all(|(service, _)| *service != Service::Here) {
                found.push((Service::Here, self.worker_count));
            }
        };
        for service in services {
            if service.trim() == "here" {
                here(&mut found);
                continue;
            }
            let address = self.peers.check(service).map_err(failed)?;
            let status: PeerStatus = self
                .peers
                .get(&format!("{address}/api/status"))
                .map_err(failed)?;
            if status.instance == self.instance {
                here(&mut found);
                continue;
            }
            if seen.contains(&status.instance) {
                continue;
            }
            seen.push(status.instance);
            if status.version != super::VERSION {
                return Err(failed(format!(
                    "{address} is version {}, this one {}: its parts might mesh otherwise",
                    status.version,
                    super::VERSION
                )));
            }
            let solvers: Vec<SolverInfo> = self
                .peers
                .get(&format!("{address}/api/solvers"))
                .map_err(failed)?;
            match solvers.iter().find(|other| other.id == solver.id) {
                Some(other) if other == solver => {}
                Some(other) => {
                    return Err(failed(format!(
                        "{address} has {} {}, this one {}: its parts might mesh otherwise",
                        other.name, other.version, solver.version
                    )));
                }
                None => {
                    return Err(failed(format!("{address} has no solver '{}'", solver.id)));
                }
            }
            found.push((Service::At(address), status.workers.max(1)));
        }
        if found.is_empty() {
            here(&mut found);
        }
        let most = found.iter().map(|(_, workers)| *workers).max().unwrap_or(1);
        Ok((0..most)
            .flat_map(|turn| {
                found
                    .iter()
                    .filter(move |(_, workers)| turn < *workers)
                    .map(|(service, _)| service.clone())
            })
            .collect())
    }

    /// Queues a part of split job `group` here or on another service.
    fn submit_part(
        &self,
        spec: &JobSpec,
        group: JobId,
        excitations: Vec<ExcitationId>,
        band: Option<BandSlice>,
        service: &Service,
    ) -> Result<Part, JobsError> {
        let mut part_spec = match band {
            Some(band) => spec.band_part(band)?,
            None => spec.part(excitations.clone())?,
        };
        part_spec.part_of = Some(group);
        let (job, service) = self.queue_part(&part_spec, service)?;
        Ok(Part {
            job,
            excitations,
            service,
            band,
            values: None,
        })
    }

    /// Queues a part's spec here or on another service: its job, and the
    /// service if not this one.
    fn queue_part(
        &self,
        spec: &JobSpec,
        service: &Service,
    ) -> Result<(JobId, Option<String>), JobsError> {
        match service {
            Service::Here => {
                let part = Job::queued(spec)?;
                Ok((self.enqueue(part, spec)?.id, None))
            }
            Service::At(address) => {
                let part: Job = self
                    .peers
                    .post(&format!("{address}/api/jobs"), spec, 201)
                    .map_err(JobsError::Split)?;
                Ok((part.id, Some(address.clone())))
            }
        }
    }

    /// A part's job, from here or from its service; `None` when it is
    /// gone.
    fn part_job(&self, part: &Part) -> Result<Option<Job>, String> {
        match &part.service {
            None => Ok(self.job(part.job).ok()),
            Some(service) => {
                let url = format!("{service}/api/jobs/{}", part.job);
                match self
                    .peers
                    .send(hyper::Method::GET, &url, None, "application/json")?
                {
                    (404, _) => Ok(None),
                    (200, body) => serde_json::from_slice(&body)
                        .map(Some)
                        .map_err(|error| format!("{url}: {error}")),
                    (status, body) => Err(format!(
                        "{url}: HTTP {status}: {}",
                        String::from_utf8_lossy(&body)
                    )),
                }
            }
        }
    }

    /// Cancels a part that has not ended, wherever it runs.
    fn cancel_part(&self, part: &Part) {
        match &part.service {
            None => {
                let _ = self.cancel(part.job);
            }
            Some(service) => {
                let url = format!("{service}/api/jobs/{}/cancel", part.job);
                let _ = self
                    .peers
                    .send(hyper::Method::POST, &url, None, "application/json");
            }
        }
    }

    /// Deletes an ended part, wherever it runs.
    pub(super) fn delete_part(&self, part: &Part) {
        match &part.service {
            None => match self.store.job(part.job).and_then(|job| {
                self.store.delete(part.job)?;
                Ok(job)
            }) {
                Ok(job) => {
                    self.publish_deleted(part.job);
                    // A split sweep point's own parts.
                    for inner in job.parts.iter().flatten() {
                        self.delete_part(inner);
                    }
                }
                Err(StoreError::JobNotFound(_)) => {}
                Err(error) => tracing::warn!("deleting part {} failed: {error}", part.job),
            },
            Some(service) => {
                let url = format!("{service}/api/jobs/{}", part.job);
                match self
                    .peers
                    .send(hyper::Method::DELETE, &url, None, "application/json")
                {
                    Ok((204 | 404, _)) => {}
                    Ok((status, body)) => tracing::warn!(
                        "deleting part {} on {service} failed: HTTP {status}: {}",
                        part.job,
                        String::from_utf8_lossy(&body)
                    ),
                    Err(error) => tracing::warn!("deleting part {}: {error}", part.job),
                }
            }
        }
    }

    /// Cancels and removes the parts of a split job that could not start,
    /// and the job itself.
    fn abandon(&self, id: JobId, parts: &[Part]) {
        for part in parts {
            self.cancel_part(part);
        }
        for part in parts {
            let deadline = Instant::now() + UNREACHABLE;
            while Instant::now() < deadline
                && self
                    .part_job(part)
                    .is_ok_and(|job| job.is_some_and(|job| !job.is_finished()))
            {
                std::thread::sleep(FOLLOW_INTERVAL);
            }
            self.delete_part(part);
        }
        let _ = self.store.delete(id);
    }

    /// Follows a split job's parts until all have ended, then joins their
    /// results, or ends it as the first part that did not finish ended.
    fn follow(&self, id: JobId, cancel: Arc<AtomicBool>) {
        let Ok(mut job) = self.job(id) else {
            return;
        };
        let parts = job.parts.clone().unwrap_or_default();
        let sweep = parts.iter().any(|part| part.values.is_some());
        let JobState::Running { started_at, .. } = job.state else {
            return;
        };
        let mut published: Option<(Instant, Progress)> = None;
        // The first part to end unfinished, before the others are cancelled.
        let mut failed: Option<String> = None;
        // Each part's state, when last asked, and when it last answered.
        let mut seen: Vec<Option<(Instant, Seen)>> = parts.iter().map(|_| None).collect();
        let mut answered: Vec<Instant> = parts.iter().map(|_| Instant::now()).collect();
        job.state = loop {
            for (index, part) in parts.iter().enumerate() {
                let due = match (&part.service, &seen[index]) {
                    (_, None) | (None, _) => true,
                    (Some(_), Some((at, Seen::Job(job)))) => {
                        !job.is_finished() && at.elapsed() >= REMOTE_INTERVAL
                    }
                    (Some(_), Some((_, Seen::Lost(_)))) => false,
                };
                if !due {
                    continue;
                }
                let now = match self.part_job(part) {
                    Ok(Some(job)) => {
                        answered[index] = Instant::now();
                        Seen::Job(Box::new(job))
                    }
                    Ok(None) => Seen::Lost("was deleted".into()),
                    Err(error) if answered[index].elapsed() >= UNREACHABLE => {
                        Seen::Lost(format!("could not be followed for a minute: {error}"))
                    }
                    // Not answering for a while: as last seen.
                    Err(_) => match seen[index].take() {
                        Some((_, last)) => last,
                        None => Seen::Job(Box::new(Job {
                            state: JobState::Queued,
                            ..job.clone()
                        })),
                    },
                };
                seen[index] = Some((Instant::now(), now));
            }
            let states: Vec<&Seen> = seen.iter().flatten().map(|(_, seen)| seen).collect();
            let cancelled = cancel.load(Ordering::Relaxed);
            let found = states.iter().zip(&parts).find_map(|(state, part)| {
                let why = match state {
                    Seen::Lost(why) => why.clone(),
                    Seen::Job(job) => match &job.state {
                        JobState::Failed { error, .. } => format!("failed: {error}"),
                        JobState::Cancelled { .. } => "was cancelled".to_owned(),
                        _ => return None,
                    },
                };
                Some(format!("{} {why}", describe(part, &parts)))
            });
            // A sweep's point fails alone.
            if failed.is_none() && !cancelled && !sweep {
                failed = found;
            }
            let ended = |state: &&Seen| match state {
                Seen::Lost(_) => true,
                Seen::Job(job) => job.is_finished(),
            };
            if cancelled || failed.is_some() {
                for (state, part) in states.iter().zip(&parts) {
                    if !ended(state) {
                        self.cancel_part(part);
                    }
                }
                if states.iter().all(ended) {
                    break match failed.take() {
                        _ if cancelled && self.queue.lock().unwrap().stopping => {
                            interrupted_state()
                        }
                        _ if cancelled => JobState::Cancelled {
                            finished_at: Utc::now(),
                        },
                        Some(error) => JobState::Failed {
                            finished_at: Utc::now(),
                            error,
                        },
                        None => unreachable!("failed or cancelled"),
                    };
                }
            } else if sweep && states.len() == parts.len() && states.iter().all(ended) {
                self.progress(id, &Progress::new(Phase::PostProcessing));
                let outcomes: Vec<Option<String>> = states
                    .iter()
                    .map(|state| match state {
                        Seen::Lost(why) => Some(why.clone()),
                        Seen::Job(job) => match &job.state {
                            JobState::Finished { .. } => None,
                            JobState::Failed { error, .. } => Some(format!("failed: {error}")),
                            _ => Some("was cancelled".to_owned()),
                        },
                    })
                    .collect();
                break match self.join_sweep(id, &parts, &outcomes) {
                    Ok(()) => JobState::Finished {
                        started_at,
                        finished_at: Utc::now(),
                    },
                    Err(error) => JobState::Failed {
                        finished_at: Utc::now(),
                        error,
                    },
                };
            } else if states.iter().all(|state| {
                matches!(state, Seen::Job(job) if matches!(job.state, JobState::Finished { .. }))
            }) {
                self.progress(id, &Progress::new(Phase::PostProcessing));
                break match self.join(id, &parts) {
                    Ok(()) => JobState::Finished {
                        started_at,
                        finished_at: Utc::now(),
                    },
                    Err(error) => JobState::Failed {
                        finished_at: Utc::now(),
                        error: format!("joining the parts failed: {error}"),
                    },
                };
            } else {
                let done = states.iter().filter(|state| ended(state)).count();
                let fraction = states
                    .iter()
                    .map(|state| match state {
                        Seen::Job(job) => match &job.state {
                            JobState::Running { progress, .. } => progress.fraction.unwrap_or(0.0),
                            JobState::Queued => 0.0,
                            _ => 1.0,
                        },
                        Seen::Lost(_) => 1.0,
                    })
                    .sum::<f64>()
                    / parts.len() as f64;
                let now = progress(done, &parts, fraction);
                let due = published.as_ref().is_none_or(|(time, last)| {
                    last.message != now.message
                        || (last.fraction != now.fraction && time.elapsed() >= PROGRESS_INTERVAL)
                });
                if due {
                    self.progress(id, &now);
                    published = Some((Instant::now(), now));
                }
            }
            std::thread::sleep(FOLLOW_INTERVAL);
        };
        // Saved before it leaves the active jobs, as a worker does.
        self.save(&job);
        self.queue.lock().unwrap().active.remove(&id);
        self.publish_job(&job);
    }

    /// A part's results index, from here or from its service.
    fn part_results(&self, part: &Part) -> Result<Results<ArrayRef>, String> {
        match &part.service {
            None => self
                .store
                .results(part.job)
                .map_err(|error| error.to_string()),
            Some(service) => self
                .peers
                .get(&format!("{service}/api/jobs/{}/results", part.job)),
        }
    }

    /// Writes a split job's results from its finished parts': the joined
    /// S-matrices, and each part's runs, their small arrays copied and
    /// large ones left with the part.
    fn join(&self, id: JobId, parts: &[Part]) -> Result<(), String> {
        if parts.iter().any(|part| part.band.is_some()) {
            return self.join_bands(id, parts);
        }
        let text = |error: StoreError| error.to_string();
        let indexes: Vec<Results<ArrayRef>> = parts
            .iter()
            .map(|part| self.part_results(part))
            .collect::<Result<_, _>>()?;
        let mut warnings: Vec<String> = Vec::new();
        let mut whole = Vec::new();
        for result in indexes[0]
            .outputs
            .iter()
            .filter(|result| result.terminal.is_none())
        {
            let data = if let OutputData::SMatrix(_) = result.data {
                let mut matrices = Vec::with_capacity(parts.len());
                for (part, index) in parts.iter().zip(&indexes) {
                    let own = index
                        .outputs
                        .iter()
                        .find(|own| {
                            own.output == result.output
                                && own.copy == result.copy
                                && own.terminal.is_none()
                        })
                        .ok_or_else(|| format!("a part has no '{}'", result.name))?;
                    match self.load_output(part, own)? {
                        OutputData::SMatrix(matrix) => matrices.push(matrix),
                        _ => return Err(format!("a part's '{}' is not an S-matrix", result.name)),
                    }
                }
                let matrices: Vec<&SMatrix<Array>> = matrices.iter().collect();
                OutputData::SMatrix(join_columns(&matrices)?)
            } else {
                warnings.push(format!(
                    "'{}' comes from the first part alone: only S-matrices are joined",
                    result.name
                ));
                self.load_output(&parts[0], result)?
            };
            whole.push(OutputResult {
                output: result.output,
                name: result.name.clone(),
                copy: result.copy,
                terminal: None,
                point: None,
                data,
            });
        }
        let dir = self.store.data_dir(id).map_err(text)?;
        let mut index = crate::files::write_results(
            &dir,
            Results {
                outputs: whole,
                ..Results::default()
            },
        )
        .map_err(|error| error.to_string())?;

        let limit = self.copy_limit.load(Ordering::Relaxed);
        let mut outputs = Vec::new();
        let mut diagnostics = Vec::new();
        for (number, (part, results)) in parts.iter().zip(indexes).enumerate() {
            let place =
                |owner: &Owner, array: ArrayRef| self.place(id, part, owner, array, limit, None);
            for result in results.outputs {
                if result.terminal.is_none() {
                    continue;
                }
                let owner = Owner::Output(result.output);
                outputs.push(OutputResult {
                    data: result.data.map(|_, array| place(&owner, array))?,
                    ..result
                });
            }
            for diagnostic in results.diagnostics {
                // The whole job's diagnostics, such as its mesh, are alike in
                // every part.
                if diagnostic.terminal.is_none() && number > 0 {
                    continue;
                }
                let owner = Owner::Diagnostic(diagnostic.id.clone());
                diagnostics.push(diagnostic.map(|_, array| place(&owner, array))?);
            }
            for warning in results.warnings {
                if !warnings.contains(&warning) {
                    warnings.push(warning);
                }
            }
        }
        outputs.append(&mut index.outputs);
        index.outputs = outputs;
        index.diagnostics = diagnostics;
        index.warnings = warnings;
        self.store.save_index(id, &index).map_err(text)
    }

    /// Writes a split-by-band job's results from its finished parts', in
    /// the order of their slices: each spectrum joined, an output at one
    /// frequency from the part whose slice holds it, and an output in time
    /// from the first part, each part having run its own pulse.
    fn join_bands(&self, id: JobId, parts: &[Part]) -> Result<(), String> {
        let text = |error: StoreError| error.to_string();
        let indexes: Vec<Results<ArrayRef>> = parts
            .iter()
            .map(|part| self.part_results(part))
            .collect::<Result<_, _>>()?;
        let limit = self.copy_limit.load(Ordering::Relaxed);
        let mut warnings: Vec<String> = Vec::new();
        let mut joined = Vec::new();
        let mut placed = Vec::new();
        // Per output in the first part's order: joined, or placed, and where.
        let mut order = Vec::new();
        for result in &indexes[0].outputs {
            let same: Vec<&OutputResult<ArrayRef>> = indexes
                .iter()
                .map(|index| {
                    index
                        .outputs
                        .iter()
                        .find(|own| {
                            own.output == result.output
                                && own.copy == result.copy
                                && own.terminal == result.terminal
                        })
                        .ok_or_else(|| format!("a part has no '{}'", result.name))
                })
                .collect::<Result<_, _>>()?;
            if joins_by_band(&result.data) {
                let data = parts
                    .iter()
                    .zip(&same)
                    .map(|(part, own)| self.load_output(part, own))
                    .collect::<Result<Vec<_>, _>>()?;
                let (data, note) = join_bands(&data)?;
                if let Some(note) = note {
                    warnings.push(format!("'{}': {note}", result.name));
                }
                order.push((true, joined.len()));
                joined.push(OutputResult {
                    output: result.output,
                    name: result.name.clone(),
                    copy: result.copy,
                    terminal: result.terminal,
                    point: None,
                    data,
                });
                continue;
            }
            let k = match single_frequency(&result.data) {
                Some(frequency) => parts
                    .iter()
                    .position(|part| part.band.is_some_and(|band| frequency <= band.end))
                    .unwrap_or(parts.len() - 1),
                None => {
                    let note = format!(
                        "'{}' is the first part's: each part ran its own pulse",
                        result.name
                    );
                    if !warnings.contains(&note) {
                        warnings.push(note);
                    }
                    0
                }
            };
            order.push((false, placed.len()));
            placed.push((k, same[k].clone()));
        }
        // Written before any part's arrays are copied in, as `join` does.
        let dir = self.store.data_dir(id).map_err(text)?;
        let mut index = crate::files::write_results(
            &dir,
            Results {
                outputs: joined,
                ..Results::default()
            },
        )
        .map_err(|error| error.to_string())?;
        let placed = placed
            .into_iter()
            .map(|(k, own)| {
                let owner = Owner::Output(own.output);
                Ok(OutputResult {
                    data: own
                        .data
                        .map(|_, array| self.place(id, &parts[k], &owner, array, limit, None))?,
                    ..own
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let written = std::mem::take(&mut index.outputs);
        let (mut written, mut placed) = (
            written.into_iter().map(Some).collect::<Vec<_>>(),
            placed.into_iter().map(Some).collect::<Vec<_>>(),
        );
        index.outputs = order
            .into_iter()
            .map(|(joined, at)| {
                if joined {
                    written[at].take()
                } else {
                    placed[at].take()
                }
                .expect("each output once")
            })
            .collect();
        // The mesh and the other diagnostics are alike in every part.
        let first = indexes.into_iter().next().expect("a part");
        let mut diagnostics = Vec::new();
        for diagnostic in first.diagnostics {
            let owner = Owner::Diagnostic(diagnostic.id.clone());
            diagnostics.push(
                diagnostic.map(|_, array| self.place(id, &parts[0], &owner, array, limit, None))?,
            );
        }
        index.diagnostics = diagnostics;
        for index in parts.iter().map(|part| self.part_results(part)) {
            for warning in index?.warnings {
                if !warnings.contains(&warning) {
                    warnings.push(warning);
                }
            }
        }
        index.warnings = warnings;
        self.store.save_index(id, &index).map_err(text)
    }

    /// One output of a part with its arrays loaded.
    fn load_output(
        &self,
        part: &Part,
        result: &OutputResult<ArrayRef>,
    ) -> Result<OutputData<Array>, String> {
        let owner = Owner::Output(result.output);
        result
            .data
            .clone()
            .map(|_, array: ArrayRef| match &part.service {
                None => self
                    .store
                    .dataset(part.job, &owner, &array.dataset)
                    .map_err(|error| error.to_string()),
                Some(service) => {
                    let url = dataset_url(service, part.job, &owner, &array.dataset);
                    let bytes = self.peers.npy(&url)?;
                    let (shape, data) =
                        npy::read(&bytes[..]).map_err(|error| format!("{url}: {error}"))?;
                    Ok(Array {
                        shape,
                        unit: array.unit,
                        data,
                    })
                }
            })
    }

    /// A part's array in its split job: copied there when small, else
    /// left with the part; under the name `renamed`, if given.
    fn place(
        &self,
        group: JobId,
        part: &Part,
        owner: &Owner,
        array: ArrayRef,
        limit: u64,
        renamed: Option<String>,
    ) -> Result<ArrayRef, String> {
        // Already left with a part of the part, a split sweep point's: it
        // stays there.
        if let Some(location) = array.location.clone() {
            return Ok(ArrayRef {
                location: Some(Location {
                    dataset: location
                        .dataset
                        .or_else(|| renamed.is_some().then(|| array.dataset.clone())),
                    ..location
                }),
                dataset: renamed.unwrap_or(array.dataset),
                ..array
            });
        }
        let Some(service) = &part.service else {
            let source = self.store.dataset_path(part.job, owner, &array);
            let size = fs::metadata(&source)
                .map_err(|error| format!("reading {}: {error}", array.dataset))?
                .len();
            if size > limit {
                return Ok(ArrayRef {
                    location: Some(Location {
                        job: part.job,
                        service: None,
                        dataset: renamed.is_some().then(|| array.dataset.clone()),
                    }),
                    dataset: renamed.unwrap_or(array.dataset),
                    ..array
                });
            }
            let array = ArrayRef {
                dataset: renamed.unwrap_or_else(|| array.dataset.clone()),
                ..array
            };
            let target = self.store.dataset_path(group, owner, &array);
            if let Some(dir) = target.parent() {
                fs::create_dir_all(dir).map_err(|error| error.to_string())?;
            }
            fs::copy(&source, &target)
                .map_err(|error| format!("copying {}: {error}", array.dataset))?;
            return Ok(array);
        };
        // Served as a plain f64 `.npy` file, packed or not.
        let array = ArrayRef {
            encoding: None,
            ..array
        };
        let width = match array.dtype {
            Dtype::Real => 8,
            Dtype::Complex => 16,
        };
        let size = array.shape.iter().product::<usize>() as u64 * width;
        if size > limit {
            return Ok(ArrayRef {
                location: Some(Location {
                    job: part.job,
                    service: Some(service.clone()),
                    dataset: renamed.is_some().then(|| array.dataset.clone()),
                }),
                dataset: renamed.unwrap_or(array.dataset),
                ..array
            });
        }
        let url = dataset_url(service, part.job, owner, &array.dataset);
        let bytes = self.peers.npy(&url)?;
        let array = ArrayRef {
            dataset: renamed.unwrap_or_else(|| array.dataset.clone()),
            ..array
        };
        let target = self.store.dataset_path(group, owner, &array);
        if let Some(dir) = target.parent() {
            fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        }
        fs::write(&target, &bytes)
            .map_err(|error| format!("writing {}: {error}", array.dataset))?;
        Ok(array)
    }
}

/// The frequency points of a band from `start` to `end` in `count` slices
/// in order, their sizes differing by one at most, each meshed for `end`.
fn slices(start: f64, end: f64, points: usize, count: usize) -> Vec<BandSlice> {
    let at = |n: usize| start + (end - start) * n as f64 / (points - 1) as f64;
    let (size, extra) = (points / count, points % count);
    let mut first = 0;
    (0..count)
        .map(|index| {
            let length = size + usize::from(index < extra);
            let slice = BandSlice {
                start: at(first),
                end: at(first + length - 1),
                points: length,
                mesh_frequency: end,
            };
            first += length;
            slice
        })
        .collect()
}

/// `runs` in `count` parts in order, their sizes differing by one at most.
fn divide(runs: &[ExcitationId], count: usize) -> Vec<Vec<ExcitationId>> {
    let (size, extra) = (runs.len() / count, runs.len() % count);
    let mut rest = runs;
    (0..count)
        .map(|index| {
            let (part, after) = rest.split_at(size + usize::from(index < extra));
            rest = after;
            part.to_vec()
        })
        .collect()
}

fn progress(done: usize, parts: &[Part], fraction: f64) -> Progress {
    let what = match parts.iter().any(|part| part.values.is_some()) {
        true => "points",
        false => "parts",
    };
    Progress {
        fraction: Some(fraction),
        message: format!("{done} of {} {what} ended", parts.len()),
        ..Progress::new(Phase::Solving)
    }
}

/// A part as messages name it: a sweep's point by its index and values,
/// a split job's part by its excitations, and where it runs.
fn describe(part: &Part, parts: &[Part]) -> String {
    let place = part
        .service
        .as_ref()
        .map(|service| format!(" on {service}"))
        .unwrap_or_default();
    match &part.values {
        Some(values) => {
            let index = parts
                .iter()
                .position(|other| other.job == part.job)
                .unwrap_or(0);
            format!("point {index} ({}){place}", sweep::describe_values(values))
        }
        None => format!(
            "the part running excitations {}{place}",
            list(&part.excitations)
        ),
    }
}

fn list(excitations: &[ExcitationId]) -> String {
    excitations
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The services of a split job's parts, as [`JobManager::split`] takes
/// them, each once.
pub(super) fn services_of(parts: &[Part]) -> Vec<String> {
    let mut services: Vec<String> = Vec::new();
    for part in parts {
        let service = part
            .service
            .as_deref()
            .map_or_else(|| "here".to_owned(), base);
        if !services.contains(&service) {
            services.push(service);
        }
    }
    services
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        jobs::{
            ParameterValue, SweepSpec,
            results::{ArrayData, Complex},
            solver::Solver,
            store::JobStore,
            test_solver::{TestKind, TestSolver},
        },
        pool::split::Owner,
    };
    use odezva_core::data::{
        domain::{Dimension, Face},
        excitation::{ExcitationInput, ExcitationKind},
        geometry::Point,
        material::MaterialId,
        object::{ObjectInput, Shape},
        output::{Component, MonitorField, OutputInput, OutputKind, ProbeField, Sampling},
        project::Project,
        setup::{SetupId, SetupInput, SolverSetup},
        units::{Interval, Units},
    };
    use std::path::PathBuf;
    use tokio::sync::broadcast;

    /// A line between two ports, with a probe, a time monitor and
    /// S-parameters, and one setup of `solver`.
    fn project(solver: SolverSetup<String>, reference: Option<&str>) -> Project {
        let mut project = Project::new(
            "split".into(),
            Dimension::One,
            Units::default(),
            Interval::new("1".into(), "10".into()),
        )
        .unwrap();
        // A sweep varies the line's length.
        project
            .create_parameter("length".into(), String::new(), "100".into())
            .unwrap();
        project
            .create_object(ObjectInput::new(
                "line",
                MaterialId(0),
                Shape::interval("0", "length"),
            ))
            .unwrap();
        for (name, face) in [("p1", Face::ZMin), ("p2", Face::ZMax)] {
            let mut kind = ExcitationKind::port(face);
            if let ExcitationKind::WaveguidePort {
                reference_impedance,
                ..
            } = &mut kind
            {
                *reference_impedance = reference.map(str::to_owned);
            }
            project
                .create_excitation(ExcitationInput {
                    placing: Default::default(),
                    name: name.into(),
                    signal: None,
                    kind,
                })
                .unwrap();
        }
        for (name, kind) in [
            (
                "probe",
                OutputKind::FieldProbe {
                    field: ProbeField::E,
                    component: Component::X,
                    position: Point::z("30".into()),
                    band: None,
                    conversion: None,
                },
            ),
            (
                "movie",
                OutputKind::FieldMonitor {
                    field: MonitorField::E,
                    at: Sampling::Times {
                        start: "0".into(),
                        end: Some("0.2".into()),
                        every: Some("20".into()),
                    },
                    region: None,
                    precision: Default::default(),
                },
            ),
            (
                "S",
                OutputKind::SParameters {
                    ports: None,
                    conversion: None,
                },
            ),
        ] {
            project
                .create_output(OutputInput {
                    placing: Default::default(),
                    name: name.into(),
                    kind,
                })
                .unwrap();
        }
        project
            .create_setup(SetupInput {
                name: "setup".into(),
                setup: solver,
            })
            .unwrap();
        project
    }

    fn spec(project: &Project) -> JobSpec {
        JobSpec::new(project, SetupId(0), None).unwrap()
    }

    fn study_spec(
        project: &Project,
        goals: Vec<crate::jobs::goals::Goal>,
        budget: Option<usize>,
        search: Option<crate::jobs::study::Search>,
    ) -> crate::jobs::study::StudySpec {
        crate::jobs::study::StudySpec {
            spec: spec(project),
            goals,
            budget,
            search,
            verify: None,
            fixed_mesh: false,
            optimization: None,
        }
    }

    struct Fixture {
        root: PathBuf,
        manager: Arc<JobManager>,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            self.manager.stop();
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn start(solver: Arc<dyn Solver>, workers: usize) -> Fixture {
        let root = std::env::temp_dir().join(format!("odezva-split-{}", uuid::Uuid::new_v4()));
        let (notifications, _) = broadcast::channel(1024);
        let manager = JobManager::start(
            JobStore::open(&root).unwrap(),
            vec![solver],
            workers,
            notifications,
        )
        .unwrap();
        Fixture { root, manager }
    }

    fn test_solver(step_ms: u64) -> Arc<dyn Solver> {
        Arc::new(
            TestSolver::new(TestKind::TimeDomain).with_step_delay(Duration::from_millis(step_ms)),
        )
    }

    /// Waits until the job has ended, for at most twenty seconds.
    fn ended(manager: &JobManager, id: JobId) -> Job {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let job = manager.job(id).unwrap();
            if job.is_finished() {
                return job;
            }
            assert!(Instant::now() < deadline, "job stuck in {:?}", job.state);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn finished(manager: &JobManager, id: JobId) -> Job {
        let job = ended(manager, id);
        assert!(
            matches!(job.state, JobState::Finished { .. }),
            "{:?}",
            job.state
        );
        job
    }

    fn s_values(manager: &JobManager, id: JobId) -> Vec<Complex> {
        let results = manager.store().load_results(id).unwrap();
        let matrix = results
            .outputs
            .iter()
            .find_map(|result| match &result.data {
                OutputData::SMatrix(matrix) => Some(matrix),
                _ => None,
            })
            .expect("an S-matrix");
        assert!(matrix.driven.is_empty());
        match &matrix.values.data {
            ArrayData::Complex(values) => values.clone(),
            _ => panic!("complex S"),
        }
    }

    fn worst(a: &[Complex], b: &[Complex]) -> f64 {
        assert_eq!(a.len(), b.len());
        a.iter()
            .zip(b)
            .map(|(a, b)| (*a - *b).abs())
            .fold(0.0, f64::max)
    }

    #[test]
    fn a_split_job_joins_its_parts_into_the_whole_jobs_results() {
        let fixture = start(test_solver(0), 2);
        let manager = &fixture.manager;
        // Everything left with the parts but what is joined.
        manager.set_copy_limit(0);
        let project = project(
            SolverSetup::new("test_time_domain").with_diagnostic("steps"),
            None,
        );
        let whole = manager.submit(&spec(&project)).unwrap();
        let group = manager
            .split(&spec(&project), None, &[], SplitBy::Runs)
            .unwrap();
        let parts = group.parts.clone().unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].excitations, [ExcitationId(0)]);
        assert_eq!(parts[1].excitations, [ExcitationId(1)]);
        for part in &parts {
            let part = manager.job(part.job).unwrap();
            assert_eq!(part.part_of, Some(group.id));
        }
        finished(manager, whole.id);
        let group = finished(manager, group.id);
        assert!(group.parts.is_some());

        let store = manager.store();
        let (joined, alone) = (
            store.results(group.id).unwrap(),
            store.results(whole.id).unwrap(),
        );
        let listed = |results: &Results<ArrayRef>| {
            let mut listed: Vec<_> = results
                .outputs
                .iter()
                .map(|result| (result.output, result.terminal))
                .collect();
            listed.sort_by_key(|(output, terminal)| (output.0, terminal.map(|t| t.excitation.0)));
            listed
        };
        assert_eq!(listed(&joined), listed(&alone));
        assert_eq!(joined.diagnostics.len(), alone.diagnostics.len());
        assert!(worst(&s_values(manager, group.id), &s_values(manager, whole.id)) < 1e-12);

        // A run's arrays stay with its part, and read the same through the
        // split job.
        for result in joined
            .outputs
            .iter()
            .filter(|result| result.terminal.is_some())
        {
            let owner = Owner::Output(result.output);
            let same = alone
                .outputs
                .iter()
                .find(|own| own.output == result.output && own.terminal == result.terminal)
                .unwrap();
            for ((_, array), (_, own)) in result.data.arrays().into_iter().zip(same.data.arrays()) {
                let location = array.location.as_ref().expect("left with its part");
                assert_eq!(
                    location.job,
                    parts[result.terminal.unwrap().excitation.0].job
                );
                assert_eq!(
                    store.dataset(group.id, &owner, &array.dataset).unwrap(),
                    store.dataset(whole.id, &owner, &own.dataset).unwrap()
                );
            }
        }
        // The joined S-matrix is the split job's own.
        let s = joined
            .outputs
            .iter()
            .find(|result| result.terminal.is_none())
            .unwrap();
        assert!(
            s.data
                .arrays()
                .iter()
                .all(|(_, array)| array.location.is_none())
        );

        // A part goes with its split job only.
        assert!(matches!(
            manager.delete(parts[0].job),
            Err(JobsError::InGroup { .. })
        ));
        let again = manager.rerun(group.id).unwrap();
        assert_eq!(again.parts.as_ref().map(Vec::len), Some(2));
        finished(manager, again.id);
        manager.delete(group.id).unwrap();
        for part in &parts {
            assert!(manager.job(part.job).is_err());
        }
    }

    #[test]
    fn small_arrays_are_copied_into_the_split_job() {
        let fixture = start(test_solver(0), 1);
        let manager = &fixture.manager;
        let project = project(SolverSetup::new("test_time_domain"), None);
        // One worker, but two parts asked for.
        let group = manager
            .split(&spec(&project), Some(2), &[], SplitBy::Runs)
            .unwrap();
        let group = finished(manager, group.id);
        let parts = group.parts.unwrap();
        let joined = manager.store().results(group.id).unwrap();
        assert!(joined.outputs.iter().all(|result| {
            result
                .data
                .arrays()
                .iter()
                .all(|(_, array)| array.location.is_none())
        }));
        // Copied, so they outlive the parts' own files.
        for part in &parts {
            fs::remove_dir_all(fixture.root.join(part.job.to_string())).unwrap();
        }
        for result in &joined.outputs {
            let owner = Owner::Output(result.output);
            for (_, array) in result.data.arrays() {
                manager
                    .store()
                    .dataset(group.id, &owner, &array.dataset)
                    .unwrap();
            }
        }
    }

    #[test]
    fn a_part_that_ends_early_ends_its_split_job() {
        let fixture = start(test_solver(20), 2);
        let manager = &fixture.manager;
        let project = project(SolverSetup::new("test_time_domain"), None);

        let group = manager
            .split(&spec(&project), None, &[], SplitBy::Runs)
            .unwrap();
        let parts = group.parts.unwrap();
        manager.cancel(parts[1].job).unwrap();
        let ended_group = ended(manager, group.id);
        let JobState::Failed { error, .. } = &ended_group.state else {
            panic!("{:?}", ended_group.state);
        };
        assert!(error.contains("excitations 1 was cancelled"), "{error}");
        assert!(matches!(
            manager.job(parts[0].job).unwrap().state,
            JobState::Cancelled { .. }
        ));

        let group = manager
            .split(&spec(&project), None, &[], SplitBy::Runs)
            .unwrap();
        manager.cancel(group.id).unwrap();
        assert!(matches!(
            ended(manager, group.id).state,
            JobState::Cancelled { .. }
        ));
        for part in group.parts.unwrap() {
            assert!(matches!(
                manager.job(part.job).unwrap().state,
                JobState::Cancelled { .. }
            ));
        }
        // A split job is no solver's load: two parts, two workers.
        let group = manager
            .split(&spec(&project), None, &[], SplitBy::Runs)
            .unwrap();
        assert_eq!(manager.load().0 + manager.load().1, 2);
        manager.cancel(group.id).unwrap();
        ended(manager, group.id);
    }

    #[test]
    fn a_split_job_needs_runs_to_split() {
        let fixture = start(test_solver(0), 2);
        let manager = &fixture.manager;
        let project = project(SolverSetup::new("test_time_domain"), None);
        let part = spec(&project).part(vec![ExcitationId(0)]).unwrap();
        assert!(matches!(
            manager.split(&part, None, &[], SplitBy::Runs),
            Err(JobsError::Split(_))
        ));
        assert!(matches!(
            manager.split(&spec(&project), Some(0), &[], SplitBy::Runs),
            Err(JobsError::Split(_))
        ));
        // Never more parts than runs.
        let group = manager
            .split(&spec(&project), Some(5), &[], SplitBy::Runs)
            .unwrap();
        assert_eq!(group.parts.as_ref().map(Vec::len), Some(2));
        finished(manager, group.id);
    }

    /// The 1D FDTD referred to 50 Ω, so the join must renormalize. It shows
    /// the results are right, not that splitting is faster: a 1D run takes
    /// milliseconds, less than following the parts.
    #[test]
    fn a_split_fdtd_job_gives_the_whole_jobs_s_matrix() {
        let fixture = start(Arc::new(odezva_solvers_1d::fdtd_1d::Fdtd1d), 2);
        let manager = &fixture.manager;
        let project = project(
            SolverSetup::new("fdtd_1d")
                .with("cells_per_wavelength", "30")
                .with("min_cell_size", "0.01"),
            Some("50"),
        );
        let whole = manager.submit(&spec(&project)).unwrap();
        let group = manager
            .split(&spec(&project), None, &[], SplitBy::Runs)
            .unwrap();
        finished(manager, whole.id);
        finished(manager, group.id);
        let (joined, alone) = (s_values(manager, group.id), s_values(manager, whole.id));
        // Not a delay: 50 Ω references on a 377 Ω line reflect.
        assert!(alone.iter().any(|s| s.abs() > 0.1 && s.abs() < 0.9));
        assert!(
            worst(&joined, &alone) < 1e-9,
            "off by {}",
            worst(&joined, &alone)
        );
    }

    /// A search whose budget cannot hold its first batch is refused, not
    /// closed at once without a point.
    #[test]
    fn a_budget_below_the_first_batch_is_refused() {
        use crate::jobs::{optimize::Algorithm, study::Search};
        use odezva_core::data::optimization::OptimizedParameter;
        let fixture = start(test_solver(0), 1);
        let project = project(SolverSetup::new("test_time_domain"), None);
        let search = |algorithm| Search {
            masks: Vec::new(),
            algorithm,
            parameters: vec![OptimizedParameter {
                parameter: "length".into(),
                min: 50.0,
                max: 150.0,
                start: None,
            }],
            batch: Some(6),
            tolerance: 0.01,
            assisted: false,
            seed: 0,
        };
        let refused = study_spec(
            &project,
            Vec::new(),
            Some(5),
            Some(search(Algorithm::CmaEs)),
        );
        let error = fixture
            .manager
            .study(&refused, &[])
            .unwrap_err()
            .to_string();
        assert!(error.contains("first batch of 6"), "{error}");
        // Nelder–Mead's first batch is its simplex: two points for one parameter.
        let taken = study_spec(
            &project,
            Vec::new(),
            Some(2),
            Some(search(Algorithm::NelderMead)),
        );
        fixture.manager.study(&taken, &[]).unwrap();
    }

    /// Rerunning a study starts it again with the same goals, budget and
    /// search, labeled with the same optimization; rerunning mesh passes
    /// runs them again with the same settings.
    #[test]
    fn studies_and_mesh_passes_rerun_as_they_ran() {
        use crate::jobs::{
            adapt::{AdaptSettings, AdaptSpec},
            optimize::Algorithm,
            study::Search,
        };
        use odezva_core::data::optimization::{OptimizationId, OptimizedParameter};
        let fixture = start(test_solver(0), 2);
        let manager = &fixture.manager;
        let project = project(SolverSetup::new("test_time_domain"), None);
        let search = Search {
            masks: Vec::new(),
            algorithm: Algorithm::NelderMead,
            parameters: vec![OptimizedParameter {
                parameter: "length".into(),
                min: 50.0,
                max: 150.0,
                start: None,
            }],
            batch: None,
            tolerance: 0.01,
            assisted: false,
            seed: 7,
        };
        let mut request = study_spec(&project, Vec::new(), Some(2), Some(search.clone()));
        request.optimization = Some(OptimizationId(3));
        let first = manager.study(&request, &[]).unwrap();
        assert_eq!(first.optimization, Some(OptimizationId(3)));
        let again = manager.rerun(first.id).unwrap();
        let closed = manager.close_study(again.id).unwrap();
        assert_eq!(closed.stopped, Some(crate::jobs::study::Stop::Closed));
        assert!(again.study && again.id != first.id);
        assert_eq!(again.optimization, Some(OptimizationId(3)));
        let record = manager.study_record(again.id).unwrap();
        assert_eq!((record.budget, record.search), (Some(2), Some(search)));
        // The first's two points are its whole budget.
        ended(manager, first.id);
        let stopped = manager.study_record(first.id).unwrap().stopped;
        assert_eq!(stopped, Some(crate::jobs::study::Stop::Budget));

        let fdtd = start(Arc::new(odezva_solvers_1d::fdtd_1d::Fdtd1d), 1);
        let project = super::tests::project(
            SolverSetup::new("fdtd_1d").with("cells_per_wavelength", "10"),
            Some("50"),
        );
        let settings = AdaptSettings {
            factor: 2.0,
            tolerance: 10.0,
            min_passes: 2,
            max_passes: 2,
        };
        let passes = fdtd
            .manager
            .adapt(&AdaptSpec {
                spec: spec(&project),
                settings,
            })
            .unwrap();
        ended(&fdtd.manager, passes.id);
        let again = fdtd.manager.rerun(passes.id).unwrap();
        assert!(again.adapt);
        assert_eq!(
            fdtd.manager.adaptation_record(again.id).unwrap().settings,
            settings
        );
        ended(&fdtd.manager, again.id);
    }

    /// A study keeps a mesh fixed only on a solver that can.
    #[test]
    fn a_fixed_mesh_needs_a_solver_that_keeps_mesh_lines() {
        let fixture = start(Arc::new(odezva_solvers_1d::fdtd_1d::Fdtd1d), 1);
        let project = project(
            SolverSetup::new("fdtd_1d").with("cells_per_wavelength", "10"),
            None,
        );
        let mut request = study_spec(&project, Vec::new(), Some(2), None);
        request.fixed_mesh = true;
        let error = fixture
            .manager
            .study(&request, &[])
            .unwrap_err()
            .to_string();
        assert!(error.contains("cannot keep a mesh fixed"), "{error}");
    }

    /// Mesh passes raise cells per wavelength by the factor each pass,
    /// record how far each pass's S-parameters moved, and stop once they
    /// settle or run out; their results are the passes' as sweep points.
    #[test]
    fn mesh_passes_raise_the_mesh_until_the_s_parameters_settle() {
        use crate::jobs::adapt::{AdaptOutcome, AdaptSettings, AdaptSpec, PassState};
        let fixture = start(Arc::new(odezva_solvers_1d::fdtd_1d::Fdtd1d), 2);
        let manager = &fixture.manager;
        let project = project(
            SolverSetup::new("fdtd_1d")
                .with("cells_per_wavelength", "10")
                .with("min_cell_size", "0.01"),
            Some("50"),
        );
        let run = |tolerance: f64, max_passes: usize| {
            let job = manager
                .adapt(&AdaptSpec {
                    spec: spec(&project),
                    settings: AdaptSettings {
                        factor: 1.5,
                        tolerance,
                        min_passes: 2,
                        max_passes,
                    },
                })
                .unwrap();
            assert!(job.adapt);
            let ended = ended(manager, job.id);
            (ended, manager.adaptation_record(job.id).unwrap())
        };

        // Never settling: every pass runs.
        let (job, record) = run(1e-12, 3);
        assert!(
            matches!(job.state, JobState::Finished { .. }),
            "{:?}",
            job.state
        );
        assert_eq!(record.outcome, Some(AdaptOutcome::Unsettled));
        assert_eq!(record.passes.len(), 3);
        let cells: Vec<f64> = record
            .passes
            .iter()
            .map(|pass| pass.settings["cells_per_wavelength"])
            .collect();
        assert_eq!(cells, vec![10.0, 15.0, 22.5]);
        assert!(
            record
                .passes
                .iter()
                .all(|pass| pass.state == PassState::Done)
        );
        assert!(record.passes[0].change.is_none());
        let changes: Vec<f64> = record.passes[1..]
            .iter()
            .map(|pass| pass.change.unwrap())
            .collect();
        assert!(changes.iter().all(|&change| change > 0.0), "{changes:?}");
        let results = manager.store().results(job.id).unwrap();
        assert_eq!(results.points.len(), 3);
        assert_eq!(job.parts.as_ref().map(Vec::len), Some(3));
        // A pass is outdated only as the project is.
        for pass in &record.passes {
            assert_eq!(manager.job(pass.job).unwrap().fingerprint, job.fingerprint);
        }

        // A loose tolerance settles at the fewest passes.
        let (job, record) = run(10.0, 5);
        assert!(
            matches!(job.state, JobState::Finished { .. }),
            "{:?}",
            job.state
        );
        assert_eq!(record.outcome, Some(AdaptOutcome::Settled));
        assert_eq!(record.passes.len(), 2);
    }

    /// A band split's parts each solve a slice of the frequency points,
    /// meshed alike, and the joined S-matrix is the whole job's at every
    /// point, though each part ran its own pulse.
    #[test]
    fn a_job_split_by_band_gives_the_whole_jobs_spectra() {
        let fixture = start(Arc::new(odezva_solvers_1d::fdtd_1d::Fdtd1d), 2);
        let manager = &fixture.manager;
        let project = project(
            SolverSetup::new("fdtd_1d")
                .with("cells_per_wavelength", "30")
                .with("min_cell_size", "0.01")
                .with("frequency_points", "101")
                .with_choice("stop", "energy_decay")
                .with("level_db", "-100"),
            Some("50"),
        );
        let whole = manager.submit(&spec(&project)).unwrap();
        let group = manager
            .split(&spec(&project), None, &[], SplitBy::Band)
            .unwrap();
        let parts = group.parts.clone().unwrap();
        assert_eq!(parts.len(), 2);
        let slices: Vec<BandSlice> = parts.iter().map(|part| part.band.unwrap()).collect();
        assert_eq!(slices[0].points + slices[1].points, 101);
        assert!(slices[0].end < slices[1].start);
        assert_eq!(slices[0].mesh_frequency, slices[1].mesh_frequency);
        finished(manager, whole.id);
        let group = finished(manager, group.id);
        assert!(group.parts.unwrap().iter().all(|part| part.band.is_some()));
        let frequencies = |id: JobId| {
            let results = manager.store().load_results(id).unwrap();
            results
                .outputs
                .iter()
                .find_map(|result| match &result.data {
                    OutputData::SMatrix(matrix) => {
                        Some(matrix.frequencies.data.real_values().unwrap().to_vec())
                    }
                    _ => None,
                })
                .unwrap()
        };
        let (a, b) = (frequencies(group.id), frequencies(whole.id));
        assert_eq!(a.len(), b.len());
        assert!(
            a.iter()
                .zip(&b)
                .all(|(a, b)| (a - b).abs() < 1e-6 * b.abs())
        );
        let (joined, alone) = (s_values(manager, group.id), s_values(manager, whole.id));
        // Each run stops on its own pulse's decay: deep enough, the
        // parts agree with the whole job to their truncation.
        assert!(
            worst(&joined, &alone) < 1e-4,
            "off by {}",
            worst(&joined, &alone)
        );
        // Each part's mesh is the whole job's.
        let mesh = |id: JobId| {
            let results = manager.store().load_results(id).unwrap();
            serde_json::to_string(&results.diagnostics).unwrap()
        };
        assert_eq!(mesh(parts[0].job), mesh(parts[1].job));
    }

    /// Each point of a sweep runs as if its values were the project's, a
    /// point whose model cannot be fails alone, and the sweep job's results
    /// are the points', tagged and renamed.
    #[test]
    fn a_sweep_runs_its_points_and_keeps_their_results_apart() {
        let fixture = start(Arc::new(odezva_solvers_1d::fdtd_1d::Fdtd1d), 2);
        let manager = &fixture.manager;
        let solver = SolverSetup::new("fdtd_1d")
            .with("cells_per_wavelength", "30")
            .with("min_cell_size", "0.01");
        let project = project(solver, Some("50"));
        let value = |value: &str| {
            vec![ParameterValue {
                parameter: "length".into(),
                value: value.into(),
            }]
        };
        let sweep = |values: &[&str]| SweepSpec {
            spec: spec(&project),
            points: values.iter().map(|text| value(text)).collect(),
        };

        // Values a parameter would not take are refused before any runs.
        let refused = manager
            .sweep(&sweep(&["60", "2 *"]), &[], None)
            .unwrap_err();
        assert!(refused.to_string().contains("point 1"), "{refused}");

        // A line shorter than its probe's position cannot be meshed alone.
        let group = manager
            .sweep(&sweep(&["100", "60", "-5"]), &[], None)
            .unwrap();
        let parts = group.parts.clone().unwrap();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[1].values, Some(value("60")));
        let group = finished(manager, group.id);
        let results = manager.store().load_results(group.id).unwrap();
        assert_eq!(results.points, vec![value("100"), value("60"), value("-5")]);
        assert!(
            results
                .warnings
                .iter()
                .any(|warning| warning.starts_with("point 2 (length = -5)")),
            "{:?}",
            results.warnings
        );
        assert!(results.outputs.iter().all(|result| result.point.is_some()));
        let index = manager.store().results(group.id).unwrap();
        let mut datasets: Vec<String> = Vec::new();
        for result in index
            .outputs
            .iter()
            .filter(|result| result.point == Some(1))
        {
            let _ = result.data.clone().map(|_, array| {
                datasets.push(array.dataset);
                Ok::<_, ()>(())
            });
        }
        assert!(!datasets.is_empty());
        assert!(
            datasets.iter().all(|name| name.starts_with("p1.")),
            "{datasets:?}"
        );

        // Point 1 equals the project with the length edited.
        let mut shorter = self::project(
            SolverSetup::new("fdtd_1d")
                .with("cells_per_wavelength", "30")
                .with("min_cell_size", "0.01"),
            Some("50"),
        );
        let length = shorter.expressions().parameter_id("length").unwrap();
        shorter
            .update_parameter(
                length,
                odezva_core::data::project::ParameterUpdate {
                    expression: Some("60".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        let alone = manager.submit(&spec(&shorter)).unwrap();
        finished(manager, alone.id);
        let s = |results: &Results<Array>, point: Option<usize>| {
            results
                .outputs
                .iter()
                .find_map(|result| match (&result.data, result.point == point) {
                    (OutputData::SMatrix(matrix), true) => {
                        Some(matrix.values.data.complex_values().unwrap().to_vec())
                    }
                    _ => None,
                })
                .unwrap()
        };
        let alone_id = alone.id;
        let alone = manager.store().load_results(alone.id).unwrap();
        assert_eq!(s(&results, Some(1)), s(&alone, None));
        assert_ne!(s(&results, Some(0)), s(&alone, None));

        // A point's S-matrix as a Touchstone file of its own.
        let output = results
            .outputs
            .iter()
            .find(|result| matches!(result.data, OutputData::SMatrix(_)))
            .unwrap()
            .output;
        let options = odezva_core::jobs::touchstone::TouchstoneOptions::default();
        let store = manager.store();
        let (name, text) = store
            .touchstone(group.id, output, Some(1), &options, "Odezva")
            .unwrap();
        assert!(name.contains("_p1."), "{name}");
        assert!(text.contains("Sweep point 1: length = 60"), "{text}");
        assert!(
            store
                .touchstone(group.id, output, None, &options, "Odezva")
                .is_err()
        );
        assert!(
            store
                .touchstone(alone_id, output, Some(0), &options, "Odezva")
                .is_err()
        );

        // Every finished point in one MDIF file, its data as the point's
        // version 1 Touchstone file has it.
        let (name, mdif) = store.mdif(group.id, output, &options, "Odezva").unwrap();
        assert!(name.ends_with(".mdf") && !name.contains("_p"), "{name}");
        assert_eq!(mdif.matches("BEGIN ACDATA").count(), 2);
        assert!(mdif.contains("VAR length = 100\n"), "{mdif}");
        assert!(mdif.contains("VAR length = 60\n"), "{mdif}");
        assert!(mdif.contains("! Point 2 did not finish"), "{mdif}");
        let block = mdif.split("VAR length = 60\n").nth(1).unwrap();
        let rows: Vec<&str> = block
            .lines()
            .skip_while(|line| !line.starts_with('%'))
            .skip(1)
            .take_while(|line| *line != "END")
            .collect();
        let (_, single) = store
            .touchstone(group.id, output, Some(1), &options, "Odezva")
            .unwrap();
        let expected: Vec<&str> = single
            .lines()
            .filter(|line| !line.starts_with(['!', '#']))
            .collect();
        assert_eq!(rows, expected);
        assert!(store.mdif(alone_id, output, &options, "Odezva").is_err());

        // Left with their points, the arrays read the same through the
        // sweep job, each from its own point under its own name there.
        manager.set_copy_limit(0);
        let kept = manager.sweep(&sweep(&["100", "60"]), &[], None).unwrap();
        let kept = finished(manager, kept.id);
        let index = manager.store().results(kept.id).unwrap();
        assert!(index.outputs.iter().all(|result| {
            let mut located = true;
            let _ = result.data.clone().map(|_, array| {
                located &= array
                    .location
                    .as_ref()
                    .is_some_and(|at| at.dataset.is_some());
                Ok::<_, ()>(())
            });
            located
        }));
        let kept = manager.store().load_results(kept.id).unwrap();
        assert_eq!(s(&kept, Some(1)), s(&alone, None));
        assert_eq!(s(&kept, Some(0)), s(&results, Some(0)));
    }

    /// Each point of a split sweep is a split job of its own; the sweep
    /// gives what an unsplit one does, arrays left with a point's parts
    /// read through it, and a rerun splits its points again.
    #[test]
    fn a_sweep_splits_each_point_by_band() {
        use crate::jobs::{ParameterValue, PointSplit, SweepSpec};

        let fixture = start(Arc::new(odezva_solvers_1d::fdtd_1d::Fdtd1d), 2);
        let manager = &fixture.manager;
        let project = project(
            SolverSetup::new("fdtd_1d")
                .with("cells_per_wavelength", "30")
                .with("min_cell_size", "0.01")
                .with("frequency_points", "101")
                .with_choice("stop", "energy_decay")
                .with("level_db", "-100"),
            Some("50"),
        );
        let sweep = SweepSpec {
            spec: spec(&project),
            points: ["100", "60"]
                .iter()
                .map(|value| {
                    vec![ParameterValue {
                        parameter: "length".into(),
                        value: (*value).into(),
                    }]
                })
                .collect(),
        };
        let split = PointSplit {
            by: SplitBy::Band,
            parts: None,
        };
        let s = |results: &Results<Array>, point: usize| {
            results
                .outputs
                .iter()
                .find_map(|result| match (&result.data, result.point == Some(point)) {
                    (OutputData::SMatrix(matrix), true) => {
                        Some(matrix.values.data.complex_values().unwrap().to_vec())
                    }
                    _ => None,
                })
                .unwrap()
        };

        let whole = manager.sweep(&sweep, &[], None).unwrap();
        let whole = finished(manager, whole.id);
        manager.set_copy_limit(0);
        let group = manager.sweep(&sweep, &[], Some(split)).unwrap();
        let points = group.parts.clone().unwrap();
        let group = finished(manager, group.id);
        let inner: Vec<Vec<Part>> = points
            .iter()
            .map(|point| manager.job(point.job).unwrap().parts.unwrap())
            .collect();
        assert!(
            inner
                .iter()
                .all(|parts| parts.len() == 2 && parts.iter().all(|part| part.band.is_some()))
        );
        let index = manager.store().results(group.id).unwrap();
        // The joined spectra stay with their points, the rest with the
        // points' parts.
        let (mut at_points, mut at_parts) = (0, 0);
        for result in &index.outputs {
            let _ = result.data.clone().map(|_, array| {
                let at = array.location.expect("left where it was made").job;
                if points.iter().any(|point| point.job == at) {
                    at_points += 1;
                } else {
                    assert!(inner.iter().flatten().any(|part| part.job == at));
                    at_parts += 1;
                }
                Ok::<_, ()>(())
            });
        }
        assert!(at_points > 0 && at_parts > 0, "{at_points} {at_parts}");
        let (a, b) = (
            manager.store().load_results(group.id).unwrap(),
            manager.store().load_results(whole.id).unwrap(),
        );
        for point in 0..2 {
            let off = worst(&s(&a, point), &s(&b, point));
            assert!(off < 1e-4, "point {point} off by {off}");
        }

        let again = manager.rerun(group.id).unwrap();
        let again = finished(manager, again.id);
        let first = &again.parts.unwrap()[0];
        let parts = manager.job(first.job).unwrap().parts.unwrap();
        assert!(parts.iter().all(|part| part.band.is_some()));

        manager.delete(group.id).unwrap();
        for part in points.iter().chain(inner.iter().flatten()) {
            assert!(manager.job(part.job).is_err(), "{} kept", part.job);
        }
    }

    #[test]
    fn a_study_scores_its_points_as_they_run() {
        use crate::jobs::{
            goals::{Goal, Measure, Operator, Part as Shown, Told},
            network::NetworkParameters,
            study::EvaluationState,
        };
        let fixture = start(Arc::new(odezva_solvers_1d::fdtd_1d::Fdtd1d), 2);
        let manager = &fixture.manager;
        let solver = SolverSetup::new("fdtd_1d")
            .with("cells_per_wavelength", "30")
            .with("min_cell_size", "0.01");
        let project = project(solver, Some("50"));
        let value = |value: &str| {
            vec![ParameterValue {
                parameter: "length".into(),
                value: value.into(),
            }]
        };
        let goals = vec![
            Goal {
                measure: Measure::Network {
                    output: None,
                    parameters: NetworkParameters::S,
                    row: 0,
                    column: 0,
                    reference_impedances: Some(vec![60.0]),
                    load_impedances: None,
                    distance_from: None,
                    part: Shown::Magnitude,
                    band: None,
                },
                operator: Operator::Below,
                target: 0.0.into(),
                weight: 1.0,
            },
            Goal {
                measure: Measure::Told {
                    name: "mass".into(),
                },
                operator: Operator::Below,
                target: 1.0.into(),
                weight: 1.0,
            },
        ];
        // Waits until every point has run, for at most twenty seconds.
        let ran = |id: JobId| {
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                let study = manager.study_record(id).unwrap();
                if study.evaluations.iter().all(|e| e.state.ran()) {
                    return study;
                }
                assert!(Instant::now() < deadline, "{study:?}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };

        let job = manager
            .study(&study_spec(&project, goals.clone(), Some(4), None), &[])
            .unwrap();
        assert!(job.study && matches!(job.state, JobState::Running { .. }));
        let id = job.id;
        assert!(
            manager
                .evaluate(id, vec![value("60"), value("2 *")])
                .is_err()
        );
        let study = manager
            .evaluate(id, vec![value("100"), value("60")])
            .unwrap();
        assert_eq!(study.evaluations.len(), 2);
        assert_eq!(manager.job(id).unwrap().parts.unwrap().len(), 2);

        // The told goal holds both points back until it is told.
        let study = ran(id);
        let waiting = EvaluationState::Waiting {
            told: vec!["mass".into()],
            cost: false,
        };
        assert!(study.evaluations.iter().all(|e| e.state == waiting));
        assert!(manager.tell(id, 0, Told::new(), Some(f64::NAN)).is_err());
        let told = Told::from([("mass".to_owned(), 2.0)]);
        let first = manager.tell(id, 0, told.clone(), None).unwrap();
        assert_eq!(first.state, EvaluationState::Done);
        let report = first.report.clone().unwrap();
        let mut alone = manager
            .store()
            .goals(first.job, None, &goals, &told)
            .unwrap();
        // A study that does not verify keeps no values.
        assert!(alone.goals.iter().all(|goal| !goal.values.is_empty()));
        alone.goals.iter_mut().for_each(|goal| goal.values.clear());
        assert_eq!(report, alone);
        assert!((report.goals[1].violation - 1.0).abs() < 1e-12);
        assert!(report.goals[0].violation > 0.0);
        assert_eq!(first.cost, Some(report.cost));
        // A cost of the client's own stands for the goals'.
        let second = manager.tell(id, 1, Told::new(), Some(0.5)).unwrap();
        assert_eq!(
            (second.state, second.cost, second.cost_told),
            (EvaluationState::Done, Some(0.5), true)
        );
        assert_eq!(manager.study_record(id).unwrap().best, Some(1));

        // A point whose model is invalid fails alone, and is told nothing.
        manager.evaluate(id, vec![value("-5")]).unwrap();
        let study = ran(id);
        assert_eq!(study.evaluations[2].state, EvaluationState::Failed);
        assert!(study.evaluations[2].error.is_some());
        assert!(manager.tell(id, 2, Told::new(), Some(1.0)).is_err());

        // The budget leaves one point; once it has run, the study is over.
        assert!(
            manager
                .evaluate(id, vec![value("80"), value("90")])
                .is_err()
        );
        manager.evaluate(id, vec![value("80")]).unwrap();
        let job = finished(manager, id);
        assert_eq!(job.parts.unwrap().len(), 4);
        assert!(matches!(
            manager.evaluate(id, vec![value("80")]),
            Err(JobsError::Ended(_))
        ));
        // Its record still takes what the client tells.
        let last = manager.tell(id, 3, told, None).unwrap();
        assert_eq!(last.state, EvaluationState::Done);
        let study = manager.study_record(id).unwrap();
        assert_eq!(study.evaluations[3], last);
        assert_eq!(study.best, Some(1));

        // Closed or cancelled, an open-ended study ends.
        let closed = manager
            .study(&study_spec(&project, Vec::new(), None, None), &[])
            .unwrap();
        manager.close_study(closed.id).unwrap();
        finished(manager, closed.id);
        let cancelled = manager
            .study(&study_spec(&project, Vec::new(), None, None), &[])
            .unwrap();
        manager.evaluate(cancelled.id, vec![value("100")]).unwrap();
        manager.cancel(cancelled.id).unwrap();
        let ended = ended(manager, cancelled.id);
        assert!(
            matches!(ended.state, JobState::Cancelled { .. }),
            "{:?}",
            ended.state
        );
        assert!(
            manager.study_record(cancelled.id).unwrap().evaluations[0]
                .state
                .ran()
        );
        manager.delete(cancelled.id).unwrap();

        let plain = manager.submit(&spec(&project)).unwrap();
        assert!(matches!(
            manager.study_record(plain.id),
            Err(JobsError::NotStudy(_))
        ));
    }

    /// Serves `manager`'s API on a free port of this machine, on `runtime`;
    /// its address.
    fn serve(manager: Arc<JobManager>, runtime: &tokio::runtime::Runtime) -> String {
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let address = listener.local_addr().unwrap();
        let (notifications, _) = broadcast::channel(16);
        let state = crate::api::RuntimeState {
            stop: tokio_util::sync::CancellationToken::new(),
            notifications,
            jobs: manager,
            name: "peer".into(),
        };
        let router = crate::api::router().with_state(state);
        runtime.spawn(async move { axum::serve(listener, router).await.unwrap() });
        format!("http://{address}")
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap()
    }

    #[test]
    fn a_study_verifies_its_best_points_and_corrects_the_others() {
        use crate::jobs::{
            goals::{Goal, Measure, Operator, Part as Shown, corrected},
            network::NetworkParameters,
            study::{Study, VerifySpec},
        };
        use odezva_core::data::setup::SetupInput;
        let fixture = start(Arc::new(odezva_solvers_1d::fdtd_1d::Fdtd1d), 2);
        let manager = &fixture.manager;
        let solver = |cells: &str| {
            SolverSetup::new("fdtd_1d")
                .with("cells_per_wavelength", cells)
                .with("min_cell_size", "0.01")
        };
        let mut project = project(solver("10"), Some("60"));
        let fine = project
            .create_setup(SetupInput {
                name: "fine".into(),
                setup: solver("60"),
            })
            .unwrap();
        let value = |value: &str| {
            vec![ParameterValue {
                parameter: "length".into(),
                value: value.into(),
            }]
        };
        let goals = |target: f64| {
            vec![Goal {
                measure: Measure::Network {
                    output: None,
                    parameters: NetworkParameters::S,
                    row: 0,
                    column: 0,
                    reference_impedances: None,
                    load_impedances: None,
                    distance_from: None,
                    part: Shown::Magnitude,
                    band: None,
                },
                operator: Operator::Below,
                target: target.into(),
                weight: 1.0,
            }]
        };
        let request = |target: f64, budget: usize| {
            let mut request = study_spec(&project, goals(target), Some(budget), None);
            request.verify = Some(VerifySpec {
                spec: JobSpec::new(&project, fine, None).unwrap(),
                count: 1,
            });
            request
        };
        let until = |id: JobId, done: &dyn Fn(&Study) -> bool| -> Study {
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                let study = manager.study_record(id).unwrap();
                if done(&study) {
                    return study;
                }
                assert!(Instant::now() < deadline, "{study:#?}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let verified = |index: usize| {
            move |study: &Study| {
                study.evaluations.get(index).is_some_and(|evaluation| {
                    evaluation.state.ran()
                        && evaluation
                            .verified
                            .as_ref()
                            .is_some_and(|verified| verified.state.ran())
                })
            }
        };

        // A target no point meets: the first point is verified whatever
        // its cost, and a later one corrected by it.
        let id = manager.study(&request(0.0, 4), &[]).unwrap().id;
        manager.evaluate(id, vec![value("100")]).unwrap();
        let study = until(id, &verified(0));
        let first = &study.evaluations[0];
        let fine_run = first.verified.as_ref().unwrap();
        assert!(fine_run.cost.is_some(), "{fine_run:?}");
        assert_ne!(fine_run.cost, first.cost);
        assert!(!first.report.as_ref().unwrap().goals[0].values.is_empty());
        assert_eq!(study.best, Some(0));
        let parts = manager.job(id).unwrap().parts.unwrap();
        assert!(parts.iter().any(|part| part.job == fine_run.job));

        manager.evaluate(id, vec![value("80")]).unwrap();
        let study = until(id, &|study: &Study| study.evaluations[1].state.ran());
        let second = &study.evaluations[1];
        assert_eq!(second.corrected_by, Some(0));
        let expected = corrected(
            &study.goals,
            second.report.as_ref().unwrap(),
            first.report.as_ref().unwrap(),
            fine_run.report.as_ref().unwrap(),
        )
        .unwrap();
        assert_eq!(second.cost, Some(expected.cost));
        // Only a verified point is the best.
        let best = &study.evaluations[study.best.unwrap()];
        assert!(best.verified.as_ref().unwrap().cost.is_some());
        manager.close_study(id).unwrap();
        finished(manager, id);

        // A target every point meets: the first, verified, ends the study.
        let id = manager.study(&request(1.0, 10), &[]).unwrap().id;
        manager.evaluate(id, vec![value("100")]).unwrap();
        finished(manager, id);
        let study = manager.study_record(id).unwrap();
        assert!(study.met && study.closed, "{study:#?}");
        assert_eq!(study.evaluations.len(), 1);
        assert_eq!(
            study.evaluations[0].verified.as_ref().unwrap().cost,
            Some(0.0)
        );
    }

    #[test]
    fn an_algorithm_drives_a_study_alone_or_with_approval() {
        use crate::jobs::{
            goals::Told,
            optimize::Algorithm,
            study::{EvaluationState, Search, Study},
        };
        use odezva_core::data::optimization::OptimizedParameter;
        let fixture = start(test_solver(0), 4);
        let manager = &fixture.manager;
        let project = project(SolverSetup::new("test_time_domain"), None);
        let search = |algorithm, assisted| Search {
            masks: Vec::new(),
            algorithm,
            parameters: vec![OptimizedParameter {
                parameter: "length".into(),
                min: 50.0,
                max: 150.0,
                start: Some(60.0),
            }],
            batch: None,
            tolerance: 1e-4,
            assisted,
            seed: 1,
        };
        // The client scores each point: lowest at a length of 123.
        let cost = |values: &[ParameterValue]| {
            let length: f64 = values[0].value.parse().unwrap();
            ((length - 123.0) / 100.0).powi(2)
        };
        let deadline = || Instant::now() + Duration::from_secs(60);
        // Tells every point that waits its cost, until `done` says so.
        let serve = |id: JobId, done: &dyn Fn(&Study) -> bool| -> Study {
            let deadline = deadline();
            loop {
                let study = manager.study_record(id).unwrap();
                if done(&study) {
                    return study;
                }
                for (index, evaluation) in study.evaluations.iter().enumerate() {
                    if let EvaluationState::Waiting { cost: true, .. } = evaluation.state {
                        let value = cost(&evaluation.values);
                        manager.tell(id, index, Told::new(), Some(value)).unwrap();
                    }
                }
                assert!(Instant::now() < deadline, "{study:#?}");
                std::thread::sleep(Duration::from_millis(2));
            }
        };

        for algorithm in [Algorithm::NelderMead, Algorithm::CmaEs] {
            let mut alone = search(algorithm, false);
            alone.tolerance = 1e-3;
            let job = manager
                .study(
                    &study_spec(&project, Vec::new(), Some(400), Some(alone)),
                    &[],
                )
                .unwrap();
            let ended = |_: &Study| manager.job(job.id).unwrap().is_finished();
            let study = serve(job.id, &ended);
            finished(manager, job.id);
            let best = &study.evaluations[study.best.unwrap()];
            let length: f64 = best.values[0].value.parse().unwrap();
            assert!((length - 123.0).abs() < 0.5, "{algorithm:?}: {length}");
            assert!(
                study.converged,
                "{algorithm:?} used {}",
                study.evaluations.len()
            );
            assert!(study.evaluations.iter().all(|e| e.proposed));
            // The simplex runs its start first; CMA-ES samples around it.
            if algorithm == Algorithm::NelderMead {
                assert_eq!(study.evaluations[0].values[0].value, "60");
            }
        }

        // Assisted: each batch waits; a changed point stands for its
        // proposal, a rejected batch counts as failed, and the algorithm
        // goes on.
        let job = manager
            .study(
                &study_spec(
                    &project,
                    Vec::new(),
                    Some(20),
                    Some(search(Algorithm::NelderMead, true)),
                ),
                &[],
            )
            .unwrap();
        let id = job.id;
        let proposed = |study: &Study| study.proposal.is_some();
        let study = serve(id, &proposed);
        let proposal = study.proposal.clone().unwrap();
        assert_eq!(proposal.len(), 2);
        assert!(study.evaluations.is_empty());
        let mut changed = proposal.clone();
        changed[1][0].value = "123".into();
        let study = manager.approve(id, Some(changed)).unwrap();
        assert_eq!(study.evaluations[1].values[0].value, "123");
        assert!(study.proposal.is_none());
        assert!(manager.approve(id, None).is_err());
        let study = serve(id, &proposed);
        assert_eq!(study.evaluations.len(), 2);
        manager.approve(id, Some(Vec::new())).unwrap();
        let study = serve(id, &proposed);
        assert_eq!(study.evaluations.len(), 2);
        assert_eq!(study.best, Some(1));
        let study = manager.approve(id, None).unwrap();
        assert_eq!(study.evaluations.len(), 3);
        let study = serve(id, &proposed);
        assert!(study.proposal.is_some());
        // Closing drops what it proposes.
        let study = manager.close_study(id).unwrap();
        assert!(study.proposal.is_none());
        assert!(manager.approve(id, None).is_err());
        manager.cancel(id).unwrap();
        ended(manager, id);
    }

    /// A genetic search varies a mask's cells with a parameter; the mask
    /// goes to each point as its value, and no genome runs twice.
    #[test]
    fn a_genetic_search_varies_a_mask() {
        use crate::jobs::{
            goals::Told,
            optimize::Algorithm,
            study::{EvaluationState, Search, SearchedMask},
        };
        use odezva_core::data::{
            mask::{Mask, Symmetry},
            optimization::OptimizedParameter,
        };
        let fixture = start(test_solver(0), 4);
        let manager = &fixture.manager;
        let mut project = project(SolverSetup::new("test_time_domain"), None);
        project
            .create_mask(Mask::full("cells", vec![6], 2, Symmetry::None))
            .unwrap();
        let search = Search {
            algorithm: Algorithm::Genetic,
            parameters: vec![OptimizedParameter {
                parameter: "length".into(),
                min: 50.0,
                max: 150.0,
                start: None,
            }],
            masks: vec![SearchedMask {
                mask: "cells".into(),
                levels: 2,
                start: "111111".into(),
            }],
            batch: Some(8),
            tolerance: 1e-3,
            assisted: false,
            seed: 3,
        };
        // Lowest at the pattern 010110 and a length of 100.
        let cost = |values: &[ParameterValue]| {
            let length: f64 = values[0].value.parse().unwrap();
            let wrong = values[1]
                .value
                .chars()
                .zip("010110".chars())
                .filter(|(a, b)| a != b)
                .count();
            wrong as f64 + ((length - 100.0) / 100.0).abs()
        };
        let job = manager
            .study(
                &study_spec(&project, Vec::new(), Some(160), Some(search)),
                &[],
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        let study = loop {
            let study = manager.study_record(job.id).unwrap();
            if manager.job(job.id).unwrap().is_finished() {
                break study;
            }
            for (index, evaluation) in study.evaluations.iter().enumerate() {
                if let EvaluationState::Waiting { cost: true, .. } = evaluation.state {
                    let value = cost(&evaluation.values);
                    manager
                        .tell(job.id, index, Told::new(), Some(value))
                        .unwrap();
                }
            }
            assert!(Instant::now() < deadline, "{study:#?}");
            std::thread::sleep(Duration::from_millis(2));
        };
        finished(manager, job.id);
        assert_eq!(study.evaluations[0].values[1].value, "111111");
        let best = &study.evaluations[study.best.unwrap()];
        assert_eq!(best.values[1].value, "010110", "{:?}", best.values);
        let mut genomes = std::collections::HashSet::new();
        for evaluation in &study.evaluations {
            let length: f64 = evaluation.values[0].value.parse().unwrap();
            let key = (
                evaluation.values[1].value.clone(),
                (length * 1e6).round() as i64,
            );
            assert!(genomes.insert(key), "{:?} ran twice", evaluation.values);
        }
    }

    #[test]
    fn a_cancelled_study_continues_from_its_best_point() {
        use crate::jobs::{
            goals::Told,
            optimize::Algorithm,
            study::{EvaluationState, Search, Study},
        };
        use odezva_core::data::optimization::OptimizedParameter;
        let fixture = start(test_solver(5), 2);
        let manager = &fixture.manager;
        let project = project(SolverSetup::new("test_time_domain"), None);
        let search = Search {
            masks: Vec::new(),
            algorithm: Algorithm::NelderMead,
            parameters: vec![OptimizedParameter {
                parameter: "length".into(),
                min: 50.0,
                max: 150.0,
                start: Some(60.0),
            }],
            batch: None,
            tolerance: 1e-3,
            assisted: false,
            seed: 1,
        };
        let job = manager
            .study(
                &study_spec(&project, Vec::new(), Some(400), Some(search)),
                &[],
            )
            .unwrap();
        let id = job.id;
        // Tells every waiting point its cost, lowest at a length of 123,
        // until `done`.
        let serve = |done: &dyn Fn(&Study) -> bool| -> Study {
            let deadline = Instant::now() + Duration::from_secs(60);
            loop {
                let study = manager.study_record(id).unwrap();
                if done(&study) {
                    return study;
                }
                for (index, evaluation) in study.evaluations.iter().enumerate() {
                    if let EvaluationState::Waiting { cost: true, .. } = evaluation.state {
                        let length: f64 = evaluation.values[0].value.parse().unwrap();
                        let cost = ((length - 123.0) / 100.0).powi(2);
                        manager.tell(id, index, Told::new(), Some(cost)).unwrap();
                    }
                }
                assert!(Instant::now() < deadline, "{study:#?}");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        assert!(manager.continue_study(id, &[]).is_err());
        serve(&|study| study.evaluations.len() >= 6);
        manager.cancel(id).unwrap();
        ended(manager, id);
        let study = manager.study_record(id).unwrap();
        let before = study.evaluations.len();
        assert!(study.evaluations.iter().all(|evaluation| matches!(
            evaluation.state,
            EvaluationState::Done | EvaluationState::Cancelled | EvaluationState::Waiting { .. }
        )));

        let job = manager.continue_study(id, &[]).unwrap();
        assert!(matches!(job.state, JobState::Running { .. }));
        assert!(manager.continue_study(id, &[]).is_err());
        let study = serve(&|_| manager.job(id).unwrap().is_finished());
        finished(manager, id);
        assert!(study.evaluations.len() > before);
        assert!(study.converged);
        let best = &study.evaluations[study.best.unwrap()];
        let length: f64 = best.values[0].value.parse().unwrap();
        assert!((length - 123.0).abs() < 0.5, "{length}");
        assert!(manager.continue_study(id, &[]).is_err());
    }

    #[test]
    fn a_restart_ends_a_study_and_fails_its_points_that_had_not_run() {
        let fixture = start(test_solver(50), 1);
        let project = project(SolverSetup::new("test_time_domain"), None);
        let study = fixture
            .manager
            .study(&study_spec(&project, Vec::new(), None, None), &[])
            .unwrap();
        let point = |value: &str| {
            vec![ParameterValue {
                parameter: "length".into(),
                value: value.into(),
            }]
        };
        let record = fixture
            .manager
            .evaluate(study.id, vec![point("90"), point("110")])
            .unwrap();
        let first = record.evaluations[0].job;
        let deadline = Instant::now() + Duration::from_secs(20);
        while !matches!(
            fixture.manager.job(first).unwrap().state,
            JobState::Running { .. }
        ) {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        fixture.manager.stop();
        // A crash leaves the record as it was: a point running, and a
        // batch waiting.
        let store = JobStore::open(&fixture.root).unwrap();
        let mut stale = store.study(study.id).unwrap();
        stale.evaluations[1].state = crate::jobs::study::EvaluationState::Running;
        stale.proposal = Some(vec![point("100")]);
        store.save_study(study.id, &stale).unwrap();

        let (notifications, _) = broadcast::channel(16);
        let manager = JobManager::start(
            JobStore::open(&fixture.root).unwrap(),
            vec![test_solver(0)],
            1,
            notifications,
        )
        .unwrap();
        assert!(matches!(
            manager.job(study.id).unwrap().state,
            JobState::Failed { .. }
        ));
        let record = manager.study_record(study.id).unwrap();
        assert!(record.proposal.is_none());
        for evaluation in &record.evaluations {
            assert_eq!(
                evaluation.state,
                crate::jobs::study::EvaluationState::Failed
            );
        }
        manager.stop();
    }

    #[test]
    fn a_studys_points_on_other_services_are_measured_there() {
        use crate::jobs::{
            goals::{Goal, Measure, Operator, Part as Shown, Told},
            network::NetworkParameters,
            study::EvaluationState,
        };
        let server = runtime();
        let (here, there) = (start(test_solver(0), 1), start(test_solver(0), 1));
        let (address, peer) = (
            serve(here.manager.clone(), &server),
            serve(there.manager.clone(), &server),
        );
        let manager = &here.manager;
        let project = project(SolverSetup::new("test_time_domain"), None);
        let goals = vec![Goal {
            measure: Measure::Network {
                output: None,
                parameters: NetworkParameters::Z,
                row: 0,
                column: 0,
                reference_impedances: None,
                load_impedances: None,
                distance_from: None,
                part: Shown::Real,
                band: None,
            },
            operator: Operator::Equal,
            target: 10.0.into(),
            weight: 2.0,
        }];
        let study = manager
            .study(
                &study_spec(&project, goals.clone(), Some(2), None),
                &[peer.clone(), address],
            )
            .unwrap();
        let value = |value: &str| {
            vec![ParameterValue {
                parameter: "length".into(),
                value: value.into(),
            }]
        };
        let record = manager
            .evaluate(study.id, vec![value("100"), value("90")])
            .unwrap();
        assert_eq!(
            record.evaluations[0].service.as_deref(),
            Some(peer.as_str())
        );
        assert_eq!(record.evaluations[1].service, None);
        finished(manager, study.id);
        let record = manager.study_record(study.id).unwrap();
        assert!(record.proposal.is_none());
        let remote = &record.evaluations[0];
        assert_eq!(remote.state, EvaluationState::Done, "{remote:?}");
        let mut measured = there
            .manager
            .store()
            .goals(remote.job, None, &goals, &Told::new())
            .unwrap();
        measured
            .goals
            .iter_mut()
            .for_each(|goal| goal.values.clear());
        assert_eq!(remote.report.as_ref(), Some(&measured));
        assert!(measured.cost > 0.0);
        assert_eq!(record.evaluations[1].state, EvaluationState::Done);
    }

    #[test]
    fn parts_run_on_other_job_services_and_join_here() {
        let server = runtime();
        let (here, there) = (start(test_solver(0), 1), start(test_solver(0), 1));
        let (address, peer) = (
            serve(here.manager.clone(), &server),
            serve(there.manager.clone(), &server),
        );
        let manager = &here.manager;
        manager.set_copy_limit(0);
        let project = project(
            SolverSetup::new("test_time_domain").with_diagnostic("steps"),
            None,
        );
        let whole = manager.submit(&spec(&project)).unwrap();
        // This one by its address, the other with a trailing slash.
        let group = manager
            .split(
                &spec(&project),
                None,
                &[format!("{peer}/"), address],
                SplitBy::Runs,
            )
            .unwrap();
        let parts = group.parts.clone().unwrap();
        assert_eq!(parts[0].service.as_deref(), Some(peer.as_str()));
        assert_eq!(parts[1].service, None);
        let remote = there.manager.job(parts[0].job).unwrap();
        assert_eq!(remote.part_of, Some(group.id));
        assert_eq!(remote.excitations, Some(vec![ExcitationId(0)]));
        finished(manager, whole.id);
        let group = finished(manager, group.id);
        assert!(worst(&s_values(manager, group.id), &s_values(manager, whole.id)) < 1e-12);

        // The other service's arrays stay there until read through this one.
        let store = manager.store();
        let (joined, alone) = (
            store.results(group.id).unwrap(),
            store.results(whole.id).unwrap(),
        );
        let mut fetched = 0;
        for result in joined
            .outputs
            .iter()
            .filter(|result| result.terminal.is_some())
        {
            let owner = Owner::Output(result.output);
            let same = alone
                .outputs
                .iter()
                .find(|own| own.output == result.output && own.terminal == result.terminal)
                .unwrap();
            for ((_, array), (_, own)) in result.data.arrays().into_iter().zip(same.data.arrays()) {
                let location = array.location.as_ref().unwrap();
                if location.service.is_some() {
                    fetched += 1;
                }
                let read = store.dataset(group.id, &owner, &array.dataset).unwrap();
                let original = store.dataset(whole.id, &owner, &own.dataset).unwrap();
                assert_eq!(read.shape, original.shape);
                assert_eq!(read.data.real_values(), original.data.real_values());
                assert_eq!(read.data.complex_values(), original.data.complex_values());
            }
        }
        assert!(fetched > 0);
        // Once fetched, kept: read again with the other service gone.
        there.manager.delete(parts[0].job).unwrap();
        for result in joined
            .outputs
            .iter()
            .filter(|result| result.terminal.is_some())
        {
            let owner = Owner::Output(result.output);
            for (_, array) in result.data.arrays() {
                store.dataset(group.id, &owner, &array.dataset).unwrap();
            }
        }

        // Rerun on the same services; deleting it deletes the part there.
        let again = manager.rerun(group.id).unwrap();
        let again = finished(manager, again.id);
        let remote = again.parts.as_ref().unwrap()[0].clone();
        assert_eq!(remote.service.as_deref(), Some(peer.as_str()));
        manager.delete(again.id).unwrap();
        assert!(there.manager.job(remote.job).is_err());
    }

    #[test]
    fn a_part_cancelled_on_its_service_fails_the_split_job() {
        let server = runtime();
        let (here, there) = (start(test_solver(20), 1), start(test_solver(20), 1));
        let peer = serve(there.manager.clone(), &server);
        let manager = &here.manager;
        let project = project(SolverSetup::new("test_time_domain"), None);
        let group = manager
            .split(
                &spec(&project),
                None,
                &["here".into(), peer.clone()],
                SplitBy::Runs,
            )
            .unwrap();
        let parts = group.parts.unwrap();
        assert_eq!(parts[1].service.as_deref(), Some(peer.as_str()));
        there.manager.cancel(parts[1].job).unwrap();
        let ended_group = ended(manager, group.id);
        let JobState::Failed { error, .. } = &ended_group.state else {
            panic!("{:?}", ended_group.state);
        };
        assert!(
            error.contains(&format!("excitations 1 on {peer} was cancelled")),
            "{error}"
        );
        // Cancelled, unless it finished before the other was seen cancelled:
        // that one is asked about every second.
        assert!(matches!(
            manager.job(parts[0].job).unwrap().state,
            JobState::Cancelled { .. } | JobState::Finished { .. }
        ));
    }

    #[test]
    fn a_split_job_calls_only_job_services_it_may() {
        let server = runtime();
        let (here, there) = (start(test_solver(0), 1), start(test_solver(0), 1));
        let peer = serve(there.manager.clone(), &server);
        let manager = &here.manager;
        let project = project(SolverSetup::new("test_time_domain"), None);
        let refused = |services: &[String]| match manager.split(
            &spec(&project),
            None,
            services,
            SplitBy::Runs,
        ) {
            Err(JobsError::Split(why)) => why,
            other => panic!("{other:?}"),
        };
        assert!(refused(&["https://lab:8082".into()]).contains("plain http"));
        assert!(refused(&["lab:8082".into()]).contains("not a job service's address"));
        // A port nothing listens on any more.
        let closed = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        assert!(refused(&[format!("http://{closed}")]).contains(&closed.to_string()));
        manager.allow_peers(vec!["http://127.0.0.1:1".into()]);
        assert!(refused(std::slice::from_ref(&peer)).contains("not a peer"));
        manager.allow_peers(vec![format!("{peer}/")]);
        let group = manager
            .split(&spec(&project), None, &[peer], SplitBy::Runs)
            .unwrap();
        assert!(
            group
                .parts
                .unwrap()
                .iter()
                .all(|part| part.service.is_some())
        );
    }
}

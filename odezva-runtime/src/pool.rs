//! The local worker pool: a queue of jobs by priority, run on worker
//! threads as [`admission`] lets them start.
//!
//! Jobs and results live in a [`JobStore`]. While a job is queued or
//! running, its current state (with progress) is kept here and saved on
//! every state change, not on every progress report.

use crate::{
    events::{JobDeleted, JobProgress, Notification},
    jobs::{
        Combination, Job, JobId, JobSpec, JobState, Phase, PointSplit, Progress, QueuePlace,
        SplitBy, SubmitError, SweepSpec,
        combine::combine,
        solver::{
            JobError, Mesher, RunContext, Solver, check_supported, mesh_job, port_modes_job,
            run_job_into,
        },
        store::{JobStore, StoreError},
    },
    peers::Peers,
};
use chrono::Utc;
use odezva_core::{
    data::{
        capability::{CoreUse, GpuUse, MesherInfo, SolverInfo},
        model::ModelIssue,
    },
    jobs::results::{Array, DiagnosticResult},
};
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    sync::{
        Arc, Condvar, Mutex, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use tokio::sync::broadcast;

mod admission;
mod split;

const VERSION: &str = env!("APP_VERSION");

/// The shortest time between two progress events of one job. Phase changes
/// are always sent.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

/// How long a job just started may take its memory before others start,
/// when memory runs short: while it prepares or meshes, up to this long.
const SETTLING: Duration = Duration::from_secs(30);

/// How often queued jobs look again at the machine's free memory and the
/// jobs settling.
const RECHECK: Duration = Duration::from_secs(1);

/// The free memory a job needs to start beside others: a tenth of the
/// machine's, at least a GiB.
fn memory_reserve(total: u64) -> u64 {
    (total / 10).max(1 << 30)
}

#[derive(Debug, thiserror::Error)]
pub enum JobsError {
    #[error(transparent)]
    Submit(#[from] SubmitError),

    #[error("this service has no solver '{0}'")]
    NoSolver(String),

    #[error("{0} has no mesher of its own")]
    NoMesher(String),

    #[error("meshing failed: {0}")]
    Meshing(String),

    #[error("{0} solves no port modes")]
    NoPortModes(String),

    #[error("solving the port modes failed: {0}")]
    PortModes(String),

    #[error("job {0} has not ended; cancel it first")]
    NotEnded(JobId),

    #[error("job {0} has already ended")]
    Ended(JobId),

    #[error("job {0} has no results to combine")]
    NoResults(JobId),

    #[error("job {0} is a combination; combine the job it combines instead")]
    Combined(JobId),

    #[error("{0}")]
    Split(String),

    #[error("job {0} is not a study")]
    NotStudy(JobId),

    #[error("job {part} is a part of split job {group}; delete that instead")]
    InGroup { part: JobId, group: JobId },

    #[error(transparent)]
    Store(#[from] StoreError),
}

struct Active {
    job: Job,
    cancel: Arc<AtomicBool>,
    /// While it runs on a GPU: that GPU, as its worker names it, and how
    /// the job uses it.
    gpu: Option<(String, GpuUse)>,
    /// While it runs: the cores it claims and when it started.
    running: Option<(CoreUse, Instant)>,
}

#[derive(Default)]
struct Queue {
    /// By priority, then in the order submitted.
    waiting: VecDeque<JobId>,
    /// Queued and running jobs.
    active: HashMap<JobId, Active>,
    /// Workers waiting for a job.
    idle: BTreeSet<usize>,
    stopping: bool,
}

impl Queue {
    /// Puts `id` in the waiting line behind every job of its priority or
    /// higher.
    fn line_up(&mut self, id: JobId) {
        let priority = self.active[&id].job.priority;
        let at = self
            .waiting
            .iter()
            .position(|other| self.active[other].job.priority < priority)
            .unwrap_or(self.waiting.len());
        self.waiting.insert(at, id);
    }
}

pub struct JobManager {
    store: JobStore,
    /// By solver id.
    solvers: HashMap<String, Arc<dyn Solver>>,

    /// What each solver reports of itself, in the order they were given.
    infos: Vec<SolverInfo>,

    queue: Mutex<Queue>,
    available: Condvar,
    notifications: broadcast::Sender<Arc<Notification>>,
    workers: Mutex<Vec<JoinHandle<()>>>,
    worker_count: usize,
    /// The threads following split jobs' parts.
    coordinators: Mutex<Vec<JoinHandle<()>>>,
    /// The records of running studies, by their jobs.
    studies: Mutex<HashMap<JobId, split::study::OpenStudy>>,
    /// Bytes: a part's arrays up to this size are copied into its split
    /// job; larger ones stay where they are.
    copy_limit: AtomicU64,
    /// The GPU each worker steps on, by its index modulo their number.
    gpus: Mutex<Vec<String>>,
    /// Other job services, which run parts of split jobs.
    peers: Arc<Peers>,
    /// Tells this service from others in their status, whatever address
    /// a client knows it by.
    instance: String,
    me: Weak<Self>,
}

impl JobManager {
    /// Fails jobs a previous run left unfinished and starts `workers`
    /// threads.
    pub fn start(
        store: JobStore,
        solvers: Vec<Arc<dyn Solver>>,
        workers: usize,
        notifications: broadcast::Sender<Arc<Notification>>,
    ) -> Result<Arc<Self>, StoreError> {
        for job in store.recover_interrupted()? {
            tracing::warn!("job {} was interrupted by a stop", job.id);
        }
        let infos: Vec<SolverInfo> = solvers.iter().map(|solver| solver.info()).collect();
        let peers = Arc::new(Peers::default());
        let store = store.with_peers(peers.clone());
        let manager = Arc::new_cyclic(|me| Self {
            store,
            solvers: infos
                .iter()
                .map(|info| info.id.clone())
                .zip(solvers)
                .collect(),
            infos,
            queue: Mutex::default(),
            available: Condvar::new(),
            notifications,
            workers: Mutex::default(),
            worker_count: workers.max(1),
            coordinators: Mutex::default(),
            studies: Mutex::default(),
            copy_limit: AtomicU64::new(split::COPY_LIMIT),
            gpus: Mutex::default(),
            peers,
            instance: uuid::Uuid::new_v4().to_string(),
            me: me.clone(),
        });
        let handles = (0..workers.max(1))
            .map(|index| {
                let manager = manager.clone();
                std::thread::Builder::new()
                    .name(format!("job-worker-{index}"))
                    .spawn(move || manager.work(index))
                    .expect("failed to start a job worker thread")
            })
            .collect();
        *manager.workers.lock().unwrap() = handles;
        Ok(manager)
    }

    pub fn store(&self) -> &JobStore {
        &self.store
    }

    pub fn solvers(&self) -> &[SolverInfo] {
        &self.infos
    }

    /// The solvers' meshers, each once, in the order of their solvers.
    pub fn meshers(&self) -> Vec<MesherInfo> {
        let mut meshers: Vec<MesherInfo> = Vec::new();
        for info in &self.infos {
            if let Some(mesher) = self.solvers[&info.id].mesher() {
                let mesher = mesher.info();
                if meshers.iter().all(|known| known.id != mesher.id) {
                    meshers.push(mesher);
                }
            }
        }
        meshers
    }

    /// The mesh a job of `spec` would run on, from its solver's mesher,
    /// without queueing it.
    pub fn mesh(&self, spec: &JobSpec) -> Result<DiagnosticResult<Array>, JobsError> {
        let model = spec.build_model();
        let setup = model
            .setups
            .iter()
            .find(|setup| setup.id == spec.setup)
            .ok_or(SubmitError::SetupNotFound(spec.setup))?;
        let id = &setup.setup.solver;
        let solver = self
            .solvers
            .get(id)
            .ok_or_else(|| JobsError::NoSolver(id.clone()))?;
        let info = solver.info();
        let mesher: Arc<dyn Mesher> = solver
            .mesher()
            .ok_or_else(|| JobsError::NoMesher(info.name.clone()))?;
        mesh_job(spec, &info, mesher.as_ref()).map_err(|error| match error {
            JobError::Submit(error) => JobsError::Submit(error),
            error => JobsError::Meshing(error.to_string()),
        })
    }

    /// The modes of the spec's waveguide ports as its setup's solver would
    /// solve them, without queueing it.
    pub fn port_modes(&self, spec: &JobSpec) -> Result<DiagnosticResult<Array>, JobsError> {
        let model = spec.build_model();
        let setup = model
            .setups
            .iter()
            .find(|setup| setup.id == spec.setup)
            .ok_or(SubmitError::SetupNotFound(spec.setup))?;
        let id = &setup.setup.solver;
        let solver = self
            .solvers
            .get(id)
            .ok_or_else(|| JobsError::NoSolver(id.clone()))?;
        match port_modes_job(spec, solver.as_ref()) {
            Ok(Some(modes)) => Ok(modes),
            Ok(None) => Err(JobsError::NoPortModes(solver.info().name)),
            Err(JobError::Submit(error)) => Err(JobsError::Submit(error)),
            Err(error) => Err(JobsError::PortModes(error.to_string())),
        }
    }

    /// Checks a submitted spec, as the editor did, and queues a job for it.
    pub fn submit(&self, spec: &JobSpec) -> Result<Job, JobsError> {
        let model = spec.model()?;
        let job = Job::queued(spec)?;
        let solver = self
            .infos
            .iter()
            .find(|info| info.id == job.solver)
            .ok_or_else(|| JobsError::NoSolver(job.solver.clone()))?;
        check_supported(&model, spec.setup, solver)?;
        self.enqueue(job, spec)
    }

    /// What the setup's solver would reject in `spec`: what the setup uses
    /// that the solver does not support, and settings it does not take.
    /// General model issues are left to the editor.
    pub fn check(&self, spec: &JobSpec) -> Result<Vec<ModelIssue>, JobsError> {
        let model = spec.build_model();
        let setup = model
            .setups
            .iter()
            .find(|setup| setup.id == spec.setup)
            .ok_or(SubmitError::SetupNotFound(spec.setup))?;
        let solver = self
            .infos
            .iter()
            .find(|info| info.id == setup.setup.solver)
            .ok_or_else(|| JobsError::NoSolver(setup.setup.solver.clone()))?;
        Ok(match check_supported(&model, spec.setup, solver) {
            Ok(_) => Vec::new(),
            Err(SubmitError::NotRunnable { issues }) => issues,
            Err(error) => return Err(error.into()),
        })
    }

    /// Queues a new job with the spec of `id`.
    pub fn rerun(&self, id: JobId) -> Result<Job, JobsError> {
        let old = self.job(id)?;
        if old.study {
            return self.rerun_study(&old);
        }
        if old.adapt {
            let request = crate::jobs::adapt::AdaptSpec {
                spec: self.store.spec(id)?,
                settings: self.store.adaptation(id)?.settings,
            };
            return self.adapt(&request);
        }
        let spec = self.store.spec(id)?;
        if let Some(parts) = &old.parts
            && parts.iter().any(|part| part.values.is_some())
        {
            let points = parts
                .iter()
                .map(|part| part.values.clone().unwrap_or_default())
                .collect();
            // Split points again as the first point that was.
            let inner = parts
                .iter()
                .filter(|part| part.service.is_none())
                .find_map(|part| self.job(part.job).ok()?.parts);
            return match inner {
                Some(inner) => self.sweep(
                    &SweepSpec { spec, points },
                    &split::services_of(&inner),
                    Some(PointSplit {
                        by: if inner.iter().any(|part| part.band.is_some()) {
                            SplitBy::Band
                        } else {
                            SplitBy::Runs
                        },
                        parts: Some(inner.len()),
                    }),
                ),
                None => self.sweep(
                    &SweepSpec { spec, points },
                    &split::services_of(parts),
                    None,
                ),
            };
        }
        if let Some(parts) = &old.parts {
            let by = if parts.iter().any(|part| part.band.is_some()) {
                SplitBy::Band
            } else {
                SplitBy::Runs
            };
            return self.split(&spec, Some(parts.len()), &split::services_of(parts), by);
        }
        let job = Job {
            id: JobId::random(),
            submitted_at: Utc::now(),
            state: JobState::Queued,
            part_of: None,
            ..old
        };
        self.enqueue(job, &spec)
    }

    /// Queues a job that combines the runs of `combination.source`, after
    /// checking its drives against that job's snapshot.
    pub fn combine(&self, combination: Combination) -> Result<Job, JobsError> {
        let source = self.job(combination.source)?;
        if source.combination.is_some() {
            return Err(JobsError::Combined(source.id));
        }
        if !matches!(source.state, JobState::Finished { .. }) {
            return Err(JobsError::NoResults(source.id));
        }
        let spec = self.store.spec(source.id)?;
        spec.combination_model(&combination)?;
        let job = Job {
            id: JobId::random(),
            submitted_at: Utc::now(),
            state: JobState::Queued,
            combination: Some(combination),
            parts: None,
            part_of: None,
            excitations: None,
            band: None,
            values: None,
            ..source
        };
        self.enqueue(job, &spec)
    }

    /// Stores a job and queues it.
    fn enqueue(&self, job: Job, spec: &JobSpec) -> Result<Job, JobsError> {
        if !self.solvers.contains_key(&job.solver) {
            return Err(JobsError::NoSolver(job.solver.clone()));
        }
        self.store.create(&job, spec)?;
        let mut queue = self.queue.lock().unwrap();
        queue.active.insert(
            job.id,
            Active {
                job: job.clone(),
                cancel: Arc::default(),
                gpu: None,
                running: None,
            },
        );
        queue.line_up(job.id);
        // Arranging publishes it with its place, under the lock: a worker
        // needs the lock to start the job, so the queued event always comes
        // before the running one.
        self.arrange(&mut queue);
        let job = queue.active[&job.id].job.clone();
        drop(queue);
        // Not every worker may take it: one whose GPU is busy waits on.
        self.available.notify_all();
        Ok(job)
    }

    /// A job's current state.
    pub fn job(&self, id: JobId) -> Result<Job, JobsError> {
        if let Some(active) = self.queue.lock().unwrap().active.get(&id) {
            return Ok(active.job.clone());
        }
        Ok(self.store.job(id)?)
    }

    /// Every job, newest first, with the current state of active ones.
    /// Jobs running, jobs waiting, and how many can run at once.
    pub fn load(&self) -> (usize, usize, usize) {
        let queue = self.queue.lock().unwrap();
        // A split job runs no solver; its parts count.
        let running = queue
            .active
            .values()
            .filter(|active| active.job.parts.is_none())
            .filter(|active| matches!(active.job.state, JobState::Running { .. }))
            .count();
        (running, queue.waiting.len(), self.worker_count)
    }

    pub fn jobs(&self) -> Result<Vec<Job>, JobsError> {
        let mut jobs = self.store.jobs()?;
        let queue = self.queue.lock().unwrap();
        for job in &mut jobs {
            if let Some(active) = queue.active.get(&job.id) {
                *job = active.job.clone();
            }
        }
        Ok(jobs)
    }

    /// Cancels a job. A queued job ends at once; a running one ends as
    /// cancelled when its solver next checks.
    pub fn cancel(&self, id: JobId) -> Result<Job, JobsError> {
        let mut queue = self.queue.lock().unwrap();
        let Some(active) = queue.active.get(&id) else {
            drop(queue);
            self.store.job(id)?;
            return Err(JobsError::Ended(id));
        };
        active.cancel.store(true, Ordering::Relaxed);
        if !matches!(active.job.state, JobState::Queued) {
            return Ok(active.job.clone());
        }
        let mut job = active.job.clone();
        job.state = JobState::Cancelled {
            finished_at: Utc::now(),
        };
        job.queue = None;
        // Saved while still active, so readers never see it queued in the
        // store; a small file, written under the lock.
        self.store.save(&job)?;
        queue.waiting.retain(|&waiting| waiting != id);
        queue.active.remove(&id);
        self.arrange(&mut queue);
        drop(queue);
        self.publish_job(&job);
        self.available.notify_all();
        Ok(job)
    }

    /// Sets a job's priority. A queued job moves in the queue: behind every
    /// job of its new priority or higher.
    pub fn set_priority(&self, id: JobId, priority: i32) -> Result<Job, JobsError> {
        let mut queue = self.queue.lock().unwrap();
        let Some(active) = queue.active.get_mut(&id) else {
            drop(queue);
            self.store.job(id)?;
            return Err(JobsError::Ended(id));
        };
        active.job.priority = priority;
        let mut stored = active.job.clone();
        stored.queue = None;
        // Saved under the lock, as a cancel is: a small file.
        self.store.save(&stored)?;
        if queue.waiting.contains(&id) {
            queue.waiting.retain(|&waiting| waiting != id);
            queue.line_up(id);
        }
        self.publish_job(&queue.active[&id].job);
        self.arrange(&mut queue);
        let job = queue.active[&id].job.clone();
        drop(queue);
        self.available.notify_all();
        Ok(job)
    }

    /// Deletes an ended job and its results; a split job with its parts.
    pub fn delete(&self, id: JobId) -> Result<(), JobsError> {
        if self.queue.lock().unwrap().active.contains_key(&id) {
            return Err(JobsError::NotEnded(id));
        }
        let job = self.store.job(id)?;
        if let Some(group) = job.part_of
            && self.store.job(group).is_ok()
        {
            return Err(JobsError::InGroup { part: id, group });
        }
        self.store.delete(id)?;
        for part in job.parts.iter().flatten() {
            self.delete_part(part);
        }
        self.publish_deleted(id);
        Ok(())
    }

    fn publish_deleted(&self, id: JobId) {
        let _ = self
            .notifications
            .send(Arc::new(Notification::JobDeleted(JobDeleted {
                job_id: id,
            })));
    }

    /// Stops the workers: queued jobs and running ones fail as interrupted.
    /// Waits for running solvers to notice.
    pub fn stop(&self) {
        let mut queue = self.queue.lock().unwrap();
        queue.stopping = true;
        let waiting: Vec<_> = queue.waiting.drain(..).collect();
        let mut interrupted = Vec::new();
        for id in waiting {
            if let Some(active) = queue.active.remove(&id) {
                interrupted.push(active.job);
            }
        }
        for active in queue.active.values() {
            active.cancel.store(true, Ordering::Relaxed);
        }
        drop(queue);
        self.available.notify_all();

        for mut job in interrupted {
            job.state = interrupted_state();
            self.save_and_publish(&job);
        }
        for handle in self.workers.lock().unwrap().drain(..) {
            let _ = handle.join();
        }
        let coordinators: Vec<_> = self.coordinators.lock().unwrap().drain(..).collect();
        for handle in coordinators {
            let _ = handle.join();
        }
    }

    /// This service's instance, as its status gives it.
    pub fn instance(&self) -> &str {
        &self.instance
    }

    /// Lets split jobs call only the job services `peers`; empty, any a
    /// client names.
    pub fn allow_peers(&self, peers: Vec<String>) {
        self.peers.allow(peers);
    }

    /// Sets the GPUs the workers step on: worker `i` on `gpus[i % len]`,
    /// as [`odezva_solver::gpu::choose`] takes them. Empty: each solver's
    /// own choice.
    pub fn set_gpus(&self, gpus: Vec<String>) {
        *self.gpus.lock().unwrap() = gpus;
    }

    /// The GPU worker `index` steps on, if one was set.
    fn gpu(&self, index: usize) -> Option<String> {
        let gpus = self.gpus.lock().unwrap();
        (!gpus.is_empty()).then(|| gpus[index % gpus.len()].clone())
    }

    fn work(&self, index: usize) {
        while let Some((job, cancel)) = self.next_job(index) {
            self.run(job, cancel, index);
        }
    }

    /// How a job's runs use a GPU: as its solver's do; a combination runs
    /// none.
    fn gpu_use(&self, job: &Job) -> GpuUse {
        if job.combination.is_some() {
            return GpuUse::None;
        }
        self.infos
            .iter()
            .find(|info| info.id == job.solver)
            .map_or(GpuUse::None, |info| info.gpu)
    }

    /// How many cores a job's runs keep busy: as its solver's do; a
    /// combination one.
    fn core_use(&self, job: &Job) -> CoreUse {
        if job.combination.is_some() {
            return CoreUse::One;
        }
        self.infos
            .iter()
            .find(|info| info.id == job.solver)
            .map_or(CoreUse::All, |info| info.cores)
    }

    /// The machine as admission sees it now.
    fn room(&self) -> admission::Room {
        let machine = crate::status::Machine::read();
        admission::Room {
            cores: machine.cores,
            memory: match (machine.memory_available, machine.memory_total) {
                (Some(available), Some(total)) if available < memory_reserve(total) => {
                    admission::Memory::Low
                }
                (Some(available), Some(total)) if available < 3 * memory_reserve(total) => {
                    admission::Memory::Short
                }
                _ => admission::Memory::Plenty,
            },
        }
    }

    /// Decides which queued jobs the free workers start, and gives every
    /// queued job its place, publishing those that changed. The jobs to
    /// start, with their workers.
    fn arrange(&self, queue: &mut Queue) -> Vec<(JobId, usize)> {
        let ids: Vec<JobId> = queue.waiting.iter().copied().collect();
        let wants: Vec<admission::Want> = ids
            .iter()
            .map(|id| {
                let job = &queue.active[id].job;
                admission::Want {
                    gpu: self.gpu_use(job),
                    cores: self.core_use(job),
                }
            })
            .collect();
        let running: Vec<admission::Held> = queue
            .active
            .values()
            .filter_map(|active| {
                let (cores, since) = active.running?;
                let starting = matches!(
                    &active.job.state,
                    JobState::Running { progress, .. }
                        if matches!(progress.phase, Phase::Preparing | Phase::Meshing)
                );
                Some(admission::Held {
                    gpu: active.gpu.clone(),
                    cores,
                    settling: starting && since.elapsed() < SETTLING,
                })
            })
            .collect();
        let idle: Vec<usize> = queue.idle.iter().copied().collect();
        // Workers without a GPU set all step on the solvers' choice: one GPU.
        let gpus: Vec<String> = idle
            .iter()
            .map(|&index| self.gpu(index).unwrap_or_default())
            .collect();
        let plan = admission::arrange(&wants, &running, &gpus, self.room());

        let mut starts = Vec::new();
        for (position, (id, verdict)) in ids.iter().zip(plan).enumerate() {
            let place = QueuePlace {
                position: position + 1,
                waiting_for: verdict.err(),
            };
            if let Ok(at) = verdict {
                starts.push((*id, idle[at]));
            }
            let job = &mut queue
                .active
                .get_mut(id)
                .expect("waiting jobs are active")
                .job;
            if job.queue != Some(place) {
                job.queue = Some(place);
                self.publish_job(job);
            }
        }
        starts
    }

    /// Waits for the next queued job worker `index` may start, as
    /// [`admission`] lets it, and marks it running; `None` when stopping.
    fn next_job(&self, index: usize) -> Option<(Job, Arc<AtomicBool>)> {
        let mut queue = self.queue.lock().unwrap();
        queue.idle.insert(index);
        loop {
            if queue.stopping {
                queue.idle.remove(&index);
                return None;
            }
            let starts = self.arrange(&mut queue);
            if starts.iter().any(|&(_, worker)| worker != index) {
                self.available.notify_all();
            }
            if let Some(&(id, _)) = starts.iter().find(|&&(_, worker)| worker == index) {
                queue.idle.remove(&index);
                queue.waiting.retain(|&waiting| waiting != id);
                let gpu = self.gpu(index).unwrap_or_default();
                let active = queue.active.get_mut(&id).expect("waiting jobs are active");
                let used = self.gpu_use(&active.job);
                active.gpu = (used != GpuUse::None).then_some((gpu, used));
                active.running = Some((self.core_use(&active.job), Instant::now()));
                active.job.queue = None;
                active.job.state = JobState::Running {
                    started_at: Utc::now(),
                    progress: Progress::new(Phase::Preparing),
                };
                let started = (active.job.clone(), active.cancel.clone());
                // The jobs behind it move up.
                self.arrange(&mut queue);
                return Some(started);
            }
            // Free memory and jobs settling change without a notice.
            queue = if queue.waiting.is_empty() {
                self.available.wait(queue).unwrap()
            } else {
                self.available.wait_timeout(queue, RECHECK).unwrap().0
            };
        }
    }

    fn run(&self, mut job: Job, cancel: Arc<AtomicBool>, worker: usize) {
        self.save_and_publish(&job);
        let JobState::Running { started_at, .. } = job.state else {
            unreachable!("next_job marks jobs running");
        };

        job.state = match self.execute(&job, cancel, worker) {
            Outcome::Finished => JobState::Finished {
                started_at,
                finished_at: Utc::now(),
            },
            Outcome::Cancelled if self.queue.lock().unwrap().stopping => interrupted_state(),
            Outcome::Cancelled => JobState::Cancelled {
                finished_at: Utc::now(),
            },
            Outcome::Failed(error) => JobState::Failed {
                finished_at: Utc::now(),
                error,
            },
        };
        // Saved before it leaves the active jobs, so readers never see the
        // stored running state of an ended job.
        self.save(&job);
        let mut queue = self.queue.lock().unwrap();
        queue.active.remove(&job.id);
        self.publish_job(&job);
        self.arrange(&mut queue);
        drop(queue);
        // Its GPU may be free for a job that waits for it whole.
        self.available.notify_all();
    }

    /// Loads the spec, runs the solver and saves the results.
    fn execute(&self, job: &Job, cancel: Arc<AtomicBool>, worker: usize) -> Outcome {
        let spec = match self.store.spec(job.id) {
            Ok(spec) => spec,
            Err(error) => return Outcome::Failed(format!("loading the job failed: {error}")),
        };
        let solver = self.solvers[&job.solver].clone();
        let mut last: Option<(Instant, Phase)> = None;
        let mut context = RunContext::new(cancel, |progress: &Progress| {
            let now = Instant::now();
            if let Some((time, phase)) = last
                && phase == progress.phase
                && now - time < PROGRESS_INTERVAL
            {
                return;
            }
            last = Some((now, progress.phase));
            self.progress(job.id, progress);
        })
        .with_gpu(self.gpu(worker));
        let outcome = match &job.combination {
            Some(combination) => match self.store.load_results(combination.source) {
                Ok(source) => combine(&spec, combination, source, &mut context),
                Err(error) => {
                    return Outcome::Failed(format!(
                        "loading the results of job {} failed: {error}",
                        combination.source
                    ));
                }
            },
            None => {
                let dir = match self.store.data_dir(job.id) {
                    Ok(dir) => dir,
                    Err(error) => {
                        return Outcome::Failed(format!("loading the job failed: {error}"));
                    }
                };
                // The solver writes the arrays where the store keeps them.
                return match run_job_into(&spec, solver.as_ref(), &mut context, &dir) {
                    Ok(index) => match self.store.save_index(job.id, &index) {
                        Ok(()) => Outcome::Finished,
                        Err(error) => {
                            Outcome::Failed(format!("saving the results failed: {error}"))
                        }
                    },
                    Err(error) if error.is_cancelled() => Outcome::Cancelled,
                    Err(error) => Outcome::Failed(error.to_string()),
                };
            }
        };
        match outcome {
            Ok(results) => match self.store.save_results(job.id, results) {
                Ok(_) => Outcome::Finished,
                Err(error) => Outcome::Failed(format!("saving the results failed: {error}")),
            },
            Err(error) if error.is_cancelled() => Outcome::Cancelled,
            Err(error) => Outcome::Failed(error.to_string()),
        }
    }

    fn progress(&self, id: JobId, progress: &Progress) {
        if let Some(active) = self.queue.lock().unwrap().active.get_mut(&id)
            && let JobState::Running {
                progress: stored, ..
            } = &mut active.job.state
        {
            *stored = progress.clone();
        }
        let _ = self
            .notifications
            .send(Arc::new(Notification::JobProgress(JobProgress {
                job_id: id,
                progress: progress.clone(),
            })));
    }

    fn save(&self, job: &Job) {
        if let Err(error) = self.store.save(job) {
            tracing::error!("saving job {} failed: {error}", job.id);
        }
    }

    fn save_and_publish(&self, job: &Job) {
        self.save(job);
        self.publish_job(job);
    }

    fn publish_job(&self, job: &Job) {
        let _ = self
            .notifications
            .send(Arc::new(Notification::Job(Box::new(job.clone()))));
    }
}

enum Outcome {
    Finished,
    Cancelled,
    Failed(String),
}

fn interrupted_state() -> JobState {
    JobState::Failed {
        finished_at: Utc::now(),
        error: "interrupted: the application stopped before the job ended".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::{
        results::OutputData,
        test_solver::{TestKind, TestSolver},
    };
    use odezva_core::data::{
        capability::ExcitationType,
        domain::{Dimension, Face},
        excitation::{ExcitationInput, ExcitationKind},
        geometry::Point,
        material::MaterialId,
        model::IssueCode,
        object::{ObjectInput, Shape},
        output::{Component, OutputInput, OutputKind, ProbeField},
        project::Project,
        setup::{SetupId, SetupInput, SolverSetup},
        units::{Interval, Units},
    };
    use std::path::PathBuf;

    const TD: SetupId = SetupId(0);
    const FD: SetupId = SetupId(1);

    /// A slab with a port and a probe; a time-domain setup and a
    /// frequency-domain one.
    fn project() -> Project {
        let mut project = Project::new(
            "jobs".into(),
            Dimension::One,
            Units::default(),
            Interval::new("1".into(), "10".into()),
        )
        .unwrap();
        project
            .create_object(ObjectInput::new(
                "slab",
                MaterialId(0),
                Shape::interval("0", "5"),
            ))
            .unwrap();
        project
            .create_excitation(ExcitationInput {
                placing: Default::default(),
                name: "p1".into(),
                signal: None,
                kind: ExcitationKind::port(Face::ZMin),
            })
            .unwrap();
        project
            .create_output(OutputInput {
                placing: Default::default(),
                name: "probe".into(),
                kind: OutputKind::FieldProbe {
                    field: ProbeField::E,
                    component: Component::X,
                    position: Point::z("1".into()),
                    band: None,
                    conversion: None,
                },
            })
            .unwrap();
        project
            .create_setup(SetupInput {
                name: "td".into(),
                setup: SolverSetup::new("test_time_domain"),
            })
            .unwrap();
        project
            .create_setup(SetupInput {
                name: "fd".into(),
                setup: SolverSetup::new("test_frequency_domain").with("points", "5"),
            })
            .unwrap();
        project
    }

    struct Fixture {
        root: PathBuf,
        manager: Arc<JobManager>,
        events: broadcast::Receiver<Arc<Notification>>,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            self.manager.stop();
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    /// A manager with one worker and a time-domain test solver sleeping
    /// `step_ms` per step.
    fn start(step_ms: u64) -> Fixture {
        let root = std::env::temp_dir().join(format!("odezva-app-jobs-{}", uuid::Uuid::new_v4()));
        start_in(root, step_ms)
    }

    fn start_in(root: PathBuf, step_ms: u64) -> Fixture {
        let (notifications, events) = broadcast::channel(1024);
        let solver =
            TestSolver::new(TestKind::TimeDomain).with_step_delay(Duration::from_millis(step_ms));
        let manager = JobManager::start(
            JobStore::open(&root).unwrap(),
            vec![Arc::new(solver)],
            1,
            notifications,
        )
        .unwrap();
        Fixture {
            root,
            manager,
            events,
        }
    }

    /// A spec as any client could send it, unchecked.
    fn spec(project: &Project, setup: SetupId) -> JobSpec {
        JobSpec {
            project: serde_json::from_value(serde_json::to_value(project).unwrap()).unwrap(),
            setup,
            project_id: None,
            excitations: None,
            part_of: None,
            band: None,
            values: None,
            mesh_lines: None,
            priority: 0,
        }
    }

    fn submit(manager: &JobManager, project: &Project) -> Job {
        manager.submit(&spec(project, TD)).unwrap()
    }

    /// Waits until the job satisfies `done`, for at most five seconds.
    fn wait(manager: &JobManager, id: JobId, done: impl Fn(&JobState) -> bool) -> Job {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let job = manager.job(id).unwrap();
            if done(&job.state) {
                return job;
            }
            assert!(Instant::now() < deadline, "job stuck in {:?}", job.state);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn ended(state: &JobState) -> bool {
        !matches!(state, JobState::Queued | JobState::Running { .. })
    }

    #[test]
    fn the_load_counts_running_and_waiting_jobs_against_the_workers() {
        let fixture = start(50);
        let manager = &fixture.manager;
        assert_eq!(manager.load(), (0, 0, 1));
        let project = project();
        let first = submit(manager, &project);
        let second = submit(manager, &project);
        wait(manager, first.id, |state| {
            matches!(state, JobState::Running { .. })
        });
        assert_eq!(manager.load(), (1, 1, 1));
        manager.cancel(first.id).unwrap();
        manager.cancel(second.id).unwrap();
        wait(manager, second.id, ended);
        wait(manager, first.id, ended);
        assert_eq!(manager.load(), (0, 0, 1));
    }

    #[test]
    fn a_combination_is_a_job_of_its_own_over_another_jobs_runs() {
        use odezva_core::data::{excitation::ExcitationId, setup::Drive};
        let fixture = start(0);
        let manager = &fixture.manager;
        let source = submit(manager, &project());
        let drives = |delay: &str| Combination {
            source: source.id,
            drives: vec![Drive {
                excitation: ExcitationId(0),
                copy: None,
                mode: 0,
                amplitude: Some("2".into()),
                delay: Some(delay.into()),
                phase: None,
            }],
            reference_signal: None,
            phase_frequency: None,
        };
        // Not before the job has results.
        let early = manager.combine(drives("0"));
        assert!(
            matches!(early, Err(JobsError::NoResults(_))) || early.is_ok(),
            "{early:?}"
        );
        wait(manager, source.id, ended);
        let error = manager.combine(drives("-1")).unwrap_err();
        assert!(
            matches!(&error, JobsError::Submit(SubmitError::NotRunnable { issues })
                if issues[0].field.as_deref() == Some("drives[0].delay")),
            "{error:?}"
        );

        let job = manager.combine(drives("0.1")).unwrap();
        assert_eq!(job.combination.as_ref().unwrap().source, source.id);
        assert_eq!(job.setup, source.setup);
        let job = wait(manager, job.id, ended);
        assert!(
            matches!(job.state, JobState::Finished { .. }),
            "{:?}",
            job.state
        );
        let results = manager.store().load_results(job.id).unwrap();
        let OutputData::TimeSignal(signal) = &results.outputs[0].data else {
            panic!("{:?}", results.outputs[0].data);
        };
        assert_eq!(results.outputs[0].terminal, None);
        assert!(signal.spectrum.is_some());

        // Rerunning combines again; a combination cannot be combined.
        let again = wait(manager, manager.rerun(job.id).unwrap().id, ended);
        assert!(
            matches!(again.state, JobState::Finished { .. }),
            "{:?}",
            again.state
        );
        assert!(again.combination.is_some());
        let mut nested = drives("0");
        nested.source = job.id;
        assert!(matches!(
            manager.combine(nested),
            Err(JobsError::Combined(_))
        ));
    }

    #[test]
    fn a_job_runs_to_results_and_reports_each_state() {
        let mut fixture = start(0);
        let project = project();
        let job = submit(&fixture.manager, &project);
        let job = wait(&fixture.manager, job.id, ended);
        assert!(
            matches!(job.state, JobState::Finished { .. }),
            "{:?}",
            job.state
        );

        let results = fixture.manager.store().results(job.id).unwrap();
        assert!(matches!(results.outputs[0].data, OutputData::TimeSignal(_)));

        let mut states = Vec::new();
        while let Ok(notification) = fixture.events.try_recv() {
            if let Notification::Job(event) = notification.as_ref() {
                states.push(match event.state {
                    JobState::Queued => "queued",
                    JobState::Running { .. } => "running",
                    JobState::Finished { .. } => "finished",
                    _ => "other",
                });
            }
        }
        assert_eq!(states, ["queued", "running", "finished"]);

        // A rerun has the same snapshot and its own results.
        let rerun = fixture.manager.rerun(job.id).unwrap();
        assert_ne!(rerun.id, job.id);
        assert_eq!(rerun.fingerprint, job.fingerprint);
        wait(&fixture.manager, rerun.id, ended);
        assert_eq!(fixture.manager.jobs().unwrap().len(), 2);

        while fixture.events.try_recv().is_ok() {}
        fixture.manager.delete(job.id).unwrap();
        assert!(matches!(
            fixture.manager.job(job.id),
            Err(JobsError::Store(StoreError::JobNotFound(_)))
        ));
        // Clients learn of the deletion.
        let deleted = std::iter::from_fn(|| fixture.events.try_recv().ok()).any(|notification| {
            matches!(notification.as_ref(), Notification::JobDeleted(event) if event.job_id == job.id)
        });
        assert!(deleted);
    }

    #[test]
    fn submitting_needs_a_runnable_setup_and_a_solver() {
        let fixture = start(0);
        let project = project();
        // Only a time-domain solver is installed.
        assert!(matches!(
            fixture.manager.submit(&spec(&project, FD)),
            Err(JobsError::NoSolver(id)) if id == "test_frequency_domain"
        ));
        assert!(matches!(
            fixture.manager.submit(&spec(&project, SetupId(9))),
            Err(JobsError::Submit(SubmitError::SetupNotFound(_)))
        ));
        let mut broken = project;
        broken
            .update_output(
                odezva_core::data::output::OutputId(0),
                odezva_core::data::output::OutputPatch {
                    kind: Some(OutputKind::FieldProbe {
                        field: ProbeField::E,
                        component: Component::X,
                        position: Point::z("100".into()),
                        band: None,
                        conversion: None,
                    }),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(matches!(
            fixture.manager.submit(&spec(&broken, TD)),
            Err(JobsError::Submit(SubmitError::NotRunnable { .. }))
        ));
    }

    #[test]
    fn a_part_of_a_split_job_runs_some_of_the_setups_excitations() {
        use odezva_core::data::excitation::ExcitationId;
        let fixture = start(0);
        let project = project();
        let part = |excitations| JobSpec {
            excitations: Some(excitations),
            ..spec(&project, TD)
        };
        assert!(matches!(
            fixture.manager.submit(&part(vec![ExcitationId(3)])),
            Err(JobsError::Submit(SubmitError::NotRunnable { .. }))
        ));
        let job = fixture
            .manager
            .submit(&part(vec![ExcitationId(0)]))
            .unwrap();
        assert_eq!(job.excitations, Some(vec![ExcitationId(0)]));
        let job = wait(&fixture.manager, job.id, ended);
        assert!(
            matches!(job.state, JobState::Finished { .. }),
            "{:?}",
            job.state
        );
        let again = fixture.manager.rerun(job.id).unwrap();
        assert_eq!(again.excitations, Some(vec![ExcitationId(0)]));
    }

    /// The test solver, noting the GPU each run was given. Its first
    /// `together` runs wait for one another to start, so they run at once.
    struct Noting {
        solver: TestSolver,
        gpus: Arc<Mutex<Vec<Option<String>>>>,
        together: usize,
        started: (Mutex<usize>, Condvar),
    }

    impl Solver for Noting {
        fn info(&self) -> SolverInfo {
            self.solver.info()
        }

        fn run(
            &self,
            input: &odezva_solver::jobs::solver::SolverInput,
            context: &mut RunContext,
        ) -> Result<
            odezva_core::jobs::results::Results<Array>,
            odezva_solver::jobs::solver::SolverError,
        > {
            self.gpus
                .lock()
                .unwrap()
                .push(context.gpu().map(str::to_owned));
            let (started, all) = &self.started;
            let mut started = started.lock().unwrap();
            *started += 1;
            all.notify_all();
            let (started, timeout) = all
                .wait_timeout_while(started, Duration::from_secs(30), |n| *n < self.together)
                .unwrap();
            assert!(!timeout.timed_out(), "only {} runs started", *started);
            drop(started);
            self.solver.run(input, context)
        }
    }

    /// The test solver as a solver of `gpu` and `cores` use, counting the
    /// most of its runs at once.
    struct Counting {
        solver: TestSolver,
        gpu: GpuUse,
        cores: CoreUse,
        running: Arc<std::sync::atomic::AtomicUsize>,
        most: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl Solver for Counting {
        fn info(&self) -> SolverInfo {
            SolverInfo {
                gpu: self.gpu,
                cores: self.cores,
                ..self.solver.info()
            }
        }

        fn run(
            &self,
            input: &odezva_solver::jobs::solver::SolverInput,
            context: &mut RunContext,
        ) -> Result<
            odezva_core::jobs::results::Results<Array>,
            odezva_solver::jobs::solver::SolverError,
        > {
            use std::sync::atomic::Ordering::SeqCst;
            let now = self.running.fetch_add(1, SeqCst) + 1;
            self.most.fetch_max(now, SeqCst);
            let result = self.solver.run(input, context);
            self.running.fetch_sub(1, SeqCst);
            result
        }
    }

    /// The most runs at once of three jobs on `workers` workers stepping on
    /// `gpus`, of a solver of `gpu` use.
    fn most_at_once(gpu: GpuUse, workers: usize, gpus: &[&str]) -> usize {
        most_at_once_of(gpu, CoreUse::One, workers, gpus)
    }

    fn most_at_once_of(gpu: GpuUse, cores: CoreUse, workers: usize, gpus: &[&str]) -> usize {
        let root = std::env::temp_dir().join(format!("odezva-app-jobs-{}", uuid::Uuid::new_v4()));
        let most = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let solver = Counting {
            solver: TestSolver::new(TestKind::TimeDomain)
                .with_step_delay(Duration::from_millis(20)),
            gpu,
            cores,
            running: Arc::default(),
            most: most.clone(),
        };
        let (notifications, events) = broadcast::channel(1024);
        let manager = JobManager::start(
            JobStore::open(&root).unwrap(),
            vec![Arc::new(solver)],
            workers,
            notifications,
        )
        .unwrap();
        let fixture = Fixture {
            root,
            manager,
            events,
        };
        let manager = &fixture.manager;
        manager.set_gpus(gpus.iter().map(|&gpu| gpu.into()).collect());
        let project = project();
        let jobs: Vec<Job> = (0..3).map(|_| submit(manager, &project)).collect();
        for job in jobs {
            let job = wait(manager, job.id, ended);
            assert!(
                matches!(job.state, JobState::Finished { .. }),
                "{:?}",
                job.state
            );
        }
        most.load(std::sync::atomic::Ordering::SeqCst)
    }

    #[test]
    fn runs_that_fill_a_gpu_take_it_one_at_a_time() {
        // Three workers on one GPU, named or the solvers' own.
        assert_eq!(most_at_once(GpuUse::Whole, 3, &["3090"; 3]), 1);
        assert_eq!(most_at_once(GpuUse::Whole, 3, &[]), 1);
        // One on each of two GPUs.
        assert_eq!(most_at_once(GpuUse::Whole, 3, &["0", "1", "0"]), 2);
        // Runs that share a GPU, and CPU runs, use every worker.
        assert_eq!(most_at_once(GpuUse::Shared, 3, &["3090"; 3]), 3);
        assert_eq!(most_at_once(GpuUse::None, 3, &[]), 3);
    }

    #[test]
    fn runs_that_use_every_core_take_the_cpu_one_at_a_time() {
        assert_eq!(most_at_once_of(GpuUse::None, CoreUse::All, 3, &[]), 1);
    }

    #[test]
    fn each_worker_steps_on_its_own_gpu() {
        let root = std::env::temp_dir().join(format!("odezva-app-jobs-{}", uuid::Uuid::new_v4()));
        let gpus = Arc::new(Mutex::new(Vec::new()));
        let solver = Noting {
            solver: TestSolver::new(TestKind::TimeDomain),
            gpus: gpus.clone(),
            together: 2,
            started: Default::default(),
        };
        let (notifications, events) = broadcast::channel(1024);
        let manager = JobManager::start(
            JobStore::open(&root).unwrap(),
            vec![Arc::new(solver)],
            2,
            notifications,
        )
        .unwrap();
        let fixture = Fixture {
            root,
            manager,
            events,
        };
        let manager = &fixture.manager;
        manager.set_gpus(vec!["0".into(), "3090".into()]);
        let project = project();
        // Both workers busy at once: neither run goes on until both started.
        let jobs: Vec<Job> = (0..2).map(|_| submit(manager, &project)).collect();
        for job in jobs {
            wait(manager, job.id, ended);
        }
        let mut seen = gpus.lock().unwrap().clone();
        seen.sort();
        assert_eq!(seen, [Some("0".to_owned()), Some("3090".to_owned())]);

        manager.set_gpus(Vec::new());
        let job = submit(manager, &project);
        wait(manager, job.id, ended);
        assert_eq!(gpus.lock().unwrap().last(), Some(&None));
    }

    #[test]
    fn submitted_jobs_are_checked_against_their_solver() {
        let mut capabilities = TestKind::TimeDomain.capabilities();
        capabilities
            .excitations
            .retain(|kind| *kind != ExcitationType::WaveguidePort);
        let solver = TestSolver::new(TestKind::TimeDomain).with_capabilities(capabilities);
        let (notifications, _events) = broadcast::channel(16);
        let root = std::env::temp_dir().join(format!("odezva-app-jobs-{}", uuid::Uuid::new_v4()));
        let manager = JobManager::start(
            JobStore::open(&root).unwrap(),
            vec![Arc::new(solver)],
            1,
            notifications,
        )
        .unwrap();

        let listed = manager.solvers();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "test_time_domain");

        let checked = manager.check(&spec(&project(), TD)).unwrap();
        let result = manager.submit(&spec(&project(), TD));
        manager.stop();
        let _ = std::fs::remove_dir_all(&root);
        let Err(JobsError::Submit(SubmitError::NotRunnable { issues })) = result else {
            panic!("expected a rejection, got {result:?}");
        };
        assert!(issues.iter().any(|issue| {
            issue.code == IssueCode::Unsupported
                && issue
                    .message
                    .starts_with("Test solver (time domain) does not support waveguide_port")
        }));
        assert_eq!(checked, issues, "a check finds what submitting rejects");
    }

    #[test]
    fn jobs_can_be_cancelled_queued_or_running() {
        let fixture = start(20);
        let project = project();
        let running = submit(&fixture.manager, &project);
        let queued = submit(&fixture.manager, &project);
        wait(
            &fixture.manager,
            running.id,
            |state| matches!(state, JobState::Running { progress, .. } if progress.phase == Phase::Solving),
        );

        // The second job waits for the only worker; cancelling ends it.
        let cancelled = fixture.manager.cancel(queued.id).unwrap();
        assert!(matches!(cancelled.state, JobState::Cancelled { .. }));
        assert_eq!(fixture.manager.store().job(queued.id).unwrap(), cancelled);
        assert!(matches!(
            fixture.manager.cancel(queued.id),
            Err(JobsError::Ended(_))
        ));

        assert!(matches!(
            fixture.manager.delete(running.id),
            Err(JobsError::NotEnded(_))
        ));
        let still_running = fixture.manager.cancel(running.id).unwrap();
        assert!(matches!(still_running.state, JobState::Running { .. }));
        let job = wait(&fixture.manager, running.id, ended);
        assert!(
            matches!(job.state, JobState::Cancelled { .. }),
            "{:?}",
            job.state
        );
        assert!(matches!(
            fixture.manager.store().results(running.id),
            Err(StoreError::NoResults(_))
        ));
    }

    #[test]
    fn queued_jobs_start_by_priority_and_know_their_place() {
        use odezva_core::jobs::QueueWait;

        let fixture = start(20);
        let manager = &fixture.manager;
        let project = project();
        let running = submit(manager, &project);
        wait(
            manager,
            running.id,
            |state| matches!(state, JobState::Running { progress, .. } if progress.phase == Phase::Solving),
        );
        let first = submit(manager, &project);
        let second = submit(manager, &project);
        let urgent = manager
            .submit(&JobSpec {
                priority: 5,
                ..spec(&project, TD)
            })
            .unwrap();
        let place = |id| manager.job(id).unwrap().queue.unwrap();
        let waits = |position| QueuePlace {
            position,
            waiting_for: Some(QueueWait::Worker),
        };
        assert_eq!(urgent.priority, 5);
        assert_eq!(place(urgent.id), waits(1));
        assert_eq!(place(first.id), waits(2));
        assert_eq!(place(second.id), waits(3));

        // Raised to the urgent one's priority, a job goes behind it.
        let raised = manager.set_priority(second.id, 5).unwrap();
        assert_eq!(raised.queue, Some(waits(2)));
        assert_eq!(place(first.id), waits(3));
        assert_eq!(manager.store().job(second.id).unwrap().priority, 5);

        manager.cancel(running.id).unwrap();
        let started = |id| match wait(manager, id, ended).state {
            JobState::Finished { started_at, .. } => started_at,
            state => panic!("{state:?}"),
        };
        let order = [started(urgent.id), started(second.id), started(first.id)];
        assert!(order.is_sorted(), "{order:?}");
        assert_eq!(manager.job(first.id).unwrap().queue, None);
        assert!(matches!(
            manager.set_priority(first.id, 1),
            Err(JobsError::Ended(_))
        ));
    }

    #[test]
    fn stopping_interrupts_jobs_and_a_restart_keeps_them_failed() {
        let fixture = start(20);
        let project = project();
        let running = submit(&fixture.manager, &project);
        let queued = submit(&fixture.manager, &project);
        wait(&fixture.manager, running.id, |state| {
            matches!(state, JobState::Running { .. })
        });
        fixture.manager.stop();

        let root = fixture.root.clone();
        std::mem::forget(fixture);
        let fixture = start_in(root, 0);
        for id in [running.id, queued.id] {
            let JobState::Failed { error, .. } = fixture.manager.job(id).unwrap().state else {
                panic!("job {id} should have failed");
            };
            assert!(error.starts_with("interrupted"), "{error}");
        }
    }

    #[test]
    fn a_solver_without_a_mesher_meshes_nothing() {
        let fixture = start(0);
        assert!(fixture.manager.meshers().is_empty());
        let error = fixture.manager.mesh(&spec(&project(), TD)).unwrap_err();
        assert!(matches!(error, JobsError::NoMesher(_)), "{error}");
    }
}

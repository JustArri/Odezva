//! The local worker pool: a FIFO queue of jobs, run on worker threads.
//!
//! Jobs and results live in a [`JobStore`]. While a job is queued or
//! running, its current state (with progress) is kept here and saved on
//! every state change, not on every progress report.

use crate::events::{JobDeleted, JobProgress, Notification};
use chrono::Utc;
use odezva_core::{
    data::{
        capability::SolverKind,
        project::{Project, ProjectId},
        setup::SetupId,
    },
    jobs::{
        Job, JobId, JobSpec, JobState, Phase, Progress, SubmitError,
        solver::{RunContext, Solver, run_job},
        store::{JobStore, StoreError},
    },
};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use tokio::sync::broadcast;

/// The shortest time between two progress events of one job. Phase changes
/// are always sent.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Debug, thiserror::Error)]
pub enum JobsError {
    #[error(transparent)]
    Submit(#[from] SubmitError),

    #[error("{} is not available", .0.name())]
    NoSolver(SolverKind),

    #[error("job {0} has not ended; cancel it first")]
    NotEnded(JobId),

    #[error("job {0} has already ended")]
    Ended(JobId),

    #[error(transparent)]
    Store(#[from] StoreError),
}

struct Active {
    job: Job,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<JobId>,
    /// Queued and running jobs.
    active: HashMap<JobId, Active>,
    stopping: bool,
}

pub struct JobManager {
    store: JobStore,
    solvers: HashMap<SolverKind, Arc<dyn Solver>>,
    queue: Mutex<Queue>,
    available: Condvar,
    notifications: broadcast::Sender<Arc<Notification>>,
    workers: Mutex<Vec<JoinHandle<()>>>,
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
        let manager = Arc::new(Self {
            store,
            solvers: solvers
                .into_iter()
                .map(|solver| (solver.kind(), solver))
                .collect(),
            queue: Mutex::default(),
            available: Condvar::new(),
            notifications,
            workers: Mutex::default(),
        });
        let handles = (0..workers.max(1))
            .map(|index| {
                let manager = manager.clone();
                std::thread::Builder::new()
                    .name(format!("job-worker-{index}"))
                    .spawn(move || manager.work())
                    .expect("failed to start a job worker thread")
            })
            .collect();
        *manager.workers.lock().unwrap() = handles;
        Ok(manager)
    }

    pub fn store(&self) -> &JobStore {
        &self.store
    }

    /// A queued job for `setup` of `project` as it is now, not yet stored:
    /// cheap, so it can run under the project's lock. Pass the result to
    /// [`JobManager::enqueue`].
    pub fn prepare(
        &self,
        project_id: ProjectId,
        project: &Project,
        setup: SetupId,
    ) -> Result<(Job, JobSpec), JobsError> {
        let spec = JobSpec::new(project, setup)?;
        let job = Job::queued(project_id, project, &spec);
        if !self.solvers.contains_key(&job.solver) {
            return Err(JobsError::NoSolver(job.solver));
        }
        Ok((job, spec))
    }

    /// Queues a new job with the spec of `id`.
    pub fn rerun(&self, id: JobId) -> Result<Job, JobsError> {
        let old = self.job(id)?;
        let spec = self.store.spec(id)?;
        let job = Job {
            id: JobId::random(),
            submitted_at: Utc::now(),
            state: JobState::Queued,
            ..old
        };
        self.enqueue(job, &spec)
    }

    /// Stores a job and queues it.
    pub fn enqueue(&self, job: Job, spec: &JobSpec) -> Result<Job, JobsError> {
        if !self.solvers.contains_key(&job.solver) {
            return Err(JobsError::NoSolver(job.solver));
        }
        self.store.create(&job, spec)?;
        let mut queue = self.queue.lock().unwrap();
        queue.waiting.push_back(job.id);
        queue.active.insert(
            job.id,
            Active {
                job: job.clone(),
                cancel: Arc::default(),
            },
        );
        // Published under the lock: a worker needs it to start the job, so
        // the queued event always comes before the running one.
        self.publish_job(&job);
        drop(queue);
        self.available.notify_one();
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
        // Saved while still active, so readers never see it queued in the
        // store; a small file, written under the lock.
        self.store.save(&job)?;
        queue.waiting.retain(|&waiting| waiting != id);
        queue.active.remove(&id);
        drop(queue);
        self.publish_job(&job);
        Ok(job)
    }

    /// Deletes an ended job and its results.
    pub fn delete(&self, id: JobId) -> Result<(), JobsError> {
        if self.queue.lock().unwrap().active.contains_key(&id) {
            return Err(JobsError::NotEnded(id));
        }
        self.store.delete(id)?;
        let _ = self
            .notifications
            .send(Arc::new(Notification::JobDeleted(JobDeleted {
                job_id: id,
            })));
        Ok(())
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
    }

    fn work(&self) {
        while let Some((job, cancel)) = self.next_job() {
            self.run(job, cancel);
        }
    }

    /// Waits for the next queued job and marks it running; `None` when
    /// stopping.
    fn next_job(&self) -> Option<(Job, Arc<AtomicBool>)> {
        let mut queue = self.queue.lock().unwrap();
        loop {
            if queue.stopping {
                return None;
            }
            if let Some(id) = queue.waiting.pop_front() {
                let active = queue.active.get_mut(&id).expect("waiting jobs are active");
                active.job.state = JobState::Running {
                    started_at: Utc::now(),
                    progress: Progress::new(Phase::Preparing),
                };
                return Some((active.job.clone(), active.cancel.clone()));
            }
            queue = self.available.wait(queue).unwrap();
        }
    }

    fn run(&self, mut job: Job, cancel: Arc<AtomicBool>) {
        self.save_and_publish(&job);
        let JobState::Running { started_at, .. } = job.state else {
            unreachable!("next_job marks jobs running");
        };

        job.state = match self.execute(&job, cancel) {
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
        self.queue.lock().unwrap().active.remove(&job.id);
        self.publish_job(&job);
    }

    /// Loads the spec, runs the solver and saves the results.
    fn execute(&self, job: &Job, cancel: Arc<AtomicBool>) -> Outcome {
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
        });
        match run_job(&spec, solver.as_ref(), &mut context) {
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
            .send(Arc::new(Notification::Job(job.clone())));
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
    use odezva_core::{
        data::{
            domain::{Dimension, Face},
            excitation::{ExcitationInput, ExcitationKind},
            material::MaterialId,
            object::{ObjectInput, Shape},
            output::{Component, OutputInput, OutputKind, ProbeField},
            setup::{Mesh, SetupInput, SolverSetup, StopCriterion},
            units::{Interval, Units},
        },
        jobs::{results::OutputData, test_solver::TestSolver},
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
                name: "p1".into(),
                signal: None,
                kind: ExcitationKind::port(Face::ZMin),
            })
            .unwrap();
        project
            .create_output(OutputInput {
                name: "probe".into(),
                kind: OutputKind::FieldProbe {
                    field: ProbeField::E,
                    component: Component::X,
                    position: "1".into(),
                },
            })
            .unwrap();
        let mesh = || Mesh {
            cells_per_wavelength: "20".into(),
            min_cell_size: "0.01".into(),
        };
        project
            .create_setup(SetupInput {
                name: "td".into(),
                setup: SolverSetup::TimeDomain {
                    frequency_points: None,
                    mesh: mesh(),
                    stop: StopCriterion::Duration { time: "1".into() },
                    excitations: None,
                },
            })
            .unwrap();
        project
            .create_setup(SetupInput {
                name: "fd".into(),
                setup: SolverSetup::FrequencyDomain {
                    mesh: mesh(),
                    points: "5".into(),
                    excitations: None,
                },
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
            TestSolver::new(SolverKind::TimeDomain).with_step_delay(Duration::from_millis(step_ms));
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

    fn submit(manager: &JobManager, project: &Project) -> Job {
        let (job, spec) = manager.prepare(ProjectId::random(), project, TD).unwrap();
        manager.enqueue(job, &spec).unwrap()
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
            fixture.manager.prepare(ProjectId::random(), &project, FD),
            Err(JobsError::NoSolver(SolverKind::FrequencyDomain))
        ));
        assert!(matches!(
            fixture
                .manager
                .prepare(ProjectId::random(), &project, SetupId(9)),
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
                        position: "100".into(),
                    }),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(matches!(
            fixture.manager.prepare(ProjectId::random(), &broken, TD),
            Err(JobsError::Submit(SubmitError::NotRunnable { .. }))
        ));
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
}

use crate::{
    events::{Notification, ProjectChange, ProjectChangeKind},
    jobs::JobManager,
};
use odezva_core::{
    data::project::{Project, ProjectId},
    jobs::{solver::Solver, store::JobStore},
    projects,
};
use std::sync::Arc;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub struct AppState {
    pub stop: CancellationToken,
    pub notifications: broadcast::Sender<Arc<Notification>>,
    pub projects: Arc<projects::Manager>,
    pub jobs: Arc<JobManager>,
}

/// How jobs run.
pub struct JobsConfig {
    pub store: JobStore,
    pub solvers: Vec<Arc<dyn Solver>>,
    /// Jobs running at once.
    pub workers: usize,
}

impl AppState {
    /// Fails jobs a previous run left unfinished and starts the job workers.
    pub fn new(
        stop: CancellationToken,
        jobs: JobsConfig,
    ) -> Result<Self, odezva_core::jobs::store::StoreError> {
        let (notifications, _) = broadcast::channel(256);
        let jobs = JobManager::start(
            jobs.store,
            jobs.solvers,
            jobs.workers,
            notifications.clone(),
        )?;
        Ok(Self {
            stop,
            notifications,
            projects: Arc::new(projects::Manager::default()),
            jobs,
        })
    }

    /// Publishes a change of `project`. Call it while still holding the
    /// project's lock, so notifications go out in revision order.
    pub fn publish(&self, project_id: ProjectId, project: &Project, kind: ProjectChangeKind) {
        let change = ProjectChange {
            project_id,
            revision: project.revision(),
            dirty: project.is_dirty(),
            unsaved: project.is_unsaved(),
            fingerprint: project.fingerprint(),
            kind,
        };
        // No subscribers is not an error.
        let _ = self
            .notifications
            .send(Arc::new(Notification::ProjectChange(change)));
    }
}

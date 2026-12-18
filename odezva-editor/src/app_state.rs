use crate::events::{Notification, ProjectChange, ProjectChangeKind};
use odezva_core::{
    data::project::{Project, ProjectId},
    projects,
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub struct AppState {
    pub stop: CancellationToken,
    pub notifications: broadcast::Sender<Arc<Notification>>,
    pub projects: Arc<projects::Manager>,

    /// The folder each new project's first save goes into, while it has
    /// none on disk; projects not listed go to the top.
    pub first_folders: Arc<Mutex<HashMap<ProjectId, String>>>,
}

impl AppState {
    pub fn new(stop: CancellationToken) -> Self {
        let (notifications, _) = broadcast::channel(256);
        Self {
            stop,
            notifications,
            projects: Arc::new(projects::Manager::default()),
            first_folders: Arc::default(),
        }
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

    /// Tells clients to list saved projects and folders again.
    pub fn publish_saved(&self) {
        let _ = self
            .notifications
            .send(Arc::new(Notification::SavedProjects));
    }
}

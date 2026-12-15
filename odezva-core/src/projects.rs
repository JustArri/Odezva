use crate::data::project::{Project, ProjectId};
use std::{collections::HashMap, sync::Arc};
use tokio::sync::RwLock;

#[derive(Debug, thiserror::Error)]
pub enum InsertError {
    #[error("project with the same id already exists")]
    AlreadyExists,
}

#[derive(Debug, thiserror::Error)]
pub enum RemoveError {
    #[error("project not found")]
    NotFound,

    #[error("project in use")]
    ProjectInUse,
}

pub struct Manager {
    map: RwLock<HashMap<ProjectId, Arc<RwLock<Project>>>>,
}

impl Manager {
    pub fn new() -> Self {
        Self {
            map: RwLock::new(HashMap::new()),
        }
    }

    /// Opens a project under `id` and returns its shared handle.
    pub async fn insert(
        &self,
        id: ProjectId,
        project: Project,
    ) -> Result<Arc<RwLock<Project>>, InsertError> {
        use std::collections::hash_map::Entry;

        match self.map.write().await.entry(id) {
            Entry::Occupied(_) => Err(InsertError::AlreadyExists),
            Entry::Vacant(entry) => Ok(entry.insert(Arc::new(RwLock::new(project))).clone()),
        }
    }

    /// Closes a project and returns it. Fails while a request still holds it.
    pub async fn remove(&self, id: ProjectId) -> Result<Project, RemoveError> {
        let mut map = self.map.write().await;
        let project = map.remove(&id).ok_or(RemoveError::NotFound)?;

        match Arc::try_unwrap(project) {
            Ok(project) => Ok(project.into_inner()),

            Err(project) => {
                map.insert(id, project);
                Err(RemoveError::ProjectInUse)
            }
        }
    }

    pub async fn get(&self, id: ProjectId) -> Option<Arc<RwLock<Project>>> {
        self.map.read().await.get(&id).cloned()
    }

    pub async fn list(&self) -> Vec<ProjectId> {
        self.map.read().await.keys().copied().collect()
    }
}

impl Default for Manager {
    fn default() -> Self {
        Self::new()
    }
}

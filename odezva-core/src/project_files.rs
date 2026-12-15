use crate::{
    APP_ID,
    data::project::{Project, ProjectId, ProjectPreview},
};
use directories::ProjectDirs;
use std::path::PathBuf;
use tokio::{fs, io};

#[derive(Debug, thiserror::Error)]
pub enum ProjectFileError {
    #[error(transparent)]
    Json(#[from] serde_json::Error),

    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Every saved project: its preview, or why the file cannot be read.
pub async fn list() -> io::Result<Vec<(ProjectId, Result<ProjectPreview, String>)>> {
    let mut entries = fs::read_dir(projects_dir().await?).await?;
    let mut result: Vec<(ProjectId, Result<ProjectPreview, String>)> = Vec::new();

    while let Some(entry) = entries.next_entry().await? {
        if !entry.file_type().await?.is_file() {
            continue;
        }

        let path = entry.path();

        let is_json = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));

        if !is_json {
            continue;
        }

        let Some(filename) = path.file_stem().and_then(|filename| filename.to_str()) else {
            continue;
        };

        let Ok(id) = uuid::Uuid::parse_str(filename) else {
            continue;
        };

        if id.get_version() != Some(uuid::Version::Random) {
            continue;
        }

        let contents = fs::read_to_string(&path).await?;
        let preview = if contents.trim().is_empty() {
            Err("the file is empty".to_owned())
        } else {
            serde_json::from_str::<ProjectPreview>(&contents).map_err(|error| error.to_string())
        };
        result.push((id.into(), preview))
    }

    result.sort_by(
        |(id_a, preview_a), (id_b, preview_b)| match (preview_a, preview_b) {
            (Ok(a), Ok(b)) => a
                .name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| id_a.cmp(id_b)),
            (Ok(_), Err(_)) => std::cmp::Ordering::Less,
            (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
            (Err(_), Err(_)) => id_a.cmp(id_b),
        },
    );

    Ok(result)
}

pub async fn load(id: ProjectId) -> Result<Project, ProjectFileError> {
    let path = projects_dir().await?.join(format!("{id}.json"));
    let contents = fs::read_to_string(&path).await?;
    let project = serde_json::from_str::<Project>(&contents)?;
    Ok(project)
}

pub async fn save(id: ProjectId, project: &Project) -> Result<(), ProjectFileError> {
    let contents = serde_json::to_string(&project)?;
    let path = projects_dir().await?.join(format!("{id}.json"));
    fs::write(path, contents).await?;
    Ok(())
}

/// Deletes a saved project's file. Answers `false` when there is none.
pub async fn delete(id: ProjectId) -> io::Result<bool> {
    let path = projects_dir().await?.join(format!("{id}.json"));
    match fs::remove_file(path).await {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

pub async fn projects_dir() -> io::Result<PathBuf> {
    let dirs = ProjectDirs::from("", "", APP_ID).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "could not determine application data directory",
        )
    })?;
    let path = dirs.data_local_dir().join("projects");
    fs::create_dir_all(&path).await?;
    Ok(path)
}

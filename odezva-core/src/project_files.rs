use crate::{
    APP_ID,
    data::project::{Project, ProjectId, ProjectPreview},
};
use chrono::{DateTime, Utc};
use directories::ProjectDirs;
use std::path::{Path, PathBuf};
use tokio::{fs, io};

#[derive(Debug, thiserror::Error)]
pub enum ProjectFileError {
    #[error(transparent)]
    Json(#[from] serde_json::Error),

    #[error(transparent)]
    Io(#[from] io::Error),
}

#[derive(Debug, thiserror::Error)]
pub enum FolderError {
    #[error("{0}")]
    InvalidPath(String),

    #[error("no folder {0:?}")]
    NotFound(String),

    #[error("a folder {0:?} already exists")]
    AlreadyExists(String),

    #[error("folder {0:?} is not empty")]
    NotEmpty(String),

    #[error("no saved project {0}")]
    ProjectNotFound(ProjectId),

    #[error("a folder cannot move into itself")]
    IntoItself,

    #[error(transparent)]
    Io(#[from] io::Error),
}

/// A saved project as the list shows it.
#[derive(Debug)]
pub struct SavedFile {
    pub id: ProjectId,
    /// Its folder's path, such as `antennas/patches`; empty at the top.
    pub folder: String,
    /// Its preview, or why the file cannot be read.
    pub preview: Result<ProjectPreview, String>,
    /// When the file was last written.
    pub modified: Option<DateTime<Utc>>,
}

/// Every saved project, by name, and every folder's path, sorted.
pub async fn list() -> io::Result<(Vec<SavedFile>, Vec<String>)> {
    let root = projects_dir().await?;
    blocking(move || {
        let mut files = Vec::new();
        let mut folders = Vec::new();
        walk(&root, "", &mut |folder, entry| {
            match entry {
                Entry::Folder(path) => folders.push(path.to_owned()),
                Entry::Project(id, path) => {
                    files.push(read_saved(id, folder, path));
                }
            }
            Ok(())
        })?;
        folders.sort_by_key(|folder| folder.to_lowercase());
        files.sort_by(|a, b| match (&a.preview, &b.preview) {
            (Ok(x), Ok(y)) => x
                .name
                .to_lowercase()
                .cmp(&y.name.to_lowercase())
                .then_with(|| a.id.cmp(&b.id)),
            (Ok(_), Err(_)) => std::cmp::Ordering::Less,
            (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
            (Err(_), Err(_)) => a.id.cmp(&b.id),
        });
        Ok((files, folders))
    })
    .await
}

pub async fn load(id: ProjectId) -> Result<Project, ProjectFileError> {
    let root = projects_dir().await?;
    let path = blocking(move || find(&root, id))
        .await?
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no saved project {id}")))?;
    let contents = fs::read_to_string(&path).await?;
    let project = serde_json::from_str::<Project>(&contents)?;
    Ok(project)
}

/// Saves over the project's file wherever its folder is. A first save goes
/// into `folder` (a normalized path; empty is the top), made again if it
/// was deleted meanwhile.
pub async fn save(id: ProjectId, project: &Project, folder: &str) -> Result<(), ProjectFileError> {
    let contents = serde_json::to_string(&project)?;
    let root = projects_dir().await?;
    let found = blocking({
        let root = root.clone();
        move || find(&root, id)
    })
    .await?;
    let path = match found {
        Some(path) => path,
        None => {
            let folder = root.join(folder);
            fs::create_dir_all(&folder).await?;
            folder.join(format!("{id}.json"))
        }
    };
    // Written beside it and renamed over it, so that a failed or cut
    // write leaves the last save whole.
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, contents).await?;
    fs::File::open(&temporary).await?.sync_all().await?;
    fs::rename(&temporary, &path).await?;
    Ok(())
}

/// The folder a saved project is in, or `None` when it is not saved.
pub async fn folder_of(id: ProjectId) -> io::Result<Option<String>> {
    let root = projects_dir().await?;
    blocking(move || {
        let mut found = None;
        walk(&root, "", &mut |folder, entry| {
            if let Entry::Project(entry_id, _) = entry
                && entry_id == id
            {
                found = Some(folder.to_owned());
            }
            Ok(())
        })?;
        Ok(found)
    })
    .await
}

/// Deletes a saved project's file. Answers `false` when there is none.
pub async fn delete(id: ProjectId) -> io::Result<bool> {
    let root = projects_dir().await?;
    let Some(path) = blocking(move || find(&root, id)).await? else {
        return Ok(false);
    };
    match fs::remove_file(path).await {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Moves a saved project into a folder that exists; `""` is the top.
pub async fn move_project(id: ProjectId, folder: &str) -> Result<(), FolderError> {
    let root = projects_dir().await?;
    let folder = normalize(folder)?;
    blocking(move || {
        let target = existing_folder(&root, &folder)?;
        let from = find(&root, id)?.ok_or(FolderError::ProjectNotFound(id))?;
        std::fs::rename(from, target.join(format!("{id}.json")))?;
        Ok(())
    })
    .await
}

/// Creates a folder, and the folders it is in that do not exist yet.
pub async fn create_folder(path: &str) -> Result<String, FolderError> {
    let root = projects_dir().await?;
    let path = normalize(path)?;
    if path.is_empty() {
        return Err(FolderError::InvalidPath("a folder needs a name".into()));
    }
    blocking(move || {
        let full = root.join(&path);
        if full.exists() {
            return Err(FolderError::AlreadyExists(path));
        }
        std::fs::create_dir_all(full)?;
        Ok(path)
    })
    .await
}

/// Renames or moves a folder with all it holds; `to`'s parent must exist.
pub async fn rename_folder(from: &str, to: &str) -> Result<String, FolderError> {
    let root = projects_dir().await?;
    let from = normalize(from)?;
    let to = normalize(to)?;
    if from.is_empty() || to.is_empty() {
        return Err(FolderError::InvalidPath(
            "the top folder cannot move".into(),
        ));
    }
    if to == from || to.starts_with(&format!("{from}/")) {
        return Err(FolderError::IntoItself);
    }
    blocking(move || {
        let source = existing_folder(&root, &from)?;
        let parent = to.rsplit_once('/').map_or("", |(parent, _)| parent);
        existing_folder(&root, parent)?;
        let target = root.join(&to);
        // Differing in case alone may name the same folder.
        if target.exists() && !from.eq_ignore_ascii_case(&to) {
            return Err(FolderError::AlreadyExists(to));
        }
        std::fs::rename(source, target)?;
        Ok(to)
    })
    .await
}

/// Deletes an empty folder.
pub async fn delete_folder(path: &str) -> Result<(), FolderError> {
    let root = projects_dir().await?;
    let path = normalize(path)?;
    if path.is_empty() {
        return Err(FolderError::InvalidPath(
            "the top folder cannot be deleted".into(),
        ));
    }
    blocking(move || {
        let full = existing_folder(&root, &path)?;
        if std::fs::read_dir(&full)?.next().is_some() {
            return Err(FolderError::NotEmpty(path));
        }
        std::fs::remove_dir(full)?;
        Ok(())
    })
    .await
}

/// A folder's path with its separators made `/` and checked: names that are
/// empty, `.` or `..`, start with a dot or hold characters some systems
/// refuse in file names are refused.
pub fn normalize(path: &str) -> Result<String, FolderError> {
    let mut names = Vec::new();
    for name in path.split(['/', '\\']) {
        if name.is_empty() {
            continue;
        }
        let invalid = |why: &str| FolderError::InvalidPath(format!("folder name {name:?} {why}"));
        if name.starts_with('.') {
            return Err(invalid("starts with a dot"));
        }
        if name.trim() != name {
            return Err(invalid("starts or ends with a space"));
        }
        if name
            .chars()
            .any(|c| c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        {
            return Err(invalid("holds a character file names cannot"));
        }
        names.push(name);
    }
    Ok(names.join("/"))
}

enum Entry<'a> {
    Folder(&'a str),
    Project(ProjectId, &'a Path),
}

/// Visits every folder and project file below `dir`, whose path is `folder`.
fn walk(
    dir: &Path,
    folder: &str,
    visit: &mut dyn FnMut(&str, Entry) -> Result<(), io::Error>,
) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let kind = entry.file_type()?;
        if kind.is_dir() {
            if name.starts_with('.') {
                continue;
            }
            let inner = if folder.is_empty() {
                name.to_owned()
            } else {
                format!("{folder}/{name}")
            };
            visit(folder, Entry::Folder(&inner))?;
            walk(&path, &inner, visit)?;
        } else if kind.is_file()
            && let Some(id) = project_id(&path)
        {
            visit(folder, Entry::Project(id, &path))?;
        }
    }
    Ok(())
}

/// The id a project file's name gives, if it is one.
fn project_id(path: &Path) -> Option<ProjectId> {
    let is_json = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
    let id = uuid::Uuid::parse_str(path.file_stem()?.to_str()?).ok()?;
    (is_json && id.get_version() == Some(uuid::Version::Random)).then(|| id.into())
}

fn find(root: &Path, id: ProjectId) -> io::Result<Option<PathBuf>> {
    let mut found = None;
    walk(root, "", &mut |_, entry| {
        if let Entry::Project(entry_id, path) = entry
            && entry_id == id
        {
            found = Some(path.to_owned());
        }
        Ok(())
    })?;
    Ok(found)
}

/// Normalizes a folder's path and checks that the folder exists.
pub async fn check_folder(path: &str) -> Result<String, FolderError> {
    let root = projects_dir().await?;
    let folder = normalize(path)?;
    blocking(move || existing_folder(&root, &folder).map(|_| folder)).await
}

fn existing_folder(root: &Path, folder: &str) -> Result<PathBuf, FolderError> {
    let full = root.join(folder);
    if !full.is_dir() {
        return Err(FolderError::NotFound(folder.to_owned()));
    }
    Ok(full)
}

fn read_saved(id: ProjectId, folder: &str, path: &Path) -> SavedFile {
    let metadata = std::fs::metadata(path).ok();
    let modified = metadata
        .as_ref()
        .and_then(|metadata| metadata.modified().ok())
        .map(DateTime::<Utc>::from);
    // One unreadable file shows as such, not hiding the others.
    let preview = match std::fs::read_to_string(path) {
        Err(error) => Err(error.to_string()),
        Ok(contents) if contents.trim().is_empty() => Err("the file is empty".to_owned()),
        Ok(contents) => {
            serde_json::from_str::<ProjectPreview>(&contents).map_err(|error| error.to_string())
        }
    };
    SavedFile {
        id,
        folder: folder.to_owned(),
        preview,
        modified,
    }
}

async fn blocking<T: Send + 'static, E: From<io::Error> + Send + 'static>(
    work: impl FnOnce() -> Result<T, E> + Send + 'static,
) -> Result<T, E> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(io::Error::other)?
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

/// The JSON Schema (draft 2020-12) of a project file, generated from the
/// types it is read into, so that other tools can write projects and check
/// them without the editor. Loading still checks more than the schema can:
/// that every id refers to something and names are unique.
#[cfg(feature = "openapi")]
pub fn schema() -> serde_json::Value {
    use crate::data::project::ProjectDefinition;
    use serde_json::{Map, Value, json};
    use utoipa::{PartialSchema, ToSchema};

    fn local_refs(value: &mut Value) {
        match value {
            Value::String(text) => {
                if let Some(name) = text.strip_prefix("#/components/schemas/") {
                    *text = format!("#/$defs/{name}");
                }
            }
            Value::Array(items) => items.iter_mut().for_each(local_refs),
            Value::Object(fields) => fields.values_mut().for_each(local_refs),
            _ => {}
        }
    }

    let mut schemas = Vec::new();
    ProjectDefinition::schemas(&mut schemas);
    let mut defs = Map::new();
    for (name, schema) in schemas {
        defs.insert(
            name,
            serde_json::to_value(schema).expect("a schema serializes"),
        );
    }
    let mut root = serde_json::to_value(ProjectDefinition::schema()).expect("a schema serializes");
    let fields = root.as_object_mut().expect("the project is an object");
    fields.insert(
        "$schema".into(),
        json!("https://json-schema.org/draft/2020-12/schema"),
    );
    fields.insert("title".into(), json!("Odezva project file"));
    fields.insert("$defs".into(), Value::Object(defs));
    local_refs(&mut root);
    root
}

#[cfg(all(test, feature = "openapi"))]
mod tests {
    use super::*;
    use crate::data::{
        domain::Dimension,
        units::{Interval, Units},
    };

    fn refs<'a>(value: &'a serde_json::Value, found: &mut Vec<&'a str>) {
        match value {
            serde_json::Value::Object(fields) => {
                for (key, value) in fields {
                    match (key.as_str(), value.as_str()) {
                        ("$ref", Some(target)) => found.push(target),
                        _ => refs(value, found),
                    }
                }
            }
            serde_json::Value::Array(items) => items.iter().for_each(|item| refs(item, found)),
            _ => {}
        }
    }

    #[test]
    fn the_schema_covers_a_project_file_and_every_ref_resolves() {
        let schema = schema();
        let mut found = Vec::new();
        refs(&schema, &mut found);
        assert!(!found.is_empty());
        for target in found {
            let name = target
                .strip_prefix("#/$defs/")
                .unwrap_or_else(|| panic!("{target}"));
            assert!(schema["$defs"][name].is_object(), "{name} is not defined");
        }

        let project = Project::new(
            "schema".into(),
            Dimension::One,
            Units::default(),
            Interval::new("1".into(), "2".into()),
        )
        .unwrap();
        let file = serde_json::to_value(&project).unwrap();
        let mut keys: Vec<_> = file.as_object().unwrap().keys().cloned().collect();
        // Sections left out while empty.
        keys.push("order".into());
        keys.push("boards".into());
        keys.push("meshes".into());
        keys.push("sweeps".into());
        keys.push("masks".into());
        keys.push("optimizations".into());
        keys.push("part_models".into());
        keys.push("footprints".into());
        let mut properties: Vec<_> = schema["properties"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        keys.sort();
        properties.sort();
        assert_eq!(keys, properties);
    }
}

#[cfg(test)]
mod folder_tests {
    use super::*;

    #[test]
    fn folder_paths_are_normalized_and_checked() {
        assert_eq!(
            normalize("/antennas//patches/").unwrap(),
            "antennas/patches"
        );
        assert_eq!(normalize("a\\b").unwrap(), "a/b");
        assert_eq!(normalize("").unwrap(), "");
        for bad in ["..", "a/../b", ".hidden", " a", "a:b", "a?"] {
            assert!(normalize(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn projects_are_found_in_folders() {
        let root = std::env::temp_dir().join(format!("odezva-folders-{}", uuid::Uuid::new_v4()));
        let id = ProjectId::random();
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::create_dir_all(root.join(".skipped")).unwrap();
        std::fs::write(root.join(format!("a/b/{id}.json")), "{}").unwrap();
        std::fs::write(root.join("a/notes.json"), "{}").unwrap();

        assert_eq!(
            find(&root, id).unwrap(),
            Some(root.join(format!("a/b/{id}.json")))
        );
        let mut folders = Vec::new();
        let mut projects = Vec::new();
        walk(&root, "", &mut |folder, entry| {
            match entry {
                Entry::Folder(path) => folders.push(path.to_owned()),
                Entry::Project(id, _) => projects.push((id, folder.to_owned())),
            }
            Ok(())
        })
        .unwrap();
        folders.sort();
        assert_eq!(folders, ["a", "a/b"]);
        assert_eq!(projects, [(id, "a/b".to_owned())]);
        std::fs::remove_dir_all(root).unwrap();
    }
}

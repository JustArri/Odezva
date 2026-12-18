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

        // One unreadable file shows as such, not hiding the others.
        let preview = match fs::read_to_string(&path).await {
            Err(error) => Err(error.to_string()),
            Ok(contents) if contents.trim().is_empty() => Err("the file is empty".to_owned()),
            Ok(contents) => {
                serde_json::from_str::<ProjectPreview>(&contents).map_err(|error| error.to_string())
            }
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
    let dir = projects_dir().await?;
    let path = dir.join(format!("{id}.json"));
    // Written beside it and renamed over it, so that a failed or cut
    // write leaves the last save whole.
    let temporary = dir.join(format!("{id}.json.tmp"));
    fs::write(&temporary, contents).await?;
    fs::File::open(&temporary).await?.sync_all().await?;
    fs::rename(&temporary, &path).await?;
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
        keys.extend(["groups".into(), "order".into()]);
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

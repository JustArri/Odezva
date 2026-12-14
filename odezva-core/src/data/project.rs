//! A project definition: what the user edits and what gets saved.
//!
//! Every edit goes through a [`Project`] method, which keeps the expression
//! Engine evaluated, bumps the edit revision and marks the computed [`Model`]
//! dirty when the edit affects it. The model itself is only rebuilt by
//! [`Project::update_model`].

use crate::{
    data::{
        field::FieldError,
        geometry::one_d::{CompiledGeometry1D, Layer, LayerInfo},
        model::Model,
        units::{Frequency, Interval},
    },
    expressions::{
        ExpressionId, ParameterId,
        engine::{ChangeSet, Engine, EngineError, ExpressionValue},
    },
};
use migrations_derive::Migrations;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use std::collections::HashSet;

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProjectId(uuid::Uuid);

impl ProjectId {
    pub fn random() -> Self {
        Self(uuid::Uuid::new_v4())
    }
}

impl From<uuid::Uuid> for ProjectId {
    fn from(value: uuid::Uuid) -> Self {
        ProjectId(value)
    }
}

impl std::fmt::Display for ProjectId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    #[error("project name must not be empty")]
    EmptyName,

    #[error("frequency range must be finite, non-negative and have start below end")]
    InvalidFrequencyRange,

    #[error("parameter {0} not found")]
    ParameterNotFound(ParameterId),

    #[error("layer {0} not found")]
    LayerNotFound(usize),

    #[error(transparent)]
    Field(#[from] FieldError),

    #[error(transparent)]
    Engine(#[from] EngineError),
}

/// A parameter as clients see it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParameterInfo {
    pub id: ParameterId,
    pub name: String,
    pub description: String,
    pub expression: String,
    pub value: ExpressionValue,
}

/// Fields to change on a parameter; absent fields are kept.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParameterUpdate {
    pub name: Option<String>,
    pub description: Option<String>,
    pub expression: Option<String>,
}

/// Parameters affected by an edit: created, edited, or whose value may have
/// changed through their dependencies.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ParameterChanges {
    pub updated: Vec<ParameterInfo>,
    pub deleted: Vec<ParameterId>,
}

/// An open project: its saved definition plus editing state.
#[derive(Debug)]
pub struct Project {
    definition: ProjectDefinition,

    /// Increases with every edit, so clients can tell whether they missed one.
    revision: u64,
    dirty: bool,
    model: Option<Model>,
}

/// What a project file stores. Saved files carry a `version` field; loading an
/// older version migrates it (see `docs/project-model.md`, "Saved files").
///
/// To change this format: bump `version`, freeze the previous layout as
/// `ProjectDefinitionV{n}` (including any nested types that change) and
/// implement `From<ProjectDefinitionV{n}> for ProjectDefinitionV{n + 1}`.
#[derive(Debug, Migrations)]
#[migrations(version = 1, version_type = u32, schema = false)]
pub struct ProjectDefinition {
    name: String,
    frequency_range: Interval<Frequency>,
    expressions: Engine,
    geometry: CompiledGeometry1D,
}

impl ProjectDefinition {
    /// Expressions owned by project sections, with the owning section's name.
    /// Every section with expression fields must list its fields here.
    fn owned_expressions(&self) -> impl Iterator<Item = (ExpressionId, &'static str)> + '_ {
        self.geometry.expression_ids().map(|id| (id, "geometry"))
    }

    /// Checks everything a loaded definition must satisfy: valid settings,
    /// and every non-parameter expression owned by exactly one field.
    fn validate(&self) -> Result<(), String> {
        check_name(&self.name).map_err(|error| error.to_string())?;
        check_frequency_range(&self.frequency_range).map_err(|error| error.to_string())?;

        let mut owned = HashSet::new();
        for (id, section) in self.owned_expressions() {
            let expression = self
                .expressions
                .expression(id)
                .ok_or_else(|| format!("{section} refers to missing expression {id}"))?;
            if expression.parameter_id().is_some() || !owned.insert(id) {
                return Err(format!("{section} expression {id} has more than one owner"));
            }
        }

        for (id, expression) in self.expressions.expressions() {
            if expression.parameter_id().is_none() && !owned.contains(&id) {
                return Err(format!("expression {id} belongs to nothing"));
            }
        }

        Ok(())
    }
}

impl Serialize for Project {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.definition.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Project {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let definition = ProjectDefinition::deserialize(deserializer)?;
        definition.validate().map_err(D::Error::custom)?;
        Ok(Self::from_definition(definition))
    }
}

impl Project {
    pub fn new(name: String, frequency_range: Interval<Frequency>) -> Result<Self, ProjectError> {
        check_name(&name)?;
        check_frequency_range(&frequency_range)?;

        Ok(Self::from_definition(ProjectDefinition {
            name,
            frequency_range,
            expressions: Engine::default(),
            geometry: CompiledGeometry1D::default(),
        }))
    }

    fn from_definition(definition: ProjectDefinition) -> Self {
        Self {
            definition,
            revision: 0,
            dirty: true,
            model: None,
        }
    }

    pub fn name(&self) -> &str {
        &self.definition.name
    }

    pub fn frequency_range(&self) -> Interval<Frequency> {
        self.definition.frequency_range
    }

    pub fn expressions(&self) -> &Engine {
        &self.definition.expressions
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether edits since the last [`Project::update_model`] affect the model.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// The last built model; it may be outdated when the project is dirty.
    pub fn model(&self) -> Option<&Model> {
        self.model.as_ref()
    }

    pub fn set_name(&mut self, name: String) -> Result<(), ProjectError> {
        check_name(&name)?;
        self.definition.name = name;
        self.revision += 1;
        Ok(())
    }

    pub fn set_frequency_range(
        &mut self,
        frequency_range: Interval<Frequency>,
    ) -> Result<(), ProjectError> {
        check_frequency_range(&frequency_range)?;
        self.definition.frequency_range = frequency_range;
        self.revision += 1;
        self.dirty = true;
        Ok(())
    }

    pub fn parameters(&self) -> Vec<ParameterInfo> {
        self.definition
            .expressions
            .parameter_views()
            .into_iter()
            .map(|view| {
                self.parameter_info(view.id)
                    .expect("listed parameter exists")
            })
            .collect()
    }

    pub fn parameter_info(&self, id: ParameterId) -> Option<ParameterInfo> {
        let view = self.definition.expressions.parameter_view(id)?;
        Some(ParameterInfo {
            id,
            name: view.name.to_owned(),
            description: view.description.to_owned(),
            expression: view.expression_source.to_owned(),
            value: self
                .definition
                .expressions
                .expression_value(view.expression_id)
                .expect("parameter expression exists"),
        })
    }

    pub fn create_parameter(
        &mut self,
        name: String,
        description: String,
        expression: String,
    ) -> Result<(ParameterId, ParameterChanges), ProjectError> {
        let (id, changes) =
            self.definition
                .expressions
                .create_parameter(name, description, expression)?;
        Ok((id, self.finish_parameter_edit(changes)))
    }

    /// Applies an update atomically: if any field is rejected, nothing changes.
    pub fn update_parameter(
        &mut self,
        id: ParameterId,
        update: ParameterUpdate,
    ) -> Result<ParameterChanges, ProjectError> {
        if self.definition.expressions.parameter(id).is_none() {
            return Err(ProjectError::ParameterNotFound(id));
        }

        // Renaming is the only step that can fail, so it goes first.
        let mut changes = match update.name {
            Some(name) => self.definition.expressions.set_parameter_name(id, name)?,
            None => ChangeSet::default(),
        };
        if let Some(description) = update.description {
            changes.merge(
                self.definition
                    .expressions
                    .set_parameter_description(id, description)?,
            );
        }
        if let Some(expression) = update.expression {
            changes.merge(
                self.definition
                    .expressions
                    .set_parameter_expression(id, expression)?,
            );
        }

        Ok(self.finish_parameter_edit(changes))
    }

    pub fn delete_parameter(&mut self, id: ParameterId) -> Result<ParameterChanges, ProjectError> {
        let changes =
            self.definition
                .expressions
                .delete_parameter(id)
                .map_err(|error| match error {
                    EngineError::InvalidParameterId => ProjectError::ParameterNotFound(id),
                    error => error.into(),
                })?;
        Ok(self.finish_parameter_edit(changes))
    }

    pub fn layers(&self) -> Vec<LayerInfo> {
        self.definition
            .geometry
            .layer_infos(&self.definition.expressions)
    }

    pub fn layer(&self, id: usize) -> Option<LayerInfo> {
        self.definition
            .geometry
            .layer_info(id, &self.definition.expressions)
    }

    pub fn add_layer(&mut self, layer: Layer) -> Result<usize, ProjectError> {
        let (id, changes) = self
            .definition
            .geometry
            .add_layer(layer, &mut self.definition.expressions)?;
        self.finish_edit(&changes);
        Ok(id)
    }

    pub fn set_layer(&mut self, id: usize, layer: Layer) -> Result<(), ProjectError> {
        let changes = self
            .definition
            .geometry
            .set_layer(id, layer, &mut self.definition.expressions)
            .ok_or(ProjectError::LayerNotFound(id))??;
        self.finish_edit(&changes);
        Ok(())
    }

    pub fn remove_layer(&mut self, id: usize) -> Result<(), ProjectError> {
        let changes = self
            .definition
            .geometry
            .remove_layer(id, &mut self.definition.expressions)
            .ok_or(ProjectError::LayerNotFound(id))?;
        self.finish_edit(&changes);
        Ok(())
    }

    pub fn replace_layers(&mut self, layers: Vec<Layer>) -> Result<(), ProjectError> {
        let changes = self
            .definition
            .geometry
            .replace(layers, &mut self.definition.expressions)?;
        self.finish_edit(&changes);
        Ok(())
    }

    /// Rebuilds the model from the current definition and clears the dirty
    /// flag.
    pub fn update_model(&mut self) -> &Model {
        let revision = self.model.as_ref().map_or(1, |model| model.revision + 1);
        self.dirty = false;
        self.model.insert(Model::build(
            revision,
            &self.definition.geometry,
            &self.definition.expressions,
        ))
    }

    /// Evaluates the Engine after an edit and records it. Any edit that changes
    /// expressions can change the model.
    fn finish_edit(&mut self, changes: &ChangeSet) {
        self.definition.expressions.evaluate_pending();
        if !changes.is_empty() {
            self.revision += 1;
        }
        if !changes.invalidated_expressions().is_empty()
            || !changes.deleted_expressions().is_empty()
        {
            self.dirty = true;
        }
    }

    fn finish_parameter_edit(&mut self, changes: ChangeSet) -> ParameterChanges {
        self.finish_edit(&changes);

        let mut updated: Vec<_> = changes
            .created_parameters()
            .iter()
            .chain(changes.updated_parameters())
            .chain(changes.invalidated_parameters())
            .copied()
            .collect();
        updated.sort_unstable();
        updated.dedup();

        ParameterChanges {
            updated: updated
                .into_iter()
                .filter_map(|id| self.parameter_info(id))
                .collect(),
            deleted: changes.deleted_parameters().to_vec(),
        }
    }
}

/// The name of a saved project, read without loading the rest of it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectPreview {
    pub name: String,
}

fn check_name(name: &str) -> Result<(), ProjectError> {
    if name.trim().is_empty() {
        return Err(ProjectError::EmptyName);
    }
    Ok(())
}

fn check_frequency_range(range: &Interval<Frequency>) -> Result<(), ProjectError> {
    let (start, end) = (range.start.0, range.end.0);
    if !(start.is_finite() && end.is_finite() && start >= 0.0 && start < end) {
        return Err(ProjectError::InvalidFrequencyRange);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::model::{IssueCode, IssueTarget, ModelIssue};

    fn project() -> Project {
        Project::new("test".into(), Interval::new(Frequency(1e9), Frequency(2e9))).unwrap()
    }

    #[test]
    fn edits_mark_the_model_dirty_until_it_is_updated() {
        let mut project = project();
        assert!(project.is_dirty());
        assert!(project.model().is_none());

        let (width, _) = project
            .create_parameter("w".into(), String::new(), "0.5".into())
            .unwrap();
        let layer = project.add_layer(Layer::new("0", "w")).unwrap();

        let model = project.update_model();
        assert_eq!(model.revision, 1);
        assert!(model.is_valid());
        assert_eq!(model.layers[0].end.constant(), Some(0.5));
        assert!(!project.is_dirty());

        project.set_name("renamed".into()).unwrap();
        assert!(!project.is_dirty(), "renaming does not affect the model");

        let changes = project
            .update_parameter(
                width,
                ParameterUpdate {
                    expression: Some("2".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(changes.updated.len(), 1);
        assert_eq!(changes.updated[0].value.constant(), Some(2.0));
        assert!(project.is_dirty());
        assert_eq!(project.model().unwrap().layers[0].end.constant(), Some(0.5));

        let model = project.update_model();
        assert_eq!(model.revision, 2);
        assert_eq!(model.layers[0].id, layer);
        assert_eq!(model.layers[0].end.constant(), Some(2.0));
    }

    #[test]
    fn rejected_parameter_update_changes_nothing() {
        let mut project = project();
        let (a, _) = project
            .create_parameter("a".into(), String::new(), "1".into())
            .unwrap();
        project
            .create_parameter("b".into(), String::new(), "2".into())
            .unwrap();
        let revision = project.revision();

        let result = project.update_parameter(
            a,
            ParameterUpdate {
                name: Some("b".into()),
                expression: Some("5".into()),
                description: None,
            },
        );
        assert!(matches!(
            result,
            Err(ProjectError::Engine(EngineError::NameAlreadyExists))
        ));
        let info = project.parameter_info(a).unwrap();
        assert_eq!(info.name, "a");
        assert_eq!(info.expression, "1");
        assert_eq!(project.revision(), revision);
    }

    #[test]
    fn model_reports_geometry_issues() {
        let mut project = project();
        project
            .create_parameter("v".into(), String::new(), "$t".into())
            .unwrap();
        let add = |project: &mut Project, start: &str, end: &str| {
            project.add_layer(Layer::new(start, end)).unwrap()
        };
        let varying = add(&mut project, "0", "1 + v");
        let reversed = add(&mut project, "3", "2");
        add(&mut project, "10", "20");
        let overlapping = add(&mut project, "15", "25");
        let broken = add(&mut project, "missing", "1");

        let model = project.update_model();
        let issues: Vec<_> = model
            .issues
            .iter()
            .map(
                |ModelIssue {
                     target,
                     field,
                     code,
                     ..
                 }| (*target, field.as_deref(), *code),
            )
            .collect();
        let layer = |id| IssueTarget::Layer { id };
        assert_eq!(
            issues,
            [
                (layer(varying), Some("end"), IssueCode::VariableNotAllowed),
                (layer(reversed), None, IssueCode::InvalidInterval),
                (layer(broken), Some("start"), IssueCode::Unevaluable),
                (layer(overlapping), None, IssueCode::Overlap),
            ]
        );
    }

    #[test]
    fn layer_bounds_reject_direct_variables() {
        let mut project = project();
        let revision = project.revision();
        assert!(matches!(
            project.add_layer(Layer::new("0", "1 + $t")),
            Err(ProjectError::Field(_))
        ));
        assert_eq!(project.revision(), revision);
        assert!(project.layers().is_empty());
    }

    #[test]
    fn saved_projects_round_trip_and_reject_broken_geometry() {
        let mut project = project();
        project
            .create_parameter("w".into(), String::new(), "3".into())
            .unwrap();
        project.add_layer(Layer::new("0", "w")).unwrap();
        let removed = project.add_layer(Layer::new("1", "2")).unwrap();
        project.remove_layer(removed).unwrap();

        let json = serde_json::to_string(&project).unwrap();
        let mut restored: Project = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.layers(), project.layers());
        assert!(restored.is_dirty());
        assert_eq!(restored.update_model().layers[0].end.constant(), Some(3.0));
        restored.add_layer(Layer::new("5", "6")).unwrap();

        let load = |value: serde_json::Value| {
            serde_json::from_value::<Project>(value)
                .unwrap_err()
                .to_string()
        };
        let saved: serde_json::Value = serde_json::from_str(&json).unwrap();

        let mut broken = saved.clone();
        broken["geometry"]["layers"]["0"]["interval"]["end"] = 99.into();
        assert!(load(broken).contains("missing expression 99"));

        let mut shared = saved.clone();
        let start = shared["geometry"]["layers"]["0"]["interval"]["start"].clone();
        shared["geometry"]["layers"]["0"]["interval"]["end"] = start;
        assert!(load(shared).contains("more than one owner"));

        let mut orphan = saved.clone();
        orphan["expressions"]["expressions"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({ "id": 50, "source": "1", "parameter": null }));
        assert!(load(orphan).contains("expression 50 belongs to nothing"));
    }

    #[test]
    fn saved_projects_carry_a_version() {
        let json = serde_json::to_value(project()).unwrap();
        assert_eq!(json["version"], 1);

        let mut future = json.clone();
        future["version"] = 99.into();
        let error = serde_json::from_value::<Project>(future).unwrap_err();
        assert!(error.to_string().contains("unsupported version: 99"));

        let mut unversioned = json;
        unversioned.as_object_mut().unwrap().remove("version");
        assert!(serde_json::from_value::<Project>(unversioned).is_err());
    }
}

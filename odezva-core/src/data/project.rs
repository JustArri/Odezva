//! A project definition: what the user edits and what gets saved.
//!
//! Every edit goes through a [`Project`] method, which keeps the expression
//! Engine evaluated, bumps the edit revision and marks the computed [`Model`]
//! dirty when the edit affects it. The model itself is only rebuilt by
//! [`Project::update_model`].

use crate::{
    data::{
        geometry::one_d::{CompiledGeometry1D, Layer, LayerInfo},
        model::Model,
        units::{Frequency, Interval},
    },
    expressions::{
        ParameterId,
        engine::{ChangeSet, Engine, EngineError, ExpressionValue},
    },
};
use serde::{Deserialize, Serialize};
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

#[derive(Debug, Serialize, Deserialize)]
#[serde(try_from = "StoredProject")]
pub struct Project {
    name: String,
    frequency_range: Interval<Frequency>,
    expressions: Engine,
    geometry: CompiledGeometry1D,

    /// Increases with every edit, so clients can tell whether they missed one.
    #[serde(skip)]
    revision: u64,
    #[serde(skip)]
    dirty: bool,
    #[serde(skip)]
    model: Option<Model>,
}

/// The saved form of a [`Project`], validated when loaded.
#[derive(Deserialize)]
struct StoredProject {
    name: String,
    frequency_range: Interval<Frequency>,
    expressions: Engine,
    geometry: CompiledGeometry1D,
}

impl TryFrom<StoredProject> for Project {
    type Error = String;

    fn try_from(stored: StoredProject) -> Result<Self, Self::Error> {
        let mut owned = HashSet::new();
        for id in stored.geometry.expression_ids() {
            let expression = stored
                .expressions
                .expression(id)
                .ok_or_else(|| format!("geometry refers to missing expression {id}"))?;
            if expression.parameter_id().is_some() || !owned.insert(id) {
                return Err(format!("geometry expression {id} is shared"));
            }
        }

        let mut project =
            Project::new(stored.name, stored.frequency_range).map_err(|error| error.to_string())?;
        project.expressions = stored.expressions;
        project.geometry = stored.geometry;
        Ok(project)
    }
}

impl Project {
    pub fn new(name: String, frequency_range: Interval<Frequency>) -> Result<Self, ProjectError> {
        check_name(&name)?;
        check_frequency_range(&frequency_range)?;

        Ok(Self {
            name,
            frequency_range,
            expressions: Engine::default(),
            geometry: CompiledGeometry1D::default(),
            revision: 0,
            dirty: true,
            model: None,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn frequency_range(&self) -> Interval<Frequency> {
        self.frequency_range
    }

    pub fn expressions(&self) -> &Engine {
        &self.expressions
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
        self.name = name;
        self.revision += 1;
        Ok(())
    }

    pub fn set_frequency_range(
        &mut self,
        frequency_range: Interval<Frequency>,
    ) -> Result<(), ProjectError> {
        check_frequency_range(&frequency_range)?;
        self.frequency_range = frequency_range;
        self.revision += 1;
        self.dirty = true;
        Ok(())
    }

    pub fn parameters(&self) -> Vec<ParameterInfo> {
        self.expressions
            .parameter_views()
            .into_iter()
            .map(|view| {
                self.parameter_info(view.id)
                    .expect("listed parameter exists")
            })
            .collect()
    }

    pub fn parameter_info(&self, id: ParameterId) -> Option<ParameterInfo> {
        let view = self.expressions.parameter_view(id)?;
        Some(ParameterInfo {
            id,
            name: view.name.to_owned(),
            description: view.description.to_owned(),
            expression: view.expression_source.to_owned(),
            value: self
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
        let (id, changes) = self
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
        if self.expressions.parameter(id).is_none() {
            return Err(ProjectError::ParameterNotFound(id));
        }

        // Renaming is the only step that can fail, so it goes first.
        let mut changes = match update.name {
            Some(name) => self.expressions.set_parameter_name(id, name)?,
            None => ChangeSet::default(),
        };
        if let Some(description) = update.description {
            changes.merge(
                self.expressions
                    .set_parameter_description(id, description)?,
            );
        }
        if let Some(expression) = update.expression {
            changes.merge(self.expressions.set_parameter_expression(id, expression)?);
        }

        Ok(self.finish_parameter_edit(changes))
    }

    pub fn delete_parameter(&mut self, id: ParameterId) -> Result<ParameterChanges, ProjectError> {
        let changes = self
            .expressions
            .delete_parameter(id)
            .map_err(|error| match error {
                EngineError::InvalidParameterId => ProjectError::ParameterNotFound(id),
                error => error.into(),
            })?;
        Ok(self.finish_parameter_edit(changes))
    }

    pub fn layers(&self) -> Vec<LayerInfo> {
        self.geometry.layer_infos(&self.expressions)
    }

    pub fn layer(&self, id: usize) -> Option<LayerInfo> {
        self.geometry.layer_info(id, &self.expressions)
    }

    pub fn add_layer(&mut self, layer: Layer) -> usize {
        let (id, changes) = self.geometry.add_layer(layer, &mut self.expressions);
        self.finish_edit(&changes);
        id
    }

    pub fn set_layer(&mut self, id: usize, layer: Layer) -> Result<(), ProjectError> {
        let changes = self
            .geometry
            .set_layer(id, layer, &mut self.expressions)
            .ok_or(ProjectError::LayerNotFound(id))?;
        self.finish_edit(&changes);
        Ok(())
    }

    pub fn remove_layer(&mut self, id: usize) -> Result<(), ProjectError> {
        let changes = self
            .geometry
            .remove_layer(id, &mut self.expressions)
            .ok_or(ProjectError::LayerNotFound(id))?;
        self.finish_edit(&changes);
        Ok(())
    }

    pub fn replace_layers(&mut self, layers: Vec<Layer>) {
        let changes = self.geometry.replace(layers, &mut self.expressions);
        self.finish_edit(&changes);
    }

    /// Rebuilds the model from the current definition and clears the dirty
    /// flag.
    pub fn update_model(&mut self) -> &Model {
        let revision = self.model.as_ref().map_or(1, |model| model.revision + 1);
        self.dirty = false;
        self.model
            .insert(Model::build(revision, &self.geometry, &self.expressions))
    }

    /// Evaluates the Engine after an edit and records it. Any edit that changes
    /// expressions can change the model.
    fn finish_edit(&mut self, changes: &ChangeSet) {
        self.expressions.evaluate_pending();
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
    use crate::data::model::ModelIssue;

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
        let layer = project.add_layer(Layer::new("0", "w"));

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
        let varying = project.add_layer(Layer::new("0", "1 + $t"));
        let reversed = project.add_layer(Layer::new("3", "2"));
        project.add_layer(Layer::new("10", "20"));
        let overlapping = project.add_layer(Layer::new("15", "25"));
        let broken = project.add_layer(Layer::new("missing", "1"));

        let model = project.update_model();
        let layers: Vec<_> = model
            .issues
            .iter()
            .map(|ModelIssue { layer, .. }| *layer)
            .collect();
        assert_eq!(
            layers,
            [
                Some(varying),
                Some(reversed),
                Some(broken),
                Some(overlapping)
            ]
        );
    }

    #[test]
    fn saved_projects_round_trip_and_reject_broken_geometry() {
        let mut project = project();
        project
            .create_parameter("w".into(), String::new(), "3".into())
            .unwrap();
        project.add_layer(Layer::new("0", "w"));
        let removed = project.add_layer(Layer::new("1", "2"));
        project.remove_layer(removed).unwrap();

        let json = serde_json::to_string(&project).unwrap();
        let mut restored: Project = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.layers(), project.layers());
        assert!(restored.is_dirty());
        assert_eq!(restored.update_model().layers[0].end.constant(), Some(3.0));
        restored.add_layer(Layer::new("5", "6"));

        let mut broken: serde_json::Value = serde_json::from_str(&json).unwrap();
        broken["geometry"]["layers"]["0"]["interval"]["end"] = 99.into();
        let error = serde_json::from_value::<Project>(broken).unwrap_err();
        assert!(error.to_string().contains("missing expression 99"));
    }
}

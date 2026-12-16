//! Objects: shapes filled with a material.
//!
//! Shapes are given in the axes of the project's dimension (in 1D, a box is
//! an interval along z), as expression fields in the project's length unit
//! that must be constant. Overlapping objects are a model issue. A disabled
//! object stays in the project but not in the model.

use crate::{
    data::{
        collection::{Collection, Entity, check_name, entity_id},
        domain::Dimension,
        field::{
            ExprField, ExprInfo, FieldSet, FieldSpec, check_fields, create_fields, delete_fields,
            field_ids, field_infos, field_specs, replace_fields,
        },
        geometry::Point,
        material::MaterialId,
        project::ProjectError,
    },
    expressions::{
        ExpressionId,
        engine::{ChangeSet, Engine},
    },
};
use serde::{Deserialize, Serialize};

entity_id!(ObjectId);

/// An object's shape, in the axes of the project's dimension. `F` is the
/// field type: sources in requests, fields in saved projects, values in the
/// model. More shapes come with 2D and 3D.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Shape<F> {
    /// An axis-aligned box from `min` to `max`: an interval in 1D.
    Box { min: Point<F>, max: Point<F> },
}

impl<F> FieldSet<F> for Shape<F> {
    type With<G> = Shape<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        match self {
            Shape::Box { min, max } => {
                let mut fields = min.prefixed_fields("min.");
                fields.extend(max.prefixed_fields("max."));
                fields
            }
        }
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Shape<G> {
        match self {
            Shape::Box { min, max } => Shape::Box {
                min: min.map(f),
                max: max.map(f),
            },
        }
    }
}

impl<F> Shape<F> {
    /// Checks that the shape gives exactly the axes of `dimension`.
    pub fn check_axes(&self, dimension: Dimension) -> Result<(), ProjectError> {
        match self {
            Shape::Box { min, max } => min
                .check_axes(dimension, "min")
                .and_then(|()| max.check_axes(dimension, "max"))
                .map_err(ProjectError::DimensionMismatch),
        }
    }
}

impl Shape<String> {
    /// A box along z, as 1D projects use: the interval from `start` to
    /// `end`.
    pub fn interval(start: impl Into<String>, end: impl Into<String>) -> Self {
        Shape::Box {
            min: Point::z(start.into()),
            max: Point::z(end.into()),
        }
    }
}

/// A new object.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObjectInput {
    pub name: String,
    pub material: MaterialId,
    pub shape: Shape<String>,
    /// Absent means enabled.
    #[serde(default = "enabled")]
    pub enabled: bool,
}

fn enabled() -> bool {
    true
}

impl ObjectInput {
    pub fn new(name: impl Into<String>, material: MaterialId, shape: Shape<String>) -> Self {
        Self {
            name: name.into(),
            material,
            shape,
            enabled: true,
        }
    }
}

/// Changes to an object; absent fields are kept.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ObjectPatch {
    pub name: Option<String>,
    pub material: Option<MaterialId>,
    pub shape: Option<Shape<String>>,
    pub enabled: Option<bool>,
}

/// An object as clients see it, with its shape in project units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObjectInfo {
    pub id: ObjectId,
    pub name: String,
    pub material: MaterialId,
    pub shape: Shape<ExprInfo>,
    /// A disabled object is not in the model.
    pub enabled: bool,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Object {
    name: String,
    material: MaterialId,
    shape: Shape<ExprField>,
    #[serde(default = "enabled")]
    enabled: bool,
}

impl Entity for Object {
    const KIND: &'static str = "object";

    fn name(&self) -> &str {
        &self.name
    }
}

impl Object {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn material(&self) -> MaterialId {
        self.material
    }

    pub fn shape(&self) -> &Shape<ExprField> {
        &self.shape
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    fn info(&self, id: ObjectId, engine: &Engine) -> ObjectInfo {
        ObjectInfo {
            id,
            name: self.name.clone(),
            material: self.material,
            shape: field_infos(&self.shape, engine),
            enabled: self.enabled,
        }
    }
}

/// The project's objects. Ids are stable; names are unique. Material
/// references are checked by the project, which owns both collections.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Objects {
    items: Collection<ObjectId, Object>,
}

#[cfg(feature = "openapi")]
crate::data::collection::collection_schema!(Objects, Object);

impl Objects {
    pub fn get(&self, id: ObjectId) -> Option<&Object> {
        self.items.get(id)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Every object, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (ObjectId, &Object)> {
        self.items.iter()
    }

    pub fn ids(&self) -> Vec<ObjectId> {
        self.items.ids()
    }

    /// All objects, in id order.
    pub fn infos(&self, engine: &Engine) -> Vec<ObjectInfo> {
        self.iter()
            .map(|(id, object)| object.info(id, engine))
            .collect()
    }

    pub fn info(&self, id: ObjectId, engine: &Engine) -> Option<ObjectInfo> {
        Some(self.get(id)?.info(id, engine))
    }

    /// Names of the objects made of `material`, in id order.
    pub fn using_material(&self, material: MaterialId) -> Vec<String> {
        self.iter()
            .filter(|(_, object)| object.material == material)
            .map(|(_, object)| object.name.clone())
            .collect()
    }

    pub fn create(
        &mut self,
        input: ObjectInput,
        dimension: Dimension,
        engine: &mut Engine,
    ) -> Result<(ObjectId, ChangeSet), ProjectError> {
        let name = self.items.check_name(&input.name, None)?;
        input.shape.check_axes(dimension)?;
        let (shape, changes) = create_fields(input.shape, engine)?;
        let id = self.items.push(Object {
            name,
            material: input.material,
            shape,
            enabled: input.enabled,
        });
        Ok((id, changes))
    }

    /// Applies a patch, all of it or nothing.
    pub fn update(
        &mut self,
        id: ObjectId,
        patch: ObjectPatch,
        dimension: Dimension,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        if !self.items.contains(id) {
            return Err(ProjectError::ObjectNotFound(id));
        }
        let name = patch
            .name
            .map(|name| self.items.check_name(&name, Some(id)))
            .transpose()?;
        if let Some(shape) = &patch.shape {
            shape.check_axes(dimension)?;
            check_fields(shape)?;
        }

        let object = self.items.get_mut(id).expect("checked");
        if let Some(name) = name {
            object.name = name;
        }
        if let Some(material) = patch.material {
            object.material = material;
        }
        if let Some(enabled) = patch.enabled {
            object.enabled = enabled;
        }
        Ok(match patch.shape {
            Some(shape) => replace_fields(&mut object.shape, shape, engine)?,
            None => ChangeSet::default(),
        })
    }

    pub fn delete(&mut self, id: ObjectId, engine: &mut Engine) -> Result<ChangeSet, ProjectError> {
        let object = self
            .items
            .remove(id)
            .ok_or(ProjectError::ObjectNotFound(id))?;
        Ok(delete_fields(&object.shape, engine))
    }

    /// Replaces all objects. The new objects get ids 0, 1, … in order.
    /// Nothing changes if any object is rejected.
    pub fn replace(
        &mut self,
        inputs: Vec<ObjectInput>,
        dimension: Dimension,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        let mut names = Vec::new();
        for input in &inputs {
            names.push(check_name(
                Object::KIND,
                &input.name,
                names.iter().map(String::as_str),
            )?);
            input.shape.check_axes(dimension)?;
            check_fields(&input.shape)?;
        }

        let mut changes = ChangeSet::default();
        for object in self.items.take_all() {
            changes.merge(delete_fields(&object.shape, engine));
        }
        for input in inputs {
            let (_, created) = self.create(input, dimension, engine).expect("checked");
            changes.merge(created);
        }
        Ok(changes)
    }

    pub(crate) fn expression_ids(&self) -> impl Iterator<Item = ExpressionId> + '_ {
        self.iter().flat_map(|(_, object)| field_ids(&object.shape))
    }

    /// Every field with its spec.
    pub(crate) fn field_specs(&self) -> impl Iterator<Item = (ExprField, &'static FieldSpec)> + '_ {
        self.iter()
            .flat_map(|(_, object)| field_specs(&object.shape))
    }

    /// Checks loaded objects: valid unique names and shapes in the axes of
    /// `dimension`. Material references are checked by the project.
    pub(crate) fn validate(&self, dimension: Dimension) -> Result<(), String> {
        self.items.validate_names()?;
        for (_, object) in self.iter() {
            object
                .shape
                .check_axes(dimension)
                .map_err(|error| format!("object '{}': {error}", object.name))?;
        }
        Ok(())
    }
}

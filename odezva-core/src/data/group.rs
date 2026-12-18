//! Groups: named nodes of the geometry tree. Objects and groups name their
//! `parent` group, so the tree is stored flat and every id stays stable. A
//! group's transform applies to everything in it, after their own; a
//! disabled group disables everything in it.

use crate::{
    data::{
        collection::{Collection, Entity, entity_id},
        domain::Dimension,
        field::{
            ExprField, ExprInfo, FieldSpec, check_fields, create_fields, delete_fields, field_ids,
            field_infos, field_specs, replace_fields,
        },
        project::ProjectError,
        transform::Transform,
    },
    expressions::{
        ExpressionId,
        engine::{ChangeSet, Engine},
    },
};
use serde::{Deserialize, Deserializer, Serialize};

entity_id!(GroupId);

fn enabled() -> bool {
    true
}

/// For patches: absent keeps the value, `null` clears it.
pub(crate) fn some_or_null<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// A new group.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupInput {
    pub name: String,
    /// Absent is the identity.
    #[serde(default, skip_serializing_if = "Transform::is_identity")]
    pub transform: Transform<String>,
    /// Absent means enabled.
    #[serde(default = "enabled")]
    pub enabled: bool,
    /// The group it is in; absent at the top.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<GroupId>,
    /// Where it goes among its siblings, from 0; absent or past the end
    /// puts it last, in front.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
}

impl GroupInput {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            transform: Transform::default(),
            enabled: true,
            parent: None,
            index: None,
        }
    }
}

/// Changes to a group; absent fields are kept. `parent: null` moves it to
/// the top.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GroupPatch {
    pub name: Option<String>,
    /// Replaces the whole transform; `{}` is the identity.
    pub transform: Option<Transform<String>>,
    pub enabled: Option<bool>,
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<GroupId>))]
    pub parent: Option<Option<GroupId>>,
    /// Moves it among its siblings; a new parent without one puts it last.
    pub index: Option<usize>,
}

/// A group as clients see it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupInfo {
    pub id: GroupId,
    pub name: String,
    pub transform: Transform<ExprInfo>,
    pub enabled: bool,
    pub parent: Option<GroupId>,
    /// Its place among its siblings, from 0.
    pub index: usize,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Group {
    name: String,
    #[serde(default, skip_serializing_if = "Transform::is_identity")]
    transform: Transform<ExprField>,
    #[serde(default = "enabled")]
    enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<GroupId>,
}

impl Entity for Group {
    const KIND: &'static str = "group";

    fn name(&self) -> &str {
        &self.name
    }
}

impl Group {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn transform(&self) -> &Transform<ExprField> {
        &self.transform
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn parent(&self) -> Option<GroupId> {
        self.parent
    }

    fn info(&self, id: GroupId, engine: &Engine) -> GroupInfo {
        GroupInfo {
            id,
            name: self.name.clone(),
            transform: field_infos(&self.transform, engine),
            enabled: self.enabled,
            parent: self.parent,
            // The project sets it from the tree's order.
            index: 0,
        }
    }
}

/// The project's groups. Ids are stable; names are unique among groups.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Groups {
    pub(crate) items: Collection<GroupId, Group>,
}

#[cfg(feature = "openapi")]
crate::data::collection::collection_schema!(Groups, Group);

fn check_transform(
    transform: &Transform<String>,
    dimension: Dimension,
    what: &str,
) -> Result<(), ProjectError> {
    transform
        .check_axes(dimension, what)
        .map_err(ProjectError::DimensionMismatch)?;
    check_fields(transform)?;
    Ok(())
}

/// Checks an object's or group's transform from a request: its axes and
/// its fields.
pub(crate) fn check_input_transform(
    transform: &Transform<String>,
    dimension: Dimension,
) -> Result<(), ProjectError> {
    check_transform(transform, dimension, "transform")
}

impl Groups {
    pub fn get(&self, id: GroupId) -> Option<&Group> {
        self.items.get(id)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn contains(&self, id: GroupId) -> bool {
        self.items.contains(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (GroupId, &Group)> {
        self.items.iter()
    }

    pub fn ids(&self) -> Vec<GroupId> {
        self.items.ids()
    }

    pub fn infos(&self, engine: &Engine) -> Vec<GroupInfo> {
        self.iter()
            .map(|(id, group)| group.info(id, engine))
            .collect()
    }

    pub fn info(&self, id: GroupId, engine: &Engine) -> Option<GroupInfo> {
        Some(self.get(id)?.info(id, engine))
    }

    /// `id` and the groups it is in, innermost first. Stops at a missing
    /// group or a cycle, which loading and edits rule out.
    pub fn ancestors(&self, id: Option<GroupId>) -> Vec<GroupId> {
        let mut chain = Vec::new();
        let mut next = id;
        while let Some(id) = next {
            if chain.contains(&id) || !self.contains(id) {
                break;
            }
            chain.push(id);
            next = self.get(id).and_then(Group::parent);
        }
        chain
    }

    /// Whether everything in `id` (none: the top) is enabled.
    pub fn enabled(&self, id: Option<GroupId>) -> bool {
        self.ancestors(id)
            .into_iter()
            .all(|id| self.get(id).is_some_and(Group::enabled))
    }

    /// Checks that `parent` exists and, for group `id`, is not in it.
    pub(crate) fn check_parent(
        &self,
        id: Option<GroupId>,
        parent: Option<GroupId>,
    ) -> Result<(), ProjectError> {
        let Some(parent) = parent else {
            return Ok(());
        };
        if !self.contains(parent) {
            return Err(ProjectError::UnknownGroup(parent));
        }
        if let Some(id) = id
            && self.ancestors(Some(parent)).contains(&id)
        {
            return Err(ProjectError::InvalidGroup(format!(
                "group '{}' cannot be put in itself or in a group inside it",
                self.get(id).map_or("?", Group::name)
            )));
        }
        Ok(())
    }

    pub fn create(
        &mut self,
        input: GroupInput,
        dimension: Dimension,
        engine: &mut Engine,
    ) -> Result<(GroupId, ChangeSet), ProjectError> {
        let name = self.items.check_name(&input.name, None)?;
        check_input_transform(&input.transform, dimension)?;
        self.check_parent(None, input.parent)?;
        let (transform, changes) = create_fields(input.transform, engine)?;
        let id = self.items.push(Group {
            name,
            transform,
            enabled: input.enabled,
            parent: input.parent,
        });
        Ok((id, changes))
    }

    /// Applies a patch, all of it or nothing.
    pub fn update(
        &mut self,
        id: GroupId,
        patch: GroupPatch,
        dimension: Dimension,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        if !self.items.contains(id) {
            return Err(ProjectError::GroupNotFound(id));
        }
        let name = patch
            .name
            .map(|name| self.items.check_name(&name, Some(id)))
            .transpose()?;
        if let Some(transform) = &patch.transform {
            check_input_transform(transform, dimension)?;
        }
        if let Some(parent) = patch.parent {
            self.check_parent(Some(id), parent)?;
        }

        let group = self.items.get_mut(id).expect("checked");
        if let Some(name) = name {
            group.name = name;
        }
        if let Some(enabled) = patch.enabled {
            group.enabled = enabled;
        }
        if let Some(parent) = patch.parent {
            group.parent = parent;
        }
        Ok(match patch.transform {
            Some(transform) => replace_fields(&mut group.transform, transform, engine)?,
            None => ChangeSet::default(),
        })
    }

    /// Deletes an empty group; the project checks that nothing is in it.
    pub(crate) fn delete(
        &mut self,
        id: GroupId,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        let group = self
            .items
            .remove(id)
            .ok_or(ProjectError::GroupNotFound(id))?;
        Ok(delete_fields(&group.transform, engine))
    }

    /// The groups inside `id`, by name.
    pub fn children(&self, id: GroupId) -> Vec<String> {
        self.iter()
            .filter(|(_, group)| group.parent == Some(id))
            .map(|(_, group)| format!("group '{}'", group.name))
            .collect()
    }

    pub(crate) fn expression_ids(&self) -> impl Iterator<Item = ExpressionId> + '_ {
        self.iter()
            .flat_map(|(_, group)| field_ids(&group.transform))
    }

    pub(crate) fn field_specs(&self) -> impl Iterator<Item = (ExprField, &'static FieldSpec)> + '_ {
        self.iter()
            .flat_map(|(_, group)| field_specs(&group.transform))
    }

    /// Checks loaded groups: unique names, transforms in the axes of
    /// `dimension`, and parents that exist without cycles.
    pub(crate) fn validate(&self, dimension: Dimension) -> Result<(), String> {
        self.items.validate_names()?;
        for (id, group) in self.iter() {
            group
                .transform
                .check_axes(dimension, "transform")
                .map_err(|error| format!("group '{}': {error}", group.name))?;
            if let Some(parent) = group.parent {
                if !self.contains(parent) {
                    return Err(format!(
                        "group '{}': there is no group {parent}",
                        group.name
                    ));
                }
                if self.ancestors(Some(parent)).contains(&id) {
                    return Err(format!("group '{}' is inside itself", group.name));
                }
            }
        }
        Ok(())
    }
}

//! The geometry tree's nodes: groups, objects and booleans, under one kind
//! of id (`book/src/design/geometry-tree.md`).
//!
//! Nodes name their `parent`, so the tree is stored flat and every id stays
//! stable; the order among siblings is the project's (see
//! [`super::order`]). Names are unique among siblings, so a path of names
//! (`board/top/feed`) names a node as well as its id does.
//!
//! - A **group** holds nodes; its transform applies to them, after their
//!   own, and disabling it disables them.
//! - An **object** is a shape filled with a material.
//! - A **boolean** combines its children, in their order, into one body
//!   filled with its material: their union, the first less the others, or
//!   their intersection. Nodes inside a boolean are its operands and take
//!   no material of their own; a group among them counts as the union of
//!   its contents.

use crate::{
    data::{
        collection::{Collection, Entity, entity_id},
        domain::Dimension,
        field::{
            ExprField, ExprInfo, FieldSpec, check_fields, create_fields, delete_fields, field_ids,
            field_infos, field_specs, replace_fields,
        },
        material::MaterialId,
        object::Shape,
        project::ProjectError,
        transform::Transform,
    },
    expressions::{
        ExpressionId,
        engine::{ChangeSet, Engine},
    },
};
use serde::{Deserialize, Deserializer, Serialize};

entity_id!(NodeId);

/// Separates the names of a node's path.
pub const PATH_SEPARATOR: char = '/';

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

/// How a boolean combines its operands.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    /// Every point in any operand.
    Union,
    /// The first operand less the others.
    Subtract,
    /// Every point in all operands.
    Intersect,
}

impl Operation {
    pub fn name(self) -> &'static str {
        match self {
            Operation::Union => "union",
            Operation::Subtract => "subtract",
            Operation::Intersect => "intersect",
        }
    }
}

/// What a node is, with its own fields. `F` is the field type: sources in
/// requests, fields in saved projects, values for clients.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NodeKind<F> {
    /// Holds nodes.
    Group,
    /// A shape filled with `material`; inside a boolean, an operand without
    /// one.
    Object {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material: Option<MaterialId>,
        shape: Shape<F>,
    },
    /// Its children combined by `operation`, filled with `material`.
    Boolean {
        operation: Operation,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material: Option<MaterialId>,
    },
}

impl<F> NodeKind<F> {
    pub fn name(&self) -> &'static str {
        match self {
            NodeKind::Group => "group",
            NodeKind::Object { .. } => "object",
            NodeKind::Boolean { .. } => "boolean",
        }
    }

    pub fn material(&self) -> Option<MaterialId> {
        match self {
            NodeKind::Group => None,
            NodeKind::Object { material, .. } | NodeKind::Boolean { material, .. } => *material,
        }
    }

    /// Whether other nodes may be put in it.
    pub fn holds_nodes(&self) -> bool {
        !matches!(self, NodeKind::Object { .. })
    }
}

/// A reference to a node: its id, or its path of names from the top
/// (`"board/top/feed"`).
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum NodeRef {
    Id(NodeId),
    Path(String),
}

impl From<NodeId> for NodeRef {
    fn from(id: NodeId) -> Self {
        NodeRef::Id(id)
    }
}

impl From<&str> for NodeRef {
    fn from(path: &str) -> Self {
        NodeRef::Path(path.to_owned())
    }
}

impl std::fmt::Display for NodeRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NodeRef::Id(id) => write!(f, "{id}"),
            NodeRef::Path(path) => write!(f, "'{path}'"),
        }
    }
}

/// A new node, and the nodes to create in it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeInput {
    /// Unique among its siblings; no `/`.
    pub name: String,
    #[serde(flatten)]
    pub kind: NodeKind<String>,
    /// Absent means enabled.
    #[serde(default = "enabled")]
    pub enabled: bool,
    /// Applied to the node, before its parents' transforms. Absent is the
    /// identity.
    #[serde(default, skip_serializing_if = "Transform::is_identity")]
    pub transform: Transform<String>,
    /// The group or boolean it is in, by id or path; absent at the top.
    /// Children given in `children` need none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<NodeRef>,
    /// Where it goes among its siblings, from 0; absent or past the end
    /// puts it last, in front.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
    /// Nodes to create in it, in order: a group's contents or a boolean's
    /// operands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "openapi", schema(no_recursion))]
    pub children: Vec<NodeInput>,
}

impl NodeInput {
    pub fn new(name: impl Into<String>, kind: NodeKind<String>) -> Self {
        Self {
            name: name.into(),
            kind,
            enabled: true,
            transform: Transform::default(),
            parent: None,
            index: None,
            children: Vec::new(),
        }
    }

    pub fn group(name: impl Into<String>) -> Self {
        Self::new(name, NodeKind::Group)
    }

    pub fn object(name: impl Into<String>, material: MaterialId, shape: Shape<String>) -> Self {
        Self::new(
            name,
            NodeKind::Object {
                material: Some(material),
                shape,
            },
        )
    }

    /// An object inside a boolean, which gives the material.
    pub fn operand(name: impl Into<String>, shape: Shape<String>) -> Self {
        Self::new(
            name,
            NodeKind::Object {
                material: None,
                shape,
            },
        )
    }

    pub fn boolean(
        name: impl Into<String>,
        operation: Operation,
        material: MaterialId,
        children: Vec<NodeInput>,
    ) -> Self {
        Self {
            children,
            ..Self::new(
                name,
                NodeKind::Boolean {
                    operation,
                    material: Some(material),
                },
            )
        }
    }

    pub fn in_parent(self, parent: impl Into<NodeRef>) -> Self {
        Self {
            parent: Some(parent.into()),
            ..self
        }
    }

    pub fn with_transform(self, transform: Transform<String>) -> Self {
        Self { transform, ..self }
    }

    pub fn with_children(self, children: Vec<NodeInput>) -> Self {
        Self { children, ..self }
    }
}

/// Changes to a node; absent fields are kept, and a node keeps its kind.
/// `parent: null` moves it to the top; `material: null` clears it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NodePatch {
    pub name: Option<String>,
    /// An object's or boolean's.
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<MaterialId>))]
    pub material: Option<Option<MaterialId>>,
    /// An object's.
    pub shape: Option<Shape<String>>,
    /// A boolean's.
    pub operation: Option<Operation>,
    pub enabled: Option<bool>,
    /// Replaces the whole transform; `{}` is the identity.
    pub transform: Option<Transform<String>>,
    #[serde(default, deserialize_with = "some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<NodeRef>))]
    pub parent: Option<Option<NodeRef>>,
    /// Moves it among its siblings; a new parent without one puts it last.
    pub index: Option<usize>,
}

/// A node as clients see it, its fields in project units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeInfo {
    pub id: NodeId,
    /// Its names from the top, joined by `/`.
    pub path: String,
    pub name: String,
    #[serde(flatten)]
    pub kind: NodeKind<ExprInfo>,
    /// A disabled node, and all in it, is not in the model.
    pub enabled: bool,
    pub transform: Transform<ExprInfo>,
    pub parent: Option<NodeId>,
    /// Its place among its siblings, from 0; where objects overlap, the
    /// later in the tree wins.
    pub index: usize,
}

/// A node with its children, as the tree's nested view gives it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeTree {
    #[serde(flatten)]
    pub node: NodeInfo,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "openapi", schema(no_recursion))]
    pub children: Vec<NodeTree>,
}

/// One edit of a batch: the batch applies them in order, all or none.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum GeometryEdit {
    /// Creates a node and its children.
    Create { node: NodeInput },
    /// Changes a node: renames, moves, or sets its fields.
    Update { node: NodeRef, patch: NodePatch },
    /// Deletes a node; one holding others only `with_contents`, which
    /// deletes them too.
    Delete {
        node: NodeRef,
        #[serde(default)]
        with_contents: bool,
    },
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Node {
    name: String,
    #[serde(flatten)]
    kind: NodeKind<ExprField>,
    #[serde(default = "enabled")]
    enabled: bool,
    #[serde(default, skip_serializing_if = "Transform::is_identity")]
    transform: Transform<ExprField>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<NodeId>,
}

impl Entity for Node {
    const KIND: &'static str = "node";

    fn name(&self) -> &str {
        &self.name
    }
}

impl Node {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn kind(&self) -> &NodeKind<ExprField> {
        &self.kind
    }

    pub fn material(&self) -> Option<MaterialId> {
        self.kind.material()
    }

    /// An object's shape.
    pub fn shape(&self) -> Option<&Shape<ExprField>> {
        match &self.kind {
            NodeKind::Object { shape, .. } => Some(shape),
            _ => None,
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn transform(&self) -> &Transform<ExprField> {
        &self.transform
    }

    pub fn parent(&self) -> Option<NodeId> {
        self.parent
    }

    fn kind_info(&self, engine: &Engine) -> NodeKind<ExprInfo> {
        match &self.kind {
            NodeKind::Group => NodeKind::Group,
            NodeKind::Object { material, shape } => NodeKind::Object {
                material: *material,
                shape: field_infos(shape, engine),
            },
            NodeKind::Boolean {
                operation,
                material,
            } => NodeKind::Boolean {
                operation: *operation,
                material: *material,
            },
        }
    }

    fn delete_fields(&self, engine: &mut Engine) -> ChangeSet {
        let mut changes = delete_fields(&self.transform, engine);
        if let Some(shape) = self.shape() {
            changes.merge(delete_fields(shape, engine));
        }
        changes
    }
}

/// Checks a node's transform from a request: its axes and its fields.
pub(crate) fn check_input_transform(
    transform: &Transform<String>,
    dimension: Dimension,
) -> Result<(), ProjectError> {
    transform
        .check_axes(dimension, "transform")
        .map_err(ProjectError::DimensionMismatch)?;
    check_fields(transform)?;
    Ok(())
}

/// Checks a request's node kind: its shape's axes and fields.
fn check_input_kind(kind: &NodeKind<String>, dimension: Dimension) -> Result<(), ProjectError> {
    if let NodeKind::Object { shape, .. } = kind {
        shape.check_axes(dimension)?;
        check_fields(shape)?;
    }
    Ok(())
}

/// The project's geometry nodes. Material references are checked by the
/// project, which owns both collections.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Nodes {
    pub(crate) items: Collection<NodeId, Node>,
}

#[cfg(feature = "openapi")]
crate::data::collection::collection_schema!(Nodes, Node);

impl Nodes {
    pub fn get(&self, id: NodeId) -> Option<&Node> {
        self.items.get(id)
    }

    pub fn contains(&self, id: NodeId) -> bool {
        self.items.contains(id)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Every node, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (NodeId, &Node)> {
        self.items.iter()
    }

    pub fn ids(&self) -> Vec<NodeId> {
        self.items.ids()
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.get(id).and_then(Node::parent)
    }

    /// `id` and the nodes it is in, innermost first. Stops at a missing
    /// node or a cycle, which loading and edits rule out.
    pub fn ancestors(&self, id: Option<NodeId>) -> Vec<NodeId> {
        let mut chain = Vec::new();
        let mut next = id;
        while let Some(id) = next {
            if chain.contains(&id) || !self.contains(id) {
                break;
            }
            chain.push(id);
            next = self.parent(id);
        }
        chain
    }

    /// Whether `id` (none: the top) and every node it is in are enabled.
    pub fn enabled(&self, id: Option<NodeId>) -> bool {
        self.ancestors(id)
            .into_iter()
            .all(|id| self.get(id).is_some_and(Node::enabled))
    }

    /// The innermost boolean `id` is inside, itself excluded.
    pub fn boolean_around(&self, id: NodeId) -> Option<NodeId> {
        self.ancestors(self.parent(id)).into_iter().find(|&outer| {
            self.get(outer)
                .is_some_and(|node| matches!(node.kind, NodeKind::Boolean { .. }))
        })
    }

    /// The node's names from the top, joined by `/`.
    pub fn path(&self, id: NodeId) -> String {
        let mut names: Vec<&str> = self
            .ancestors(Some(id))
            .into_iter()
            .filter_map(|id| self.get(id).map(Node::name))
            .collect();
        names.reverse();
        names.join(&PATH_SEPARATOR.to_string())
    }

    /// The node `reference` names.
    pub fn resolve(&self, reference: &NodeRef) -> Result<NodeId, ProjectError> {
        match reference {
            NodeRef::Id(id) if self.contains(*id) => Ok(*id),
            NodeRef::Id(id) => Err(ProjectError::UnknownNode(NodeRef::Id(*id))),
            NodeRef::Path(path) => {
                let mut parent = None;
                for name in path.split(PATH_SEPARATOR).map(str::trim) {
                    parent = Some(
                        self.iter()
                            .find(|(_, node)| node.parent == parent && node.name == name)
                            .map(|(id, _)| id)
                            .ok_or_else(|| ProjectError::UnknownNode(reference.clone()))?,
                    );
                }
                parent.ok_or_else(|| ProjectError::UnknownNode(reference.clone()))
            }
        }
    }

    /// The parent a reference names, checked to hold nodes and, for node
    /// `id`, not to be inside it.
    pub(crate) fn check_parent(
        &self,
        id: Option<NodeId>,
        parent: Option<&NodeRef>,
    ) -> Result<Option<NodeId>, ProjectError> {
        let Some(parent) = parent else {
            return Ok(None);
        };
        let parent = self.resolve(parent)?;
        let node = self.get(parent).expect("resolved");
        if !node.kind.holds_nodes() {
            return Err(ProjectError::InvalidNode(format!(
                "'{}' is an object and holds no nodes; put them in a group or a boolean",
                self.path(parent)
            )));
        }
        if let Some(id) = id
            && self.ancestors(Some(parent)).contains(&id)
        {
            return Err(ProjectError::InvalidNode(format!(
                "'{}' cannot be put in itself or in a node inside it",
                self.path(id)
            )));
        }
        Ok(Some(parent))
    }

    /// Checks a name among the children of `parent`, `except` itself when
    /// renaming or moving, and returns it trimmed.
    pub(crate) fn check_name(
        &self,
        name: &str,
        parent: Option<NodeId>,
        except: Option<NodeId>,
    ) -> Result<String, ProjectError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(ProjectError::EmptyEntityName("node"));
        }
        if name.contains(PATH_SEPARATOR) {
            return Err(ProjectError::InvalidNode(format!(
                "node name '{name}' contains '{PATH_SEPARATOR}', which separates the names of a \
                 path"
            )));
        }
        let taken = self
            .iter()
            .any(|(id, node)| Some(id) != except && node.parent == parent && node.name == name);
        if taken {
            return Err(ProjectError::InvalidNode(match parent {
                Some(parent) => format!(
                    "'{}' already holds a node named '{name}'",
                    self.path(parent)
                ),
                None => format!("a node at the top is already named '{name}'"),
            }));
        }
        Ok(name.to_owned())
    }

    pub fn info(&self, id: NodeId, engine: &Engine, index: usize) -> Option<NodeInfo> {
        let node = self.get(id)?;
        Some(NodeInfo {
            id,
            path: self.path(id),
            name: node.name.clone(),
            kind: node.kind_info(engine),
            enabled: node.enabled,
            transform: field_infos(&node.transform, engine),
            parent: node.parent,
            index,
        })
    }

    /// The nodes inside `id`, by path.
    pub fn children(&self, id: NodeId) -> Vec<String> {
        self.iter()
            .filter(|(_, node)| node.parent == Some(id))
            .map(|(child, _)| format!("'{}'", self.path(child)))
            .collect()
    }

    /// The nodes filled with `material`, as `object 'path'`, in id order.
    pub fn using_material(&self, material: MaterialId) -> Vec<String> {
        self.iter()
            .filter(|(_, node)| node.material() == Some(material))
            .map(|(id, node)| format!("{} '{}'", node.kind.name(), self.path(id)))
            .collect()
    }

    /// Creates one node in `parent`, already resolved and checked.
    pub(crate) fn create(
        &mut self,
        input: NodeInput,
        parent: Option<NodeId>,
        dimension: Dimension,
        engine: &mut Engine,
    ) -> Result<(NodeId, ChangeSet), ProjectError> {
        let name = self.check_name(&input.name, parent, None)?;
        check_input_kind(&input.kind, dimension)?;
        check_input_transform(&input.transform, dimension)?;
        let (kind, mut changes) = match input.kind {
            NodeKind::Group => (NodeKind::Group, ChangeSet::default()),
            NodeKind::Object { material, shape } => {
                let (shape, changes) = create_fields(shape, engine)?;
                (NodeKind::Object { material, shape }, changes)
            }
            NodeKind::Boolean {
                operation,
                material,
            } => (
                NodeKind::Boolean {
                    operation,
                    material,
                },
                ChangeSet::default(),
            ),
        };
        let (transform, transform_changes) = create_fields(input.transform, engine)?;
        changes.merge(transform_changes);
        let id = self.items.push(Node {
            name,
            kind,
            enabled: input.enabled,
            transform,
            parent,
        });
        Ok((id, changes))
    }

    /// Applies a patch whose parent is resolved and checked, all of it or
    /// nothing.
    pub(crate) fn update(
        &mut self,
        id: NodeId,
        patch: NodePatch,
        parent: Option<Option<NodeId>>,
        dimension: Dimension,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        let node = self.get(id).ok_or(ProjectError::NodeNotFound(id))?;
        let kind = node.kind.name();
        let new_parent = parent.unwrap_or(node.parent);
        let name = match (&patch.name, parent) {
            (Some(name), _) => Some(self.check_name(name, new_parent, Some(id))?),
            (None, Some(_)) => Some(self.check_name(&node.name.clone(), new_parent, Some(id))?),
            (None, None) => None,
        };
        let refuse = |field: &str| {
            Err(ProjectError::InvalidNode(format!(
                "a {kind} has no {field}"
            )))
        };
        match &node.kind {
            NodeKind::Group if patch.material.is_some() => return refuse("material"),
            NodeKind::Group | NodeKind::Boolean { .. } if patch.shape.is_some() => {
                return refuse("shape");
            }
            NodeKind::Group | NodeKind::Object { .. } if patch.operation.is_some() => {
                return refuse("operation");
            }
            _ => {}
        }
        if let Some(shape) = &patch.shape {
            shape.check_axes(dimension)?;
            check_fields(shape)?;
        }
        if let Some(transform) = &patch.transform {
            check_input_transform(transform, dimension)?;
        }

        let node = self.items.get_mut(id).expect("checked");
        if let Some(name) = name {
            node.name = name;
        }
        if let Some(enabled) = patch.enabled {
            node.enabled = enabled;
        }
        if let Some(parent) = parent {
            node.parent = parent;
        }
        let mut changes = ChangeSet::default();
        match &mut node.kind {
            NodeKind::Group => {}
            NodeKind::Object { material, shape } => {
                if let Some(new) = patch.material {
                    *material = new;
                }
                if let Some(new) = patch.shape {
                    changes.merge(replace_fields(shape, new, engine)?);
                }
            }
            NodeKind::Boolean {
                operation,
                material,
            } => {
                if let Some(new) = patch.material {
                    *material = new;
                }
                if let Some(new) = patch.operation {
                    *operation = new;
                }
            }
        }
        if let Some(transform) = patch.transform {
            changes.merge(replace_fields(&mut node.transform, transform, engine)?);
        }
        Ok(changes)
    }

    /// Deletes a node; the project checks that nothing is in it.
    pub(crate) fn delete(
        &mut self,
        id: NodeId,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        let node = self
            .items
            .remove(id)
            .ok_or(ProjectError::NodeNotFound(id))?;
        Ok(node.delete_fields(engine))
    }

    /// Removes every node, their fields deleted; new ones still get new
    /// ids.
    pub(crate) fn clear(&mut self, engine: &mut Engine) -> ChangeSet {
        let mut changes = ChangeSet::default();
        for node in self.items.take_all() {
            changes.merge(node.delete_fields(engine));
        }
        changes
    }

    pub(crate) fn expression_ids(&self) -> impl Iterator<Item = ExpressionId> + '_ {
        self.iter().flat_map(|(_, node)| {
            let mut ids = field_ids(&node.transform);
            if let Some(shape) = node.shape() {
                ids.extend(field_ids(shape));
            }
            ids
        })
    }

    /// Every field with its spec.
    pub(crate) fn field_specs(&self) -> impl Iterator<Item = (ExprField, &'static FieldSpec)> + '_ {
        self.iter().flat_map(|(_, node)| {
            let mut specs = field_specs(&node.transform);
            if let Some(shape) = node.shape() {
                specs.extend(field_specs(shape));
            }
            specs
        })
    }

    /// Checks loaded nodes: names valid and unique among siblings, shapes
    /// and transforms in the axes of `dimension`, parents that exist, hold
    /// nodes and make no cycle. Material references are checked by the
    /// project.
    pub(crate) fn validate(&self, dimension: Dimension) -> Result<(), String> {
        for (id, node) in self.iter() {
            let path = format!("{} '{}'", node.kind.name(), self.path(id));
            let name = self
                .check_name(&node.name, node.parent, Some(id))
                .map_err(|error| error.to_string())?;
            if name != node.name {
                return Err(format!("node name '{}' is not trimmed", node.name));
            }
            if let Some(shape) = node.shape() {
                shape
                    .check_axes(dimension)
                    .map_err(|error| format!("{path}: {error}"))?;
            }
            node.transform
                .check_axes(dimension, "transform")
                .map_err(|error| format!("{path}: {error}"))?;
            if let Some(parent) = node.parent {
                let Some(outer) = self.get(parent) else {
                    return Err(format!("{path}: there is no node {parent}"));
                };
                if !outer.kind.holds_nodes() {
                    return Err(format!("{path}: its parent is an object"));
                }
                if self.ancestors(Some(parent)).contains(&id) {
                    return Err(format!("{path} is inside itself"));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::object::Shape;

    fn nodes() -> (Nodes, Engine) {
        let mut nodes = Nodes::default();
        let mut engine = Engine::default();
        let box_shape = || Shape::rectangle(("0", "0"), ("1", "1"));
        let (outer, _) = nodes
            .create(NodeInput::group("board"), None, Dimension::Two, &mut engine)
            .unwrap();
        let (top, _) = nodes
            .create(
                NodeInput::group("top"),
                Some(outer),
                Dimension::Two,
                &mut engine,
            )
            .unwrap();
        nodes
            .create(
                NodeInput::operand("feed", box_shape()),
                Some(top),
                Dimension::Two,
                &mut engine,
            )
            .unwrap();
        (nodes, engine)
    }

    #[test]
    fn paths_name_nodes_as_ids_do() {
        let (nodes, _) = nodes();
        let feed = nodes.resolve(&"board/top/feed".into()).unwrap();
        assert_eq!(nodes.path(feed), "board/top/feed");
        assert_eq!(nodes.resolve(&NodeRef::Id(feed)).unwrap(), feed);
        assert!(nodes.resolve(&"board/feed".into()).is_err());
        assert!(nodes.resolve(&NodeRef::Id(NodeId(9))).is_err());
    }

    #[test]
    fn names_are_unique_among_siblings_only() {
        let (mut nodes, mut engine) = nodes();
        let top = nodes.resolve(&"board/top".into()).unwrap();
        // Another "feed" at the top is fine; a second in "top" is not.
        assert!(
            nodes
                .create(NodeInput::group("feed"), None, Dimension::Two, &mut engine)
                .is_ok()
        );
        assert!(
            nodes
                .create(
                    NodeInput::group("feed"),
                    Some(top),
                    Dimension::Two,
                    &mut engine
                )
                .is_err()
        );
        assert!(
            nodes
                .create(NodeInput::group("a/b"), None, Dimension::Two, &mut engine)
                .is_err()
        );
    }

    #[test]
    fn objects_hold_no_nodes_and_nothing_goes_in_itself() {
        let (nodes, _) = nodes();
        let board = nodes.resolve(&"board".into()).unwrap();
        assert!(
            nodes
                .check_parent(None, Some(&"board/top/feed".into()))
                .is_err()
        );
        assert!(
            nodes
                .check_parent(Some(board), Some(&"board/top".into()))
                .is_err()
        );
        assert!(nodes.check_parent(None, Some(&"board/top".into())).is_ok());
    }
}

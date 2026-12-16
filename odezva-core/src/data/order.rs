//! The order of the geometry tree, as its list shows it: objects and groups
//! from first to last, the last in front. Only the order among siblings
//! counts; reading the tree depth first gives every object's place, so a
//! group's contents stay together. Where objects overlap the later wins.

use super::{group::GroupId, object::ObjectId};
use serde::{Deserialize, Serialize};

/// An object or a group.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Node {
    Object(ObjectId),
    Group(GroupId),
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Order {
    nodes: Vec<Node>,
}

impl Order {
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// The children of `parent` with their places in the whole list.
    fn siblings(
        &self,
        parent: Option<GroupId>,
        parent_of: &impl Fn(Node) -> Option<GroupId>,
    ) -> Vec<(usize, Node)> {
        self.nodes
            .iter()
            .copied()
            .enumerate()
            .filter(|&(_, node)| parent_of(node) == parent)
            .collect()
    }

    /// Where `node` is among its siblings, from 0.
    pub fn index(&self, node: Node, parent_of: impl Fn(Node) -> Option<GroupId>) -> usize {
        self.siblings(parent_of(node), &parent_of)
            .iter()
            .position(|&(_, sibling)| sibling == node)
            .unwrap_or(0)
    }

    pub fn remove(&mut self, node: Node) {
        self.nodes.retain(|&other| other != node);
    }

    /// Puts `node` among the children of `parent` at `index`; none or past
    /// the end puts it last. `parent_of` gives every node's parent, `node`'s
    /// new one included.
    pub fn insert(
        &mut self,
        node: Node,
        parent: Option<GroupId>,
        index: Option<usize>,
        parent_of: impl Fn(Node) -> Option<GroupId>,
    ) {
        self.remove(node);
        let siblings = self.siblings(parent, &parent_of);
        let at = match (index, siblings.last()) {
            (Some(index), _) if index < siblings.len() => siblings[index].0,
            (_, Some(&(last, _))) => last + 1,
            (_, None) => self.nodes.len(),
        };
        self.nodes.insert(at, node);
    }

    /// Keeps each node of `present` once, in its place, and adds those
    /// missing at the end, in the order given.
    pub fn normalize(&mut self, present: impl IntoIterator<Item = Node>) {
        let present: Vec<_> = present.into_iter().collect();
        let mut kept = Vec::with_capacity(present.len());
        for node in self.nodes.drain(..) {
            if present.contains(&node) && !kept.contains(&node) {
                kept.push(node);
            }
        }
        for node in present {
            if !kept.contains(&node) {
                kept.push(node);
            }
        }
        self.nodes = kept;
    }

    /// Every object, the tree read depth first: the first at the back, the
    /// last in front.
    pub fn objects(&self, parent_of: impl Fn(Node) -> Option<GroupId>) -> Vec<ObjectId> {
        let mut result = Vec::new();
        self.visit(None, &parent_of, &mut result, 0);
        result
    }

    fn visit(
        &self,
        parent: Option<GroupId>,
        parent_of: &impl Fn(Node) -> Option<GroupId>,
        result: &mut Vec<ObjectId>,
        depth: usize,
    ) {
        // Groups cannot nest in themselves; the bound only stops a bad file.
        if depth > self.nodes.len() {
            return;
        }
        for (_, node) in self.siblings(parent, parent_of) {
            match node {
                Node::Object(id) => result.push(id),
                Node::Group(id) => self.visit(Some(id), parent_of, result, depth + 1),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(nodes: &[(Node, Option<usize>)]) -> (Order, impl Fn(Node) -> Option<GroupId> + use<>) {
        let order = Order {
            nodes: nodes.iter().map(|(node, _)| *node).collect(),
        };
        let parents: Vec<_> = nodes
            .iter()
            .map(|&(node, parent)| (node, parent.map(GroupId)))
            .collect();
        let parent_of = move |node| {
            parents
                .iter()
                .find(|(other, _)| *other == node)
                .and_then(|(_, parent)| *parent)
        };
        (order, parent_of)
    }

    fn object(id: usize) -> Node {
        Node::Object(ObjectId(id))
    }

    fn group(id: usize) -> Node {
        Node::Group(GroupId(id))
    }

    #[test]
    fn the_tree_reads_depth_first_and_keeps_groups_together() {
        // The group's contents come in its place, though listed elsewhere.
        let (order, parent_of) = ids(&[
            (object(0), None),
            (object(1), Some(0)),
            (group(0), None),
            (object(2), None),
            (object(3), Some(0)),
        ]);
        let objects: Vec<usize> = order
            .objects(&parent_of)
            .into_iter()
            .map(|id| id.0)
            .collect();
        assert_eq!(objects, [0, 1, 3, 2]);
        assert_eq!(order.index(object(3), &parent_of), 1);
        assert_eq!(order.index(object(2), &parent_of), 2);
    }

    #[test]
    fn inserting_goes_before_the_sibling_at_the_index_or_last() {
        let (mut order, parent_of) =
            ids(&[(object(0), None), (object(1), None), (object(2), None)]);
        order.insert(object(2), None, Some(0), &parent_of);
        assert_eq!(order.nodes, [object(2), object(0), object(1)]);
        order.insert(object(2), None, None, &parent_of);
        assert_eq!(order.nodes, [object(0), object(1), object(2)]);
        order.insert(object(0), None, Some(9), &parent_of);
        assert_eq!(order.nodes, [object(1), object(2), object(0)]);
    }

    #[test]
    fn normalizing_drops_strays_and_adds_the_missing() {
        let mut order = Order {
            nodes: vec![object(5), object(1), object(1), group(0)],
        };
        order.normalize([object(0), object(1), group(0)]);
        assert_eq!(order.nodes, [object(1), group(0), object(0)]);
    }
}

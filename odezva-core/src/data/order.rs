//! The order of the geometry tree, as its list shows it: nodes from first
//! to last, the last in front. Only the order among siblings counts;
//! reading the tree depth first gives every node's place, so a group's
//! contents stay together. Where objects overlap the later wins.

use super::node::NodeId;
use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Order {
    nodes: Vec<NodeId>,
}

impl Order {
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// The children of `parent` with their places in the whole list.
    fn siblings(
        &self,
        parent: Option<NodeId>,
        parent_of: &impl Fn(NodeId) -> Option<NodeId>,
    ) -> Vec<(usize, NodeId)> {
        self.nodes
            .iter()
            .copied()
            .enumerate()
            .filter(|&(_, node)| parent_of(node) == parent)
            .collect()
    }

    /// The children of `parent` (none: the top), first to last.
    pub fn children(
        &self,
        parent: Option<NodeId>,
        parent_of: impl Fn(NodeId) -> Option<NodeId>,
    ) -> Vec<NodeId> {
        self.siblings(parent, &parent_of)
            .into_iter()
            .map(|(_, node)| node)
            .collect()
    }

    /// Where `node` is among its siblings, from 0.
    pub fn index(&self, node: NodeId, parent_of: impl Fn(NodeId) -> Option<NodeId>) -> usize {
        self.siblings(parent_of(node), &parent_of)
            .iter()
            .position(|&(_, sibling)| sibling == node)
            .unwrap_or(0)
    }

    pub fn remove(&mut self, node: NodeId) {
        self.nodes.retain(|&other| other != node);
    }

    /// Puts `node` among the children of `parent` at `index`; none or past
    /// the end puts it last. `parent_of` gives every node's parent, `node`'s
    /// new one included.
    pub fn insert(
        &mut self,
        node: NodeId,
        parent: Option<NodeId>,
        index: Option<usize>,
        parent_of: impl Fn(NodeId) -> Option<NodeId>,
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
    pub fn normalize(&mut self, present: impl IntoIterator<Item = NodeId>) {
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

    /// Every node, the tree read depth first: the first at the back, the
    /// last in front.
    pub fn depth_first(&self, parent_of: impl Fn(NodeId) -> Option<NodeId>) -> Vec<NodeId> {
        let mut result = Vec::new();
        self.visit(None, &parent_of, &mut result, 0);
        result
    }

    fn visit(
        &self,
        parent: Option<NodeId>,
        parent_of: &impl Fn(NodeId) -> Option<NodeId>,
        result: &mut Vec<NodeId>,
        depth: usize,
    ) {
        // Nodes cannot nest in themselves; the bound only stops a bad file.
        if depth > self.nodes.len() {
            return;
        }
        for (_, node) in self.siblings(parent, parent_of) {
            result.push(node);
            self.visit(Some(node), parent_of, result, depth + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(nodes: &[(usize, Option<usize>)]) -> (Order, impl Fn(NodeId) -> Option<NodeId> + use<>) {
        let order = Order {
            nodes: nodes.iter().map(|&(node, _)| NodeId(node)).collect(),
        };
        let parents: Vec<_> = nodes
            .iter()
            .map(|&(node, parent)| (NodeId(node), parent.map(NodeId)))
            .collect();
        let parent_of = move |node| {
            parents
                .iter()
                .find(|(other, _)| *other == node)
                .and_then(|(_, parent)| *parent)
        };
        (order, parent_of)
    }

    fn list(nodes: &[NodeId]) -> Vec<usize> {
        nodes.iter().map(|id| id.0).collect()
    }

    #[test]
    fn the_tree_reads_depth_first_and_keeps_groups_together() {
        // Node 9's contents come in its place, though listed elsewhere.
        let (order, parent_of) =
            ids(&[(0, None), (1, Some(9)), (9, None), (2, None), (3, Some(9))]);
        assert_eq!(list(&order.depth_first(&parent_of)), [0, 9, 1, 3, 2]);
        assert_eq!(list(&order.children(Some(NodeId(9)), &parent_of)), [1, 3]);
        assert_eq!(order.index(NodeId(3), &parent_of), 1);
        assert_eq!(order.index(NodeId(2), &parent_of), 2);
    }

    #[test]
    fn inserting_goes_before_the_sibling_at_the_index_or_last() {
        let (mut order, parent_of) = ids(&[(0, None), (1, None), (2, None)]);
        order.insert(NodeId(2), None, Some(0), &parent_of);
        assert_eq!(list(&order.nodes), [2, 0, 1]);
        order.insert(NodeId(2), None, None, &parent_of);
        assert_eq!(list(&order.nodes), [0, 1, 2]);
        order.insert(NodeId(0), None, Some(9), &parent_of);
        assert_eq!(list(&order.nodes), [1, 2, 0]);
    }

    #[test]
    fn normalizing_drops_strays_and_adds_the_missing() {
        let mut order = Order {
            nodes: [5, 1, 1, 7].map(NodeId).to_vec(),
        };
        order.normalize([0, 1, 7].map(NodeId));
        assert_eq!(list(&order.nodes), [1, 7, 0]);
    }
}

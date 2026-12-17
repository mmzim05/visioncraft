//! Copying nodes: the clipboard and duplicate of the node editor.

use super::*;

impl Project {
    /// Copies of the nodes of the open graph that have these ids, for the clipboard. Folders are
    /// left out: their inside holds nodes with ids of their own.
    #[must_use]
    pub fn copy_nodes(&self, ids: &[NodeId]) -> Vec<Node> {
        ids.iter()
            .filter_map(|id| self.graph().nodes.get(id))
            .filter(|node| !matches!(node.kind, NodeKind::Folder(_)))
            .cloned()
            .collect()
    }

    /// Adds copies of `nodes` to the open graph, each with a new id, and tells which new id
    /// stands for which old one. A wire between two copied nodes joins the copies. A wire from a
    /// node that is still in the open graph stays. Any other wire is cut, and so is a tag the
    /// original writes to: two nodes writing one tag would fight over it.
    pub fn paste_nodes(&mut self, nodes: &[Node]) -> Vec<(NodeId, NodeId)> {
        let ids: Vec<(NodeId, NodeId)> =
            nodes.iter().map(|node| (node.id, NodeId::new())).collect();
        let mut copies = Vec::new();
        for node in nodes {
            let mut copy = node.clone();
            copy.id = ids
                .iter()
                .find(|(old, _)| *old == node.id)
                .map_or(node.id, |(_, new)| *new);
            copy.writes.clear();
            let present = |id: NodeId| {
                ids.iter()
                    .find(|(old, _)| *old == id)
                    .map(|(_, new)| *new)
                    .or_else(|| self.graph().nodes.contains_key(&id).then_some(id))
            };
            remap(&mut copy, &present);
            copies.push(copy);
        }
        let graph = self.graph_mut();
        for copy in copies {
            graph.add(copy);
        }
        ids
    }

    /// Switches nodes on, or off when every one of them is on. A node whose enable setting is a
    /// wire or a tag is left as it is.
    pub fn toggle_enabled(&mut self, ids: &[NodeId]) {
        let graph = self.graph_mut();
        let all_on = ids.iter().all(|id| {
            graph
                .nodes
                .get(id)
                .is_none_or(|node| !matches!(node.enabled, Binding::Literal(false)))
        });
        for id in ids {
            if let Some(node) = graph.nodes.get_mut(id)
                && matches!(node.enabled, Binding::Literal(_))
            {
                node.enabled = Binding::Literal(!all_on);
            }
        }
    }
}

/// Points the wires of a copy at the nodes `present` names, and cuts the others.
fn remap(node: &mut Node, present: &dyn Fn(NodeId) -> Option<NodeId>) {
    fn fix<L>(binding: &mut Binding<L>, present: &dyn Fn(NodeId) -> Option<NodeId>) -> bool {
        if let Binding::Wire { node, .. } = binding {
            match present(*node) {
                Some(found) => *node = found,
                None => return false,
            }
        }
        true
    }
    if !fix(&mut node.enabled, present) {
        node.enabled = Binding::Literal(true);
    }
    node_inputs_mut(node).retain(|_, binding| fix(binding, present));
    if let NodeKind::Tool(tool) = &mut node.kind {
        tool.params.retain(|_, binding| fix(binding, present));
    }
}

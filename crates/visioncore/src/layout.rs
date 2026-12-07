use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::graph::{Graph, Job};
use crate::id::NodeId;
use crate::job::JobError;

/// The version of the node editor sidecar format.
pub const LAYOUT_SCHEMA_VERSION: u32 = 1;

/// Where the node editor draws a node.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodePosition {
    /// Horizontal position.
    pub x: f32,
    /// Vertical position.
    pub y: f32,
}

/// The node editor's view of a job: node positions.
///
/// It is saved next to the job in its own file, never inside it, so the job stays the
/// same whichever editor is used. A node without a position gets one when it is drawn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeLayout {
    /// Version of the file format.
    pub schema_version: u32,
    /// Positions by node id. Node ids are unique across the whole job, so one map
    /// holds the nodes of every folder and function block.
    pub nodes: BTreeMap<NodeId, NodePosition>,
}

impl Default for NodeLayout {
    fn default() -> Self {
        Self {
            schema_version: LAYOUT_SCHEMA_VERSION,
            nodes: BTreeMap::new(),
        }
    }
}

fn collect_ids(graph: &Graph, ids: &mut Vec<NodeId>) {
    for (id, node) in &graph.nodes {
        ids.push(*id);
        if let crate::graph::NodeKind::Folder(folder) = &node.kind {
            collect_ids(&folder.body.graph, ids);
        }
    }
}

impl NodeLayout {
    /// Drops the positions of nodes that are no longer in the job.
    pub fn prune(&mut self, job: &Job) {
        let mut ids = Vec::new();
        collect_ids(&job.graph, &mut ids);
        for block in job.blocks.values() {
            collect_ids(&block.body.graph, &mut ids);
        }
        self.nodes.retain(|id, _| ids.contains(id));
    }

    /// Writes the layout as deterministic JSON.
    pub fn to_json(&self) -> Result<String, JobError> {
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        Ok(text)
    }

    /// Reads a layout from JSON.
    pub fn from_json(text: &str) -> Result<Self, JobError> {
        Ok(serde_json::from_str(text)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{Node, NodeKind, ToolNode};

    #[test]
    fn layout_round_trips_and_prunes_removed_nodes() -> Result<(), JobError> {
        let mut job = Job::new("layout");
        let kept = job
            .graph
            .add(Node::new("kept", NodeKind::Tool(ToolNode::default())));
        let mut layout = NodeLayout::default();
        layout.nodes.insert(kept, NodePosition { x: 10.0, y: 20.0 });
        layout
            .nodes
            .insert(NodeId::new(), NodePosition { x: 1.0, y: 2.0 });
        layout.prune(&job);
        assert_eq!(layout.nodes.len(), 1);
        let text = layout.to_json()?;
        assert_eq!(NodeLayout::from_json(&text)?, layout);
        assert!(
            !job.to_json()?.contains("10.0"),
            "positions must not be in the job"
        );
        Ok(())
    }
}

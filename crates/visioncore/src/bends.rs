//! The bends the node editor gives wires: points a wire is drawn through, so the user can arrange
//! wires.
//!
//! Like the node editor's layout, they are saved next to the job in a file of their own, never
//! inside it: the job is the same whether a wire is bent or not.

use serde::{Deserialize, Serialize};

use crate::graph::{Graph, Job, NodeKind};
use crate::id::NodeId;
use crate::job::JobError;
use crate::layout::NodePosition;

/// The version of the wire bends sidecar format.
pub const BENDS_SCHEMA_VERSION: u32 = 1;

/// The node editor's stand-in for the input pins of an open folder: wires from it start at a pin of
/// the folder.
pub const PINS_IN: NodeId = NodeId::from_u128(1);
/// The node editor's stand-in for the output pins of an open folder: wires to it end at a pin.
pub const PINS_OUT: NodeId = NodeId::from_u128(2);

/// A wire in the job's terms: from an output of one node to an input of another.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct WireKey {
    /// The node the wire starts at.
    pub from: NodeId,
    /// The output of that node.
    pub output: String,
    /// The node the wire ends at.
    pub to: NodeId,
    /// The input of that node.
    pub input: String,
}

/// The points one wire is drawn through, from its start towards its end.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Bent {
    wire: WireKey,
    points: Vec<NodePosition>,
}

/// The bent wires of a job.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WireBends {
    /// Version of the file format.
    pub schema_version: u32,
    wires: Vec<Bent>,
}

impl Default for WireBends {
    fn default() -> Self {
        Self {
            schema_version: BENDS_SCHEMA_VERSION,
            wires: Vec::new(),
        }
    }
}

fn collect_ids(graph: &Graph, ids: &mut Vec<NodeId>) {
    for (id, node) in &graph.nodes {
        ids.push(*id);
        if let NodeKind::Folder(folder) = &node.kind {
            collect_ids(&folder.body.graph, ids);
        }
    }
}

impl WireBends {
    /// The points the wire is drawn through, from its start towards its end.
    #[must_use]
    pub fn get(&self, wire: &WireKey) -> &[NodePosition] {
        self.wires
            .iter()
            .find(|bent| bent.wire == *wire)
            .map_or(&[], |bent| bent.points.as_slice())
    }

    /// Draws the wire through `points`. No points make it plain again.
    pub fn set(&mut self, wire: WireKey, points: Vec<NodePosition>) {
        self.wires.retain(|bent| bent.wire != wire);
        if !points.is_empty() {
            self.wires.push(Bent { wire, points });
            self.wires.sort_by(|a, b| a.wire.cmp(&b.wire));
        }
    }

    /// Every bent wire with its points.
    pub fn all(&self) -> impl Iterator<Item = (&WireKey, &[NodePosition])> {
        self.wires
            .iter()
            .map(|bent| (&bent.wire, bent.points.as_slice()))
    }

    /// Whether no wire is bent.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.wires.is_empty()
    }

    /// Drops the bends of wires whose nodes are no longer in the job.
    pub fn prune(&mut self, job: &Job) {
        let mut ids = vec![PINS_IN, PINS_OUT];
        collect_ids(&job.graph, &mut ids);
        for block in job.blocks.values() {
            collect_ids(&block.body.graph, &mut ids);
        }
        self.wires
            .retain(|bent| ids.contains(&bent.wire.from) && ids.contains(&bent.wire.to));
    }

    /// Writes the bends as deterministic JSON.
    ///
    /// # Errors
    ///
    /// The bends cannot be turned into JSON.
    pub fn to_json(&self) -> Result<String, JobError> {
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        Ok(text)
    }

    /// Reads bends from JSON.
    ///
    /// # Errors
    ///
    /// The text is not a list of bends.
    pub fn from_json(text: &str) -> Result<Self, JobError> {
        Ok(serde_json::from_str(text)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{Node, NodeKind, ToolNode};

    fn key(from: NodeId, to: NodeId) -> WireKey {
        WireKey {
            from,
            output: "image".to_owned(),
            to,
            input: "image".to_owned(),
        }
    }

    fn point(x: f32, y: f32) -> NodePosition {
        NodePosition { x, y }
    }

    #[test]
    fn bends_are_set_read_and_taken_away() {
        let (a, b) = (NodeId::new(), NodeId::new());
        let mut bends = WireBends::default();
        assert!(bends.get(&key(a, b)).is_empty());
        bends.set(key(a, b), vec![point(1.0, 2.0), point(3.0, 4.0)]);
        assert_eq!(bends.get(&key(a, b)), [point(1.0, 2.0), point(3.0, 4.0)]);
        bends.set(key(a, b), Vec::new());
        assert!(bends.is_empty());
    }

    #[test]
    fn bends_survive_json_and_are_pruned_with_their_nodes() -> Result<(), JobError> {
        let mut job = Job::new("bent");
        let first = Node::new("first", NodeKind::Tool(ToolNode::default()));
        let second = Node::new("second", NodeKind::Tool(ToolNode::default()));
        let (a, b) = (first.id, second.id);
        job.graph.add(first);
        job.graph.add(second);
        let mut bends = WireBends::default();
        bends.set(key(a, b), vec![point(5.0, 6.0)]);
        // A wire from a pin of a folder keeps its bends, one from a deleted node loses them.
        bends.set(key(PINS_IN, b), vec![point(7.0, 8.0)]);
        bends.set(key(NodeId::new(), b), vec![point(9.0, 9.0)]);
        bends.prune(&job);
        assert_eq!(bends.all().count(), 2);
        let again = WireBends::from_json(&bends.to_json()?)?;
        assert_eq!(again, bends);
        assert_eq!(again.get(&key(a, b)), [point(5.0, 6.0)]);
        Ok(())
    }
}

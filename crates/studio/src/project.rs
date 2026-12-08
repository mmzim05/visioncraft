//! The program being edited: the job, the tools it can use, and the editing operations. The node
//! editor is a view of this. The job stays the single source of truth.

use eframe::egui::Pos2;
use tool_api::{Descriptor, PortType, Registry};
use visioncore::{Binding, Job, Node, NodeId, NodeKind, ToolNode};

/// Why an editing operation was refused.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    /// The node or tool is not known.
    #[error("{0} does not exist")]
    Unknown(String),
    /// The two ports carry different types.
    #[error("cannot connect {from} to {to}")]
    TypeMismatch {
        /// The output's type.
        from: String,
        /// The input's type.
        to: String,
    },
}

/// A job with the tools to edit it.
pub struct Project {
    /// The program.
    pub job: Job,
    /// Every tool the editor offers.
    pub tools: Registry,
}

impl Project {
    /// An empty program with every built-in tool available.
    #[must_use]
    pub fn new() -> Self {
        let mut tools = Registry::new();
        // The built-in tools are known to register: a failure here is a bug in the build.
        let _ = visiontools::register_all(&mut tools);
        Self {
            job: Job::new("Untitled"),
            tools,
        }
    }

    /// The descriptor of a node's tool.
    #[must_use]
    pub fn descriptor_of(&self, node: &Node) -> Option<&Descriptor> {
        match &node.kind {
            NodeKind::Tool(tool) => self
                .tools
                .get(&tool.tool, tool.version)
                .ok()
                .map(|found| found.descriptor()),
            _ => None,
        }
    }

    /// Adds a node for the latest version of a tool.
    ///
    /// # Errors
    ///
    /// [`EditError::Unknown`] when there is no such tool.
    pub fn add_tool(&mut self, tool_id: &str) -> Result<NodeId, EditError> {
        let found = self
            .tools
            .latest(tool_id)
            .map_err(|_| EditError::Unknown(tool_id.to_owned()))?;
        let descriptor = found.descriptor();
        let node = Node::new(
            &descriptor.name,
            NodeKind::Tool(ToolNode {
                tool: tool_id.to_owned(),
                version: descriptor.version,
                ..ToolNode::default()
            }),
        );
        Ok(self.job.graph.add(node))
    }

    /// The type of an output of a node.
    fn output_type(&self, node: NodeId, output: &str) -> Result<PortType, EditError> {
        let node = self
            .job
            .graph
            .nodes
            .get(&node)
            .ok_or_else(|| EditError::Unknown("the source node".to_owned()))?;
        self.descriptor_of(node)
            .and_then(|descriptor| descriptor.outputs.iter().find(|port| port.name == output))
            .map(|port| port.port_type.clone())
            .ok_or_else(|| EditError::Unknown(format!("the output '{output}'")))
    }

    /// Wires an output of one node to an input of another. An input has one source: a new wire
    /// replaces the old one.
    ///
    /// # Errors
    ///
    /// The nodes or ports do not exist, or the types differ.
    pub fn connect(
        &mut self,
        from: NodeId,
        output: &str,
        to: NodeId,
        input: &str,
    ) -> Result<(), EditError> {
        let from_type = self.output_type(from, output)?;
        let target = self
            .job
            .graph
            .nodes
            .get(&to)
            .ok_or_else(|| EditError::Unknown("the target node".to_owned()))?;
        let to_type = self
            .descriptor_of(target)
            .and_then(|descriptor| descriptor.inputs.iter().find(|port| port.name == input))
            .map(|port| port.port_type.clone())
            .ok_or_else(|| EditError::Unknown(format!("the input '{input}'")))?;
        if from_type != to_type {
            return Err(EditError::TypeMismatch {
                from: from_type.to_string(),
                to: to_type.to_string(),
            });
        }
        if let Some(Node {
            kind: NodeKind::Tool(tool),
            ..
        }) = self.job.graph.nodes.get_mut(&to)
        {
            tool.inputs.insert(
                input.to_owned(),
                Binding::Wire {
                    node: from,
                    output: output.to_owned(),
                },
            );
        }
        Ok(())
    }

    /// Removes the wire into an input.
    pub fn disconnect(&mut self, to: NodeId, input: &str) {
        if let Some(Node {
            kind: NodeKind::Tool(tool),
            ..
        }) = self.job.graph.nodes.get_mut(&to)
        {
            tool.inputs.remove(input);
        }
    }

    /// Removes a node and every wire that leaves it.
    pub fn remove_node(&mut self, id: NodeId) {
        self.job.graph.nodes.remove(&id);
        for node in self.job.graph.nodes.values_mut() {
            if let NodeKind::Tool(tool) = &mut node.kind {
                tool.inputs.retain(
                    |_, binding| !matches!(binding, Binding::Wire { node, .. } if *node == id),
                );
            }
        }
    }

    /// Sets a parameter of a tool node to a fixed value.
    pub fn set_param(&mut self, node: NodeId, name: &str, value: tool_api::ParamValue) {
        if let Some(Node {
            kind: NodeKind::Tool(tool),
            ..
        }) = self.job.graph.nodes.get_mut(&node)
        {
            tool.params.insert(name.to_owned(), Binding::Literal(value));
        }
    }

    /// A small example program: grab, threshold, count blobs. For the first start of the studio and
    /// for tests.
    #[must_use]
    pub fn example() -> (Self, Vec<(NodeId, Pos2)>) {
        let mut project = Self::new();
        project.job.name = "Count blobs".to_owned();
        let mut placed = Vec::new();
        let mut previous: Option<NodeId> = None;
        for (index, tool) in ["vision.acquire", "vision.threshold", "vision.blob"]
            .into_iter()
            .enumerate()
        {
            if let Ok(id) = project.add_tool(tool) {
                if tool == "vision.acquire" {
                    project.set_param(id, "device", tool_api::ParamValue::Text("cam".to_owned()));
                }
                if let Some(before) = previous {
                    let _ = project.connect(before, "image", id, "image");
                }
                previous = Some(id);
                placed.push((id, Pos2::new(20.0 + 150.0 * index as f32, 60.0)));
            }
        }
        (project, placed)
    }
}

impl Default for Project {
    fn default() -> Self {
        Self::new()
    }
}

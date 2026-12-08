//! The program being edited: the job, the tools it can use, and the editing operations. The node
//! editor is a view of this. The job stays the single source of truth.

use eframe::egui::Pos2;
use tool_api::{Descriptor, IntKind, PortType, Registry};
use visioncore::{
    Binding, DataType, FolderNode, Graph, Job, Node, NodeId, NodeKind, Pin, Subgraph, Tag, TagId,
    ToolNode,
};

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
    /// The tag's type is not the type of the output.
    #[error("the tag is {tag} but the output is {output}")]
    TagType {
        /// The tag's type.
        tag: String,
        /// The output's type.
        output: String,
    },
}

/// The named, typed pins of a node as the editor draws them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ports {
    /// Inputs by name.
    pub inputs: Vec<(String, PortType)>,
    /// Outputs by name.
    pub outputs: Vec<(String, PortType)>,
}

/// A job with the tools to edit it.
pub struct Project {
    /// The program.
    pub job: Job,
    /// Every tool the editor offers.
    pub tools: Registry,
    /// The folders being edited, outermost first. Empty: the top level of the program.
    scope: Vec<NodeId>,
    /// Where an edit lands if the open folder is gone, which the scope checks make impossible.
    spare: Graph,
}

/// The graph inside the folders of `scope`, or `None` when one of them is not there (any more).
fn graph_in<'a>(top: &'a Graph, scope: &[NodeId]) -> Option<&'a Graph> {
    let mut graph = top;
    for id in scope {
        match &graph.nodes.get(id)?.kind {
            NodeKind::Folder(folder) => graph = &folder.body.graph,
            _ => return None,
        }
    }
    Some(graph)
}

/// The same, to change.
fn graph_in_mut<'a>(top: &'a mut Graph, scope: &[NodeId]) -> Option<&'a mut Graph> {
    let mut graph = top;
    for id in scope {
        match &mut graph.nodes.get_mut(id)?.kind {
            NodeKind::Folder(folder) => graph = &mut folder.body.graph,
            _ => return None,
        }
    }
    Some(graph)
}

/// Calls `change` on every node of the graph and of the folders inside it.
fn each_node_mut(graph: &mut Graph, change: &mut impl FnMut(&mut Node)) {
    for node in graph.nodes.values_mut() {
        change(node);
        if let NodeKind::Folder(folder) = &mut node.kind {
            each_node_mut(&mut folder.body.graph, change);
        }
    }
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
            scope: Vec::new(),
            spare: Graph::new(),
        }
    }

    /// The folders being edited, outermost first. Empty at the top level. A folder that is no
    /// longer in the program (after an undo or opening another program) ends the list there.
    #[must_use]
    pub fn scope(&self) -> &[NodeId] {
        let mut valid = 0;
        for end in 1..=self.scope.len() {
            if graph_in(&self.job.graph, &self.scope[..end]).is_none() {
                break;
            }
            valid = end;
        }
        &self.scope[..valid]
    }

    /// The names of the open folders, outermost first.
    #[must_use]
    pub fn scope_names(&self) -> Vec<String> {
        let mut graph = &self.job.graph;
        let mut names = Vec::new();
        for id in self.scope() {
            let Some(node) = graph.nodes.get(id) else {
                break;
            };
            names.push(node.name.clone());
            if let NodeKind::Folder(folder) = &node.kind {
                graph = &folder.body.graph;
            }
        }
        names
    }

    /// The graph being edited: the top level, or the inside of the open folder.
    #[must_use]
    pub fn graph(&self) -> &Graph {
        graph_in(&self.job.graph, self.scope()).unwrap_or(&self.job.graph)
    }

    /// The graph being edited, to change.
    pub fn graph_mut(&mut self) -> &mut Graph {
        let valid = self.scope().len();
        self.scope.truncate(valid);
        // The scope was just made valid, so the graph is there. Were it not, edits would land in a
        // spare graph and be lost, which is better than a panic.
        match graph_in_mut(&mut self.job.graph, &self.scope) {
            Some(graph) => graph,
            None => &mut self.spare,
        }
    }

    /// The pins of the open folder, or `None` at the top level.
    #[must_use]
    pub fn scope_pins(&self) -> Option<&Subgraph> {
        let (last, parents) = self.scope().split_last()?;
        let parent = graph_in(&self.job.graph, parents)?;
        match &parent.nodes.get(last)?.kind {
            NodeKind::Folder(folder) => Some(&folder.body),
            _ => None,
        }
    }

    /// Opens a folder of the graph being edited.
    ///
    /// # Errors
    ///
    /// [`EditError::Unknown`] when the node is not a folder here.
    pub fn enter(&mut self, folder: NodeId) -> Result<(), EditError> {
        let here = self.scope().to_vec();
        let is_folder = self
            .graph()
            .nodes
            .get(&folder)
            .is_some_and(|node| matches!(node.kind, NodeKind::Folder(_)));
        if !is_folder {
            return Err(EditError::Unknown("the folder".to_owned()));
        }
        self.scope = here;
        self.scope.push(folder);
        Ok(())
    }

    /// Goes back to the top level, or out of the innermost folders until `depth` are open.
    pub fn leave_to(&mut self, depth: usize) {
        let valid = self.scope().len().min(depth);
        self.scope.truncate(valid);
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

    /// The inputs and outputs of a node: a tool's ports, or a folder's pins.
    #[must_use]
    pub fn ports_of(&self, node: &Node) -> Option<Ports> {
        match &node.kind {
            NodeKind::Tool(_) => {
                let descriptor = self.descriptor_of(node)?;
                Some(Ports {
                    inputs: descriptor
                        .inputs
                        .iter()
                        .map(|port| (port.name.clone(), port.port_type.clone()))
                        .collect(),
                    outputs: descriptor
                        .outputs
                        .iter()
                        .map(|port| (port.name.clone(), port.port_type.clone()))
                        .collect(),
                })
            }
            NodeKind::Folder(folder) => Some(Ports {
                inputs: folder
                    .body
                    .inputs
                    .iter()
                    .map(|pin| (pin.name.clone(), pin.port_type.clone()))
                    .collect(),
                outputs: folder
                    .body
                    .outputs
                    .iter()
                    .map(|pin| (pin.name.clone(), pin.port_type.clone()))
                    .collect(),
            }),
            NodeKind::Block(_) => None,
        }
    }

    /// Adds an empty folder to the graph being edited.
    pub fn add_folder(&mut self, name: &str) -> NodeId {
        let node = Node::new(
            name,
            NodeKind::Folder(FolderNode {
                inputs: std::collections::BTreeMap::new(),
                body: Subgraph::default(),
            }),
        );
        self.graph_mut().add(node)
    }

    /// Adds a pin to a folder of the graph being edited: an input when `input` is true.
    ///
    /// # Errors
    ///
    /// [`EditError::Unknown`] when the node is not a folder here, or the pin name is empty or
    /// already used on that side.
    pub fn add_pin(
        &mut self,
        folder: NodeId,
        input: bool,
        name: &str,
        port_type: PortType,
    ) -> Result<(), EditError> {
        let name = name.trim();
        let body = self.folder_body_mut(folder)?;
        let pins = if input {
            &mut body.inputs
        } else {
            &mut body.outputs
        };
        if name.is_empty() || pins.iter().any(|pin| pin.name == name) {
            return Err(EditError::Unknown(format!("a free pin name '{name}'")));
        }
        pins.push(Pin {
            name: name.to_owned(),
            port_type,
        });
        Ok(())
    }

    /// Removes a pin of a folder, and every wire that used it, outside and inside.
    ///
    /// # Errors
    ///
    /// [`EditError::Unknown`] when the node is not a folder here.
    pub fn remove_pin(&mut self, folder: NodeId, input: bool, name: &str) -> Result<(), EditError> {
        let id = folder;
        let body = self.folder_body_mut(id)?;
        if input {
            body.inputs.retain(|pin| pin.name != name);
            // Inside, whatever read the pin is left without a source.
            each_node_mut(&mut body.graph, &mut |node| match &mut node.kind {
                NodeKind::Tool(tool) => {
                    tool.inputs
                        .retain(|_, binding| !matches!(binding, Binding::Pin(pin) if pin == name));
                }
                NodeKind::Folder(inner) => {
                    inner
                        .inputs
                        .retain(|_, binding| !matches!(binding, Binding::Pin(pin) if pin == name));
                }
                NodeKind::Block(_) => {}
            });
            body.output_bindings
                .retain(|_, binding| !matches!(binding, Binding::Pin(pin) if pin == name));
            // Outside, the wire into that pin.
            if let NodeKind::Folder(found) = &mut self.node_mut(id)?.kind {
                found.inputs.remove(name);
            }
        } else {
            body.outputs.retain(|pin| pin.name != name);
            body.output_bindings.remove(name);
            // Outside, whatever read that output of the folder.
            let graph = self.graph_mut();
            for node in graph.nodes.values_mut() {
                let drop_wire = |binding: &Binding<tool_api::Value>| matches!(binding, Binding::Wire { node, output } if *node == id && output == name);
                match &mut node.kind {
                    NodeKind::Tool(tool) => tool.inputs.retain(|_, binding| !drop_wire(binding)),
                    NodeKind::Folder(inner) => {
                        inner.inputs.retain(|_, binding| !drop_wire(binding));
                    }
                    NodeKind::Block(_) => {}
                }
            }
        }
        Ok(())
    }

    fn node_mut(&mut self, id: NodeId) -> Result<&mut Node, EditError> {
        self.graph_mut()
            .nodes
            .get_mut(&id)
            .ok_or_else(|| EditError::Unknown("the node".to_owned()))
    }

    fn folder_body_mut(&mut self, id: NodeId) -> Result<&mut Subgraph, EditError> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::Folder(folder) => Ok(&mut folder.body),
            _ => Err(EditError::Unknown("the folder".to_owned())),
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
        Ok(self.graph_mut().add(node))
    }

    /// The type of an output of a node of the graph being edited.
    fn output_type(&self, node: NodeId, output: &str) -> Result<PortType, EditError> {
        let node = self
            .graph()
            .nodes
            .get(&node)
            .ok_or_else(|| EditError::Unknown("the source node".to_owned()))?;
        self.ports_of(node)
            .and_then(|ports| ports.outputs.into_iter().find(|(name, _)| name == output))
            .map(|(_, port_type)| port_type)
            .ok_or_else(|| EditError::Unknown(format!("the output '{output}'")))
    }

    /// The type of an input of a node of the graph being edited.
    fn input_type(&self, node: NodeId, input: &str) -> Result<PortType, EditError> {
        let node = self
            .graph()
            .nodes
            .get(&node)
            .ok_or_else(|| EditError::Unknown("the target node".to_owned()))?;
        self.ports_of(node)
            .and_then(|ports| ports.inputs.into_iter().find(|(name, _)| name == input))
            .map(|(_, port_type)| port_type)
            .ok_or_else(|| EditError::Unknown(format!("the input '{input}'")))
    }

    /// The bindings of a node's inputs: a tool's or a folder's.
    fn inputs_of_mut(
        node: &mut Node,
    ) -> Option<&mut std::collections::BTreeMap<String, Binding<tool_api::Value>>> {
        match &mut node.kind {
            NodeKind::Tool(tool) => Some(&mut tool.inputs),
            NodeKind::Folder(folder) => Some(&mut folder.inputs),
            NodeKind::Block(block) => Some(&mut block.inputs),
        }
    }

    /// The pins and nodes of the open folder, to change; `None` at the top level.
    fn scope_body_mut(&mut self) -> Option<&mut Subgraph> {
        let scope = self.scope().to_vec();
        let (last, parents) = scope.split_last()?;
        let parent = graph_in_mut(&mut self.job.graph, parents)?;
        match &mut parent.nodes.get_mut(last)?.kind {
            NodeKind::Folder(folder) => Some(&mut folder.body),
            _ => None,
        }
    }

    fn bind_input(
        &mut self,
        to: NodeId,
        input: &str,
        binding: Binding<tool_api::Value>,
    ) -> Result<(), EditError> {
        let node = self.node_mut(to)?;
        let inputs = Self::inputs_of_mut(node)
            .ok_or_else(|| EditError::Unknown("the target node".to_owned()))?;
        inputs.insert(input.to_owned(), binding);
        Ok(())
    }

    fn check_types(from: &PortType, to: &PortType) -> Result<(), EditError> {
        if from == to {
            Ok(())
        } else {
            Err(EditError::TypeMismatch {
                from: from.to_string(),
                to: to.to_string(),
            })
        }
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
        let to_type = self.input_type(to, input)?;
        Self::check_types(&from_type, &to_type)?;
        self.bind_input(
            to,
            input,
            Binding::Wire {
                node: from,
                output: output.to_owned(),
            },
        )
    }

    /// Wires an input pin of the open folder to an input of a node inside it.
    ///
    /// # Errors
    ///
    /// No folder is open, the pin or input does not exist, or the types differ.
    pub fn connect_pin(&mut self, pin: &str, to: NodeId, input: &str) -> Result<(), EditError> {
        let pin_type = self
            .scope_pins()
            .and_then(|body| body.inputs.iter().find(|found| found.name == pin))
            .map(|found| found.port_type.clone())
            .ok_or_else(|| EditError::Unknown(format!("the pin '{pin}'")))?;
        let to_type = self.input_type(to, input)?;
        Self::check_types(&pin_type, &to_type)?;
        self.bind_input(to, input, Binding::Pin(pin.to_owned()))
    }

    /// Wires an output of a node to an output pin of the open folder.
    ///
    /// # Errors
    ///
    /// No folder is open, the output or pin does not exist, or the types differ.
    pub fn connect_output_pin(
        &mut self,
        from: NodeId,
        output: &str,
        pin: &str,
    ) -> Result<(), EditError> {
        let from_type = self.output_type(from, output)?;
        let pin_type = self
            .scope_pins()
            .and_then(|body| body.outputs.iter().find(|found| found.name == pin))
            .map(|found| found.port_type.clone())
            .ok_or_else(|| EditError::Unknown(format!("the pin '{pin}'")))?;
        Self::check_types(&from_type, &pin_type)?;
        let body = self
            .scope_body_mut()
            .ok_or_else(|| EditError::Unknown("the open folder".to_owned()))?;
        body.output_bindings.insert(
            pin.to_owned(),
            Binding::Wire {
                node: from,
                output: output.to_owned(),
            },
        );
        Ok(())
    }

    /// Removes the wire into an input.
    pub fn disconnect(&mut self, to: NodeId, input: &str) {
        if let Some(inputs) = self
            .graph_mut()
            .nodes
            .get_mut(&to)
            .and_then(Self::inputs_of_mut)
        {
            inputs.remove(input);
        }
    }

    /// Removes the wire into an output pin of the open folder.
    pub fn disconnect_output_pin(&mut self, pin: &str) {
        if let Some(body) = self.scope_body_mut() {
            body.output_bindings.remove(pin);
        }
    }

    /// Removes a node and every wire that leaves it.
    pub fn remove_node(&mut self, id: NodeId) {
        self.graph_mut().nodes.remove(&id);
        for node in self.graph_mut().nodes.values_mut() {
            if let Some(inputs) = Self::inputs_of_mut(node) {
                inputs.retain(
                    |_, binding| !matches!(binding, Binding::Wire { node, .. } if *node == id),
                );
            }
        }
        if let Some(body) = self.scope_body_mut() {
            body.output_bindings
                .retain(|_, binding| !matches!(binding, Binding::Wire { node, .. } if *node == id));
        }
    }

    /// Adds a tag of a plain type to the program.
    pub fn add_tag(&mut self, name: &str, data_type: PortType) -> TagId {
        let tag = Tag {
            id: TagId::new(),
            name: name.to_owned(),
            folder: None,
            data_type: DataType::Scalar(data_type),
            retentive: false,
            initial: None,
            comment: String::new(),
        };
        let id = tag.id;
        self.job.tags.tags.insert(id, tag);
        id
    }

    /// Removes a tag, and the writes of nodes, in folders too, that pointed to it.
    pub fn remove_tag(&mut self, id: TagId) {
        self.job.tags.tags.remove(&id);
        each_node_mut(&mut self.job.graph, &mut |node| {
            node.writes.retain(|_, tag| *tag != id);
        });
    }

    /// Makes a node write an output to a tag after every scan, or stop doing so.
    ///
    /// # Errors
    ///
    /// The node, output or tag does not exist, or the types differ.
    pub fn set_write(
        &mut self,
        node: NodeId,
        output: &str,
        tag: Option<TagId>,
    ) -> Result<(), EditError> {
        let output_type = self.output_type(node, output)?;
        if let Some(tag) = tag {
            let found = self
                .job
                .tags
                .tags
                .get(&tag)
                .ok_or_else(|| EditError::Unknown("the tag".to_owned()))?;
            if found.data_type != DataType::Scalar(output_type.clone()) {
                return Err(EditError::TagType {
                    tag: type_name(&found.data_type),
                    output: output_type.to_string(),
                });
            }
        }
        if let Some(found) = self.graph_mut().nodes.get_mut(&node) {
            match tag {
                Some(tag) => {
                    found.writes.insert(output.to_owned(), tag);
                }
                None => {
                    found.writes.remove(output);
                }
            }
        }
        Ok(())
    }

    /// Sets a parameter of a tool node to a fixed value.
    pub fn set_param(&mut self, node: NodeId, name: &str, value: tool_api::ParamValue) {
        if let Some(Node {
            kind: NodeKind::Tool(tool),
            ..
        }) = self.graph_mut().nodes.get_mut(&node)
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
                if tool == "vision.blob" {
                    let count = project.add_tag("Blob count", PortType::Integer(IntKind::DInt));
                    let _ = project.set_write(id, "count", Some(count));
                }
                previous = Some(id);
                placed.push((id, Pos2::new(20.0 + 150.0 * index as f32, 60.0)));
            }
        }
        (project, placed)
    }
}

/// The name of a tag's type as the tag table shows it.
#[must_use]
pub fn type_name(data_type: &DataType) -> String {
    match data_type {
        DataType::Scalar(port) => port.to_string(),
        DataType::Array {
            element,
            lower,
            upper,
        } => format!("ARRAY[{lower}..{upper}] OF {}", type_name(element)),
        DataType::Udt(_) => "user type".to_owned(),
    }
}

impl Default for Project {
    fn default() -> Self {
        Self::new()
    }
}

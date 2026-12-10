//! The program being edited: the job, the tools it can use, and the editing operations. The node
//! editor is a view of this. The job stays the single source of truth.

use tool_api::{Descriptor, IntKind, PortType, Registry};
use visioncore::{
    Binding, BlockId, BlockNode, DataType, FolderNode, FunctionBlock, Graph, Job, Node, NodeId,
    NodeKind, NodePosition, Pin, Subgraph, Tag, TagId, ToolNode,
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
    /// Something else is wrong, said in words.
    #[error("{0}")]
    Invalid(String),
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
    /// The function block whose definition is open, if any. Its graph then takes the place of the
    /// top level of the program.
    block: Option<BlockId>,
    /// The folders being edited, outermost first. Empty: the top level of the program, or of the
    /// open function block.
    scope: Vec<NodeId>,
    /// The spreadsheet view: where each function cell and result cell is. Kept next to the job.
    pub sheet: visioncore::Sheet,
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

/// Collects the ids of the nodes of a graph and of the folders inside it.
fn each_node_ids(graph: &Graph, ids: &mut Vec<NodeId>) {
    for (id, node) in &graph.nodes {
        ids.push(*id);
        if let NodeKind::Folder(folder) = &node.kind {
            each_node_ids(&folder.body.graph, ids);
        }
    }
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

type Inputs = std::collections::BTreeMap<String, Binding<tool_api::Value>>;

/// The bindings of a node's inputs, whatever its kind.
fn node_inputs_mut(node: &mut Node) -> &mut Inputs {
    match &mut node.kind {
        NodeKind::Tool(tool) => &mut tool.inputs,
        NodeKind::Folder(folder) => &mut folder.inputs,
        NodeKind::Block(block) => &mut block.inputs,
        NodeKind::Script(script) => &mut script.inputs,
    }
}

/// Calls `change` on every node of the program: the top level, the function block definitions
/// and the folders inside them.
fn each_node_of_job_mut(job: &mut Job, change: &mut impl FnMut(&mut Node)) {
    each_node_mut(&mut job.graph, change);
    for block in job.blocks.values_mut() {
        each_node_mut(&mut block.body.graph, change);
    }
}

/// Adds a pin to a body, refusing an empty name or one already used on that side.
fn add_pin_to(
    body: &mut Subgraph,
    input: bool,
    name: &str,
    port_type: PortType,
) -> Result<(), EditError> {
    let name = name.trim();
    // A pin name is used once on a body, whichever side the pin is on.
    let taken = body
        .inputs
        .iter()
        .chain(&body.outputs)
        .any(|pin| pin.name == name);
    let pins = if input {
        &mut body.inputs
    } else {
        &mut body.outputs
    };
    if name.is_empty() || taken {
        return Err(EditError::Unknown(format!("a free pin name '{name}'")));
    }
    pins.push(Pin {
        name: name.to_owned(),
        port_type,
    });
    Ok(())
}

/// Removes a pin from a body, and what inside the body used it.
fn drop_pin_inside(body: &mut Subgraph, input: bool, name: &str) {
    if input {
        body.inputs.retain(|pin| pin.name != name);
        each_node_mut(&mut body.graph, &mut |node| {
            node_inputs_mut(node)
                .retain(|_, binding| !matches!(binding, Binding::Pin(pin) if pin == name));
        });
        body.output_bindings
            .retain(|_, binding| !matches!(binding, Binding::Pin(pin) if pin == name));
    } else {
        body.outputs.retain(|pin| pin.name != name);
        body.output_bindings.remove(name);
    }
}

/// Removes the wires that read `output` of the nodes `is_source` picks, in a graph and in the
/// folders inside it. `outputs` are the output bindings of the body the graph belongs to.
fn drop_wires_from(
    graph: &mut Graph,
    outputs: Option<&mut Inputs>,
    is_source: &dyn Fn(&Node) -> bool,
    output: &str,
) {
    let sources: std::collections::BTreeSet<NodeId> = graph
        .nodes
        .values()
        .filter(|node| is_source(node))
        .map(|node| node.id)
        .collect();
    let dead = |binding: &Binding<tool_api::Value>| {
        matches!(
            binding,
            Binding::Wire { node, output: name } if sources.contains(node) && name == output
        )
    };
    for node in graph.nodes.values_mut() {
        node_inputs_mut(node).retain(|_, binding| !dead(binding));
    }
    if let Some(map) = outputs {
        map.retain(|_, binding| !dead(binding));
    }
    for node in graph.nodes.values_mut() {
        if let NodeKind::Folder(folder) = &mut node.kind {
            drop_wires_from(
                &mut folder.body.graph,
                Some(&mut folder.body.output_bindings),
                is_source,
                output,
            );
        }
    }
}

/// The same everywhere in the program.
fn drop_wires_from_everywhere(job: &mut Job, is_source: &dyn Fn(&Node) -> bool, output: &str) {
    drop_wires_from(&mut job.graph, None, is_source, output);
    for block in job.blocks.values_mut() {
        drop_wires_from(
            &mut block.body.graph,
            Some(&mut block.body.output_bindings),
            is_source,
            output,
        );
    }
}

/// What a binding is changed into when the nodes around it move.
enum Replacement {
    Pin(String),
    Wire(NodeId, String),
}

impl<L> From<Replacement> for Binding<L> {
    fn from(replacement: Replacement) -> Self {
        match replacement {
            Replacement::Pin(name) => Self::Pin(name),
            Replacement::Wire(node, output) => Self::Wire { node, output },
        }
    }
}

/// Looks at one binding: a wire may be replaced, and a pin is reported.
fn rewrite_binding<L>(
    binding: &mut Binding<L>,
    wire: &mut dyn FnMut(NodeId, &str) -> Option<Replacement>,
    pin: &mut dyn FnMut(&str),
) {
    match binding {
        Binding::Wire { node, output } => {
            if let Some(replacement) = wire(*node, output) {
                *binding = replacement.into();
            }
        }
        Binding::Pin(name) => pin(name),
        _ => {}
    }
}

/// Looks at every binding of a node: its enable setting, inputs and parameters.
fn rewrite_node(
    node: &mut Node,
    wire: &mut dyn FnMut(NodeId, &str) -> Option<Replacement>,
    pin: &mut dyn FnMut(&str),
) {
    rewrite_binding(&mut node.enabled, wire, pin);
    match &mut node.kind {
        NodeKind::Tool(tool) => {
            for binding in tool.inputs.values_mut() {
                rewrite_binding(binding, wire, pin);
            }
            for binding in tool.params.values_mut() {
                rewrite_binding(binding, wire, pin);
            }
        }
        NodeKind::Folder(folder) => {
            for binding in folder.inputs.values_mut() {
                rewrite_binding(binding, wire, pin);
            }
        }
        NodeKind::Block(block) => {
            for binding in block.inputs.values_mut() {
                rewrite_binding(binding, wire, pin);
            }
        }
        NodeKind::Script(script) => {
            for binding in script.inputs.values_mut() {
                rewrite_binding(binding, wire, pin);
            }
        }
    }
}

/// Whether a node is an instance of the function block.
fn is_instance_of(node: &Node, block: BlockId) -> bool {
    matches!(&node.kind, NodeKind::Block(instance) if instance.block == block)
}

/// A name for a new pin that no pin of the list has.
fn free_pin_name(base: &str, taken: &[Pin]) -> String {
    let base = if base.trim().is_empty() {
        "pin"
    } else {
        base.trim()
    };
    let mut name = base.to_owned();
    let mut number = 2;
    while taken.iter().any(|pin| pin.name == name) {
        name = format!("{base} {number}");
        number += 1;
    }
    name
}

impl Project {
    /// An empty program with every built-in tool available.
    #[must_use]
    pub fn new() -> Self {
        let mut tools = Registry::new();
        // The built-in tools are known to register: a failure here is a bug in the build, and the
        // tool list is then empty, which the first test that adds a tool shows.
        let _ = visiontools::register_all(&mut tools);
        Self {
            job: Job::new("Untitled"),
            tools,
            sheet: visioncore::Sheet::default(),
            block: None,
            scope: Vec::new(),
            spare: Graph::new(),
        }
    }

    /// The function block being edited, when its definition is open. One that is no longer in the
    /// program (after an undo or opening another program) counts as closed.
    #[must_use]
    pub fn open_block(&self) -> Option<BlockId> {
        self.block.filter(|id| self.job.blocks.contains_key(id))
    }

    /// The graph the open folders start from: the open function block's, or the program's.
    fn root(&self) -> &Graph {
        match self.open_block().and_then(|id| self.job.blocks.get(&id)) {
            Some(block) => &block.body.graph,
            None => &self.job.graph,
        }
    }

    /// The folders being edited, outermost first. Empty at the top level (or the top of an open
    /// function block). A folder that is no longer in the program ends the list there.
    #[must_use]
    pub fn scope(&self) -> &[NodeId] {
        let mut valid = 0;
        for end in 1..=self.scope.len() {
            if graph_in(self.root(), &self.scope[..end]).is_none() {
                break;
            }
            valid = end;
        }
        &self.scope[..valid]
    }

    /// How many levels deep the editor is: the open function block and the open folders.
    #[must_use]
    pub fn depth(&self) -> usize {
        usize::from(self.open_block().is_some()) + self.scope().len()
    }

    /// The names of what is open, outermost first: the function block, then the folders.
    #[must_use]
    pub fn scope_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        if let Some(block) = self.open_block().and_then(|id| self.job.blocks.get(&id)) {
            names.push(format!("Function block {}", block.name));
        }
        let mut graph = self.root();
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

    /// The name of a node anywhere in the program: the top level, folders and function blocks.
    #[must_use]
    pub fn node_name(&self, id: NodeId) -> Option<String> {
        fn find(graph: &Graph, id: NodeId) -> Option<String> {
            if let Some(node) = graph.nodes.get(&id) {
                return Some(node.name.clone());
            }
            graph.nodes.values().find_map(|node| match &node.kind {
                NodeKind::Folder(folder) => find(&folder.body.graph, id),
                _ => None,
            })
        }
        find(&self.job.graph, id).or_else(|| {
            self.job
                .blocks
                .values()
                .find_map(|block| find(&block.body.graph, id))
        })
    }

    /// Every node of the program with its name, folders and function blocks included.
    #[must_use]
    pub fn all_node_names(&self) -> std::collections::BTreeMap<NodeId, String> {
        fn collect(graph: &Graph, names: &mut std::collections::BTreeMap<NodeId, String>) {
            for (id, node) in &graph.nodes {
                names.insert(*id, node.name.clone());
                if let NodeKind::Folder(folder) = &node.kind {
                    collect(&folder.body.graph, names);
                }
            }
        }
        let mut names = std::collections::BTreeMap::new();
        collect(&self.job.graph, &mut names);
        for block in self.job.blocks.values() {
            collect(&block.body.graph, &mut names);
        }
        names
    }

    /// The graph being edited: the top level, or the inside of the open function block or folder.
    #[must_use]
    pub fn graph(&self) -> &Graph {
        graph_in(self.root(), self.scope()).unwrap_or_else(|| self.root())
    }

    /// The graph being edited, to change.
    pub fn graph_mut(&mut self) -> &mut Graph {
        let valid = self.scope().len();
        self.scope.truncate(valid);
        let open = self.open_block();
        let root = match open.and_then(|id| self.job.blocks.get_mut(&id)) {
            Some(block) => &mut block.body.graph,
            None => &mut self.job.graph,
        };
        // The scope was just made valid, so the graph is there. Were it not, edits would land in a
        // spare graph and be lost, which is better than a panic.
        match graph_in_mut(root, &self.scope) {
            Some(graph) => graph,
            None => &mut self.spare,
        }
    }

    /// The pins of the open folder or function block, or `None` at the top level.
    #[must_use]
    pub fn scope_pins(&self) -> Option<&Subgraph> {
        match self.scope().split_last() {
            None => self
                .open_block()
                .and_then(|id| self.job.blocks.get(&id))
                .map(|block| &block.body),
            Some((last, parents)) => {
                let parent = graph_in(self.root(), parents)?;
                match &parent.nodes.get(last)?.kind {
                    NodeKind::Folder(folder) => Some(&folder.body),
                    _ => None,
                }
            }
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

    /// Opens the definition of a function block, leaving any open folders.
    ///
    /// # Errors
    ///
    /// [`EditError::Unknown`] when there is no such function block.
    pub fn enter_block(&mut self, block: BlockId) -> Result<(), EditError> {
        if !self.job.blocks.contains_key(&block) {
            return Err(EditError::Unknown("the function block".to_owned()));
        }
        self.block = Some(block);
        self.scope.clear();
        Ok(())
    }

    /// Goes back out until `depth` levels are open: 0 is the top level of the program.
    pub fn leave_to(&mut self, depth: usize) {
        if depth == 0 {
            self.block = None;
            self.scope.clear();
            return;
        }
        let folders = depth - usize::from(self.open_block().is_some()).min(depth);
        let valid = self.scope().len().min(folders);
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
            NodeKind::Script(script) => Some(Ports {
                inputs: script
                    .input_pins
                    .iter()
                    .map(|pin| (pin.name.clone(), pin.port_type.clone()))
                    .collect(),
                outputs: script
                    .output_pins
                    .iter()
                    .map(|pin| (pin.name.clone(), pin.port_type.clone()))
                    .collect(),
            }),
            NodeKind::Block(instance) => {
                let body = &self.job.blocks.get(&instance.block)?.body;
                Some(Ports {
                    inputs: body
                        .inputs
                        .iter()
                        .map(|pin| (pin.name.clone(), pin.port_type.clone()))
                        .collect(),
                    outputs: body
                        .outputs
                        .iter()
                        .map(|pin| (pin.name.clone(), pin.port_type.clone()))
                        .collect(),
                })
            }
        }
    }

    /// Adds a script node with no pins to the graph being edited.
    pub fn add_script(&mut self, name: &str) -> NodeId {
        let node = Node::new(
            name,
            NodeKind::Script(visioncore::ScriptNode {
                code:
                    "# Each input pin is a variable. End with a dictionary that has a value for\n\
                       # each output pin, for example {'total': a + b}.\n{}\n"
                        .to_owned(),
                ..visioncore::ScriptNode::default()
            }),
        );
        self.graph_mut().add(node)
    }

    fn script_mut(&mut self, id: NodeId) -> Result<&mut visioncore::ScriptNode, EditError> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::Script(script) => Ok(script),
            _ => Err(EditError::Unknown("the script node".to_owned())),
        }
    }

    /// Sets the script of a script node.
    ///
    /// # Errors
    ///
    /// [`EditError::Unknown`] when the node is not a script node here.
    pub fn set_script_code(&mut self, id: NodeId, code: &str) -> Result<(), EditError> {
        code.clone_into(&mut self.script_mut(id)?.code);
        Ok(())
    }

    /// Sets how long one run of a script node may take, in milliseconds. `None` uses the
    /// engine's own limit.
    ///
    /// # Errors
    ///
    /// [`EditError::Unknown`] when the node is not a script node here.
    pub fn set_script_time_limit(&mut self, id: NodeId, ms: Option<u32>) -> Result<(), EditError> {
        self.script_mut(id)?.time_limit_ms = ms;
        Ok(())
    }

    /// Adds a pin to a script node: an input when `input` is true.
    ///
    /// # Errors
    ///
    /// The node is not a script node here, or the pin would not be valid: an empty name, a name
    /// a script cannot use or one already used, or a type a script cannot read or give.
    pub fn add_script_pin(
        &mut self,
        id: NodeId,
        input: bool,
        name: &str,
        port_type: PortType,
    ) -> Result<(), EditError> {
        let script = self.script_mut(id)?;
        let pin = Pin {
            name: name.trim().to_owned(),
            port_type,
        };
        let mut inputs = script.input_pins.clone();
        let mut outputs = script.output_pins.clone();
        if input {
            inputs.push(pin.clone());
        } else {
            outputs.push(pin.clone());
        }
        if let Some(problem) = visioncore::script_pin_problems(&inputs, &outputs)
            .into_iter()
            .next()
        {
            return Err(EditError::Invalid(problem));
        }
        script.input_pins = inputs;
        script.output_pins = outputs;
        Ok(())
    }

    /// Removes a pin of a script node, and the wire into it or the wires out of it.
    ///
    /// # Errors
    ///
    /// [`EditError::Unknown`] when the node is not a script node here.
    pub fn remove_script_pin(
        &mut self,
        id: NodeId,
        input: bool,
        name: &str,
    ) -> Result<(), EditError> {
        let script = self.script_mut(id)?;
        if input {
            script.input_pins.retain(|pin| pin.name != name);
            script.inputs.remove(name);
        } else {
            script.output_pins.retain(|pin| pin.name != name);
            self.node_mut(id)?.writes.remove(name);
            drop_wires_from_everywhere(&mut self.job, &|node| node.id == id, name);
        }
        Ok(())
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

    /// Moves nodes of the graph being edited into a new folder, and keeps the program doing the
    /// same: a wire from outside into the nodes becomes an input pin of the folder, a wire from
    /// the nodes to outside an output pin, and a pin of the open folder or function block that the
    /// nodes read is passed through. Gives the new folder.
    ///
    /// # Errors
    ///
    /// [`EditError::Unknown`] when no node is given or one is not in the graph being edited.
    pub fn group(
        &mut self,
        members: &std::collections::BTreeSet<NodeId>,
        name: &str,
    ) -> Result<NodeId, EditError> {
        use std::collections::BTreeMap;
        if members.is_empty()
            || members
                .iter()
                .any(|id| !self.graph().nodes.contains_key(id))
        {
            return Err(EditError::Unknown("the nodes to group".to_owned()));
        }
        let folder_id = NodeId::new();
        let mut graph = self.graph().clone();
        let mut moved = BTreeMap::new();
        for id in members {
            if let Some(node) = graph.nodes.remove(id) {
                moved.insert(*id, node);
            }
        }
        let enclosing_inputs: Vec<Pin> = self
            .scope_pins()
            .map(|body| body.inputs.clone())
            .unwrap_or_default();
        let mut enclosing_outputs: BTreeMap<String, Binding<tool_api::Value>> = self
            .scope_pins()
            .map(|body| body.output_bindings.clone())
            .unwrap_or_default();

        let in_pins: std::cell::RefCell<Vec<Pin>> = std::cell::RefCell::new(Vec::new());
        let mut out_pins: Vec<Pin> = Vec::new();
        let outer_inputs: std::cell::RefCell<Inputs> = std::cell::RefCell::new(Inputs::new());
        let mut inner_outputs: Inputs = Inputs::new();
        let mut in_names: BTreeMap<(NodeId, String), String> = BTreeMap::new();
        let mut out_names: BTreeMap<(NodeId, String), String> = BTreeMap::new();

        // Inside: what the moved nodes read from outside becomes pins.
        let mut failure: Option<EditError> = None;
        for node in moved.values_mut() {
            let mut wire = |source: NodeId, output: &str| -> Option<Replacement> {
                if members.contains(&source) {
                    return None;
                }
                let key = (source, output.to_owned());
                if let Some(pin) = in_names.get(&key) {
                    return Some(Replacement::Pin(pin.clone()));
                }
                let port_type = match self.output_type(source, output) {
                    Ok(port_type) => port_type,
                    Err(error) => {
                        failure = Some(error);
                        return None;
                    }
                };
                let sender = self
                    .graph()
                    .nodes
                    .get(&source)
                    .map_or("input", |n| n.name.as_str());
                let pin = free_pin_name(&format!("{sender} {output}"), &in_pins.borrow());
                in_pins.borrow_mut().push(Pin {
                    name: pin.clone(),
                    port_type,
                });
                outer_inputs.borrow_mut().insert(
                    pin.clone(),
                    Binding::Wire {
                        node: source,
                        output: output.to_owned(),
                    },
                );
                in_names.insert(key, pin.clone());
                Some(Replacement::Pin(pin))
            };
            let mut pin = |enclosing: &str| {
                if in_pins.borrow().iter().any(|found| found.name == enclosing) {
                    return;
                }
                if let Some(found) = enclosing_inputs
                    .iter()
                    .find(|found| found.name == enclosing)
                {
                    in_pins.borrow_mut().push(found.clone());
                    outer_inputs
                        .borrow_mut()
                        .insert(enclosing.to_owned(), Binding::Pin(enclosing.to_owned()));
                }
            };
            rewrite_node(node, &mut wire, &mut pin);
        }
        if let Some(error) = failure {
            return Err(error);
        }

        // Outside: what reads the moved nodes goes through output pins.
        let mut output_wire = |source: NodeId, output: &str| -> Option<Replacement> {
            if !members.contains(&source) {
                return None;
            }
            let key = (source, output.to_owned());
            if let Some(pin) = out_names.get(&key) {
                return Some(Replacement::Wire(folder_id, pin.clone()));
            }
            let port_type = self.output_type(source, output).ok()?;
            let sender = moved.get(&source).map_or("output", |n| n.name.as_str());
            let taken: Vec<Pin> = in_pins.borrow().iter().chain(&out_pins).cloned().collect();
            let pin = free_pin_name(&format!("{sender} {output}"), &taken);
            out_pins.push(Pin {
                name: pin.clone(),
                port_type,
            });
            inner_outputs.insert(
                pin.clone(),
                Binding::Wire {
                    node: source,
                    output: output.to_owned(),
                },
            );
            out_names.insert(key, pin.clone());
            Some(Replacement::Wire(folder_id, pin))
        };
        for node in graph.nodes.values_mut() {
            rewrite_node(node, &mut output_wire, &mut |_| {});
        }
        for binding in enclosing_outputs.values_mut() {
            rewrite_binding(binding, &mut output_wire, &mut |_| {});
        }

        let folder = Node::new(
            name,
            NodeKind::Folder(FolderNode {
                inputs: outer_inputs.into_inner(),
                body: Subgraph {
                    inputs: in_pins.into_inner(),
                    outputs: out_pins,
                    output_bindings: inner_outputs,
                    graph: Graph { nodes: moved },
                },
            }),
        );
        let mut folder = folder;
        folder.id = folder_id;
        graph.nodes.insert(folder_id, folder);
        *self.graph_mut() = graph;
        if let Some(body) = self.scope_body_mut() {
            body.output_bindings = enclosing_outputs;
        }
        Ok(folder_id)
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
        add_pin_to(self.folder_body_mut(folder)?, input, name, port_type)
    }

    /// Removes a pin of a folder, and every wire that used it, outside and inside.
    ///
    /// # Errors
    ///
    /// [`EditError::Unknown`] when the node is not a folder here.
    pub fn remove_pin(&mut self, folder: NodeId, input: bool, name: &str) -> Result<(), EditError> {
        drop_pin_inside(self.folder_body_mut(folder)?, input, name);
        if input {
            // Outside, the wire into that pin.
            if let NodeKind::Folder(found) = &mut self.node_mut(folder)?.kind {
                found.inputs.remove(name);
            }
        } else {
            // Outside, whatever read that output of the folder.
            drop_wires_from_everywhere(&mut self.job, &|node| node.id == folder, name);
        }
        Ok(())
    }

    /// Adds a pin to the definition of a function block, and so to every instance of it.
    ///
    /// # Errors
    ///
    /// [`EditError::Unknown`] when there is no such block, or the pin name is empty or used.
    pub fn add_block_pin(
        &mut self,
        block: BlockId,
        input: bool,
        name: &str,
        port_type: PortType,
    ) -> Result<(), EditError> {
        let found = self
            .job
            .blocks
            .get_mut(&block)
            .ok_or_else(|| EditError::Unknown("the function block".to_owned()))?;
        add_pin_to(&mut found.body, input, name, port_type)
    }

    /// Removes a pin of a function block, with the wires that used it inside the definition and
    /// outside, at every instance.
    ///
    /// # Errors
    ///
    /// [`EditError::Unknown`] when there is no such block.
    pub fn remove_block_pin(
        &mut self,
        block: BlockId,
        input: bool,
        name: &str,
    ) -> Result<(), EditError> {
        let found = self
            .job
            .blocks
            .get_mut(&block)
            .ok_or_else(|| EditError::Unknown("the function block".to_owned()))?;
        drop_pin_inside(&mut found.body, input, name);
        let is_instance = |node: &Node| is_instance_of(node, block);
        if input {
            each_node_of_job_mut(&mut self.job, &mut |node| {
                if is_instance(node) {
                    node_inputs_mut(node).remove(name);
                }
            });
        } else {
            drop_wires_from_everywhere(&mut self.job, &is_instance, name);
        }
        Ok(())
    }

    /// The definition of a function block as text, to keep in a file and use in other programs.
    ///
    /// # Errors
    ///
    /// [`EditError::Unknown`] when there is no such block.
    pub fn export_block(&self, block: BlockId) -> Result<String, EditError> {
        let found = self
            .job
            .blocks
            .get(&block)
            .ok_or_else(|| EditError::Unknown("the function block".to_owned()))?;
        serde_json::to_string_pretty(found).map_err(|error| EditError::Invalid(error.to_string()))
    }

    /// Adds the function block of a file made by [`Project::export_block`] to the program. The
    /// block and every node in it get new ids, so importing twice makes two separate blocks, and
    /// a name already used gets a number. Tags belong to a program, so a tag the block wrote to
    /// or read from is let go: its writes are dropped, an input read from a tag is left unwired.
    ///
    /// # Errors
    ///
    /// [`EditError::Invalid`] when the text is not a function block or it uses tools this studio
    /// does not have.
    pub fn import_block(&mut self, text: &str) -> Result<BlockId, EditError> {
        let read = |text: &str| {
            serde_json::from_str::<FunctionBlock>(text)
                .map_err(|error| EditError::Invalid(format!("not a function block file: {error}")))
        };
        let first = read(text)?;
        // The ids are plain text in the file, so new ones are swapped in for the old ones.
        let mut ids: Vec<String> = vec![first.id.to_string()];
        let mut found = Vec::new();
        each_node_ids(&first.body.graph, &mut found);
        ids.extend(found.iter().map(ToString::to_string));
        let mut renewed = text.to_owned();
        for old in &ids {
            renewed = renewed.replace(old, &NodeId::new().to_string());
        }
        let mut block = read(&renewed)?;
        let mut missing: Vec<String> = Vec::new();
        each_node_mut(&mut block.body.graph, &mut |node| {
            if let NodeKind::Tool(tool) = &node.kind
                && self.tools.get(&tool.tool, tool.version).is_err()
            {
                missing.push(format!("{} version {}", tool.tool, tool.version));
            }
            node.writes.clear();
            if matches!(node.enabled, Binding::Tag(_)) {
                node.enabled = Binding::Literal(true);
            }
            node_inputs_mut(node).retain(|_, binding| !matches!(binding, Binding::Tag(_)));
            match &mut node.kind {
                NodeKind::Tool(tool) => {
                    tool.params
                        .retain(|_, binding| !matches!(binding, Binding::Tag(_)));
                }
                NodeKind::Folder(folder) => folder
                    .body
                    .output_bindings
                    .retain(|_, binding| !matches!(binding, Binding::Tag(_))),
                NodeKind::Block(_) | NodeKind::Script(_) => {}
            }
        });
        block
            .body
            .output_bindings
            .retain(|_, binding| !matches!(binding, Binding::Tag(_)));
        if !missing.is_empty() {
            missing.sort();
            missing.dedup();
            return Err(EditError::Invalid(format!(
                "the function block needs tools this studio does not have: {}",
                missing.join(", ")
            )));
        }
        let base = block.name.clone();
        let mut number = 2;
        while self
            .job
            .blocks
            .values()
            .any(|other| other.name == block.name)
        {
            block.name = format!("{base} {number}");
            number += 1;
        }
        let id = block.id;
        self.job.blocks.insert(id, block);
        Ok(id)
    }

    /// Adds an empty user data type.
    pub fn add_data_type(&mut self, name: &str) -> visioncore::DataTypeId {
        let definition = visioncore::UserDataType {
            id: visioncore::DataTypeId::new(),
            name: name.to_owned(),
            members: Vec::new(),
        };
        let id = definition.id;
        self.job.types.insert(id, definition);
        id
    }

    /// Whether a tag or another data type uses the user data type.
    #[must_use]
    pub fn data_type_in_use(&self, id: visioncore::DataTypeId) -> bool {
        self.job
            .tags
            .tags
            .values()
            .any(|tag| mentions(&tag.data_type, id))
            || self
                .job
                .types
                .values()
                .filter(|other| other.id != id)
                .any(|other| {
                    other
                        .members
                        .iter()
                        .any(|member| mentions(&member.data_type, id))
                })
    }

    /// Removes a user data type.
    ///
    /// # Errors
    ///
    /// [`EditError::Invalid`] when a tag or another data type still uses it.
    pub fn remove_data_type(&mut self, id: visioncore::DataTypeId) -> Result<(), EditError> {
        if self.data_type_in_use(id) {
            return Err(EditError::Invalid(
                "a tag or another data type uses this data type".to_owned(),
            ));
        }
        self.job.types.remove(&id);
        Ok(())
    }

    /// Adds a member to a user data type, a DINT at first.
    ///
    /// # Errors
    ///
    /// [`EditError::Unknown`] when there is no such data type.
    pub fn add_member(&mut self, id: visioncore::DataTypeId) -> Result<(), EditError> {
        let definition = self
            .job
            .types
            .get_mut(&id)
            .ok_or_else(|| EditError::Unknown("the data type".to_owned()))?;
        let mut number = definition.members.len() + 1;
        let mut name = format!("Member {number}");
        while definition.members.iter().any(|member| member.name == name) {
            number += 1;
            name = format!("Member {number}");
        }
        definition.members.push(visioncore::Member {
            name,
            data_type: DataType::Scalar(PortType::Integer(IntKind::DInt)),
            default: None,
            comment: String::new(),
        });
        Ok(())
    }

    /// Problems with the data types and tags, in words: what the runtime would refuse to start
    /// with. Empty when there are none.
    #[must_use]
    pub fn data_type_problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        for definition in self.job.types.values() {
            let mut seen = std::collections::BTreeSet::new();
            for member in &definition.members {
                if !seen.insert(member.name.as_str()) {
                    problems.push(format!(
                        "{}: the member name {} is used twice",
                        definition.name, member.name
                    ));
                }
                if let Err(error) = member.data_type.port_type(&self.job.types) {
                    problems.push(format!("{}.{}: {error}", definition.name, member.name));
                }
            }
        }
        problems
    }

    /// Adds an empty function block definition to the program.
    pub fn add_block(&mut self, name: &str) -> BlockId {
        let block = FunctionBlock {
            id: BlockId::new(),
            name: name.to_owned(),
            body: Subgraph::default(),
        };
        let id = block.id;
        self.job.blocks.insert(id, block);
        id
    }

    /// Adds an instance of a function block to the graph being edited. A function block cannot
    /// hold instances, so none are added while a definition is open.
    ///
    /// # Errors
    ///
    /// [`EditError::Unknown`] when there is no such block, or a definition is open.
    pub fn add_block_instance(&mut self, block: BlockId) -> Result<NodeId, EditError> {
        if self.open_block().is_some() {
            return Err(EditError::Unknown(
                "a place for it: a function block cannot hold function blocks".to_owned(),
            ));
        }
        let name = self
            .job
            .blocks
            .get(&block)
            .map(|found| found.name.clone())
            .ok_or_else(|| EditError::Unknown("the function block".to_owned()))?;
        let node = Node::new(
            &name,
            NodeKind::Block(BlockNode {
                block,
                inputs: std::collections::BTreeMap::new(),
            }),
        );
        Ok(self.graph_mut().add(node))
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
        let node = self.tool_node(tool_id)?;
        Ok(self.graph_mut().add(node))
    }

    /// Adds a node for the latest version of a tool to the top level of the program, whichever
    /// folder is open in the node editor.
    ///
    /// # Errors
    ///
    /// [`EditError::Unknown`] when there is no such tool.
    pub fn add_top_tool(&mut self, tool_id: &str) -> Result<NodeId, EditError> {
        let node = self.tool_node(tool_id)?;
        Ok(self.job.graph.add(node))
    }

    /// A new node for the latest version of a tool.
    fn tool_node(&self, tool_id: &str) -> Result<Node, EditError> {
        let found = self
            .tools
            .latest(tool_id)
            .map_err(|_| EditError::Unknown(tool_id.to_owned()))?;
        let descriptor = found.descriptor();
        Ok(Node::new(
            &descriptor.name,
            NodeKind::Tool(ToolNode {
                tool: tool_id.to_owned(),
                version: descriptor.version,
                ..ToolNode::default()
            }),
        ))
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
    fn inputs_of_mut(node: &mut Node) -> Option<&mut Inputs> {
        Some(node_inputs_mut(node))
    }

    /// The pins and nodes of the open folder or function block, to change; `None` at the top
    /// level.
    fn scope_body_mut(&mut self) -> Option<&mut Subgraph> {
        let scope = self.scope().to_vec();
        let open = self.open_block();
        let root = match open.and_then(|id| self.job.blocks.get_mut(&id)) {
            Some(block) => {
                if scope.is_empty() {
                    return Some(&mut block.body);
                }
                &mut block.body.graph
            }
            None => &mut self.job.graph,
        };
        let (last, parents) = scope.split_last()?;
        let parent = graph_in_mut(root, parents)?;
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
        self.sheet.cells.remove(&id);
        self.sheet.readouts.retain(|readout| readout.node != id);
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
        each_node_of_job_mut(&mut self.job, &mut |node| {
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
            // An array tag takes a list and a tag of a user data type takes a record, as wires
            // see them.
            if found.data_type.port_type(&self.job.types).as_ref() != Ok(&output_type) {
                return Err(EditError::TagType {
                    tag: type_name_in(&found.data_type, &self.job.types),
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
    pub fn example() -> (Self, Vec<(NodeId, NodePosition)>) {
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
                // The tools and ports named here exist and have the same types, so the wire and
                // the write cannot be refused.
                if let Some(before) = previous {
                    let _ = project.connect(before, "image", id, "image");
                }
                if tool == "vision.blob" {
                    let count = project.add_tag("Blob count", PortType::Integer(IntKind::DInt));
                    let _ = project.set_write(id, "count", Some(count));
                }
                previous = Some(id);
                placed.push((
                    id,
                    NodePosition {
                        x: 20.0 + 150.0 * index as f32,
                        y: 60.0,
                    },
                ));
            }
        }
        (project, placed)
    }
}

/// The name of a tag's type as the tag table shows it, with the names of user data types.
#[must_use]
pub fn type_name_in(data_type: &DataType, types: &visioncore::UserTypes) -> String {
    match data_type {
        DataType::Scalar(port) => port.to_string(),
        DataType::Array {
            element,
            lower,
            upper,
        } => format!(
            "ARRAY[{lower}..{upper}] OF {}",
            type_name_in(element, types)
        ),
        DataType::Udt(id) => types
            .get(id)
            .map_or_else(|| "unknown type".to_owned(), |found| found.name.clone()),
    }
}

/// Whether a type is, or holds in an array, the user data type `id`.
fn mentions(data_type: &DataType, id: visioncore::DataTypeId) -> bool {
    match data_type {
        DataType::Scalar(_) => false,
        DataType::Array { element, .. } => mentions(element, id),
        DataType::Udt(other) => *other == id,
    }
}

impl Default for Project {
    fn default() -> Self {
        Self::new()
    }
}

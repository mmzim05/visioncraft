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

/// A tool and the port of it that a wire can reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolSocket {
    /// The tool's id.
    pub tool: String,
    /// The tool's name.
    pub name: String,
    /// The tool's category.
    pub category: String,
    /// The name of the port.
    pub port: String,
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
    /// The points the node editor draws wires through. Kept next to the job.
    pub bends: visioncore::WireBends,
    /// Where an edit lands if the open folder is gone, which the scope checks make impossible.
    spare: Graph,
}

mod blocks;
mod clipboard;
mod datatypes;
mod example;
mod folders;
mod graph_ops;
mod pages;
mod scripts;
mod tags;
mod types;
mod wiring;

pub use types::type_name_in;

use types::mentions;

use graph_ops::*;

impl Project {
    /// An empty program that can use the tools in `tools`. The tools come from the caller, so this
    /// crate knows no tool and no GPU code.
    #[must_use]
    pub fn new(tools: Registry) -> Self {
        Self {
            job: Job::new("Untitled"),
            tools,
            sheet: visioncore::Sheet::default(),
            bends: visioncore::WireBends::default(),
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
}

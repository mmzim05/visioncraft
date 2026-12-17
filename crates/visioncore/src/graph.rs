use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use tool_api::{ParamValue, PortType, Value};

use crate::id::{BlockId, NodeId, TagId};
use crate::tags::TagTable;
use crate::types::UserTypes;

/// Where a node input, parameter or enable setting gets its value.
///
/// There are no read-tag or write-tag nodes: any field can be a literal, a wire from
/// another node's output, a tag or a pin of the enclosing function block or folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "source", content = "value")]
pub enum Binding<Literal> {
    /// A value saved with the job.
    Literal(Literal),
    /// An output of another node in the same graph.
    Wire {
        /// The source node.
        node: NodeId,
        /// The output port of the source node.
        output: String,
    },
    /// A tag, read as a snapshot at the start of a scan.
    Tag(TagId),
    /// An input pin of the enclosing function block or folder.
    Pin(String),
}

/// A binding that carries a [`Value`] as its literal.
pub type InputBinding = Binding<Value>;
/// A binding that carries a [`ParamValue`] as its literal.
pub type ParamBinding = Binding<ParamValue>;

/// What happens to a failed node's outputs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FailurePolicy {
    /// The outputs become "no value".
    #[default]
    NoValue,
    /// The outputs keep the last value.
    KeepLast,
}

/// What starts a scan of the job while the runtime is activated.
///
/// A manual trigger (the studio's Run once, the API's scan call) always works, whatever the job
/// says. There is no queue: a trigger that arrives while a scan runs is dropped and counted in the
/// MissedTriggers system tag.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trigger {
    /// Only manual triggers (and network commands, which are manual triggers).
    #[default]
    Manual,
    /// One scan after another, as fast as they run.
    Continuous,
    /// A scan every `interval_ms` milliseconds.
    Timer {
        /// The time between two scans, in milliseconds.
        interval_ms: u32,
    },
    /// A scan whenever the BOOL tag goes from false to true.
    TagRising {
        /// The tag to watch.
        tag: TagId,
    },
}

/// An input or output pin of a function block or folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pin {
    /// Name of the pin.
    pub name: String,
    /// Type of the data the pin carries.
    pub port_type: PortType,
}

/// A graph with its own pins: the body of a function block or a folder.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Subgraph {
    /// Input pins. Nodes inside read them with [`Binding::Pin`].
    pub inputs: Vec<Pin>,
    /// Output pins.
    pub outputs: Vec<Pin>,
    /// What drives each output pin, by pin name.
    pub output_bindings: BTreeMap<String, InputBinding>,
    /// The nodes inside.
    pub graph: Graph,
}

/// A reusable definition with many instances, shareable between jobs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FunctionBlock {
    /// Permanent id.
    pub id: BlockId,
    /// Label.
    pub name: String,
    /// Pins and nodes.
    pub body: Subgraph,
}

/// A node that runs a vision tool.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ToolNode {
    /// Tool id.
    pub tool: String,
    /// The exact tool version. It never changes on its own.
    pub version: u32,
    /// Input bindings by port name.
    pub inputs: BTreeMap<String, InputBinding>,
    /// Parameter bindings by parameter name.
    pub params: BTreeMap<String, ParamBinding>,
}

/// An instance of a function block.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlockNode {
    /// The function block this node instantiates.
    pub block: BlockId,
    /// Input bindings by pin name.
    pub inputs: BTreeMap<String, InputBinding>,
}

/// A node that groups other nodes in place. It is not reusable and uses the job's tags.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FolderNode {
    /// Input bindings by pin name.
    pub inputs: BTreeMap<String, InputBinding>,
    /// Pins and nodes.
    pub body: Subgraph,
}

/// What a script node's code is written in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScriptLanguage {
    /// Python, run by the script engine the program has.
    #[default]
    Python,
    /// A spreadsheet formula (`SUM(A1:A3)*2`), run by the executor itself. Its input pins are the
    /// cells and names it reads (`C6`, `Blob_count`) and it has one output pin, `result`. The
    /// studio makes these nodes from the formulas typed into the cells of the sheet.
    Formula,
}

/// A node that runs a Python script. Each input pin is a variable of the script, which ends
/// with a dictionary that has a value for each output pin.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScriptNode {
    /// The input pins. Their names are the variables the script sees.
    pub input_pins: Vec<Pin>,
    /// The output pins the script fills.
    pub output_pins: Vec<Pin>,
    /// Input bindings by pin name.
    pub inputs: BTreeMap<String, InputBinding>,
    /// The script, or the formula when the language is a formula.
    pub code: String,
    /// What the code is written in.
    #[serde(default, skip_serializing_if = "is_default_language")]
    pub language: ScriptLanguage,
    /// How long one run may take, in milliseconds. `None` uses the engine's own limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_limit_ms: Option<u32>,
    /// Whether the script keeps state between scans. It then also sees a variable `state`, a
    /// dictionary that is empty on the first scan, and its result dictionary must hold a `state`
    /// entry, which is what `state` is in the next scan. A script that keeps state runs in every
    /// scan, also when its inputs did not change.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keeps_state: bool,
}

fn is_default_language(language: &ScriptLanguage) -> bool {
    *language == ScriptLanguage::Python
}

/// What a node does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum NodeKind {
    /// Runs a vision tool.
    Tool(ToolNode),
    /// An instance of a function block.
    Block(BlockNode),
    /// A folder of nodes.
    Folder(FolderNode),
    /// A script.
    Script(ScriptNode),
}

/// One node of a graph.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    /// Permanent id.
    pub id: NodeId,
    /// Label. Renaming never breaks a reference.
    pub name: String,
    /// Enable setting. A disabled node does not run and holds its last outputs.
    pub enabled: Binding<bool>,
    /// Overrides the job's failure policy for this node.
    pub on_failure: Option<FailurePolicy>,
    /// Tags that receive this node's outputs at the end of the scan, by output name.
    #[serde(default)]
    pub writes: BTreeMap<String, TagId>,
    /// What the node does.
    pub kind: NodeKind,
}

impl Node {
    /// The nodes this node reads from through wires, in its enable setting, inputs and
    /// parameters. Wires from nodes outside the graph are not filtered out.
    pub fn wire_sources(&self) -> Vec<NodeId> {
        fn wire<Literal>(binding: &Binding<Literal>) -> Option<NodeId> {
            match binding {
                Binding::Wire { node, .. } => Some(*node),
                _ => None,
            }
        }
        let mut sources: Vec<NodeId> = wire(&self.enabled).into_iter().collect();
        match &self.kind {
            NodeKind::Tool(tool) => {
                sources.extend(tool.inputs.values().filter_map(wire));
                sources.extend(tool.params.values().filter_map(wire));
            }
            NodeKind::Block(instance) => sources.extend(instance.inputs.values().filter_map(wire)),
            NodeKind::Folder(folder) => sources.extend(folder.inputs.values().filter_map(wire)),
            NodeKind::Script(script) => sources.extend(script.inputs.values().filter_map(wire)),
        }
        sources
    }

    /// A new enabled node with a fresh id.
    pub fn new(name: &str, kind: NodeKind) -> Self {
        Self {
            id: NodeId::new(),
            name: name.to_owned(),
            enabled: Binding::Literal(true),
            on_failure: None,
            writes: BTreeMap::new(),
            kind,
        }
    }
}

/// A set of nodes. Wires live in the nodes' bindings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Graph {
    /// The nodes by id.
    pub nodes: BTreeMap<NodeId, Node>,
}

impl Graph {
    /// An empty graph.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a node and returns its id.
    pub fn add(&mut self, node: Node) -> NodeId {
        let id = node.id;
        self.nodes.insert(id, node);
        id
    }
}

/// A program: a graph, the function blocks it uses and its settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    /// Version of the file format.
    pub schema_version: u32,
    /// Label.
    pub name: String,
    /// What happens to the outputs of a failed node, unless a node says otherwise.
    pub on_failure: FailurePolicy,
    /// What starts a scan while the runtime is activated.
    #[serde(default)]
    pub trigger: Trigger,
    /// The user-defined data types.
    #[serde(default)]
    pub types: UserTypes,
    /// The tags.
    #[serde(default)]
    pub tags: TagTable,
    /// The function block definitions.
    pub blocks: BTreeMap<BlockId, FunctionBlock>,
    /// The top-level nodes.
    pub graph: Graph,
}

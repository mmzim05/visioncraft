//! Helpers that walk and rewrite graphs, shared by the editing operations.

use super::*;

/// The graph inside the folders of `scope`, or `None` when one of them is not there (any more).
pub(super) fn graph_in<'a>(top: &'a Graph, scope: &[NodeId]) -> Option<&'a Graph> {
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
pub(super) fn graph_in_mut<'a>(top: &'a mut Graph, scope: &[NodeId]) -> Option<&'a mut Graph> {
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
pub(super) fn each_node_ids(graph: &Graph, ids: &mut Vec<NodeId>) {
    for (id, node) in &graph.nodes {
        ids.push(*id);
        if let NodeKind::Folder(folder) = &node.kind {
            each_node_ids(&folder.body.graph, ids);
        }
    }
}

/// Calls `change` on every node of the graph and of the folders inside it.
pub(super) fn each_node_mut(graph: &mut Graph, change: &mut impl FnMut(&mut Node)) {
    for node in graph.nodes.values_mut() {
        change(node);
        if let NodeKind::Folder(folder) = &mut node.kind {
            each_node_mut(&mut folder.body.graph, change);
        }
    }
}

pub(super) type Inputs = std::collections::BTreeMap<String, Binding<tool_api::Value>>;

/// The bindings of a node's inputs, whatever its kind.
pub(super) fn node_inputs_mut(node: &mut Node) -> &mut Inputs {
    match &mut node.kind {
        NodeKind::Tool(tool) => &mut tool.inputs,
        NodeKind::Folder(folder) => &mut folder.inputs,
        NodeKind::Block(block) => &mut block.inputs,
        NodeKind::Script(script) => &mut script.inputs,
    }
}

/// Calls `change` on every node of the program: the top level, the function block definitions
/// and the folders inside them.
pub(super) fn each_node_of_job_mut(job: &mut Job, change: &mut impl FnMut(&mut Node)) {
    each_node_mut(&mut job.graph, change);
    for block in job.blocks.values_mut() {
        each_node_mut(&mut block.body.graph, change);
    }
}

/// Adds a pin to a body, refusing an empty name or one already used on that side.
pub(super) fn add_pin_to(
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
pub(super) fn drop_pin_inside(body: &mut Subgraph, input: bool, name: &str) {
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
pub(super) fn drop_wires_from(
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
pub(super) fn drop_wires_from_everywhere(
    job: &mut Job,
    is_source: &dyn Fn(&Node) -> bool,
    output: &str,
) {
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
pub(super) enum Replacement {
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
pub(super) fn rewrite_binding<L>(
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
pub(super) fn rewrite_node(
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
pub(super) fn is_instance_of(node: &Node, block: BlockId) -> bool {
    matches!(&node.kind, NodeKind::Block(instance) if instance.block == block)
}

/// A name for a new pin that no pin of the list has.
pub(super) fn free_pin_name(base: &str, taken: &[Pin]) -> String {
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

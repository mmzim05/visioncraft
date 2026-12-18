use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use tool_api::{PortType, Registry, Value};

use crate::graph::{Binding, Graph, InputBinding, Job, Node, NodeKind, Pin, Subgraph, Trigger};
use crate::id::{BlockId, NodeId};

/// Something wrong with a job. A job with problems can still be saved and edited, but
/// the runtime refuses to run it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The node the problem is about, when there is one.
    pub node: Option<NodeId>,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

/// Checks a job against the installed tools and returns every problem found.
///
/// Checks: ids match their keys, every tool exists in the pinned version, inputs and
/// parameters exist and have the right types, wires point at real outputs of the same
/// graph and carry the same type, pins exist, wires do not form a loop, and function
/// blocks do not contain themselves. Tag bindings are not checked here, because the tag
/// table is not part of the job yet.
pub fn validate(job: &Job, registry: &Registry) -> Vec<Problem> {
    let mut checker = Checker {
        job,
        registry,
        problems: Vec::new(),
    };
    checker.tables();
    checker.trigger();
    checker.graph(&job.graph, &[]);
    for (key, block) in &job.blocks {
        if *key != block.id {
            checker.problem(
                None,
                format!("function block '{}' is stored under another id", block.name),
            );
        }
        checker.subgraph(&block.body, None);
    }
    checker.block_recursion();
    checker.problems
}

/// Where a binding is checked: the node it belongs to, its graph and the pins in reach.
struct Scope<'a> {
    node: Option<NodeId>,
    graph: &'a Graph,
    pins: &'a [Pin],
}

struct Checker<'a> {
    job: &'a Job,
    registry: &'a Registry,
    problems: Vec<Problem>,
}

/// The pins and outputs a node offers to wires.
fn output_pins<'a>(
    job: &'a Job,
    registry: &'a Registry,
    node: &'a Node,
) -> Vec<(&'a str, PortType)> {
    match &node.kind {
        NodeKind::Tool(tool) => registry
            .get(&tool.tool, tool.version)
            .map(|found| {
                let descriptor = found.descriptor();
                descriptor
                    .outputs
                    .iter()
                    .map(|port| (port.name.as_str(), port.port_type.clone()))
                    .collect()
            })
            .unwrap_or_default(),
        NodeKind::Block(block) => job
            .blocks
            .get(&block.block)
            .map(|found| {
                found
                    .body
                    .outputs
                    .iter()
                    .map(|pin| (pin.name.as_str(), pin.port_type.clone()))
                    .collect()
            })
            .unwrap_or_default(),
        NodeKind::Folder(folder) => folder
            .body
            .outputs
            .iter()
            .map(|pin| (pin.name.as_str(), pin.port_type.clone()))
            .collect(),
        NodeKind::Script(script) => script
            .output_pins
            .iter()
            .map(|pin| (pin.name.as_str(), pin.port_type.clone()))
            .collect(),
    }
}

impl Checker<'_> {
    fn problem(&mut self, node: Option<NodeId>, message: String) {
        self.problems.push(Problem { node, message });
    }

    fn graph(&mut self, graph: &Graph, pins: &[Pin]) {
        for (key, node) in &graph.nodes {
            if *key != node.id {
                self.problem(
                    Some(node.id),
                    format!("node '{}' is stored under another id", node.name),
                );
            }
            self.node(graph, pins, node);
        }
        self.wire_loops(graph);
    }

    fn subgraph(&mut self, body: &Subgraph, owner: Option<NodeId>) {
        let mut seen = BTreeSet::new();
        for pin in body.inputs.iter().chain(&body.outputs) {
            if !seen.insert(&pin.name) {
                self.problem(owner, format!("pin '{}' is declared twice", pin.name));
            }
        }
        self.graph(&body.graph, &body.inputs);
        for pin in &body.outputs {
            match body.output_bindings.get(&pin.name) {
                Some(binding) => {
                    let what = format!("output pin '{}'", pin.name);
                    let scope = Scope {
                        node: owner,
                        graph: &body.graph,
                        pins: &body.inputs,
                    };
                    self.input_binding(&scope, &what, binding, Some(&pin.port_type));
                }
                None => self.problem(owner, format!("output pin '{}' is not connected", pin.name)),
            }
        }
        for name in body.output_bindings.keys() {
            if !body.outputs.iter().any(|pin| &pin.name == name) {
                self.problem(owner, format!("'{name}' is not an output pin"));
            }
        }
    }

    /// Checks the tag table and the user-defined data types.
    /// The trigger must be possible: a timer needs a period, an edge needs a BOOL tag.
    fn trigger(&mut self) {
        match &self.job.trigger {
            Trigger::Timer { interval_ms: 0 } => {
                self.problem(
                    None,
                    "the timer trigger needs a period of at least 1 ms".to_owned(),
                );
            }
            Trigger::TagRising { tag } => {
                let is_bool = self.job.tags.get(tag).is_some_and(|found| {
                    found.data_type == crate::types::DataType::Scalar(PortType::Bool)
                });
                if !is_bool {
                    self.problem(
                        None,
                        "the tag-edge trigger needs a BOOL tag of this job".to_owned(),
                    );
                }
            }
            Trigger::Manual | Trigger::Continuous | Trigger::Timer { .. } => {}
        }
    }

    fn tables(&mut self) {
        for definition in self.job.types.values() {
            for member in &definition.members {
                if let Err(error) = member.data_type.port_type(&self.job.types) {
                    self.problem(
                        None,
                        format!(
                            "data type '{}', member '{}': {error}",
                            definition.name, member.name
                        ),
                    );
                }
            }
        }
        for message in self.job.tags.problems(&self.job.types) {
            self.problem(None, message);
        }
    }

    /// Checks the tags a node writes: the output exists and the types match.
    fn writes(&mut self, node: &Node) {
        let offered = output_pins(self.job, self.registry, node);
        for (output, tag_id) in &node.writes {
            let found = offered.iter().find(|(name, _)| name == output);
            let tag = self.job.tags.get(tag_id);
            match (found, tag) {
                (None, _) => self.problem(
                    Some(node.id),
                    format!("'{}' has no output '{output}' to write to a tag", node.name),
                ),
                (_, None) => self.problem(
                    Some(node.id),
                    format!(
                        "'{}' writes '{output}' to a tag that does not exist",
                        node.name
                    ),
                ),
                (Some((_, port_type)), Some(tag)) => match tag.data_type.port_type(&self.job.types)
                {
                    Ok(tag_type) if tag_type == *port_type => {}
                    Ok(tag_type) => self.problem(
                        Some(node.id),
                        format!(
                            "'{}' writes '{output}' ({port_type}) to tag '{}' ({tag_type})",
                            node.name, tag.name
                        ),
                    ),
                    Err(_) => {}
                },
            }
        }
    }

    fn node(&mut self, graph: &Graph, pins: &[Pin], node: &Node) {
        let id = Some(node.id);
        self.writes(node);
        let enabled_what = format!("enable setting of '{}'", node.name);
        let scope = Scope {
            node: id,
            graph,
            pins,
        };
        self.binding(
            &scope,
            &enabled_what,
            &node.enabled,
            Some(&PortType::Bool),
            |_| None,
        );
        // A node that is switched off for good never runs, so what it would need is not checked.
        if matches!(node.enabled, Binding::Literal(false)) {
            return;
        }
        match &node.kind {
            NodeKind::Tool(tool) => self.tool_node(graph, pins, node, tool),
            NodeKind::Block(instance) => {
                let Some(block) = self.job.blocks.get(&instance.block) else {
                    self.problem(
                        id,
                        format!("'{}' uses a function block that does not exist", node.name),
                    );
                    return;
                };
                self.pin_inputs(node, graph, pins, &instance.inputs, &block.body.inputs);
            }
            NodeKind::Folder(folder) => {
                self.pin_inputs(node, graph, pins, &folder.inputs, &folder.body.inputs);
                self.subgraph(&folder.body, id);
            }
            NodeKind::Script(script) => {
                for problem in
                    crate::script::script_pin_problems(&script.input_pins, &script.output_pins)
                {
                    self.problem(id, format!("'{}': {problem}", node.name));
                }
                if script.keeps_state
                    && script
                        .input_pins
                        .iter()
                        .chain(&script.output_pins)
                        .any(|pin| pin.name == crate::script::SCRIPT_STATE_NAME)
                {
                    self.problem(
                        id,
                        format!(
                            "'{}': a script that keeps state has a variable '{}' of its own, so no pin can have that name",
                            node.name,
                            crate::script::SCRIPT_STATE_NAME
                        ),
                    );
                }
                if let Some(ms) = script.time_limit_ms
                    && !(1..=crate::script::SCRIPT_TIME_LIMIT_MAX_MS).contains(&ms)
                {
                    self.problem(
                        id,
                        format!(
                            "'{}': the time limit of {ms} ms is out of range, use 1 to {} ms",
                            node.name,
                            crate::script::SCRIPT_TIME_LIMIT_MAX_MS
                        ),
                    );
                }
                self.pin_inputs(node, graph, pins, &script.inputs, &script.input_pins);
            }
        }
    }

    fn tool_node(
        &mut self,
        graph: &Graph,
        pins: &[Pin],
        node: &Node,
        tool: &crate::graph::ToolNode,
    ) {
        let id = Some(node.id);
        let Ok(found) = self.registry.get(&tool.tool, tool.version) else {
            self.problem(
                id,
                format!(
                    "'{}' needs tool {}@{}, which is not installed",
                    node.name, tool.tool, tool.version
                ),
            );
            return;
        };
        let descriptor = found.descriptor();
        for name in tool.inputs.keys() {
            if !descriptor.inputs.iter().any(|port| &port.name == name) {
                self.problem(id, format!("'{}' has no input '{name}'", node.name));
            }
        }
        for port in &descriptor.inputs {
            match tool.inputs.get(&port.name) {
                Some(binding) => {
                    let what = format!("input '{}' of '{}'", port.name, node.name);
                    let scope = Scope {
                        node: id,
                        graph,
                        pins,
                    };
                    self.input_binding(&scope, &what, binding, Some(&port.port_type));
                }
                None if port.optional => {}
                None => self.problem(
                    id,
                    format!("input '{}' of '{}' is not connected", port.name, node.name),
                ),
            }
        }
        for (name, binding) in &tool.params {
            let Some(spec) = descriptor.params.iter().find(|spec| &spec.name == name) else {
                self.problem(id, format!("'{}' has no parameter '{name}'", node.name));
                continue;
            };
            let what = format!("parameter '{name}' of '{}'", node.name);
            let scope = Scope {
                node: id,
                graph,
                pins,
            };
            self.binding(&scope, &what, binding, None, |_| None);
            if let Binding::Literal(value) = binding
                && let Err(error) = spec.check(value)
            {
                self.problem(id, format!("'{}': {error}", node.name));
            }
        }
    }

    /// Checks the bindings of a function block instance or a folder against its pins.
    fn pin_inputs(
        &mut self,
        node: &Node,
        graph: &Graph,
        pins: &[Pin],
        inputs: &BTreeMap<String, InputBinding>,
        wanted: &[Pin],
    ) {
        let id = Some(node.id);
        for name in inputs.keys() {
            if !wanted.iter().any(|pin| &pin.name == name) {
                self.problem(id, format!("'{}' has no input pin '{name}'", node.name));
            }
        }
        for pin in wanted {
            match inputs.get(&pin.name) {
                Some(binding) => {
                    let what = format!("input pin '{}' of '{}'", pin.name, node.name);
                    let scope = Scope {
                        node: id,
                        graph,
                        pins,
                    };
                    self.input_binding(&scope, &what, binding, Some(&pin.port_type));
                }
                None => self.problem(
                    id,
                    format!(
                        "input pin '{}' of '{}' is not connected",
                        pin.name, node.name
                    ),
                ),
            }
        }
    }

    fn input_binding(
        &mut self,
        scope: &Scope,
        what: &str,
        binding: &InputBinding,
        expected: Option<&PortType>,
    ) {
        self.binding(
            scope,
            what,
            binding,
            expected,
            |value: &Value| match value {
                Value::Image(_) => None,
                other => Some(other.port_type()),
            },
        );
        if let Binding::Literal(Value::Image(_)) = binding {
            self.problem(
                scope.node,
                format!("{what}: an image cannot be a saved literal"),
            );
        }
    }

    /// Checks one binding. `literal_type` gives the type of a literal, when it has one.
    fn binding<Literal>(
        &mut self,
        scope: &Scope,
        what: &str,
        binding: &Binding<Literal>,
        expected: Option<&PortType>,
        literal_type: impl Fn(&Literal) -> Option<PortType>,
    ) {
        let found = match binding {
            Binding::Literal(literal) => literal_type(literal),
            Binding::Tag(id) => match self.job.tags.get(id) {
                Some(tag) => match tag.data_type.port_type(&self.job.types) {
                    Ok(port_type) => Some(port_type),
                    Err(error) => {
                        self.problem(
                            scope.node,
                            format!("{what} reads tag '{}': {error}", tag.name),
                        );
                        None
                    }
                },
                None => {
                    self.problem(
                        scope.node,
                        format!("{what} reads a tag that does not exist"),
                    );
                    None
                }
            },
            Binding::Pin(name) => match scope.pins.iter().find(|pin| &pin.name == name) {
                Some(pin) => Some(pin.port_type.clone()),
                None => {
                    let message = format!("{what} reads pin '{name}', which does not exist here");
                    self.problem(scope.node, message);
                    None
                }
            },
            Binding::Wire {
                node: source,
                output,
            } => match scope.graph.nodes.get(source) {
                None => {
                    let message = format!("{what} is wired to a node that is not in this graph");
                    self.problem(scope.node, message);
                    None
                }
                Some(source_node) => {
                    let offered = output_pins(self.job, self.registry, source_node);
                    let port_type = offered.into_iter().find(|(name, _)| name == output);
                    if port_type.is_none() {
                        let message = format!(
                            "{what} is wired to '{}', which has no output '{output}'",
                            source_node.name
                        );
                        self.problem(scope.node, message);
                    }
                    port_type.map(|(_, port_type)| port_type)
                }
            },
        };
        if let (Some(expected), Some(found)) = (expected, found)
            && *expected != found
        {
            self.problem(
                scope.node,
                format!("{what} needs {expected} but gets {found}"),
            );
        }
    }

    /// Reports wires that lead back to where they started.
    fn wire_loops(&mut self, graph: &Graph) {
        #[derive(Clone, Copy, PartialEq)]
        enum Mark {
            Visiting,
            Done,
        }
        let mut marks: BTreeMap<NodeId, Mark> = BTreeMap::new();
        for start in graph.nodes.keys() {
            if marks.contains_key(start) {
                continue;
            }
            let mut stack = vec![(*start, wire_sources_in(graph, *start), 0usize)];
            marks.insert(*start, Mark::Visiting);
            while let Some((current, sources, next)) = stack.pop() {
                let Some(source) = sources.get(next).copied() else {
                    marks.insert(current, Mark::Done);
                    continue;
                };
                stack.push((current, sources, next + 1));
                match marks.get(&source) {
                    Some(Mark::Visiting) => {
                        let name = graph
                            .nodes
                            .get(&source)
                            .map_or("?", |node| node.name.as_str());
                        self.problem(Some(source), format!("wires form a loop through '{name}'"));
                    }
                    Some(Mark::Done) => {}
                    None => {
                        marks.insert(source, Mark::Visiting);
                        stack.push((source, wire_sources_in(graph, source), 0));
                    }
                }
            }
        }
    }

    /// Reports function blocks that contain themselves, directly or through others.
    fn block_recursion(&mut self) {
        for start in self.job.blocks.keys() {
            let mut seen = BTreeSet::new();
            let mut pending = self.blocks_used_by(*start);
            while let Some(next) = pending.pop() {
                if next == *start {
                    let name = self
                        .job
                        .blocks
                        .get(start)
                        .map_or("?", |block| block.name.as_str());
                    self.problem(None, format!("function block '{name}' contains itself"));
                    break;
                }
                if seen.insert(next) {
                    pending.extend(self.blocks_used_by(next));
                }
            }
        }
    }

    fn blocks_used_by(&self, id: BlockId) -> Vec<BlockId> {
        fn collect(graph: &Graph, found: &mut Vec<BlockId>) {
            for node in graph.nodes.values() {
                match &node.kind {
                    NodeKind::Block(instance) => found.push(instance.block),
                    NodeKind::Folder(folder) => collect(&folder.body.graph, found),
                    NodeKind::Tool(_) | NodeKind::Script(_) => {}
                }
            }
        }
        let mut found = Vec::new();
        if let Some(block) = self.job.blocks.get(&id) {
            collect(&block.body.graph, &mut found);
        }
        found
    }
}

fn wire_sources_in(graph: &Graph, id: NodeId) -> Vec<NodeId> {
    graph
        .nodes
        .get(&id)
        .map(|node| {
            node.wire_sources()
                .into_iter()
                .filter(|source| graph.nodes.contains_key(source))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tool_api::{
        Descriptor, Environment, ParamSpec, ParamValue, Params, PortSpec, Tool, ToolError,
        ToolOutput, Values,
    };

    use super::*;
    use crate::graph::{BlockNode, FolderNode, FunctionBlock, ToolNode};

    struct Scale(Descriptor);

    impl Tool for Scale {
        fn descriptor(&self) -> &Descriptor {
            &self.0
        }

        fn run(
            &self,
            _: &Values,
            _: &Params,
            _: &dyn Environment,
        ) -> Result<ToolOutput, ToolError> {
            Ok(ToolOutput::default())
        }
    }

    fn registry() -> Result<Registry, ToolError> {
        let mut registry = Registry::new();
        registry.register(Arc::new(Scale(Descriptor {
            id: "math.scale".to_owned(),
            version: 1,
            name: "Scale".to_owned(),
            category: "Math".to_owned(),
            keywords: Vec::new(),
            inputs: vec![PortSpec::required("value", PortType::LReal)],
            outputs: vec![PortSpec::required("result", PortType::LReal)],
            params: vec![ParamSpec::number("factor", "Factor", 0.0, 10.0, 1.0)],
            sheet: Vec::new(),
            changelog: String::new(),
        })))?;
        Ok(registry)
    }

    fn scale_node(name: &str, value: InputBinding) -> Node {
        let mut tool = ToolNode {
            tool: "math.scale".to_owned(),
            version: 1,
            ..ToolNode::default()
        };
        tool.inputs.insert("value".to_owned(), value);
        Node::new(name, NodeKind::Tool(tool))
    }

    fn wire(node: NodeId) -> InputBinding {
        Binding::Wire {
            node,
            output: "result".to_owned(),
        }
    }

    fn messages(job: &Job) -> Result<Vec<String>, ToolError> {
        Ok(validate(job, &registry()?)
            .into_iter()
            .map(|problem| problem.message)
            .collect())
    }

    #[test]
    fn a_node_switched_off_is_not_asked_for_its_inputs() -> Result<(), ToolError> {
        let mut job = Job::new("off");
        let mut node = scale_node("open", Binding::Literal(Value::LReal(1.0)));
        if let NodeKind::Tool(tool) = &mut node.kind {
            tool.inputs.clear();
        }
        assert!(
            messages(&{
                let mut with = job.clone();
                with.graph.add(node.clone());
                with
            })?
            .iter()
            .any(|m| m.contains("is not connected"))
        );
        node.enabled = Binding::Literal(false);
        job.graph.add(node);
        assert_eq!(messages(&job)?, Vec::<String>::new());
        Ok(())
    }

    #[test]
    fn a_good_job_has_no_problems() -> Result<(), ToolError> {
        let mut job = Job::new("good");
        let first = job
            .graph
            .add(scale_node("first", Binding::Literal(Value::LReal(1.0))));
        job.graph.add(scale_node("second", wire(first)));
        assert_eq!(messages(&job)?, Vec::<String>::new());
        Ok(())
    }

    #[test]
    fn reports_unknown_tools_missing_inputs_and_bad_params() -> Result<(), ToolError> {
        let mut job = Job::new("bad");
        let mut ghost = ToolNode {
            tool: "nothing".to_owned(),
            version: 1,
            ..ToolNode::default()
        };
        ghost.inputs.clear();
        job.graph.add(Node::new("ghost", NodeKind::Tool(ghost)));
        let mut open = ToolNode {
            tool: "math.scale".to_owned(),
            version: 1,
            ..ToolNode::default()
        };
        open.params.insert(
            "factor".to_owned(),
            Binding::Literal(ParamValue::Number(99.0)),
        );
        open.params.insert(
            "speed".to_owned(),
            Binding::Literal(ParamValue::Number(1.0)),
        );
        job.graph.add(Node::new("open", NodeKind::Tool(open)));
        let found = messages(&job)?;
        assert!(
            found.iter().any(|m| m.contains("not installed")),
            "{found:?}"
        );
        assert!(
            found
                .iter()
                .any(|m| m.contains("'value' of 'open' is not connected")),
            "{found:?}"
        );
        assert!(found.iter().any(|m| m.contains("99")), "{found:?}");
        assert!(
            found.iter().any(|m| m.contains("no parameter 'speed'")),
            "{found:?}"
        );
        Ok(())
    }

    #[test]
    fn reports_type_mismatches_and_bad_wires() -> Result<(), ToolError> {
        let mut job = Job::new("types");
        job.graph
            .add(scale_node("literal", Binding::Literal(Value::Bool(true))));
        let stranger = NodeId::new();
        job.graph.add(scale_node("lost", wire(stranger)));
        let first = job
            .graph
            .add(scale_node("first", Binding::Literal(Value::LReal(1.0))));
        job.graph.add(scale_node(
            "wrong output",
            Binding::Wire {
                node: first,
                output: "nope".to_owned(),
            },
        ));
        let found = messages(&job)?;
        assert!(
            found
                .iter()
                .any(|m| m.contains("needs LREAL but gets BOOL")),
            "{found:?}"
        );
        assert!(
            found.iter().any(|m| m.contains("not in this graph")),
            "{found:?}"
        );
        assert!(
            found.iter().any(|m| m.contains("no output 'nope'")),
            "{found:?}"
        );
        Ok(())
    }

    #[test]
    fn reports_wire_loops() -> Result<(), ToolError> {
        let mut job = Job::new("loop");
        let mut first = scale_node("first", Binding::Literal(Value::LReal(0.0)));
        let second = scale_node("second", wire(first.id));
        if let NodeKind::Tool(tool) = &mut first.kind {
            tool.inputs.insert("value".to_owned(), wire(second.id));
        }
        job.graph.add(first);
        job.graph.add(second);
        assert!(messages(&job)?.iter().any(|m| m.contains("loop")));
        Ok(())
    }

    #[test]
    fn checks_function_blocks_and_pins() -> Result<(), ToolError> {
        let pin = Pin {
            name: "in".to_owned(),
            port_type: PortType::LReal,
        };
        let out = Pin {
            name: "out".to_owned(),
            port_type: PortType::LReal,
        };
        let mut body = Subgraph {
            inputs: vec![pin],
            outputs: vec![out],
            ..Subgraph::default()
        };
        let inner = body
            .graph
            .add(scale_node("inner", Binding::Pin("in".to_owned())));
        body.output_bindings.insert("out".to_owned(), wire(inner));
        let block = FunctionBlock {
            id: BlockId::new(),
            name: "Twice".to_owned(),
            body,
        };
        let block_id = block.id;
        let mut job = Job::new("blocks");
        job.blocks.insert(block.id, block);
        let mut instance = BlockNode {
            block: block_id,
            inputs: Default::default(),
        };
        instance
            .inputs
            .insert("in".to_owned(), Binding::Literal(Value::LReal(2.0)));
        job.graph.add(Node::new("use", NodeKind::Block(instance)));
        assert_eq!(messages(&job)?, Vec::<String>::new());

        let missing = BlockNode {
            block: block_id,
            inputs: Default::default(),
        };
        job.graph.add(Node::new("empty", NodeKind::Block(missing)));
        assert!(
            messages(&job)?
                .iter()
                .any(|m| m.contains("input pin 'in' of 'empty' is not connected"))
        );
        Ok(())
    }

    #[test]
    fn a_pin_outside_a_block_is_a_problem() -> Result<(), ToolError> {
        let mut job = Job::new("pin");
        job.graph
            .add(scale_node("stray", Binding::Pin("in".to_owned())));
        assert!(
            messages(&job)?
                .iter()
                .any(|m| m.contains("pin 'in', which does not exist"))
        );
        Ok(())
    }

    #[test]
    fn unconnected_output_pins_and_folders_are_checked() -> Result<(), ToolError> {
        let body = Subgraph {
            outputs: vec![Pin {
                name: "out".to_owned(),
                port_type: PortType::LReal,
            }],
            ..Subgraph::default()
        };
        let mut job = Job::new("folder");
        job.graph.add(Node::new(
            "folder",
            NodeKind::Folder(FolderNode {
                inputs: Default::default(),
                body,
            }),
        ));
        assert!(
            messages(&job)?
                .iter()
                .any(|m| m.contains("output pin 'out' is not connected"))
        );
        Ok(())
    }

    #[test]
    fn a_function_block_cannot_contain_itself() -> Result<(), ToolError> {
        let id = BlockId::new();
        let mut body = Subgraph::default();
        body.graph.add(Node::new(
            "again",
            NodeKind::Block(BlockNode {
                block: id,
                inputs: Default::default(),
            }),
        ));
        let mut job = Job::new("recursion");
        job.blocks.insert(
            id,
            FunctionBlock {
                id,
                name: "Loop".to_owned(),
                body,
            },
        );
        assert!(
            messages(&job)?
                .iter()
                .any(|m| m.contains("contains itself"))
        );
        Ok(())
    }

    #[test]
    fn checks_tag_bindings_and_tag_writes() -> Result<(), ToolError> {
        use crate::tags::Tag;
        use crate::types::DataType;

        let tag = |name: &str, port_type: PortType| Tag {
            id: crate::id::TagId::new(),
            name: name.to_owned(),
            folder: None,
            data_type: DataType::Scalar(port_type),
            retentive: false,
            initial: None,
            comment: String::new(),
        };
        let number = tag("Number", PortType::LReal);
        let flag = tag("Flag", PortType::Bool);
        let (number_id, flag_id) = (number.id, flag.id);
        let mut job = Job::new("tags");
        job.tags.tags.insert(number.id, number);
        job.tags.tags.insert(flag.id, flag);
        let mut good = scale_node("good", Binding::Tag(number_id));
        good.writes.insert("result".to_owned(), number_id);
        job.graph.add(good);
        assert_eq!(messages(&job)?, Vec::<String>::new());

        job.graph.add(scale_node("wrong", Binding::Tag(flag_id)));
        job.graph
            .add(scale_node("lost", Binding::Tag(crate::id::TagId::new())));
        let mut bad_write = scale_node("bad write", number_wire());
        bad_write.writes.insert("result".to_owned(), flag_id);
        bad_write.writes.insert("nothing".to_owned(), number_id);
        job.graph.add(bad_write);
        let found = messages(&job)?;
        assert!(
            found
                .iter()
                .any(|m| m.contains("needs LREAL but gets BOOL")),
            "{found:?}"
        );
        assert!(
            found
                .iter()
                .any(|m| m.contains("reads a tag that does not exist")),
            "{found:?}"
        );
        assert!(
            found
                .iter()
                .any(|m| m.contains("writes 'result' (LREAL) to tag 'Flag' (BOOL)")),
            "{found:?}"
        );
        assert!(
            found.iter().any(|m| m.contains("no output 'nothing'")),
            "{found:?}"
        );
        Ok(())
    }

    fn number_wire() -> InputBinding {
        Binding::Literal(Value::LReal(1.0))
    }

    #[test]
    fn a_trigger_must_be_possible() {
        use crate::id::TagId;
        use crate::tags::Tag;
        use crate::types::DataType;
        let registry = Registry::new();
        let mut job = Job::new("triggers");
        assert!(
            validate(&job, &registry).is_empty(),
            "manual is always fine"
        );
        job.trigger = Trigger::Timer { interval_ms: 0 };
        assert_eq!(validate(&job, &registry).len(), 1);
        job.trigger = Trigger::Timer { interval_ms: 20 };
        assert!(validate(&job, &registry).is_empty());
        // An edge needs a BOOL tag that exists in the job.
        let flag = TagId::new();
        job.trigger = Trigger::TagRising { tag: flag };
        assert_eq!(validate(&job, &registry).len(), 1, "no such tag");
        let make = |port_type| Tag {
            id: flag,
            name: "Go".to_owned(),
            folder: None,
            data_type: DataType::Scalar(port_type),
            retentive: false,
            initial: None,
            comment: String::new(),
        };
        job.tags.tags.insert(flag, make(PortType::Real));
        assert_eq!(validate(&job, &registry).len(), 1, "not a BOOL");
        job.tags.tags.insert(flag, make(PortType::Bool));
        assert!(validate(&job, &registry).is_empty());
    }
}

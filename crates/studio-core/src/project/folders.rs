//! Folders: making one, grouping nodes into one and its pins.

use super::*;

impl Project {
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
}

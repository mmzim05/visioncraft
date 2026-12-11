//! Tool nodes and wires: adding a node, connecting, disconnecting and removing.

use super::*;

impl Project {
    pub(super) fn node_mut(&mut self, id: NodeId) -> Result<&mut Node, EditError> {
        self.graph_mut()
            .nodes
            .get_mut(&id)
            .ok_or_else(|| EditError::Unknown("the node".to_owned()))
    }

    pub(super) fn folder_body_mut(&mut self, id: NodeId) -> Result<&mut Subgraph, EditError> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::Folder(folder) => Ok(&mut folder.body),
            _ => Err(EditError::Unknown("the folder".to_owned())),
        }
    }

    /// The tools with an input that a wire of type `from` can reach, one entry per tool (its first
    /// such input), by category and name. For the menu of a wire dropped on the canvas.
    #[must_use]
    pub fn tools_with_input(&self, from: &PortType) -> Vec<ToolSocket> {
        self.sockets(|descriptor| {
            descriptor
                .inputs
                .iter()
                .find(|port| Self::check_types(from, &port.port_type).is_ok())
                .map(|port| port.name.clone())
        })
    }

    /// The tools with an output that can feed an input of type `to`, one entry per tool (its first
    /// such output), by category and name.
    #[must_use]
    pub fn tools_with_output(&self, to: &PortType) -> Vec<ToolSocket> {
        self.sockets(|descriptor| {
            descriptor
                .outputs
                .iter()
                .find(|port| Self::check_types(&port.port_type, to).is_ok())
                .map(|port| port.name.clone())
        })
    }

    fn sockets(&self, port: impl Fn(&tool_api::Descriptor) -> Option<String>) -> Vec<ToolSocket> {
        let mut found: Vec<ToolSocket> = self
            .tools
            .descriptors()
            .filter_map(|descriptor| {
                Some(ToolSocket {
                    tool: descriptor.id.clone(),
                    name: descriptor.name.clone(),
                    category: descriptor.category.clone(),
                    port: port(descriptor)?,
                })
            })
            .collect();
        found.sort_by(|a, b| (&a.category, &a.name).cmp(&(&b.category, &b.name)));
        found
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
    pub(super) fn tool_node(&self, tool_id: &str) -> Result<Node, EditError> {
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
    pub(super) fn output_type(&self, node: NodeId, output: &str) -> Result<PortType, EditError> {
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
    pub(super) fn input_type(&self, node: NodeId, input: &str) -> Result<PortType, EditError> {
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
    pub(super) fn inputs_of_mut(node: &mut Node) -> Option<&mut Inputs> {
        Some(node_inputs_mut(node))
    }

    /// The pins and nodes of the open folder or function block, to change; `None` at the top
    /// level.
    pub(super) fn scope_body_mut(&mut self) -> Option<&mut Subgraph> {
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

    pub(super) fn bind_input(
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

    pub(super) fn check_types(from: &PortType, to: &PortType) -> Result<(), EditError> {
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
}

//! Editing script nodes: their code, time limit, state and pins.

use super::*;

impl Project {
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

    pub(super) fn script_mut(
        &mut self,
        id: NodeId,
    ) -> Result<&mut visioncore::ScriptNode, EditError> {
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

    /// Sets whether a script node keeps state between scans (see `ScriptNode::keeps_state`).
    ///
    /// # Errors
    ///
    /// [`EditError::Unknown`] when the node is not a script node here, or a pin is already called
    /// `state`, which a script that keeps state uses for its own variable.
    pub fn set_script_keeps_state(&mut self, id: NodeId, keeps: bool) -> Result<(), EditError> {
        let script = self.script_mut(id)?;
        if keeps
            && script
                .input_pins
                .iter()
                .chain(&script.output_pins)
                .any(|pin| pin.name == visioncore::SCRIPT_STATE_NAME)
        {
            return Err(EditError::Invalid(format!(
                "a pin is called '{}': rename it first, a script that keeps state has a variable of that name",
                visioncore::SCRIPT_STATE_NAME
            )));
        }
        script.keeps_state = keeps;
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
        if script.keeps_state && pin.name == visioncore::SCRIPT_STATE_NAME {
            return Err(EditError::Invalid(format!(
                "'{}' is the variable that holds the state of this script",
                visioncore::SCRIPT_STATE_NAME
            )));
        }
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
}

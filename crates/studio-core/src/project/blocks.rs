//! Function blocks: their definitions, instances, pins and export and import.

use super::*;

impl Project {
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
}

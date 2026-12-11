//! Tags, tag writes and parameters.

use super::*;

impl Project {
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

    /// Adds a tag of the type of a node's output, named after the node and the output, and makes
    /// the node write that output to it. Gives the new tag.
    ///
    /// # Errors
    ///
    /// The node or the output does not exist, or the output is an image, which a tag cannot hold.
    pub fn add_tag_for_output(&mut self, node: NodeId, output: &str) -> Result<TagId, EditError> {
        let output_type = self.output_type(node, output)?;
        let node_name = self
            .graph()
            .nodes
            .get(&node)
            .map(|found| found.name.clone())
            .ok_or_else(|| EditError::Unknown("the node".to_owned()))?;
        let wanted = format!("{node_name} {output}");
        let taken = |name: &str| self.job.tags.tags.values().any(|tag| tag.name == name);
        let mut name = wanted.clone();
        let mut number = 1;
        while taken(&name) {
            number += 1;
            name = format!("{wanted} {number}");
        }
        let tag = self.add_tag(&name, output_type);
        if let Err(error) = self.set_write(node, output, Some(tag)) {
            // An output a tag cannot hold (an image): the new tag is taken back.
            self.job.tags.tags.remove(&tag);
            return Err(error);
        }
        Ok(tag)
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
}

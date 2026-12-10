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

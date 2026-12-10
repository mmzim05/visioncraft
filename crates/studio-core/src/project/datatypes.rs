//! User data types: defining, using and removing them.

use super::*;

impl Project {
    /// Adds an empty user data type.
    pub fn add_data_type(&mut self, name: &str) -> visioncore::DataTypeId {
        let definition = visioncore::UserDataType {
            id: visioncore::DataTypeId::new(),
            name: name.to_owned(),
            members: Vec::new(),
        };
        let id = definition.id;
        self.job.types.insert(id, definition);
        id
    }

    /// Whether a tag or another data type uses the user data type.
    #[must_use]
    pub fn data_type_in_use(&self, id: visioncore::DataTypeId) -> bool {
        self.job
            .tags
            .tags
            .values()
            .any(|tag| mentions(&tag.data_type, id))
            || self
                .job
                .types
                .values()
                .filter(|other| other.id != id)
                .any(|other| {
                    other
                        .members
                        .iter()
                        .any(|member| mentions(&member.data_type, id))
                })
    }

    /// Removes a user data type.
    ///
    /// # Errors
    ///
    /// [`EditError::Invalid`] when a tag or another data type still uses it.
    pub fn remove_data_type(&mut self, id: visioncore::DataTypeId) -> Result<(), EditError> {
        if self.data_type_in_use(id) {
            return Err(EditError::Invalid(
                "a tag or another data type uses this data type".to_owned(),
            ));
        }
        self.job.types.remove(&id);
        Ok(())
    }

    /// Adds a member to a user data type, a DINT at first.
    ///
    /// # Errors
    ///
    /// [`EditError::Unknown`] when there is no such data type.
    pub fn add_member(&mut self, id: visioncore::DataTypeId) -> Result<(), EditError> {
        let definition = self
            .job
            .types
            .get_mut(&id)
            .ok_or_else(|| EditError::Unknown("the data type".to_owned()))?;
        let mut number = definition.members.len() + 1;
        let mut name = format!("Member {number}");
        while definition.members.iter().any(|member| member.name == name) {
            number += 1;
            name = format!("Member {number}");
        }
        definition.members.push(visioncore::Member {
            name,
            data_type: DataType::Scalar(PortType::Integer(IntKind::DInt)),
            default: None,
            comment: String::new(),
        });
        Ok(())
    }

    /// Problems with the data types and tags, in words: what the runtime would refuse to start
    /// with. Empty when there are none.
    #[must_use]
    pub fn data_type_problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        for definition in self.job.types.values() {
            let mut seen = std::collections::BTreeSet::new();
            for member in &definition.members {
                if !seen.insert(member.name.as_str()) {
                    problems.push(format!(
                        "{}: the member name {} is used twice",
                        definition.name, member.name
                    ));
                }
                if let Err(error) = member.data_type.port_type(&self.job.types) {
                    problems.push(format!("{}.{}: {error}", definition.name, member.name));
                }
            }
        }
        problems
    }
}

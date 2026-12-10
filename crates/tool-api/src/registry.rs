use std::collections::BTreeMap;
use std::sync::Arc;

use crate::error::ToolError;
use crate::params::Params;
use crate::tool::{Descriptor, Tool};

/// The installed tools, keyed by tool id and version.
///
/// A job pins an exact version, so several versions of one tool can be registered
/// side by side.
#[derive(Clone, Default)]
pub struct Registry {
    tools: BTreeMap<(String, u32), Arc<dyn Tool>>,
}

impl Registry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a tool. Fails when the same id and version are already registered.
    pub fn register(&mut self, tool: Arc<dyn Tool>) -> Result<(), ToolError> {
        let descriptor = tool.descriptor();
        descriptor.validate()?;
        let key = (descriptor.id.clone(), descriptor.version);
        if self.tools.contains_key(&key) {
            return Err(ToolError::DuplicateTool(format!("{}@{}", key.0, key.1)));
        }
        self.tools.insert(key, tool);
        Ok(())
    }

    /// The tool with this exact id and version.
    pub fn get(&self, id: &str, version: u32) -> Result<&Arc<dyn Tool>, ToolError> {
        self.tools
            .get(&(id.to_owned(), version))
            .ok_or_else(|| ToolError::UnknownTool(format!("{id}@{version}")))
    }

    /// The newest registered version of a tool.
    pub fn latest(&self, id: &str) -> Result<&Arc<dyn Tool>, ToolError> {
        self.tools
            .range((id.to_owned(), 0)..=(id.to_owned(), u32::MAX))
            .next_back()
            .map(|(_, tool)| tool)
            .ok_or_else(|| ToolError::UnknownTool(id.to_owned()))
    }

    /// The descriptors of every registered tool version, ordered by id and version.
    pub fn descriptors(&self) -> impl Iterator<Item = &Descriptor> {
        self.tools.values().map(|tool| tool.descriptor())
    }

    /// Upgrades parameters saved by `from_version` to the newest version of the tool.
    ///
    /// Returns the newest version together with the converted parameters.
    pub fn upgrade(
        &self,
        id: &str,
        from_version: u32,
        params: Params,
    ) -> Result<(u32, Params), ToolError> {
        let newest = self.latest(id)?;
        let migrated = newest.migrate(from_version, params)?;
        Ok((newest.descriptor().version, migrated))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool::tests::Scale;

    fn registry_with_two_versions() -> Result<Registry, ToolError> {
        let mut registry = Registry::new();
        registry.register(Arc::new(Scale::new(1, false)))?;
        registry.register(Arc::new(Scale::new(2, false)))?;
        Ok(registry)
    }

    #[test]
    fn keeps_versions_side_by_side() -> Result<(), ToolError> {
        let registry = registry_with_two_versions()?;
        assert_eq!(registry.get("test.scale", 1)?.descriptor().version, 1);
        assert_eq!(registry.latest("test.scale")?.descriptor().version, 2);
        assert_eq!(registry.descriptors().count(), 2);
        Ok(())
    }

    #[test]
    fn rejects_duplicates_and_unknown_tools() -> Result<(), ToolError> {
        let mut registry = registry_with_two_versions()?;
        assert!(matches!(
            registry.register(Arc::new(Scale::new(2, false))),
            Err(ToolError::DuplicateTool(_))
        ));
        assert!(matches!(
            registry.get("test.scale", 9),
            Err(ToolError::UnknownTool(_))
        ));
        assert!(matches!(
            registry.latest("nope"),
            Err(ToolError::UnknownTool(_))
        ));
        Ok(())
    }

    #[test]
    fn upgrade_uses_the_newest_tools_migration() -> Result<(), ToolError> {
        let registry = registry_with_two_versions()?;
        let (version, _) = registry.upgrade("test.scale", 2, Params::new())?;
        assert_eq!(version, 2);
        // The test tool has no migration from version 1.
        assert!(registry.upgrade("test.scale", 1, Params::new()).is_err());
        Ok(())
    }

    #[test]
    fn rejects_an_invalid_descriptor() {
        let mut registry = Registry::new();
        let mut tool = Scale::new(1, false);
        tool.descriptor_mut().sheet[0].output = "nothing".to_owned();
        assert!(matches!(
            registry.register(Arc::new(tool)),
            Err(ToolError::Contract(_))
        ));
    }
}

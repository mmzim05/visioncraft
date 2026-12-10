//! The built-in VisionCraft tools, registered in one call. The list is every `tool-*` dependency
//! in `Cargo.toml` (see `build.rs`).

use tool_api::{Registry, ToolError};

/// Registers every built-in tool in the registry.
pub fn register_all(registry: &mut Registry) -> Result<(), ToolError> {
    for tool in include!(concat!(env!("OUT_DIR"), "/tools.rs")) {
        registry.register(tool)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_registers_with_a_valid_descriptor() -> Result<(), ToolError> {
        let mut registry = Registry::new();
        register_all(&mut registry)?;
        for descriptor in registry.descriptors() {
            descriptor.validate()?;
            assert!(descriptor.id.starts_with("vision."), "{}", descriptor.id);
            assert!(
                !descriptor.changelog.is_empty(),
                "{} has no changelog",
                descriptor.id
            );
        }
        Ok(())
    }

    #[test]
    fn every_tool_crate_in_the_tools_folder_is_registered() -> Result<(), ToolError> {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools");
        let crates = std::fs::read_dir(folder)
            .map_err(|error| ToolError::Failed(error.to_string()))?
            .filter_map(Result::ok)
            .filter(|entry| entry.path().join("Cargo.toml").exists())
            .count();
        let mut registry = Registry::new();
        register_all(&mut registry)?;
        assert_eq!(
            registry.descriptors().count(),
            crates,
            "add the tool crate to crates/visiontools/Cargo.toml (scripts/new-tool.sh does)"
        );
        Ok(())
    }
}

//! The built-in VisionCraft tools, registered in one call.

use tool_api::{Registry, ToolError};

/// Registers every built-in tool in the registry.
pub fn register_all(registry: &mut Registry) -> Result<(), ToolError> {
    for tool in [
        tool_acquire::tool(),
        tool_arithmetic::tool(),
        tool_blob::tool(),
        tool_blur::tool(),
        tool_calibrate::tool(),
        tool_caliper::tool(),
        tool_compare::tool(),
        tool_convert::tool(),
        tool_convolve::tool(),
        tool_crop::tool(),
        tool_edge_points::tool(),
        tool_equalize::tool(),
        tool_find_circle::tool(),
        tool_find_line::tool(),
        tool_fit::tool(),
        tool_fixture::tool(),
        tool_golden_compare::tool(),
        tool_id::tool(),
        tool_log::tool(),
        tool_logic::tool(),
        tool_math::tool(),
        tool_morphology::tool(),
        tool_pattern_match::tool(),
        tool_pattern_match_edge::tool(),
        tool_pixel_map::tool(),
        tool_region::tool(),
        tool_region_stats::tool(),
        tool_resize::tool(),
        tool_rotate::tool(),
        tool_sobel::tool(),
        tool_threshold::tool(),
        tool_transform::tool(),
    ] {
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
        assert_eq!(registry.descriptors().count(), 32);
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
            "add the new tool crate to crates/visiontools/Cargo.toml and register_all"
        );
        Ok(())
    }
}

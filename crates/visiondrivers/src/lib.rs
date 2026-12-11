//! The built-in VisionCraft drivers, registered in one call. The list is every `driver-*`
//! dependency in `Cargo.toml` (see `build.rs`); each driver crate has a `driver()` that gives an
//! `Arc<dyn CameraDriver>` or an `Arc<dyn ProtocolDriver>`.

use driver_api::{DriverError, DriverRegistry};

/// Registers every built-in driver in the registry.
///
/// # Errors
///
/// A driver has an invalid descriptor, or one is registered twice.
pub fn register_all(registry: &mut DriverRegistry) -> Result<(), DriverError> {
    for driver in include!(concat!(env!("OUT_DIR"), "/drivers.rs")) {
        registry.add(driver)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_driver_registers_with_a_valid_descriptor() -> Result<(), DriverError> {
        let mut registry = DriverRegistry::new();
        register_all(&mut registry)?;
        assert!(registry.get(driver_file_camera::ID, 1).is_ok());
        assert!(registry.protocol(driver_modbus_tcp::ID, 1).is_ok());
        Ok(())
    }

    #[test]
    fn every_driver_crate_in_the_drivers_folder_is_registered() -> Result<(), DriverError> {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../drivers");
        let crates = std::fs::read_dir(folder)
            .map_err(|error| DriverError::Config(error.to_string()))?
            .filter_map(Result::ok)
            .filter(|entry| entry.path().join("Cargo.toml").exists())
            .count();
        let mut registry = DriverRegistry::new();
        register_all(&mut registry)?;
        assert_eq!(
            registry.descriptors().count(),
            crates,
            "add the driver crate to crates/visiondrivers/Cargo.toml (scripts/new-driver.sh does)"
        );
        Ok(())
    }
}

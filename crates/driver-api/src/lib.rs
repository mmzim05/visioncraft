//! The contract between the VisionCraft runtime and its device drivers.
//!
//! It is separate from `tool-api` because drivers are stateful and do I/O, while tools are
//! pure functions. A driver describes itself with a [`DriverDescriptor`]: the settings that
//! open a device (its address, say) and the settings a program may change while it runs
//! (exposure, gain). The studio builds its panels from those schemas, so a new driver needs
//! no editor code.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tool_api::{Image, ParamSpec, Params, PortType, Value};

/// What can go wrong when opening a device or reading from it.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum DriverError {
    /// A setting or an image was refused by `tool-api` (a missing name, a value out of range).
    #[error("{0}")]
    Tool(#[from] tool_api::ToolError),
    /// The configuration is wrong: an unknown or invalid setting.
    #[error("configuration: {0}")]
    Config(String),
    /// The device could not be reached or failed.
    #[error("device: {0}")]
    Device(String),
    /// The device did not deliver in time.
    #[error("the device did not deliver in time")]
    Timeout,
    /// A source with a fixed end, such as a folder of images, has no more data.
    #[error("the source has no more data")]
    Exhausted,
}

/// What a driver and its schemas look like to the studio.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DriverDescriptor {
    /// Stable id, the same for every version of the driver.
    pub id: String,
    /// Version of this driver. A device configuration pins the exact version.
    pub version: u32,
    /// Name the studio shows.
    pub name: String,
    /// Settings that open a device, for example a path or an address.
    pub config: Vec<ParamSpec>,
    /// Settings a program may change while it runs, for example exposure and gain.
    pub settings: Vec<ParamSpec>,
    /// For a protocol driver: the fields of the address that maps a tag to the outside world
    /// (a register area and number, say). Empty for a camera driver.
    #[serde(default)]
    pub addresses: Vec<ParamSpec>,
    /// What changed in this version, for the Drivers tab.
    pub changelog: String,
}

impl DriverDescriptor {
    /// Checks that the descriptor is consistent: names are unique and every default fits.
    pub fn validate(&self) -> Result<(), DriverError> {
        let broken = |message: String| Err(DriverError::Config(format!("{}: {message}", self.id)));
        if self.id.is_empty() {
            return broken("the id is empty".to_owned());
        }
        for (kind, specs) in [
            ("configuration", &self.config),
            ("setting", &self.settings),
            ("address field", &self.addresses),
        ] {
            let mut seen = std::collections::BTreeSet::new();
            for spec in specs {
                if !seen.insert(&spec.name) {
                    return broken(format!("{kind} '{}' is declared twice", spec.name));
                }
                if let Err(error) = spec.check(&spec.default) {
                    return broken(format!("default of {kind} '{}': {error}", spec.name));
                }
            }
        }
        Ok(())
    }
}

/// Whether a device can be used right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceStatus {
    /// Ready.
    Connected,
    /// Not usable, with the reason.
    Disconnected(String),
}

/// An open camera.
pub trait Camera: Send {
    /// Grabs the next image. `settings` are the values from the acquire node, already
    /// checked against the driver's settings schema, with defaults filled in.
    fn grab(&mut self, settings: &Params) -> Result<Image, DriverError>;

    /// Whether the camera is usable.
    fn status(&self) -> DeviceStatus;
}

/// A driver for one kind of camera.
pub trait CameraDriver: Send + Sync {
    /// The driver's descriptor.
    fn descriptor(&self) -> &DriverDescriptor;

    /// Opens a camera. `config` is already checked against the configuration schema, with
    /// defaults filled in.
    fn open(&self, config: &Params) -> Result<Box<dyn Camera>, DriverError>;
}

/// A tag the runtime shares with the outside world through a protocol driver. The mapping is
/// part of the runtime's configuration, not of the program: the same program runs on systems
/// with other addresses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mapping {
    /// The tag's path (folders and name), the same text the tag table shows.
    pub tag: String,
    /// The address, as the driver's address fields describe it.
    pub address: Params,
    /// Whether the outside may write the tag. Off unless the user turns it on.
    #[serde(default)]
    pub writable: bool,
}

/// A mapped tag that exists in the program that runs now, with its type.
#[derive(Clone, Debug, PartialEq)]
pub struct BoundTag {
    /// The mapping, with the address fields resolved against the driver's schema.
    pub mapping: Mapping,
    /// The tag's type.
    pub port_type: PortType,
}

/// An open protocol link: a server the outside world reads tags from and writes tags to.
pub trait Link: Send {
    /// A program started (or a new one replaced the old): these are the mapped tags it has.
    /// Returns what is wrong with a mapping, for example an address that does not fit the tag's
    /// type or two tags on one address. A mapping with a problem is left out.
    fn bind(&mut self, tags: &[BoundTag]) -> Vec<String>;

    /// The current tag values, by tag path. Called often; a driver changes only what differs.
    fn publish(&mut self, values: &std::collections::BTreeMap<String, Value>);

    /// The writes the outside made since the last call, by tag path. Only tags mapped as
    /// writable arrive here.
    fn take_writes(&mut self) -> Vec<(String, Value)>;

    /// Whether the link is usable.
    fn status(&self) -> DeviceStatus;
}

/// A driver for one protocol.
pub trait ProtocolDriver: Send + Sync {
    /// The driver's descriptor.
    fn descriptor(&self) -> &DriverDescriptor;

    /// Opens a link, which starts serving at once. `config` is already checked against the
    /// configuration schema, with defaults filled in.
    fn open(&self, config: &Params) -> Result<Box<dyn Link>, DriverError>;
}

/// A driver of either kind, so one list can hold them all.
#[derive(Clone)]
pub enum Driver {
    /// A driver for one kind of camera.
    Camera(std::sync::Arc<dyn CameraDriver>),
    /// A driver for one protocol.
    Protocol(std::sync::Arc<dyn ProtocolDriver>),
}

impl From<std::sync::Arc<dyn CameraDriver>> for Driver {
    fn from(driver: std::sync::Arc<dyn CameraDriver>) -> Self {
        Self::Camera(driver)
    }
}

impl From<std::sync::Arc<dyn ProtocolDriver>> for Driver {
    fn from(driver: std::sync::Arc<dyn ProtocolDriver>) -> Self {
        Self::Protocol(driver)
    }
}

/// The installed drivers, keyed by id and version.
#[derive(Clone, Default)]
pub struct DriverRegistry {
    drivers: std::collections::BTreeMap<(String, u32), std::sync::Arc<dyn CameraDriver>>,
    protocols: std::collections::BTreeMap<(String, u32), std::sync::Arc<dyn ProtocolDriver>>,
}

impl DriverRegistry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a driver of either kind. Fails on an invalid descriptor or when the id and version
    /// exist.
    pub fn add(&mut self, driver: Driver) -> Result<(), DriverError> {
        match driver {
            Driver::Camera(driver) => self.register(driver),
            Driver::Protocol(driver) => self.register_protocol(driver),
        }
    }

    /// Adds a camera driver. Fails on an invalid descriptor or when the id and version exist.
    pub fn register(
        &mut self,
        driver: std::sync::Arc<dyn CameraDriver>,
    ) -> Result<(), DriverError> {
        let descriptor = driver.descriptor();
        descriptor.validate()?;
        let key = (descriptor.id.clone(), descriptor.version);
        if self.drivers.contains_key(&key) {
            return Err(DriverError::Config(format!(
                "driver {}@{} is registered twice",
                key.0, key.1
            )));
        }
        self.drivers.insert(key, driver);
        Ok(())
    }

    /// The driver with this exact id and version.
    pub fn get(
        &self,
        id: &str,
        version: u32,
    ) -> Result<&std::sync::Arc<dyn CameraDriver>, DriverError> {
        self.drivers
            .get(&(id.to_owned(), version))
            .ok_or_else(|| DriverError::Config(format!("driver {id}@{version} is not installed")))
    }

    /// Adds a protocol driver. Fails on an invalid descriptor or when the id and version exist.
    pub fn register_protocol(
        &mut self,
        driver: std::sync::Arc<dyn ProtocolDriver>,
    ) -> Result<(), DriverError> {
        let descriptor = driver.descriptor();
        descriptor.validate()?;
        let key = (descriptor.id.clone(), descriptor.version);
        if self.protocols.contains_key(&key) {
            return Err(DriverError::Config(format!(
                "protocol driver {}@{} is registered twice",
                key.0, key.1
            )));
        }
        self.protocols.insert(key, driver);
        Ok(())
    }

    /// The protocol driver with this exact id and version.
    pub fn protocol(
        &self,
        id: &str,
        version: u32,
    ) -> Result<&std::sync::Arc<dyn ProtocolDriver>, DriverError> {
        self.protocols
            .get(&(id.to_owned(), version))
            .ok_or_else(|| {
                DriverError::Config(format!("protocol driver {id}@{version} is not installed"))
            })
    }

    /// The descriptors of every installed driver, cameras and protocols.
    pub fn descriptors(&self) -> impl Iterator<Item = &DriverDescriptor> {
        self.drivers
            .values()
            .map(|driver| driver.descriptor())
            .chain(self.protocols.values().map(|driver| driver.descriptor()))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tool_api::ParamValue;

    use super::*;

    struct Fake(DriverDescriptor);

    impl CameraDriver for Fake {
        fn descriptor(&self) -> &DriverDescriptor {
            &self.0
        }

        fn open(&self, _: &Params) -> Result<Box<dyn Camera>, DriverError> {
            Err(DriverError::Device("fake".to_owned()))
        }
    }

    fn descriptor(version: u32) -> DriverDescriptor {
        DriverDescriptor {
            id: "test.fake".to_owned(),
            version,
            name: "Fake".to_owned(),
            config: vec![ParamSpec::text("address", "Address", "")],
            settings: Vec::new(),
            addresses: Vec::new(),
            changelog: "Test driver.".to_owned(),
        }
    }

    #[test]
    fn the_registry_keeps_versions_side_by_side_and_rejects_duplicates() -> Result<(), DriverError>
    {
        let mut registry = DriverRegistry::new();
        registry.register(Arc::new(Fake(descriptor(1))))?;
        registry.register(Arc::new(Fake(descriptor(2))))?;
        assert!(registry.register(Arc::new(Fake(descriptor(2)))).is_err());
        assert_eq!(registry.get("test.fake", 1)?.descriptor().version, 1);
        assert!(registry.get("test.fake", 3).is_err());
        assert_eq!(registry.descriptors().count(), 2);
        Ok(())
    }

    #[test]
    fn an_inconsistent_descriptor_is_refused() {
        let mut twice = descriptor(1);
        twice.settings.push(twice.config[0].clone());
        assert!(twice.validate().is_ok());
        twice.config.push(twice.config[0].clone());
        assert!(twice.validate().is_err());
        let mut bad_default = descriptor(1);
        bad_default.config[0].default = ParamValue::Bool(true);
        assert!(
            DriverRegistry::new()
                .register(Arc::new(Fake(bad_default)))
                .is_err()
        );
    }
}

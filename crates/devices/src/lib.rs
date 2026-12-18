//! The cameras of a runtime.
//!
//! A device configuration belongs to the runtime, not to the program: the program only
//! names a camera, and each runtime says which driver and settings stand behind that name.
//! [`Devices`] opens the configured cameras and serves images to tools as an
//! [`Environment`].

mod logs;

use parking_lot::Mutex;
use std::any::Any;
use std::collections::BTreeMap;
use std::sync::Arc;

use driver_api::{BoundTag, Camera, DeviceStatus, DriverRegistry, Link, Mapping};
pub use logs::{LogRoot, Syslog};
use serde::{Deserialize, Serialize};
use tool_api::{Environment, Image, ParamSpec, Params, PortType, ToolError, Value};

/// How a runtime reaches one camera.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraConfig {
    /// The driver id.
    pub driver: String,
    /// The exact driver version.
    pub version: u32,
    /// The driver's configuration, such as an address or a path.
    pub config: Params,
}

/// How a runtime reaches the outside world through a protocol, and which tags it shares.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProtocolConfig {
    /// The driver id.
    pub driver: String,
    /// The exact driver version.
    pub version: u32,
    /// The driver's configuration, such as the address to listen on.
    #[serde(default)]
    pub config: Params,
    /// The tags shared through this link, with their addresses.
    #[serde(default)]
    pub mappings: Vec<Mapping>,
}

/// Everything a runtime is configured to reach: its cameras and its protocol links. This is what
/// the studio's Devices pane edits.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DevicesConfig {
    /// The cameras, by the name programs use.
    #[serde(default)]
    pub cameras: BTreeMap<String, CameraConfig>,
    /// The protocol links.
    #[serde(default)]
    pub protocols: Vec<ProtocolConfig>,
}

/// The open protocol links of a runtime.
pub struct Links {
    slots: Vec<LinkSlot>,
}

struct LinkSlot {
    driver: String,
    mappings: Vec<Mapping>,
    link: Result<Box<dyn Link>, String>,
}

impl Links {
    /// Opens every configured link. One that cannot be opened is kept as failed, so the others
    /// still work.
    pub fn open(registry: &DriverRegistry, protocols: &[ProtocolConfig]) -> Self {
        let slots = protocols
            .iter()
            .map(|config| {
                let link = registry
                    .protocol(&config.driver, config.version)
                    .and_then(|driver| {
                        let resolved = config.config.resolve(&driver.descriptor().config)?;
                        driver.open(&resolved)
                    })
                    .map_err(|error| error.to_string());
                // The address fields are checked against the schema once, here.
                let schema = registry
                    .protocol(&config.driver, config.version)
                    .map(|driver| driver.descriptor().addresses.clone())
                    .unwrap_or_default();
                let mappings = config
                    .mappings
                    .iter()
                    .filter_map(|mapping| {
                        mapping
                            .address
                            .resolve(&schema)
                            .ok()
                            .map(|address| Mapping {
                                address,
                                ..mapping.clone()
                            })
                    })
                    .collect();
                LinkSlot {
                    driver: config.driver.clone(),
                    mappings,
                    link,
                }
            })
            .collect();
        Self { slots }
    }

    /// Whether no link is configured.
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// A program started: tells each link which of its mapped tags exist, with their types.
    /// Returns the problems, each starting with the driver id.
    pub fn bind(&mut self, tags: &BTreeMap<String, PortType>) -> Vec<String> {
        let mut problems = Vec::new();
        for slot in &mut self.slots {
            let Ok(link) = &mut slot.link else { continue };
            let mut bound = Vec::new();
            for mapping in &slot.mappings {
                match tags.get(&mapping.tag) {
                    Some(port_type) => bound.push(BoundTag {
                        mapping: mapping.clone(),
                        port_type: port_type.clone(),
                    }),
                    None => problems.push(format!(
                        "{}: the tag '{}' is not in this program",
                        slot.driver, mapping.tag
                    )),
                }
            }
            problems.extend(
                link.bind(&bound)
                    .into_iter()
                    .map(|problem| format!("{}: {problem}", slot.driver)),
            );
        }
        problems
    }

    /// Gives the links the current tag values, by tag path.
    pub fn publish(&mut self, values: &BTreeMap<String, Value>) {
        for slot in &mut self.slots {
            if let Ok(link) = &mut slot.link {
                link.publish(values);
            }
        }
    }

    /// The writes the outside made since the last call, by tag path.
    pub fn take_writes(&mut self) -> Vec<(String, Value)> {
        self.slots
            .iter_mut()
            .filter_map(|slot| slot.link.as_mut().ok())
            .flat_map(|link| link.take_writes())
            .collect()
    }

    /// Whether each link is usable right now, by driver id (in configuration order).
    pub fn status(&self) -> Vec<(String, DeviceStatus)> {
        self.slots
            .iter()
            .map(|slot| {
                let status = match &slot.link {
                    Ok(link) => link.status(),
                    Err(reason) => DeviceStatus::Disconnected(reason.clone()),
                };
                (slot.driver.clone(), status)
            })
            .collect()
    }
}

enum Slot {
    Open {
        camera: Mutex<Box<dyn Camera>>,
        settings: Vec<ParamSpec>,
    },
    Failed(String),
}

/// The configured cameras, by the name the program uses.
pub struct Devices {
    slots: BTreeMap<String, Slot>,
    accelerator: Option<Arc<dyn Any + Send + Sync>>,
    logs: Option<LogRoot>,
    dataset: Option<Arc<Mutex<dataset::Dataset>>>,
    syslog: Syslog,
}

impl Devices {
    /// Opens every configured camera. A camera that cannot be opened is kept as failed, so
    /// the others still work and the failure shows in [`Devices::status`] and in the error
    /// of a node that asks for it.
    pub fn open(registry: &DriverRegistry, cameras: &BTreeMap<String, CameraConfig>) -> Self {
        let slots = cameras
            .iter()
            .map(|(name, config)| {
                let opened = registry
                    .get(&config.driver, config.version)
                    .and_then(|driver| {
                        let descriptor = driver.descriptor();
                        let resolved = config.config.resolve(&descriptor.config)?;
                        let camera = driver.open(&resolved)?;
                        Ok(Slot::Open {
                            camera: Mutex::new(camera),
                            settings: descriptor.settings.clone(),
                        })
                    });
                (
                    name.clone(),
                    opened.unwrap_or_else(|error| Slot::Failed(error.to_string())),
                )
            })
            .collect();
        Self {
            slots,
            accelerator: None,
            logs: None,
            dataset: None,
            syslog: Syslog::default(),
        }
    }

    /// Lets programs write log files under `logs`. Without it a logging node fails.
    #[must_use]
    pub fn with_log_root(mut self, logs: LogRoot) -> Self {
        self.logs = Some(logs);
        self
    }

    /// Lets programs add pictures to the image library `dataset`. Without it a Dataset node fails.
    #[must_use]
    pub fn with_dataset(mut self, dataset: Arc<Mutex<dataset::Dataset>>) -> Self {
        self.dataset = Some(dataset);
        self
    }

    /// Gives the tools an accelerator (a GPU context). Tools that know its type use it; the
    /// others run on the CPU.
    #[must_use]
    pub fn with_accelerator(mut self, accelerator: Arc<dyn Any + Send + Sync>) -> Self {
        self.accelerator = Some(accelerator);
        self
    }

    /// Whether each camera is usable right now.
    pub fn status(&self) -> BTreeMap<String, DeviceStatus> {
        self.slots
            .iter()
            .map(|(name, slot)| {
                let status = match slot {
                    Slot::Failed(reason) => DeviceStatus::Disconnected(reason.clone()),
                    Slot::Open { camera, .. } => camera.lock().status(),
                };
                (name.clone(), status)
            })
            .collect()
    }
}

impl Environment for Devices {
    fn accelerator(&self) -> Option<&(dyn Any + Send + Sync)> {
        self.accelerator.as_deref()
    }

    fn store_picture(&self, png: &[u8], folder: &str, source: &str) -> Result<(), ToolError> {
        let dataset = self
            .dataset
            .as_ref()
            .ok_or_else(|| ToolError::Failed("this runtime has no image library".to_owned()))?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        dataset
            .lock()
            .add(
                png,
                dataset::Source::Camera {
                    camera: source.to_owned(),
                    runtime: None,
                    scan: None,
                },
                folder,
                now,
            )
            .map(|_| ())
            .map_err(|error| ToolError::Failed(error.to_string()))
    }

    fn log_line(&self, file: &str, line: &str) -> Result<(), ToolError> {
        self.logs.as_ref().map_or_else(
            || {
                Err(ToolError::Failed(
                    "this runtime has no log folder, so it cannot write log files".to_owned(),
                ))
            },
            |logs| logs.append(file, line),
        )
    }

    fn log_syslog(&self, server: &str, severity: u8, line: &str) -> Result<(), ToolError> {
        self.syslog.send(server, severity, line)
    }

    fn grab(&self, device: &str, settings: &Params) -> Result<Image, ToolError> {
        let fail = |message: String| ToolError::Failed(format!("camera '{device}': {message}"));
        let slot = self
            .slots
            .get(device)
            .ok_or_else(|| fail("no camera has this name on this runtime".to_owned()))?;
        match slot {
            Slot::Failed(reason) => Err(fail(reason.clone())),
            Slot::Open {
                camera,
                settings: schema,
            } => {
                let resolved = settings
                    .resolve(schema)
                    .map_err(|error| fail(error.to_string()))?;
                let mut camera = camera.lock();
                camera
                    .grab(&resolved)
                    .map_err(|error| fail(error.to_string()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use driver_api::{CameraDriver, DriverDescriptor, DriverError};
    use tool_api::{Layout, ParamValue};

    use super::*;

    /// A camera that counts its grabs and returns the count as the pixel value.
    struct Counting(u8);

    impl Camera for Counting {
        fn grab(&mut self, settings: &Params) -> Result<Image, DriverError> {
            self.0 += 1;
            let step = settings.integer("step")?;
            let value = u8::try_from(i64::from(self.0) * step).unwrap_or(u8::MAX);
            Image::from_u8(1, 1, Layout::Mono, vec![value])
                .map_err(|e| DriverError::Device(e.to_string()))
        }

        fn status(&self) -> DeviceStatus {
            DeviceStatus::Connected
        }
    }

    struct CountingDriver(DriverDescriptor);

    impl CameraDriver for CountingDriver {
        fn descriptor(&self) -> &DriverDescriptor {
            &self.0
        }

        fn open(&self, config: &Params) -> Result<Box<dyn Camera>, DriverError> {
            if config.flag("broken").unwrap_or(false) {
                return Err(DriverError::Device("cannot connect".to_owned()));
            }
            Ok(Box::new(Counting(0)))
        }
    }

    fn registry() -> Result<DriverRegistry, DriverError> {
        let flag = |name: &str| ParamSpec::flag(name, name, false);
        let mut registry = DriverRegistry::new();
        registry.register(Arc::new(CountingDriver(DriverDescriptor {
            id: "test.counting".to_owned(),
            version: 1,
            name: "Counting".to_owned(),
            config: vec![flag("broken")],
            settings: vec![ParamSpec::integer("step", "Step", 1, 10, 1)],
            addresses: Vec::new(),
            changelog: "Test driver.".to_owned(),
        })))?;
        Ok(registry)
    }

    fn config(broken: bool) -> CameraConfig {
        CameraConfig {
            driver: "test.counting".to_owned(),
            version: 1,
            config: Params::new().with("broken", ParamValue::Bool(broken)),
        }
    }

    fn pixel(image: &Image) -> u8 {
        image.pixel_u8(0, 0).map_or(0, |p| p[0])
    }

    #[test]
    fn cameras_are_served_by_name_with_the_settings_checked_against_the_schema()
    -> Result<(), Box<dyn std::error::Error>> {
        let devices = Devices::open(
            &registry()?,
            &BTreeMap::from([("left".to_owned(), config(false))]),
        );
        let none = Params::new();
        assert_eq!(pixel(&devices.grab("left", &none)?), 1);
        let step = Params::new().with("step", ParamValue::Integer(5));
        assert_eq!(pixel(&devices.grab("left", &step)?), 10);
        assert!(
            devices
                .grab("left", &Params::new().with("step", ParamValue::Integer(99)))
                .is_err()
        );
        assert!(
            devices
                .grab(
                    "left",
                    &Params::new().with("nonsense", ParamValue::Bool(true))
                )
                .is_err()
        );
        assert!(devices.grab("right", &none).is_err());
        Ok(())
    }

    #[test]
    fn a_camera_that_fails_to_open_does_not_stop_the_others()
    -> Result<(), Box<dyn std::error::Error>> {
        let cameras = BTreeMap::from([
            ("good".to_owned(), config(false)),
            ("bad".to_owned(), config(true)),
        ]);
        let devices = Devices::open(&registry()?, &cameras);
        assert!(devices.grab("good", &Params::new()).is_ok());
        let error = devices
            .grab("bad", &Params::new())
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(error.contains("cannot connect"), "{error}");
        let status = devices.status();
        assert_eq!(status["good"], DeviceStatus::Connected);
        assert!(matches!(status["bad"], DeviceStatus::Disconnected(_)));
        Ok(())
    }

    #[test]
    fn an_unknown_driver_is_a_failed_camera() -> Result<(), Box<dyn std::error::Error>> {
        let missing = CameraConfig {
            driver: "nope".to_owned(),
            version: 1,
            config: Params::new(),
        };
        let devices = Devices::open(&registry()?, &BTreeMap::from([("x".to_owned(), missing)]));
        assert!(matches!(
            devices.status()["x"],
            DeviceStatus::Disconnected(_)
        ));
        Ok(())
    }
}

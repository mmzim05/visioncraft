//! The cameras of a runtime.
//!
//! A device configuration belongs to the runtime, not to the program: the program only
//! names a camera, and each runtime says which driver and settings stand behind that name.
//! [`Devices`] opens the configured cameras and serves images to tools as an
//! [`Environment`].

use std::any::Any;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use driver_api::{Camera, DeviceStatus, DriverRegistry};
use serde::{Deserialize, Serialize};
use tool_api::{Environment, Image, ParamSpec, Params, ToolError};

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
                        let resolved = config
                            .config
                            .resolve(&descriptor.config)
                            .map_err(|error| driver_api::DriverError::Config(error.to_string()))?;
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
        }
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
                    Slot::Open { camera, .. } => camera.lock().map_or_else(
                        |_| DeviceStatus::Disconnected("the camera failed".to_owned()),
                        |camera| camera.status(),
                    ),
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
                let mut camera = camera
                    .lock()
                    .map_err(|_| fail("the camera failed earlier".to_owned()))?;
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
    use tool_api::{Layout, ParamKind, ParamValue};

    use super::*;

    /// A camera that counts its grabs and returns the count as the pixel value.
    struct Counting(u8);

    impl Camera for Counting {
        fn grab(&mut self, settings: &Params) -> Result<Image, DriverError> {
            self.0 += 1;
            let step = settings
                .integer("step")
                .map_err(|e| DriverError::Config(e.to_string()))?;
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
        let flag = |name: &str| ParamSpec {
            name: name.to_owned(),
            label: name.to_owned(),
            kind: ParamKind::Bool,
            default: ParamValue::Bool(false),
        };
        let mut registry = DriverRegistry::new();
        registry.register(Arc::new(CountingDriver(DriverDescriptor {
            id: "test.counting".to_owned(),
            version: 1,
            name: "Counting".to_owned(),
            config: vec![flag("broken")],
            settings: vec![ParamSpec {
                name: "step".to_owned(),
                label: "Step".to_owned(),
                kind: ParamKind::Integer { min: 1, max: 10 },
                default: ParamValue::Integer(1),
            }],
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

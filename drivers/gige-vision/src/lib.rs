//! The GigE Vision camera driver.
//!
//! It wraps `viva-genicam` behind the driver contract, so replacing that young library touches
//! this crate only. The camera is found by its IP address, the stream is opened once, and every
//! grab waits for the next frame.

mod convert;

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use driver_api::{
    Camera, CameraDriver, DeviceStatus, DriverDescriptor, DriverError, DriverRegistry,
};
use tool_api::{Image, ParamKind, ParamSpec, ParamValue, Params};
use viva_genicam::{GenicamError, StreamOptions, blocking};

pub use convert::to_image;

/// The driver id.
pub const ID: &str = "vision.gige-vision";

fn descriptor() -> DriverDescriptor {
    DriverDescriptor {
        id: ID.to_owned(),
        version: 1,
        name: "GigE Vision camera".to_owned(),
        config: vec![
            ParamSpec {
                name: "address".to_owned(),
                label: "Camera IP address".to_owned(),
                kind: ParamKind::Text,
                default: ParamValue::Text(String::new()),
            },
            ParamSpec {
                name: "timeout_ms".to_owned(),
                label: "Wait for the camera and for a frame (ms)".to_owned(),
                kind: ParamKind::Integer {
                    min: 50,
                    max: 60_000,
                },
                default: ParamValue::Integer(2_000),
            },
        ],
        settings: vec![
            ParamSpec {
                name: "exposure_us".to_owned(),
                label: "Exposure time (µs, 0 keeps the camera's own)".to_owned(),
                kind: ParamKind::Number {
                    min: 0.0,
                    max: 10_000_000.0,
                },
                default: ParamValue::Number(0.0),
            },
            ParamSpec {
                name: "gain".to_owned(),
                label: "Gain (negative keeps the camera's own)".to_owned(),
                kind: ParamKind::Number {
                    min: -1.0,
                    max: 100.0,
                },
                default: ParamValue::Number(-1.0),
            },
        ],
        addresses: Vec::new(),
        changelog: "First version. Mono, 10 to 16 bit mono, RGB, BGR and Bayer (8 and 16 bit) \
                    frames; exposure and gain."
            .to_owned(),
    }
}

fn device(error: &GenicamError) -> DriverError {
    match error {
        GenicamError::Timeout(_) => DriverError::Timeout,
        other => DriverError::Device(other.to_string()),
    }
}

/// An open camera with its stream running.
struct GigeCamera {
    camera: viva_genicam::Camera<viva_genicam::GigeRegisterIo>,
    frames: viva_genicam::FrameStream,
    timeout: Duration,
    applied: (f64, f64),
    failed: Option<String>,
}

impl Camera for GigeCamera {
    fn grab(&mut self, settings: &Params) -> Result<Image, DriverError> {
        let wanted = (
            settings.number("exposure_us").unwrap_or(0.0),
            settings.number("gain").unwrap_or(-1.0),
        );
        // Settings are written to the camera only when they change.
        if wanted != self.applied {
            if wanted.0 > 0.0 && wanted.0 != self.applied.0 {
                self.camera
                    .set_exposure_time(wanted.0)
                    .map_err(|error| device(&error))?;
            }
            if wanted.1 >= 0.0 && wanted.1 != self.applied.1 {
                self.camera
                    .set_gain(wanted.1)
                    .map_err(|error| device(&error))?;
            }
            self.applied = wanted;
        }
        let result = loop {
            match self.frames.next_frame_blocking(self.timeout) {
                Ok(Some(frame)) if frame.status.is_complete() => break to_image(&frame),
                // A frame with lost packets is not a picture to measure on: wait for the next.
                Ok(Some(_)) => {}
                Ok(None) => {
                    break Err(DriverError::Device(
                        "the camera ended the stream".to_owned(),
                    ));
                }
                Err(error) => break Err(device(&error)),
            }
        };
        if let Err(DriverError::Device(message)) = &result {
            self.failed = Some(message.clone());
        }
        result
    }

    fn status(&self) -> DeviceStatus {
        match &self.failed {
            Some(reason) => DeviceStatus::Disconnected(reason.clone()),
            None => DeviceStatus::Connected,
        }
    }
}

struct Driver(DriverDescriptor);

impl CameraDriver for Driver {
    fn descriptor(&self) -> &DriverDescriptor {
        &self.0
    }

    fn open(&self, config: &Params) -> Result<Box<dyn Camera>, DriverError> {
        let text = config
            .text("address")
            .map_err(|error| DriverError::Config(error.to_string()))?;
        let address: Ipv4Addr = text
            .trim()
            .parse()
            .map_err(|_| DriverError::Config(format!("'{text}' is not an IPv4 address")))?;
        let timeout = Duration::from_millis(
            u64::try_from(config.integer("timeout_ms").unwrap_or(2_000)).unwrap_or(2_000),
        );
        // The blocking calls of viva-genicam refuse to run inside an async runtime, and the
        // runtime's API opens devices on a thread of one: do it on a thread of our own.
        std::thread::scope(|scope| {
            scope
                .spawn(move || open_at(address, timeout))
                .join()
                .unwrap_or_else(|_| {
                    Err(DriverError::Device(
                        "opening the camera panicked".to_owned(),
                    ))
                })
        })
    }
}

/// Finds the camera at `address`, connects and starts streaming.
///
/// # Errors
///
/// The camera does not answer, or refuses the connection or the stream.
pub fn open_at(address: Ipv4Addr, timeout: Duration) -> Result<Box<dyn Camera>, DriverError> {
    let found = blocking::discover_ip(address, timeout)
        .map_err(|error| device(&error))?
        .ok_or_else(|| DriverError::Device(format!("no camera answered at {address}")))?;
    let mut camera = blocking::connect(&found).map_err(|error| device(&error))?;
    let frames = camera
        .open_stream(StreamOptions::new())
        .map_err(|error| device(&error))?;
    camera.acquisition_start().map_err(|error| device(&error))?;
    Ok(Box::new(GigeCamera {
        camera,
        frames,
        timeout,
        applied: (0.0, -1.0),
        failed: None,
    }))
}

/// The driver, to register with a [`DriverRegistry`].
#[must_use]
pub fn driver() -> Arc<dyn CameraDriver> {
    Arc::new(Driver(descriptor()))
}

/// Registers the driver.
///
/// # Errors
///
/// The driver is registered already.
pub fn register(registry: &mut DriverRegistry) -> Result<(), DriverError> {
    registry.register(driver())
}

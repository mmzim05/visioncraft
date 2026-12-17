//! The contract between VisionCraft and its vision tools.
//!
//! A tool describes itself with a [`Descriptor`] and runs as a pure function from
//! [`Values`] and [`Params`] to [`Values`]. Tools depend only on this crate.

mod device;
mod environment;
mod error;
mod image;
mod overlay;
mod params;
mod registry;
mod tool;
mod value;
mod values;

pub use device::{DeviceImage, DeviceValue};
pub use environment::{Environment, NoEnvironment};
pub use error::ToolError;
pub use image::{BayerPattern, Image, Layout, PixelFormat, SampleType, Samples};
pub use overlay::{DrawnItem, OverlayItem, OverlayRole, OverlayShape};
pub use params::{ParamKind, ParamSpec, ParamValue, Params};
pub use registry::Registry;
pub use tool::{Descriptor, FnTool, PortSpec, SheetCell, Tool, ToolOutput, execute, execute_in};
pub use value::{
    Blob, Circle, Edge, Ellipse, IntKind, Integer, Line, Point, PortType, Rect, Region, Transform,
    Value,
};
pub use values::Values;

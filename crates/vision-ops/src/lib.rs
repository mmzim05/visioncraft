//! Image primitives shared by the VisionCraft tools.
//!
//! The tools depend only on `tool-api` and on this crate. `image` and `imageproc` are used
//! only in here, so they can be replaced without touching a tool.

mod convert;
mod mask;

pub use convert::{from_gray8, from_rgb8, to_gray8, to_rgb8, to_unit};
pub use mask::Mask;

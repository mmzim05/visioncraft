//! GPU compute for the VisionCraft tools.
//!
//! - [`Gpu`]: the adapter, device and queue, and a cache of compiled kernels.
//! - [`GpuImage`]: an image that lives on the GPU as 32-bit float samples, so a chain of GPU
//!   tools never copies pixels back to the CPU. [`Gpu::upload`] and [`Gpu::download`] move
//!   an [`Image`](tool_api::Image) in and out.
//!
//! Kernels are written in WGSL for the lowest common Vulkan limits so they run on a
//! Raspberry Pi: f32 only, storage buffers, workgroups of at most 256 invocations, no
//! subgroup operations. See DESIGN.md, GPU-first execution.

mod blobs;
mod context;
mod correlate;
mod environment;
mod error;
mod filters;
mod image;
mod kernels;
mod poses;
mod profile;
mod pyramid;
mod resize;
mod shape;
#[doc(hidden)]
pub mod testing;
mod tool_run;

pub use blobs::BlobStats;
pub use context::{Gpu, Preference};
pub use correlate::match_zncc_pose;
pub use environment::GpuOnly;
pub use error::GpuError;
pub use filters::ColorRanges;
pub use image::GpuImage;
pub use kernels::{BUNDLE_PATH, KernelBundle};
pub use profile::{GpuProfiler, measure_profiles};
pub use resize::ResizeFilter;
pub use shape::match_shape;
pub use tool_run::no_gpu;

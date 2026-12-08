use std::any::Any;
use std::fmt;
use std::sync::{Arc, OnceLock};

use crate::error::ToolError;
use crate::image::{Image, PixelFormat};

/// An image that lives on an accelerator (a GPU) instead of in host memory.
///
/// This crate knows nothing about GPUs: a GPU library implements this trait for its own image
/// type. Tools that run on the accelerator downcast the handle with [`DeviceImage::as_any`] and
/// work on it in place. Every other tool gets a host copy, read back once and then kept.
pub trait DeviceImage: Send + Sync {
    /// Width in pixels.
    fn width(&self) -> u32;
    /// Height in pixels.
    fn height(&self) -> u32;
    /// The pixel format the image has when it is read back.
    fn format(&self) -> PixelFormat;
    /// Bytes the image takes on the accelerator, for a memory budget.
    fn device_bytes(&self) -> u64;
    /// The concrete type, so a tool of the same library can use the image without a copy.
    fn as_any(&self) -> &dyn Any;
    /// Copies the image into host memory.
    fn read_back(&self) -> Result<Image, ToolError>;
}

/// A [`DeviceImage`] travelling between tools, with a cache of its host copy.
///
/// Clones share the handle and the cache, so the image is read back at most once.
#[derive(Clone)]
pub struct DeviceValue {
    handle: Arc<dyn DeviceImage>,
    host: Arc<OnceLock<Image>>,
}

impl DeviceValue {
    /// Wraps an accelerator image.
    pub fn new(handle: Arc<dyn DeviceImage>) -> Self {
        Self {
            handle,
            host: Arc::new(OnceLock::new()),
        }
    }

    /// A number that identifies the accelerator image: the same for clones, different for
    /// another image. For counting each image once.
    pub fn id(&self) -> usize {
        Arc::as_ptr(&self.handle).cast::<()>() as usize
    }

    /// The accelerator image.
    pub fn handle(&self) -> &dyn DeviceImage {
        self.handle.as_ref()
    }

    /// The image in host memory, read back on the first call.
    pub fn host(&self) -> Result<&Image, ToolError> {
        if let Some(image) = self.host.get() {
            return Ok(image);
        }
        let image = self.handle.read_back()?;
        // Another thread may have filled the cache first: either copy is the same image.
        Ok(self.host.get_or_init(|| image))
    }
}

impl fmt::Debug for DeviceValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "DeviceImage({}x{} {})",
            self.handle.width(),
            self.handle.height(),
            self.handle.format()
        )
    }
}

impl PartialEq for DeviceValue {
    /// Two device values are equal when they are the same accelerator image.
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.handle, &other.handle)
    }
}

use std::any::Any;

use tool_api::{Environment, Image, Params, ToolError};

use crate::{Gpu, GpuError, Preference};

/// An environment that offers a GPU and no devices: for running tools outside a runtime, in a
/// command line tool or in a test.
pub struct GpuOnly(Gpu);

impl GpuOnly {
    /// Wraps a GPU.
    #[must_use]
    pub const fn new(gpu: Gpu) -> Self {
        Self(gpu)
    }

    /// The software adapter, the same on every machine. Tests use it.
    ///
    /// # Errors
    ///
    /// [`GpuError::NoAdapter`] when the machine has no software Vulkan driver.
    pub fn software() -> Result<Self, GpuError> {
        Ok(Self(Gpu::new(Preference::Software)?))
    }

    /// The GPU.
    #[must_use]
    pub const fn gpu(&self) -> &Gpu {
        &self.0
    }
}

impl Environment for GpuOnly {
    fn grab(&self, device: &str, _: &Params) -> Result<Image, ToolError> {
        Err(ToolError::Failed(format!(
            "there is no device '{device}': no devices are connected"
        )))
    }

    fn accelerator(&self) -> Option<&(dyn Any + Send + Sync)> {
        Some(&self.0)
    }
}

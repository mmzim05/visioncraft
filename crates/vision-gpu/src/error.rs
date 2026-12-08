/// Why a GPU operation failed.
#[derive(Debug, thiserror::Error)]
pub enum GpuError {
    /// No usable adapter was found.
    #[error("no usable GPU adapter: {0}")]
    NoAdapter(String),
    /// The adapter would not give a device.
    #[error("cannot open the GPU device: {0}")]
    Device(String),
    /// A buffer could not be read back.
    #[error("cannot read back from the GPU: {0}")]
    Readback(String),
    /// The image is too large for the GPU's buffer limits.
    #[error("{0}")]
    TooLarge(String),
    /// The image or the request is not valid for this operation.
    #[error("{0}")]
    Invalid(String),
}

impl From<GpuError> for tool_api::ToolError {
    fn from(error: GpuError) -> Self {
        Self::Failed(error.to_string())
    }
}

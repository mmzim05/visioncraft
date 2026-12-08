use std::any::Any;

use crate::error::ToolError;
use crate::image::Image;
use crate::params::Params;

/// What a running tool can reach besides its inputs: the devices of the runtime.
///
/// Most tools never touch it. A tool that grabs images asks the environment, so the tool
/// stays free of driver code and a test can supply a fake.
pub trait Environment: Send + Sync {
    /// Grabs one image from a camera. `device` is the name the program uses for the camera,
    /// and `settings` are the camera settings chosen on the node.
    fn grab(&self, device: &str, settings: &Params) -> Result<Image, ToolError>;

    /// The accelerator (a GPU context) of this runtime, if it has one.
    ///
    /// This crate does not know the type: a GPU library downcasts it. A tool that finds none,
    /// or one it does not recognise, runs its CPU path.
    fn accelerator(&self) -> Option<&(dyn Any + Send + Sync)> {
        None
    }
}

/// An environment with no devices, for running tools that need none.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoEnvironment;

impl Environment for NoEnvironment {
    fn grab(&self, device: &str, _: &Params) -> Result<Image, ToolError> {
        Err(ToolError::Failed(format!(
            "there is no device '{device}': no devices are connected"
        )))
    }
}

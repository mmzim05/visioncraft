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

    /// Appends one line to a log file of this runtime. `file` is a name relative to the log
    /// folder of the runtime, which decides where the file really is and how big it may get.
    ///
    /// # Errors
    ///
    /// The runtime keeps no logs, the name is not allowed, or the file cannot be written.
    fn log_line(&self, _file: &str, _line: &str) -> Result<(), ToolError> {
        Err(ToolError::Failed("this runtime keeps no logs".to_owned()))
    }

    /// Sends one message to a syslog server over UDP (RFC 5424). `server` is `host` or
    /// `host:port` (514 without a port), and `severity` is 0 (emergency) to 7 (debug).
    ///
    /// # Errors
    ///
    /// The runtime cannot send syslog, the server name does not resolve, or the send fails.
    fn log_syslog(&self, _server: &str, _severity: u8, _line: &str) -> Result<(), ToolError> {
        Err(ToolError::Failed(
            "this runtime cannot send syslog messages".to_owned(),
        ))
    }

    /// Adds a picture (PNG bytes) to the image library of this runtime. `folder` is a folder of
    /// the library (`""` for the top) and `source` names what made the picture, for its metadata.
    ///
    /// # Errors
    ///
    /// The runtime keeps no image library, or the library cannot be written.
    fn store_picture(&self, _png: &[u8], _folder: &str, _source: &str) -> Result<(), ToolError> {
        Err(ToolError::Failed(
            "this runtime keeps no image library".to_owned(),
        ))
    }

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

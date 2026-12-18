//! The runtime program: reads its configuration, opens the runtime and serves the API.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use devices::{CameraConfig, ProtocolConfig};
use runtime::{GpuChoice, RuntimeConfig, State};
use serde::Deserialize;

/// Why the runtime could not start.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// The configuration file could not be read.
    #[error("cannot read {0}: {1}")]
    Read(PathBuf, std::io::Error),
    /// The configuration is not valid.
    #[error("configuration: {0}")]
    Config(#[from] toml::de::Error),
    /// A setting has a value that cannot work.
    #[error("configuration: {0}")]
    Invalid(String),
    /// A tool could not be registered.
    #[error("tools: {0}")]
    Tools(#[from] tool_api::ToolError),
    /// A driver could not be registered.
    #[error("drivers: {0}")]
    Drivers(#[from] driver_api::DriverError),
    /// The runtime could not open.
    #[error("runtime: {0}")]
    Runtime(#[from] runtime::RuntimeError),
    /// The accounts file could not be opened.
    #[error("accounts: {0}")]
    Accounts(#[from] service::AccountError),
    /// The certificate, the socket or the server failed.
    #[error("server: {0}")]
    Server(#[from] std::io::Error),
}

/// The settings file of a runtime (`runtime.toml`).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Where the runtime keeps packages, accounts, retained values and its certificate.
    pub data_dir: PathBuf,
    /// The address and port of the HTTPS API.
    #[serde(default = "default_listen")]
    pub listen: SocketAddr,
    /// The host names and addresses the self-made certificate is valid for.
    #[serde(default = "default_names")]
    pub names: Vec<String>,
    /// `"deactivated"` (the default) or `"activated"`: the state after boot.
    #[serde(default)]
    pub boot_state: BootState,
    /// Whether a manual scan may run while the runtime is deactivated.
    #[serde(default = "yes")]
    pub manual_scans_while_deactivated: bool,
    /// `"fastest"` (the default) or `"software"`. A runtime needs a GPU: with none it does not
    /// start.
    #[serde(default)]
    pub gpu: Gpu,
    /// How many megabytes of images a scan may keep on the GPU between nodes (default 512). Beyond
    /// it the oldest images are dropped and made again when needed, so a small number saves GPU
    /// memory at the cost of time. Between 16 and 65536.
    #[serde(default = "default_gpu_cache_mb")]
    pub gpu_cache_mb: u64,
    /// The folder programs may write log files in (default: `logs` in `data_dir`).
    #[serde(default)]
    pub log_dir: Option<PathBuf>,
    /// How many megabytes a log file may reach before a new one starts (default 10). Between 1
    /// and 1024. A file is kept once, as `name.1`, so a file takes at most twice this.
    #[serde(default = "default_log_max_mb")]
    pub log_max_mb: u64,
    /// How many megabytes the whole log folder may hold (default 100). A write that would pass
    /// it deletes the oldest rotated files (`name.1`) first, and fails when none is left.
    /// Between 1 and 1000000.
    #[serde(default = "default_log_folder_max_mb")]
    pub log_folder_max_mb: u64,
    /// Extra folders programs may write log files in, by name: `[log_extra_dirs]` with
    /// `usb = "/mnt/usb/logs"` lets a Log node write `@usb/line1/out.log`. The folder cap does not
    /// cover them. Names are letters, digits, `-` and `_`; a folder is an absolute path.
    #[serde(default)]
    pub log_extra_dirs: BTreeMap<String, PathBuf>,
    /// The name this runtime announces on the local network (mDNS), so a studio can find it. Not
    /// set: nothing is announced, which is the default because an announcement tells everyone on
    /// the network that the runtime is there.
    #[serde(default)]
    pub announce_as: Option<String>,
    /// The cameras by the name programs use.
    #[serde(default)]
    pub cameras: BTreeMap<String, CameraConfig>,
    /// The protocol links (Modbus TCP, for example) that share tags with PLCs.
    #[serde(default)]
    pub protocols: Vec<ProtocolConfig>,
}

/// The boot state as written in the settings.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BootState {
    /// Automatic triggers are ignored until someone activates the runtime.
    #[default]
    Deactivated,
    /// Automatic triggers run right after boot.
    Activated,
}

/// The GPU choice as written in the settings.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Gpu {
    /// The fastest adapter.
    #[default]
    Fastest,
    /// The software adapter.
    Software,
}

fn default_listen() -> SocketAddr {
    SocketAddr::from(([0, 0, 0, 0], 8443))
}

fn default_names() -> Vec<String> {
    vec!["localhost".to_owned(), "127.0.0.1".to_owned()]
}

fn default_gpu_cache_mb() -> u64 {
    RuntimeConfig::new(PathBuf::new()).device_budget / (1024 * 1024)
}

fn default_log_max_mb() -> u64 {
    runtime::DEFAULT_LOG_MAX_BYTES / (1024 * 1024)
}

fn default_log_folder_max_mb() -> u64 {
    runtime::DEFAULT_LOG_FOLDER_MAX_BYTES / (1024 * 1024)
}

const fn yes() -> bool {
    true
}

impl Settings {
    /// Parses the text of a settings file.
    ///
    /// # Errors
    ///
    /// [`StartError::Config`] when the text is not valid settings.
    pub fn parse(text: &str) -> Result<Self, StartError> {
        let settings: Self = toml::from_str(text)?;
        if !(16..=65536).contains(&settings.gpu_cache_mb) {
            return Err(StartError::Invalid(format!(
                "gpu_cache_mb is {}: it must be between 16 and 65536",
                settings.gpu_cache_mb
            )));
        }
        if !(1..=1024).contains(&settings.log_max_mb) {
            return Err(StartError::Invalid(format!(
                "log_max_mb is {}: it must be between 1 and 1024",
                settings.log_max_mb
            )));
        }
        if !(1..=1_000_000).contains(&settings.log_folder_max_mb) {
            return Err(StartError::Invalid(format!(
                "log_folder_max_mb is {}: it must be between 1 and 1000000",
                settings.log_folder_max_mb
            )));
        }
        for (name, folder) in &settings.log_extra_dirs {
            let plain = !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            if !plain || !folder.is_absolute() {
                return Err(StartError::Invalid(format!(
                    "log_extra_dirs '{name}': the name takes letters, digits, - and _, and the \
                     folder must be an absolute path"
                )));
            }
        }
        Ok(settings)
    }

    /// Reads a settings file.
    ///
    /// # Errors
    ///
    /// [`StartError::Read`] or [`StartError::Config`].
    pub fn load(path: &Path) -> Result<Self, StartError> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| StartError::Read(path.to_owned(), error))?;
        Self::parse(&text)
    }

    /// The configuration the runtime crate takes.
    #[must_use]
    pub fn runtime_config(&self) -> RuntimeConfig {
        let mut config = RuntimeConfig::new(self.data_dir.clone());
        config.boot_state = match self.boot_state {
            BootState::Deactivated => State::Deactivated,
            BootState::Activated => State::Activated,
        };
        config.manual_scans_while_deactivated = self.manual_scans_while_deactivated;
        config.gpu = match self.gpu {
            Gpu::Fastest => GpuChoice::Fastest,
            Gpu::Software => GpuChoice::Software,
        };
        config.device_budget = self.gpu_cache_mb * 1024 * 1024;
        config.log_dir.clone_from(&self.log_dir);
        config.log_max_bytes = self.log_max_mb * 1024 * 1024;
        config.log_folder_max_bytes = self.log_folder_max_mb * 1024 * 1024;
        config.log_extra_dirs.clone_from(&self.log_extra_dirs);
        config.cameras = self.cameras.clone();
        config.protocols = self.protocols.clone();
        config
    }
}

/// Opens the runtime with every built-in tool and driver.
///
/// # Errors
///
/// [`StartError::Tools`], [`StartError::Drivers`] or [`StartError::Runtime`].
pub fn open_runtime(settings: &Settings) -> Result<runtime::Runtime, StartError> {
    let mut tools = tool_api::Registry::new();
    visiontools::register_all(&mut tools)?;
    let mut drivers = driver_api::DriverRegistry::new();
    visiondrivers::register_all(&mut drivers)?;
    Ok(runtime::Runtime::open(
        settings.runtime_config(),
        tools,
        &drivers,
    )?)
}

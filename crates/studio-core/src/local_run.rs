//! Running the program on this PC: a runtime inside the studio, fed like any other runtime, with
//! a package built from the project (the job and its compiled GPU kernels).
//!
//! Later this runtime becomes a child process that the studio talks to over the same API as a
//! remote one. The package it is fed stays the same.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use devices::CameraConfig;
use driver_api::DriverRegistry;
use runtime::{Frame, GpuChoice, Runtime, RuntimeConfig, ScanReport};
use tool_api::{ParamValue, Params, Registry};

/// The name programs use for the camera of a local run.
pub const CAMERA: &str = "cam";

/// A local runtime.
pub struct LocalRun {
    runtime: Runtime,
    /// The program the runtime runs now. An unchanged program is not packaged again.
    deployed: std::sync::Mutex<Option<visioncore::Job>>,
}

/// What a run produced.
pub struct RunResult {
    /// The scan's totals.
    pub report: ScanReport,
    /// The last image and the overlays.
    pub frame: Option<Arc<Frame>>,
}

impl LocalRun {
    /// Starts the runtime. `camera_folder` is where the camera named [`CAMERA`] reads its pictures.
    ///
    /// # Errors
    ///
    /// The runtime could not start, or the kernels could not be compiled.
    pub fn start(
        data_dir: PathBuf,
        camera_folder: Option<PathBuf>,
        gpu: GpuChoice,
    ) -> Result<Self, String> {
        let mut tools = Registry::new();
        visiontools::register_all(&mut tools).map_err(|error| error.to_string())?;
        let mut drivers = DriverRegistry::new();
        drivers
            .register(driver_file_camera::driver())
            .map_err(|error| error.to_string())?;
        let mut config = RuntimeConfig::new(data_dir);
        config.gpu = gpu;
        if let Some(folder) = camera_folder {
            config.cameras = BTreeMap::from([(
                CAMERA.to_owned(),
                CameraConfig {
                    driver: driver_file_camera::ID.to_owned(),
                    version: 1,
                    config: Params::new().with(
                        "path",
                        ParamValue::Text(folder.to_string_lossy().into_owned()),
                    ),
                },
            )]);
        }
        let runtime = Runtime::open(config, tools, &drivers).map_err(|error| error.to_string())?;
        Ok(Self {
            runtime,
            deployed: std::sync::Mutex::new(None),
        })
    }

    /// Sets the nodes a scan stops before.
    pub fn set_breakpoints(&self, nodes: std::collections::BTreeSet<visioncore::NodeId>) {
        self.runtime.set_breakpoints(nodes);
    }

    /// The node a scan is stopped before, if it is.
    #[must_use]
    pub fn paused_at(&self) -> Option<visioncore::NodeId> {
        self.runtime.paused_at()
    }

    /// The path to the node a scan is stopped before.
    #[must_use]
    pub fn paused_path(&self) -> Option<Vec<visioncore::NodeId>> {
        self.runtime.paused_path()
    }

    /// Lets a stopped scan go on; with `step` it stops again before the next node.
    pub fn resume(&self, step: bool) {
        self.runtime.resume(step);
    }

    /// Makes the next scan stop before its first node.
    pub fn step_next(&self) {
        self.runtime.step_next();
    }

    /// The tag values as of the end of the last scan.
    #[must_use]
    pub fn tags(&self) -> std::collections::BTreeMap<visioncore::TagId, tool_api::Value> {
        self.runtime.tags()
    }

    /// Deploys the project to the runtime when it changed since the last run, and runs one scan.
    ///
    /// # Errors
    ///
    /// The package could not be built or activated, or the scan could not run.
    pub fn run_once(&self, job: &visioncore::Job) -> Result<RunResult, String> {
        let mut deployed = self
            .deployed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if deployed.as_ref() != Some(job) {
            // The studio compiles the kernels; the runtime only loads them.
            let (manifest, objects) = crate::deploy::package(job)?;
            let id = self
                .runtime
                .store()
                .add_package(&manifest, &objects)
                .map_err(|error| error.to_string())?;
            self.runtime
                .activate_package(&id)
                .map_err(|error| error.to_string())?;
            *deployed = Some(job.clone());
        }
        drop(deployed);
        let report = self.runtime.scan_now().map_err(|error| error.to_string())?;
        Ok(RunResult {
            report,
            frame: self.runtime.last_frame(),
        })
    }
}

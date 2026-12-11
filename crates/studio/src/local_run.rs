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
use parking_lot::Mutex;
use runtime::{Frame, GpuChoice, Runtime, RuntimeConfig, ScanReport};
use tool_api::Registry;

/// The name programs use for the camera of a local run.
pub const CAMERA: &str = "cam";

/// A local runtime.
pub struct LocalRun {
    runtime: Runtime,
    /// The program the runtime runs now. An unchanged program is not packaged again.
    deployed: Mutex<Option<visioncore::Job>>,
}

/// Why a local run could not start or run.
#[derive(Debug, thiserror::Error)]
pub enum LocalRunError {
    /// A tool could not be registered.
    #[error("tools: {0}")]
    Tools(#[from] tool_api::ToolError),
    /// A driver could not be registered.
    #[error("drivers: {0}")]
    Drivers(#[from] driver_api::DriverError),
    /// The package could not be built.
    #[error("{0}")]
    Deploy(#[from] crate::deploy::DeployError),
    /// The package could not be stored.
    #[error("package: {0}")]
    Package(#[from] package::PackageError),
    /// The runtime refused or could not do what was asked.
    #[error("{0}")]
    Runtime(#[from] runtime::RuntimeError),
}

/// What a run produced.
pub struct RunResult {
    /// The scan's totals.
    pub report: ScanReport,
}

impl LocalRun {
    /// Starts the runtime. `cameras` says, by camera name, how each camera is reached.
    ///
    /// # Errors
    ///
    /// The runtime could not start, or the kernels could not be compiled.
    pub fn start(
        data_dir: PathBuf,
        cameras: &BTreeMap<String, CameraConfig>,
        gpu: GpuChoice,
    ) -> Result<Self, LocalRunError> {
        let mut tools = Registry::new();
        visiontools::register_all(&mut tools)?;
        let mut drivers = DriverRegistry::new();
        visiondrivers::register_all(&mut drivers)?;
        let mut config = RuntimeConfig::new(data_dir);
        config.gpu = gpu;
        config.cameras.clone_from(cameras);
        let runtime = Runtime::open(config, tools, &drivers)?;
        // The window shows the image of the node the user selected.
        runtime.set_previews(true);
        Ok(Self {
            runtime,
            deployed: Mutex::new(None),
        })
    }

    /// The image a node produced in the last scan, with that node's overlay.
    #[must_use]
    pub fn node_frame(&self, path: &[visioncore::NodeId]) -> Option<Arc<Frame>> {
        self.runtime.node_frame(path)
    }

    /// The last image of the last scan, and the overlays of all nodes.
    #[must_use]
    pub fn last_frame(&self) -> Option<Arc<Frame>> {
        self.runtime.last_frame()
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
    pub fn run_once(&self, job: &visioncore::Job) -> Result<RunResult, LocalRunError> {
        self.run(job, runtime::ScanScope::Everything)
    }

    /// Whether the runtime runs this program: the next scan will not deploy anything.
    #[must_use]
    pub fn is_deployed(&self, job: &visioncore::Job) -> bool {
        self.deployed.lock().as_ref() == Some(job)
    }

    /// Like [`Self::run_once`], but a scan of another scope: for a program that was edited and
    /// runs again, the tools that did not change keep their results.
    ///
    /// # Errors
    ///
    /// The package could not be built or activated, or the scan could not run.
    pub fn run(
        &self,
        job: &visioncore::Job,
        scope: runtime::ScanScope,
    ) -> Result<RunResult, LocalRunError> {
        let mut deployed = self.deployed.lock();
        if deployed.as_ref() != Some(job) {
            // The studio compiles the kernels; the runtime only loads them.
            let (manifest, objects) = crate::deploy::package(job)?;
            let id = self.runtime.store().add_package(&manifest, &objects)?;
            self.runtime.activate_package(&id)?;
            *deployed = Some(job.clone());
        }
        drop(deployed);
        let report = self.runtime.scan_scope(scope)?;
        Ok(RunResult { report })
    }
}

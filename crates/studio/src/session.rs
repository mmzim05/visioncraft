//! The local runtime and the runs the window makes on it.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use runtime::GpuChoice;

use crate::local_run::{LocalRun, LocalRunError, RunResult};

/// A scan under way on its own thread.
pub(crate) struct PendingRun {
    pub(crate) done: Receiver<Result<RunResult, LocalRunError>>,
    pub(crate) quiet: bool,
}

/// The local runtime, the run being made, and what decides how and where runs happen.
pub(crate) struct Session {
    pub(crate) local: Option<Arc<LocalRun>>,
    /// A run that may stop at a breakpoint is made on its own thread so the window stays alive.
    pub(crate) pending: Option<PendingRun>,
    /// The camera folders the local runtime was started with.
    pub(crate) started_with: std::collections::BTreeMap<String, devices::CameraConfig>,
    /// Where the local runtime keeps its files.
    pub(crate) data_dir: PathBuf,
    pub(crate) gpu: GpuChoice,
    /// Whether the runtime scans again and again.
    pub(crate) continuous: bool,
    pub(crate) last_run: Option<std::time::Instant>,
    /// The node whose image the viewer shows, and the scan it comes from; `None` for the image of
    /// the last node that made one.
    pub(crate) shown: (Option<visioncore::NodeId>, u64),
}

impl Session {
    /// No runtime yet, one single run at a time, on the fastest GPU.
    pub(crate) fn new(data_dir: PathBuf) -> Self {
        Self {
            local: None,
            pending: None,
            started_with: std::collections::BTreeMap::new(),
            data_dir,
            gpu: GpuChoice::Fastest,
            continuous: false,
            last_run: None,
            shown: (None, 0),
        }
    }
}

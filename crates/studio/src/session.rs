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
    /// Whether the program on show is the one that ran, so a change to it runs it again. False
    /// until the first run, and again after another project is opened.
    pub(crate) following: bool,
    /// Set when a scan that stopped at the edited node left the nodes after it for the end of the
    /// edit.
    pub(crate) downstream_due: bool,
    /// The program a run failed on (it did not pass the checks), so a changed program runs again
    /// but the same one does not run again and again.
    pub(crate) failed_on: Option<visioncore::Job>,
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
            following: false,
            downstream_due: false,
            failed_on: None,
        }
    }
}

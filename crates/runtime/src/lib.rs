//! The runtime core: runs a deployed program scan by scan.
//!
//! A [`Runtime`] owns a package store, the cameras and the GPU. It runs the active program on a
//! thread of its own, so the scan timing never depends on whoever talks to the runtime. Every
//! request (a manual scan, a tag write, a new program) is a message that the scan thread handles
//! between two scans, so a program is never changed in the middle of one.
//!
//! The service that wraps this (HTTPS, accounts, the operator page) is a later step.

pub mod crash;
mod debug;
mod retentive;

use parking_lot::Mutex;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::Instant;

pub use debug::Debugger;
use std::time::Duration;

use devices::{CameraConfig, Devices, DevicesConfig, Links, LogRoot, ProtocolConfig};
use driver_api::DriverRegistry;
use package::{Hash, Store};
use tool_api::{Image, OverlayItem, Registry, ToolError, Value, Values};
use vision_gpu::{BUNDLE_PATH, Gpu, KernelBundle, Preference};
use visioncore::{
    Event, Executor, Job, ScanOptions, StoreError, TagId, TagStore, Trigger, carry_over, validate,
};

/// Whether automatic triggers are accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// The default after boot: automatic triggers are ignored, manual ones still run.
    Deactivated,
    /// Automatic triggers run too. This is the deployed state.
    Activated,
}

/// Which GPU the runtime uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuChoice {
    /// The fastest adapter there is. A runtime needs one: without any, it does not start.
    Fastest,
    /// The software adapter, slow but the same everywhere: for tests.
    Software,
}

/// The default size of one log file before a new one starts: 10 MiB.
pub const DEFAULT_LOG_MAX_BYTES: u64 = 10 * 1024 * 1024;

/// The default cap on the whole log folder (100 MB).
pub const DEFAULT_LOG_FOLDER_MAX_BYTES: u64 = 100 * 1024 * 1024;

/// How a runtime starts.
#[derive(Clone, Debug)]
pub struct RuntimeConfig {
    /// The data directory: the package store lives under it.
    pub data_dir: PathBuf,
    /// The state to enter after boot.
    pub boot_state: State,
    /// Whether a manual scan may run while the runtime is deactivated.
    pub manual_scans_while_deactivated: bool,
    /// Which GPU to use.
    pub gpu: GpuChoice,
    /// How many bytes of images a scan may keep on the GPU between nodes. Beyond this the images
    /// of the nodes that ran longest ago are dropped and made again when needed.
    pub device_budget: u64,
    /// The folder programs may write log files in, and nowhere else. `None` means the `logs`
    /// folder in the data directory.
    pub log_dir: Option<PathBuf>,
    /// How big a log file may get before it is renamed and a new one starts.
    pub log_max_bytes: u64,
    /// How much the whole log folder may hold. A write that would pass it deletes the oldest
    /// rotated files first and fails when none is left. 0 means no cap.
    pub log_folder_max_bytes: u64,
    /// Extra folders programs may write log files in, by the name a node gives (`@name/file`).
    pub log_extra_dirs: BTreeMap<String, PathBuf>,
    /// The cameras, by the name programs use.
    pub cameras: BTreeMap<String, CameraConfig>,
    /// The protocol links that share tags with the outside world (PLCs, for example).
    pub protocols: Vec<ProtocolConfig>,
}

impl RuntimeConfig {
    /// A configuration with the defaults: deactivated after boot, manual scans allowed, the
    /// fastest GPU, no cameras.
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            boot_state: State::Deactivated,
            manual_scans_while_deactivated: true,
            gpu: GpuChoice::Fastest,
            device_budget: visioncore::DEFAULT_DEVICE_BUDGET,
            log_dir: None,
            log_max_bytes: DEFAULT_LOG_MAX_BYTES,
            log_folder_max_bytes: DEFAULT_LOG_FOLDER_MAX_BYTES,
            log_extra_dirs: BTreeMap::new(),
            cameras: BTreeMap::new(),
            protocols: Vec::new(),
        }
    }
}

/// Why a runtime request failed.
#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    /// The package store failed.
    #[error("package store: {0}")]
    Package(#[from] package::PackageError),
    /// The program in the package has problems and was not started.
    #[error("the program has problems: {}", problem_text(.0))]
    Program(Vec<visioncore::Problem>),
    /// No program in the store has this name.
    #[error("the runtime has no program named '{0}'")]
    NoSuchProgram(String),
    /// There is no usable GPU. VisionCraft needs one (a real adapter, or the software adapter
    /// lavapipe), so the runtime does not start.
    #[error("no usable GPU: {0}")]
    NoGpu(#[source] vision_gpu::GpuError),
    /// The kernels of the package could not be made ready.
    #[error("GPU kernels: {0}")]
    Kernels(#[from] vision_gpu::GpuError),
    /// No program is active.
    #[error("no program is active")]
    NoProgram,
    /// The runtime is deactivated and does not run this.
    #[error("the runtime is deactivated")]
    Deactivated,
    /// A tag write was refused.
    #[error("tag: {0}")]
    Tag(#[from] visioncore::StoreError),
    /// The scan thread could not be started.
    #[error("cannot start the scan thread: {0}")]
    Thread(#[source] std::io::Error),
    /// The scan thread is gone.
    #[error("the scan thread has stopped")]
    Stopped,
}

/// The problems of a program in one line, for the error text.
fn problem_text(problems: &[visioncore::Problem]) -> String {
    problems
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

/// How much of the program a requested scan runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ScanScope {
    /// Every node. A tool that reads from a device reads it again.
    #[default]
    Everything,
    /// Every node, but a tool that reads from a device gives its last result again when its inputs
    /// and parameters are the same. For a person who edited a parameter: the picture stays, and
    /// only the edited tool and the tools after it run.
    Edited,
    /// Only the node at this path (from the top graph) and the nodes it reads from. For a person
    /// who is still dragging a parameter: the tools after the node wait for the end of the edit.
    UpTo(Vec<visioncore::NodeId>),
}

/// What one scan did.
#[derive(Clone, Debug, PartialEq)]
pub struct ScanReport {
    /// How many scans have run since the program started, this one included.
    pub number: u64,
    /// How long the scan took, without event delivery.
    pub duration: Duration,
    /// How many nodes failed.
    pub failed_nodes: usize,
    /// The name and message of the first node that failed.
    pub first_failure: Option<(String, String)>,
    /// How each node did, in the order they ran.
    pub nodes: Vec<NodeTiming>,
}

/// How one node did in a scan.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeTiming {
    /// Where the node is: the folders it sits in and its own id last.
    pub path: Vec<visioncore::NodeId>,
    /// The node's name.
    pub name: String,
    /// How it ended.
    pub status: visioncore::NodeStatus,
    /// How long the tool ran. Zero for cached, skipped and disabled nodes.
    pub duration: Duration,
    /// Whether the result came from the cache because the inputs did not change.
    pub cached: bool,
    /// The outputs as short text by output name, for the spreadsheet's result cells. Images have
    /// no short form and are left out.
    pub shown: BTreeMap<String, String>,
}

/// What the last scan showed: its last image and the overlay of every node.
///
/// The image may still be on the GPU: it is read back only when someone asks for it.
#[derive(Clone, Debug)]
pub struct Frame {
    /// The scan this comes from.
    pub scan: u64,
    image: Values,
    /// The overlay items of all nodes, in the order the nodes ran.
    pub overlay: Vec<OverlayItem>,
}

impl Frame {
    /// The image, in host memory.
    ///
    /// # Errors
    ///
    /// The image could not be read back from the GPU.
    pub fn image(&self) -> Result<&Image, ToolError> {
        self.image.image("image")
    }
}

/// A program ready to run.
struct Program {
    id: Hash,
    job: Job,
}

enum Command {
    Load(Box<Program>, Sender<()>),
    Scan(ScanScope, Sender<Result<ScanReport, RuntimeError>>),
    SetTag(TagId, Value, Sender<Result<(), RuntimeError>>),
    /// The devices or links were replaced: start the program again with them.
    Reconfigured(Sender<()>),
    Wake,
    Shutdown,
}

/// What the scan thread shares with the rest of the runtime.
#[derive(Default)]
struct Shared {
    state: Option<State>,
    active: Option<Hash>,
    tags: BTreeMap<TagId, Value>,
    kernels_prepared: bool,
    frame: Option<Arc<Frame>>,
    /// Whether scans keep the image of every node (for a studio that shows any node's image).
    previews: bool,
    /// The image each node produced in the last scan, when `previews` is on.
    node_frames: BTreeMap<visioncore::NodePath, Arc<Frame>>,
    tag_names: BTreeMap<TagId, String>,
    fault: Option<String>,
    /// What is wrong with the tag mappings of the protocol links, for the running program.
    link_problems: Vec<String>,
}

/// A runtime: packages, devices, a GPU and a scan thread.
pub struct Runtime {
    config: RuntimeConfig,
    store: Store,
    tools: Arc<Registry>,
    gpu: Gpu,
    shared: Arc<Mutex<Shared>>,
    links: Arc<Mutex<Links>>,
    debugger: Arc<Debugger>,
    /// The image library programs add pictures to (a Dataset node), in `dataset` in the data
    /// folder. `None` when it cannot be opened.
    dataset: Option<Arc<Mutex<dataset::Dataset>>>,
    /// The open cameras; replaced as a whole when the devices are reconfigured.
    devices: Arc<Mutex<Arc<Devices>>>,
    drivers: DriverRegistry,
    devices_config: Mutex<DevicesConfig>,
    commands: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl Runtime {
    /// Starts a runtime: opens the package store, the cameras and the GPU, and the scan thread.
    /// No program runs until [`Runtime::activate_package`] gives it one.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Package`] when the package store cannot be opened.
    pub fn open(
        config: RuntimeConfig,
        tools: Registry,
        drivers: &DriverRegistry,
    ) -> Result<Self, RuntimeError> {
        let store = Store::open(&config.data_dir.join("packages"))?;
        let gpu = Gpu::new(match config.gpu {
            GpuChoice::Fastest => Preference::Fastest,
            GpuChoice::Software => Preference::Software,
        })
        .map_err(RuntimeError::NoGpu)?;
        // The devices a user set through the API (saved in the data folder) win over the ones in
        // the start-up configuration, which only say where to begin.
        let devices_config = load_devices(&config.data_dir).unwrap_or_else(|| DevicesConfig {
            cameras: config.cameras.clone(),
            protocols: config.protocols.clone(),
        });
        let dataset = dataset::Dataset::open(&config.data_dir.join("dataset"))
            .ok()
            .map(|library| Arc::new(Mutex::new(library)));
        let devices = Arc::new(Mutex::new(open_devices(
            drivers,
            &devices_config.cameras,
            &gpu,
            log_root(&config),
            dataset.as_ref(),
        )));
        let links = Arc::new(Mutex::new(Links::open(drivers, &devices_config.protocols)));
        // A program that crashed the runtime does not start running again on its own: after an
        // unacknowledged crash the runtime boots deactivated, whatever its boot state says.
        let crashes = crash::unacknowledged(&config.data_dir);
        let (boot_state, crash_fault) = if crashes.is_empty() {
            (config.boot_state, None)
        } else {
            (
                State::Deactivated,
                Some(format!(
                    "the runtime crashed ({} report(s) in {}): it started deactivated; \
                     acknowledge the reports to let the boot state apply again",
                    crashes.len(),
                    config.data_dir.join("crashes").display()
                )),
            )
        };
        let shared = Arc::new(Mutex::new(Shared {
            state: Some(boot_state),
            fault: crash_fault,
            ..Shared::default()
        }));
        let tools = Arc::new(tools);
        let debugger = Arc::new(Debugger::default());
        let (commands, inbox) = mpsc::channel();
        let thread = {
            let (shared, tools) = (Arc::clone(&shared), Arc::clone(&tools));
            let (links, devices) = (Arc::clone(&links), Arc::clone(&devices));
            let debugger = Arc::clone(&debugger);
            let settings = ScanSettings {
                retentive_path: config.data_dir.join("retentive.json"),
                device_budget: config.device_budget,
                scripts: scripting::MontyEngine::new(),
            };
            std::thread::Builder::new()
                .name("scan".to_owned())
                .spawn(move || {
                    scan_thread(
                        &inbox, &tools, &devices, &links, &debugger, &shared, &settings,
                    );
                })
                .map_err(RuntimeError::Thread)?
        };
        let runtime = Self {
            config,
            store,
            tools,
            gpu,
            shared,
            links,
            debugger,
            dataset,
            devices,
            drivers: drivers.clone(),
            devices_config: Mutex::new(devices_config),
            commands,
            thread: Some(thread),
        };
        // After a restart the runtime goes back to the program it was running, in its boot
        // state. If that program cannot start, the runtime says why and runs no scans.
        if let Ok(Some(id)) = runtime.store.active()
            && let Err(error) = runtime.activate_package(&id)
        {
            runtime.shared.lock().fault = Some(error.to_string());
        }
        Ok(runtime)
    }

    /// Sets the nodes a manual scan stops before, while the runtime is deactivated.
    pub fn set_breakpoints(&self, nodes: BTreeSet<visioncore::NodeId>) {
        self.debugger.set_breakpoints(nodes);
    }

    /// The node a scan is stopped before, if it is.
    #[must_use]
    pub fn paused_at(&self) -> Option<visioncore::NodeId> {
        self.debugger.paused_at()
    }

    /// The path to the node a scan is stopped before: the folders and function block instances it
    /// is inside, then the node.
    #[must_use]
    pub fn paused_path(&self) -> Option<Vec<visioncore::NodeId>> {
        self.debugger.paused_path()
    }

    /// Lets a stopped scan go on; with `step` it stops again before the next node.
    pub fn resume(&self, step: bool) {
        self.debugger.resume(step);
    }

    /// Makes the next manual scan stop before its first node, as a step does.
    pub fn step_next(&self) {
        self.debugger.step_next();
    }

    /// The crash reports nobody has acknowledged: their paths.
    #[must_use]
    pub fn crash_reports(&self) -> Vec<PathBuf> {
        crash::unacknowledged(&self.config.data_dir)
    }

    /// Marks the crash reports as read, which lets the boot state apply again at the next start,
    /// and clears the fault they caused.
    ///
    /// # Errors
    ///
    /// A report cannot be renamed.
    pub fn acknowledge_crashes(&self) -> std::io::Result<usize> {
        let count = crash::acknowledge(&self.config.data_dir)?;
        let mut shared = self.shared.lock();
        if shared
            .fault
            .as_deref()
            .is_some_and(|fault| fault.starts_with("the runtime crashed"))
        {
            shared.fault = None;
        }
        Ok(count)
    }

    /// The newest package of the store whose program has this name.
    fn find_program(&self, name: &str) -> Result<package::Hash, RuntimeError> {
        for id in self.store.history()? {
            let manifest = self.store.manifest(&id)?;
            if let Ok(job) = self.store.job(&manifest)
                && job.name == name
            {
                return Ok(id);
            }
        }
        Err(RuntimeError::NoSuchProgram(name.to_owned()))
    }

    /// What the runtime is configured to reach.
    #[must_use]
    pub fn devices_config(&self) -> DevicesConfig {
        self.devices_config.lock().clone()
    }

    /// Whether each camera is usable right now.
    #[must_use]
    pub fn camera_status(&self) -> BTreeMap<String, driver_api::DeviceStatus> {
        self.devices.lock().status()
    }

    /// The installed drivers.
    #[must_use]
    pub const fn drivers(&self) -> &DriverRegistry {
        &self.drivers
    }

    /// Replaces the cameras and protocol links. The new set is opened first and saved in the data
    /// folder, so it is still there after a restart; then the running program starts again with
    /// it. A device that cannot be opened is kept as failed and the others work.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Package`] when the configuration cannot be saved, or
    /// [`RuntimeError::Stopped`] when the runtime has stopped.
    pub fn set_devices(&self, wanted: DevicesConfig) -> Result<(), RuntimeError> {
        save_devices(&self.config.data_dir, &wanted)
            .map_err(|error| RuntimeError::Package(package::PackageError::Io(error)))?;
        *self.devices.lock() = open_devices(
            &self.drivers,
            &wanted.cameras,
            &self.gpu,
            log_root(&self.config),
            self.dataset.as_ref(),
        );
        *self.links.lock() = Links::open(&self.drivers, &wanted.protocols);
        *self.devices_config.lock() = wanted;
        let (done, wait) = mpsc::channel();
        self.commands
            .send(Command::Reconfigured(done))
            .map_err(|_| RuntimeError::Stopped)?;
        wait.recv().map_err(|_| RuntimeError::Stopped)
    }

    /// Whether each protocol link is usable, by driver id, and what is wrong with the tag
    /// mappings of the running program.
    #[must_use]
    pub fn links(&self) -> (Vec<(String, driver_api::DeviceStatus)>, Vec<String>) {
        (
            self.links.lock().status(),
            self.shared.lock().link_problems.clone(),
        )
    }

    /// Why the program that was running before a restart could not start, if it could not.
    #[must_use]
    pub fn fault(&self) -> Option<String> {
        self.shared.lock().fault.clone()
    }

    /// The package store, to add packages to.
    #[must_use]
    pub const fn store(&self) -> &Store {
        &self.store
    }

    /// The name of the GPU the runtime runs on.
    #[must_use]
    pub fn gpu_name(&self) -> &str {
        self.gpu.adapter_name()
    }

    /// The runtime's state.
    #[must_use]
    pub fn state(&self) -> State {
        self.shared.lock().state.unwrap_or(State::Deactivated)
    }

    /// Changes the state. Going to deactivated stops continuous scanning at once, between scans.
    pub fn set_state(&self, state: State) {
        self.shared.lock().state = Some(state);
        // The scan thread may be waiting for a command while it should start or stop.
        let _ = self.commands.send(Command::Wake);
    }

    /// The package that runs now.
    #[must_use]
    pub fn active_program(&self) -> Option<Hash> {
        self.shared.lock().active
    }

    /// Whether the kernels of the active package were loaded and prepared ahead of the first
    /// scan.
    #[must_use]
    pub fn kernels_prepared(&self) -> bool {
        self.shared.lock().kernels_prepared
    }

    /// Makes a package in the store the running program.
    ///
    /// The package must be complete and its program must pass the checks. Its GPU kernels, if it
    /// has any, are loaded and every pipeline is made now, so the first scan compiles nothing.
    /// The scan thread switches between two scans and keeps the values of retentive tags.
    ///
    /// # Errors
    ///
    /// The package is missing files, the program has problems, or its kernels do not load.
    pub fn activate_package(&self, id: &Hash) -> Result<(), RuntimeError> {
        let manifest = self.store.manifest(id)?;
        if let Some(missing) = self.store.missing(&manifest).first() {
            return Err(package::PackageError::Missing(*missing).into());
        }
        let job = self.store.job(&manifest)?;
        let problems = validate(&job, &self.tools);
        if !problems.is_empty() {
            return Err(RuntimeError::Program(problems));
        }
        let mut prepared = false;
        if let (gpu, Some(hash)) = (&self.gpu, manifest.files.get(BUNDLE_PATH)) {
            let bundle = KernelBundle::from_bytes(&self.store.get(hash)?)?;
            gpu.load_kernels(bundle);
            gpu.prepare()?;
            prepared = true;
        }
        let (done, wait) = mpsc::channel();
        self.commands
            .send(Command::Load(Box::new(Program { id: *id, job }), done))
            .map_err(|_| RuntimeError::Stopped)?;
        wait.recv().map_err(|_| RuntimeError::Stopped)?;
        self.shared.lock().kernels_prepared = prepared;
        self.store.activate(id)?;
        Ok(())
    }

    /// Runs one scan now and waits for it. Allowed while deactivated unless the configuration
    /// forbids manual scans.
    ///
    /// # Errors
    ///
    /// No program is active, or the runtime is deactivated and manual scans are not allowed.
    pub fn scan_now(&self) -> Result<ScanReport, RuntimeError> {
        self.scan_scope(ScanScope::Everything)
    }

    /// Runs one scan of the given scope now and waits for it. Otherwise like [`Self::scan_now`].
    ///
    /// # Errors
    ///
    /// No program is active, or the runtime is deactivated and manual scans are not allowed.
    pub fn scan_scope(&self, scope: ScanScope) -> Result<ScanReport, RuntimeError> {
        if self.state() == State::Deactivated && !self.config.manual_scans_while_deactivated {
            return Err(RuntimeError::Deactivated);
        }
        let (reply, wait) = mpsc::channel();
        self.commands
            .send(Command::Scan(scope, reply))
            .map_err(|_| RuntimeError::Stopped)?;
        wait.recv().map_err(|_| RuntimeError::Stopped)?
    }

    /// The names of the tags of the active program, by tag id (with their folders).
    #[must_use]
    pub fn tag_names(&self) -> BTreeMap<TagId, String> {
        self.shared.lock().tag_names.clone()
    }

    /// Switches on keeping the image of every node from each scan, for a viewer that shows the
    /// image of the node the user selected. Off by default: a deployed runtime keeps only the last
    /// image.
    pub fn set_previews(&self, on: bool) {
        let mut shared = self.shared.lock();
        shared.previews = on;
        if !on {
            shared.node_frames.clear();
        }
    }

    /// The image and overlays a node produced in the last scan, when previews are on and the node
    /// has an image output.
    #[must_use]
    pub fn node_frame(&self, path: &[visioncore::NodeId]) -> Option<Arc<Frame>> {
        self.shared.lock().node_frames.get(path).cloned()
    }

    /// The last image and overlays, if a scan produced an image.
    #[must_use]
    pub fn last_frame(&self) -> Option<Arc<Frame>> {
        self.shared.lock().frame.clone()
    }

    /// The values of all tags as of the end of the last scan.
    #[must_use]
    pub fn tags(&self) -> BTreeMap<TagId, Value> {
        self.shared.lock().tags.clone()
    }

    /// One tag's value.
    #[must_use]
    pub fn tag(&self, id: &TagId) -> Option<Value> {
        self.shared.lock().tags.get(id).cloned()
    }

    /// Writes a tag. The scan thread applies it between two scans, after checking the type.
    ///
    /// # Errors
    ///
    /// No program is active, or the tag is unknown or of another type.
    pub fn set_tag(&self, id: TagId, value: Value) -> Result<(), RuntimeError> {
        // A program name written to ProgramRequest switches the program, as DESIGN.md says: a
        // PLC, a script or the studio asks by name.
        if id == visioncore::system::PROGRAM_REQUEST
            && let Value::Text(name) = &value
            && !name.is_empty()
        {
            let target = self.find_program(name)?;
            return self.activate_package(&target);
        }
        let (reply, wait) = mpsc::channel();
        self.commands
            .send(Command::SetTag(id, value, reply))
            .map_err(|_| RuntimeError::Stopped)?;
        wait.recv().map_err(|_| RuntimeError::Stopped)?
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // The scan thread may have ended already, and then there is nothing to tell.
        let _ = self.commands.send(Command::Shutdown);
        if let Some(thread) = self.thread.take() {
            // A scan thread that panicked has left a crash report: nothing more to do here.
            let _ = thread.join();
        }
    }
}

/// Why `serve` returned.
enum Exit {
    Reload(Box<Program>, Sender<()>),
    Reconfigured(Sender<()>),
    Shutdown,
}

/// The log folder of a runtime: the one in its configuration, else `logs` in the data folder.
fn log_root(config: &RuntimeConfig) -> LogRoot {
    let root = LogRoot::new(
        config
            .log_dir
            .clone()
            .unwrap_or_else(|| config.data_dir.join("logs")),
        config.log_max_bytes,
    )
    .with_folder_cap(config.log_folder_max_bytes);
    config
        .log_extra_dirs
        .iter()
        .fold(root, |root, (name, folder)| {
            root.with_extra_folder(name, folder)
        })
}

/// Opens the cameras, with the GPU as the accelerator the tools may use and the log folder
/// programs may write in.
fn open_devices(
    drivers: &DriverRegistry,
    cameras: &BTreeMap<String, CameraConfig>,
    gpu: &Gpu,
    logs: LogRoot,
    dataset: Option<&Arc<Mutex<dataset::Dataset>>>,
) -> Arc<Devices> {
    let devices = Devices::open(drivers, cameras)
        .with_log_root(logs)
        .with_accelerator(Arc::new(gpu.clone()));
    Arc::new(match dataset {
        Some(dataset) => devices.with_dataset(Arc::clone(dataset)),
        None => devices,
    })
}

/// The file where the devices a user set are kept.
fn devices_path(data_dir: &std::path::Path) -> PathBuf {
    data_dir.join("devices.json")
}

fn load_devices(data_dir: &std::path::Path) -> Option<DevicesConfig> {
    let text = std::fs::read_to_string(devices_path(data_dir)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Writes the devices through a temporary file, so a crash never leaves half a file.
fn save_devices(data_dir: &std::path::Path, devices: &DevicesConfig) -> std::io::Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let path = devices_path(data_dir);
    let temporary = path.with_extension("tmp");
    let text = serde_json::to_string_pretty(devices).map_err(std::io::Error::other)?;
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, path)
}

/// Saves the retentive tag values. A failure is lost data after a restart, so it goes to standard
/// error, which the service manager collects, once for each different reason: `last_error` keeps
/// the reason, and a save that works clears it.
fn save_retentive(
    path: &std::path::Path,
    job: &Job,
    values: &visioncore::TagSnapshot,
    last_error: &mut Option<String>,
) {
    match retentive::save(path, job, values) {
        Ok(_) => *last_error = None,
        Err(error) => {
            let text = error.to_string();
            if last_error.as_deref() != Some(text.as_str()) {
                eprintln!(
                    "visioncraft-runtime: cannot save the retentive values to {}: {text}",
                    path.display()
                );
                *last_error = Some(text);
            }
        }
    }
}

/// The scan thread: waits for a program, then serves it until another program or a shutdown.
fn scan_thread(
    inbox: &Receiver<Command>,
    tools: &Arc<Registry>,
    devices_cell: &Arc<Mutex<Arc<Devices>>>,
    links: &Arc<Mutex<Links>>,
    debugger: &Arc<Debugger>,
    shared: &Arc<Mutex<Shared>>,
    settings: &ScanSettings,
) {
    let retentive_path = settings.retentive_path.as_path();
    // Until a program arrives, the only things that matter are loading one and shutting down.
    let mut next: Option<(Box<Program>, Sender<()>)> = None;
    let mut kept: Option<(Job, BTreeMap<TagId, Value>)> = None;
    // What the nodes of the last program remember: a program loaded again with a few nodes changed
    // runs only those, and the nodes after them.
    let mut memory: Option<visioncore::Memory> = None;
    loop {
        let (program, done) = match next.take() {
            Some(pair) => pair,
            None => match inbox.recv() {
                Ok(Command::Load(program, done)) => (program, done),
                Ok(Command::Scan(_, reply)) => {
                    // A caller that gave up waiting is no longer there to read the answer.
                    let _ = reply.send(Err(RuntimeError::NoProgram));
                    continue;
                }
                Ok(Command::SetTag(_, _, reply)) => {
                    // A caller that gave up waiting is no longer there to read the answer.
                    let _ = reply.send(Err(RuntimeError::NoProgram));
                    continue;
                }
                Ok(Command::Reconfigured(done)) => {
                    // A caller that gave up waiting is no longer there to read the answer.
                    let _ = done.send(());
                    continue;
                }
                Ok(Command::Wake) => continue,
                Ok(Command::Shutdown) | Err(_) => return,
            },
        };
        let Program { id, job } = *program;
        let mut tags = TagStore::new(&job.tags, &job.types);
        match kept.take() {
            Some((old_job, old_values)) => tags.restore(carry_over(
                &old_job.tags,
                &old_job.types,
                &old_values,
                &job.tags,
                &job.types,
            )),
            // The first program since boot: take back what the last run saved.
            None => tags.restore(retentive::load(retentive_path, &job)),
        }
        {
            let mut shared = shared.lock();
            shared.active = Some(id);
            shared.tags = tags.snapshot().clone();
            shared.tag_names = job
                .tags
                .all()
                .map(|tag| (tag.id, job.tags.path(tag)))
                .collect();
            shared.frame = None;
        }
        // A caller that gave up waiting is no longer there to read the answer.
        let _ = done.send(());
        // A change of devices restarts the program with them, keeping its tag values.
        let exit = loop {
            let devices = Arc::clone(&devices_cell.lock());
            let exit = serve(
                &job,
                &mut tags,
                &mut memory,
                World {
                    tools,
                    devices: &devices,
                    links,
                    debugger,
                    inbox,
                    shared,
                    settings,
                },
            );
            match exit {
                Exit::Reconfigured(done) => {
                    // The nodes' results come from the devices that went away.
                    memory = None;
                    // A caller that gave up waiting is no longer there to read the answer.
                    let _ = done.send(());
                }
                other => break other,
            }
        };
        // Whatever ends this program (a new one, a shutdown), its retentive values are kept.
        save_retentive(retentive_path, &job, tags.snapshot(), &mut None);
        kept = Some((job, tags.snapshot().clone()));
        match exit {
            Exit::Reload(program, done) => next = Some((program, done)),
            // The loop above handles a reconfiguration, so it never ends the program.
            Exit::Reconfigured(done) => {
                // A caller that gave up waiting is no longer there to read the answer.
                let _ = done.send(());
            }
            Exit::Shutdown => return,
        }
    }
}

/// Writes a tag from outside the program (the API, a protocol link). Also says whether the write
/// was the rising edge the job's trigger waits for.
fn write_tag(
    job: &Job,
    tags: &mut TagStore,
    id: TagId,
    value: Value,
) -> (Result<(), RuntimeError>, bool) {
    let was_high = matches!(tags.get(&id), Some(Value::Bool(true)));
    let result = tags
        .set(&job.tags, &job.types, id, value)
        .map_err(RuntimeError::from);
    let rose = result.is_ok()
        && !was_high
        && matches!(tags.get(&id), Some(Value::Bool(true)))
        && job.trigger == (Trigger::TagRising { tag: id });
    (result, rose)
}

/// What a running program reaches: the tools, the devices, the protocol links, the commands to
/// obey and what is shared with the rest of the runtime.
#[derive(Clone, Copy)]
struct World<'a> {
    tools: &'a Registry,
    devices: &'a Devices,
    links: &'a Arc<Mutex<Links>>,
    debugger: &'a Arc<Debugger>,
    inbox: &'a Receiver<Command>,
    shared: &'a Arc<Mutex<Shared>>,
    settings: &'a ScanSettings,
}

/// What the scan thread needs from the runtime's configuration.
struct ScanSettings {
    /// Where the retentive tag values are saved.
    retentive_path: std::path::PathBuf,
    /// The byte budget of the images a scan keeps on the GPU.
    device_budget: u64,
    /// Runs the scripts of script nodes.
    scripts: scripting::MontyEngine,
}

/// How often the retentive tag values reach the disk while scans change them.
const SAVE_EVERY: Duration = Duration::from_secs(1);
/// The heartbeat has a timer of its own: it must tick when scans are far apart.
const BEAT_EVERY: Duration = Duration::from_secs(1);
/// How often the protocol links exchange tags with the outside.
const LINK_EVERY: Duration = Duration::from_millis(20);

/// What `next_command` found.
enum Wait {
    /// A request for the scan thread.
    Command(Command),
    /// Nothing to handle: a scan ran, or the wait ended with nothing to do.
    Idle,
    /// The runtime is gone.
    Shutdown,
}

/// Runs one program: scans on request, and back to back while continuous scanning is on and the
/// runtime is activated.
fn serve(
    job: &Job,
    tags: &mut TagStore,
    memory: &mut Option<visioncore::Memory>,
    world: World<'_>,
) -> Exit {
    let mut state = ScanLoop::new(job, tags, world, memory.take().unwrap_or_default());
    let exit = serve_requests(&mut state);
    *memory = Some(state.executor.into_memory());
    exit
}

/// Obeys requests and runs scans until something ends the program.
fn serve_requests(state: &mut ScanLoop<'_>) -> Exit {
    loop {
        let now = Instant::now();
        state.save_retentive_if_due(now);
        state.beat_if_due(now);
        let activated = state.is_activated();
        state.exchange_links(now, activated);
        if state.run_timer_if_due(now, activated) {
            continue;
        }
        match state.next_command(now, activated) {
            Wait::Command(command) => {
                if let Some(exit) = state.handle(command, activated) {
                    return exit;
                }
            }
            Wait::Idle => {}
            Wait::Shutdown => return Exit::Shutdown,
        }
    }
}

/// Everything the scan thread keeps between two passes of its loop, with one method for each of
/// the loop's jobs.
struct ScanLoop<'a> {
    job: &'a Job,
    tags: &'a mut TagStore,
    executor: Executor<'a>,
    world: World<'a>,
    /// The path of every tag of the program, for the protocol links.
    names: BTreeMap<String, TagId>,
    has_links: bool,
    scans: u64,
    last_saved: Instant,
    /// The last reason saving the retentive values failed, so a failing disk is said once.
    save_error: Option<String>,
    next_beat: Instant,
    next_link: Instant,
    next_timer: Option<Instant>,
}

impl<'a> ScanLoop<'a> {
    fn new(
        job: &'a Job,
        tags: &'a mut TagStore,
        world: World<'a>,
        memory: visioncore::Memory,
    ) -> Self {
        let executor = Executor::new(job, world.tools)
            .with_memory(memory)
            .with_environment(world.devices)
            .with_script_engine(&world.settings.scripts)
            .with_device_budget(world.settings.device_budget);
        let names = bind_links(job, world.links, world.shared);
        let now = Instant::now();
        Self {
            job,
            tags,
            executor,
            has_links: !world.links.lock().is_empty(),
            world,
            names,
            scans: 0,
            last_saved: now,
            save_error: None,
            next_beat: now + BEAT_EVERY,
            next_link: now,
            next_timer: None,
        }
    }

    fn is_activated(&self) -> bool {
        self.world.shared.lock().state == Some(State::Activated)
    }

    /// Gives the rest of the runtime the tag values as they are now.
    fn publish_tags(&self) {
        self.world.shared.lock().tags = self.tags.snapshot().clone();
    }

    /// Runs one scan and publishes its tags and last image.
    fn run_scan(&mut self, scope: &ScanScope) -> ScanReport {
        let World {
            debugger, shared, ..
        } = self.world;
        let number = self.scans + 1;
        let mut image: Option<Value> = None;
        let mut overlay: Vec<OverlayItem> = Vec::new();
        let previews = shared.lock().previews;
        let mut node_frames: BTreeMap<visioncore::NodePath, Arc<Frame>> = BTreeMap::new();
        let mut nodes: Vec<NodeTiming> = Vec::new();
        // Breakpoints and steps stop before a node, so a scan that may stop runs one node at a time.
        let serial = debugger.armed() && !self.is_activated();
        let until = match scope {
            ScanScope::UpTo(path) => Some(path.as_slice()),
            ScanScope::Everything | ScanScope::Edited => None,
        };
        let summary = self.executor.scan_until(
            self.tags.snapshot(),
            ScanOptions {
                overlays: true,
                serial,
                reuse_devices: *scope != ScanScope::Everything,
            },
            until,
            &mut |event| match event {
                Event::NodeStarted(path) => {
                    crash::note(format!("scan {number}, node {path:?}"));
                    // Breakpoints only stop a deactivated runtime, at nodes at any depth.
                    let deactivated = shared.lock().state != Some(State::Activated);
                    debugger.before_node(path, deactivated);
                }
                Event::NodeFinished(report) => {
                    nodes.push(node_timing(report));
                    if let Some(found) = drawn_image(report) {
                        image = Some(found.clone());
                        if previews {
                            node_frames.insert(
                                report.path.clone(),
                                Arc::new(Frame {
                                    scan: number,
                                    image: Values::new().with("image", found.clone()),
                                    overlay: report.overlay.clone(),
                                }),
                            );
                        }
                    }
                    overlay.extend(report.overlay.iter().cloned());
                }
                _ => {}
            },
        );
        debugger.scan_ended();
        let refused: Vec<StoreError> =
            self.tags
                .end_scan(&self.job.tags, &self.job.types, &summary);
        drop(refused);
        self.scans = number;
        {
            let mut shared = shared.lock();
            shared.tags = self.tags.snapshot().clone();
            // A scan that stops at one node leaves the pictures of the other nodes as they were.
            if previews && until.is_some() {
                shared.node_frames.extend(node_frames);
            } else if previews {
                shared.node_frames = node_frames;
            }
            let frame = image.map(|image| {
                Arc::new(Frame {
                    scan: number,
                    image: Values::new().with("image", image),
                    overlay,
                })
            });
            if frame.is_some() || until.is_none() {
                shared.frame = frame;
            }
        }
        ScanReport {
            number,
            duration: summary.duration,
            failed_nodes: summary.failed_nodes,
            first_failure: summary.first_failure,
            nodes,
        }
    }

    /// Retentive values reach the disk at least once a second while scans change them.
    fn save_retentive_if_due(&mut self, now: Instant) {
        if self.last_saved.elapsed() >= SAVE_EVERY {
            save_retentive(
                self.world.settings.retentive_path.as_path(),
                self.job,
                self.tags.snapshot(),
                &mut self.save_error,
            );
            self.last_saved = now;
        }
    }

    fn beat_if_due(&mut self, now: Instant) {
        if now >= self.next_beat {
            self.tags.beat();
            self.publish_tags();
            self.next_beat = now + BEAT_EVERY;
        }
    }

    /// The protocol links: what the outside wrote goes into the tags, and the tags go out. A
    /// write that raises the trigger tag starts a scan.
    fn exchange_links(&mut self, now: Instant, activated: bool) {
        if !self.has_links || now < self.next_link {
            return;
        }
        self.next_link = now + LINK_EVERY;
        let writes = self.world.links.lock().take_writes();
        let mut rose = false;
        for (name, value) in writes {
            if let Some(id) = self.names.get(&name) {
                rose |= write_tag(self.job, self.tags, *id, value).1;
            }
        }
        let values: BTreeMap<String, Value> = self
            .names
            .iter()
            .filter_map(|(name, id)| self.tags.get(id).map(|value| (name.clone(), value.clone())))
            .collect();
        self.world.links.lock().publish(&values);
        self.publish_tags();
        if rose && activated {
            self.run_scan(&ScanScope::Everything);
        }
    }

    /// Runs the scan of a timer trigger that is due. Says whether it did.
    fn run_timer_if_due(&mut self, now: Instant, activated: bool) -> bool {
        let period = match self.job.trigger {
            Trigger::Timer { interval_ms } => {
                Some(Duration::from_millis(u64::from(interval_ms.max(1))))
            }
            _ => None,
        };
        self.next_timer = match (activated, period, self.next_timer) {
            (true, Some(period), None) => Some(now + period),
            (true, Some(_), due) => due,
            _ => None,
        };
        let (Some(due), Some(period)) = (self.next_timer, period) else {
            return false;
        };
        if now < due {
            return false;
        }
        self.run_scan(&ScanScope::Everything);
        // A period that passed while the scan ran is a trigger that was dropped.
        let end = Instant::now();
        let mut due = due + period;
        while due <= end {
            self.tags.count_missed_trigger();
            due += period;
        }
        self.publish_tags();
        self.next_timer = Some(due);
        true
    }

    /// With continuous scanning on, scans while no request waits. Otherwise sleeps until a request
    /// comes or the next timer, heartbeat or link exchange is due.
    fn next_command(&mut self, now: Instant, activated: bool) -> Wait {
        let inbox = self.world.inbox;
        if activated && self.job.trigger == Trigger::Continuous {
            return match inbox.try_recv() {
                Ok(command) => Wait::Command(command),
                Err(mpsc::TryRecvError::Empty) => {
                    self.run_scan(&ScanScope::Everything);
                    Wait::Idle
                }
                Err(mpsc::TryRecvError::Disconnected) => Wait::Shutdown,
            };
        }
        let mut wake = self
            .next_timer
            .map_or(self.next_beat, |due| due.min(self.next_beat));
        if self.has_links {
            wake = wake.min(self.next_link);
        }
        match inbox.recv_timeout(wake.saturating_duration_since(now)) {
            Ok(command) => Wait::Command(command),
            Err(mpsc::RecvTimeoutError::Timeout) => Wait::Idle,
            Err(mpsc::RecvTimeoutError::Disconnected) => Wait::Shutdown,
        }
    }

    /// Obeys one request. Returns how the program ends when the request ends it.
    fn handle(&mut self, command: Command, activated: bool) -> Option<Exit> {
        match command {
            Command::Load(program, done) => Some(Exit::Reload(program, done)),
            Command::Reconfigured(done) => Some(Exit::Reconfigured(done)),
            Command::Scan(scope, reply) => {
                // A caller that gave up waiting is no longer there to read the answer.
                let _ = reply.send(Ok(self.run_scan(&scope)));
                None
            }
            Command::SetTag(id, value, reply) => {
                let (result, rose) = write_tag(self.job, self.tags, id, value);
                self.publish_tags();
                // A watched tag that went from false to true starts a scan, once the writer has
                // its answer.
                let _ = reply.send(result);
                if rose && activated {
                    self.run_scan(&ScanScope::Everything);
                }
                None
            }
            Command::Wake => None,
            Command::Shutdown => Some(Exit::Shutdown),
        }
    }
}

/// The protocol links learn which of their mapped tags this program has, and with which types.
/// Returns the path of every tag of the program.
fn bind_links(job: &Job, links: &Mutex<Links>, shared: &Mutex<Shared>) -> BTreeMap<String, TagId> {
    let types: BTreeMap<String, tool_api::PortType> = job
        .tags
        .all()
        .filter_map(|tag| match &tag.data_type {
            visioncore::DataType::Scalar(port) => Some((job.tags.path(tag), port.clone())),
            _ => None,
        })
        .collect();
    let problems = links.lock().bind(&types);
    shared.lock().link_problems = problems;
    job.tags
        .all()
        .map(|tag| (job.tags.path(tag), tag.id))
        .collect()
}

/// What a finished node adds to the scan report.
fn node_timing(report: &visioncore::NodeReport) -> NodeTiming {
    NodeTiming {
        path: report.path.clone(),
        name: report.name.clone(),
        status: report.status.clone(),
        duration: report.duration,
        cached: report.cached,
        shown: report
            .outputs
            .as_ref()
            .map(|outputs| {
                outputs
                    .iter()
                    .filter(|(_, value)| !matches!(value, Value::Image(_) | Value::Device(_)))
                    .map(|(name, value)| (name.to_owned(), value.summary()))
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// The image a finished node produced, when there is one: the viewer shows the last.
fn drawn_image(report: &visioncore::NodeReport) -> Option<&Value> {
    report
        .outputs
        .as_ref()
        .and_then(|outputs| outputs.get("image"))
        .filter(|value| matches!(value, Value::Image(_) | Value::Device(_)))
}

#[cfg(test)]
mod tests {
    use tool_api::Layout;
    use visioncore::{NodeReport, NodeStatus};

    use super::*;

    fn finished(outputs: Option<Values>) -> NodeReport {
        NodeReport {
            path: Vec::new(),
            name: "node".to_owned(),
            status: NodeStatus::Ok,
            duration: Duration::from_millis(3),
            cached: false,
            outputs,
            overlay: Vec::new(),
        }
    }

    fn picture() -> Result<Value, ToolError> {
        Ok(Value::Image(Image::from_u8(1, 1, Layout::Mono, vec![0])?))
    }

    #[test]
    fn a_node_timing_shows_numbers_but_not_images() -> Result<(), ToolError> {
        let report = finished(Some(
            Values::new()
                .with("count", Value::LReal(2.5))
                .with("image", picture()?),
        ));
        let timing = node_timing(&report);
        assert_eq!(
            timing.shown,
            BTreeMap::from([("count".to_owned(), "2.500000".to_owned())])
        );
        assert_eq!(timing.duration, Duration::from_millis(3));
        Ok(())
    }

    #[test]
    fn a_node_without_outputs_shows_nothing() {
        assert!(node_timing(&finished(None)).shown.is_empty());
    }

    #[test]
    fn only_the_image_output_is_drawn() -> Result<(), ToolError> {
        let with_image = finished(Some(Values::new().with("image", picture()?)));
        assert!(drawn_image(&with_image).is_some());
        let other_name = finished(Some(Values::new().with("mask", picture()?)));
        assert!(drawn_image(&other_name).is_none());
        let number = finished(Some(Values::new().with("image", Value::LReal(1.0))));
        assert!(drawn_image(&number).is_none());
        Ok(())
    }
}

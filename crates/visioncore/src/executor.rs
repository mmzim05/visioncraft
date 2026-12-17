use parking_lot::{Mutex, MutexGuard};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use rayon::prelude::*;

use tool_api::{
    Environment, NoEnvironment, OverlayItem, ParamKind, ParamSpec, ParamValue, Params, PortType,
    Registry, Value, Values, execute_in,
};

use crate::graph::{Binding, FailurePolicy, Graph, Job, Node, NodeKind, Pin, Subgraph, ToolNode};
use crate::id::{NodeId, TagId};

/// A node's place in a job: the ids from the top level down to the node, so a node inside
/// a folder or a function block instance has its own entry for every instance.
pub type NodePath = Vec<NodeId>;

/// How a node ended in one scan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeStatus {
    /// The node ran, or its cached result was still valid.
    Ok,
    /// The node ran and failed, with a message.
    Failed(String),
    /// The node did not run because an input had no value.
    Skipped,
    /// The node is switched off. It holds its last outputs.
    Disabled,
}

/// What the executor reports about one node after it finished.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeReport {
    /// Where the node is.
    pub path: NodePath,
    /// The node's name.
    pub name: String,
    /// How it ended.
    pub status: NodeStatus,
    /// How long the tool ran. Zero for cached, skipped and disabled nodes.
    pub duration: Duration,
    /// Whether the result came from the cache because the inputs did not change.
    pub cached: bool,
    /// The node's outputs, `None` when it has no value.
    pub outputs: Option<Values>,
    /// The overlay, only when [`ScanOptions::overlays`] is set.
    pub overlay: Vec<OverlayItem>,
}

/// The totals of one scan.
#[derive(Clone, Debug, PartialEq)]
pub struct ScanSummary {
    /// Time from the start to the end of the scan, without event delivery.
    pub duration: Duration,
    /// How many nodes failed.
    pub failed_nodes: usize,
    /// The name and message of the first node that failed.
    pub first_failure: Option<(String, String)>,
    /// The tag writes of the scan. They are published together at the end, see
    /// [`crate::TagStore::end_scan`]. When two nodes write one tag, the later one wins.
    pub writes: BTreeMap<TagId, Value>,
}

/// What the executor tells its listener, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A scan began.
    ScanStarted,
    /// A node is about to run its tool.
    NodeStarted(NodePath),
    /// A node finished, ran or not.
    NodeFinished(Box<NodeReport>),
    /// The scan ended.
    ScanEnded(ScanSummary),
}

/// Settings for one scan.
#[derive(Clone, Copy, Debug, Default)]
pub struct ScanOptions {
    /// Collect overlay items. They are built only when someone is watching.
    pub overlays: bool,
    /// Run the nodes one at a time in wire order, and tell the listener that a node starts
    /// before it runs. A person stepping through a scan needs this: with several threads the
    /// listener hears of a level of nodes after it ran.
    pub serial: bool,
    /// Let a tool that reads from a device (such as Acquire) give its last result again when its
    /// inputs and parameters are the same, as a tool that does not read from a device always does.
    /// A person editing a parameter needs this: the picture must stay while the tools after it run
    /// again.
    pub reuse_devices: bool,
}

/// The tag values a scan reads. They are a snapshot taken at the start of the scan.
pub type TagSnapshot = BTreeMap<TagId, Value>;

#[derive(Default)]
struct NodeState {
    /// The last outputs of a successful run, held while the node is disabled.
    last: Option<Values>,
    /// The inputs, parameters and result of the last run.
    cache: Option<(Values, Params, tool_api::ToolOutput)>,
    /// The scan in which the node last ran or was found unchanged.
    used: u64,
    /// Which tool made `cache`: a result is not used for another tool or another version.
    tool: String,
    /// The state a script node that keeps state hands from one scan to the next. It belongs to
    /// the script text in `tool`: another text starts again from an empty state.
    script_state: Option<serde_json::Value>,
}

/// What an executor remembers of its nodes. A program that is loaded again gets it back, so the
/// nodes that did not change do not run again.
#[derive(Default)]
pub struct Memory {
    states: BTreeMap<NodePath, NodeState>,
    scans: u64,
}

impl NodeState {
    /// The accelerator images this node holds on to, as (id, bytes) pairs.
    fn device_images(&self) -> Vec<(usize, u64)> {
        let mut found = self
            .last
            .as_ref()
            .map_or_else(Vec::new, Values::device_images);
        if let Some((inputs, _, output)) = &self.cache {
            found.extend(inputs.device_images());
            found.extend(output.values.device_images());
        }
        found
    }
}

/// How many bytes of accelerator memory the result caches may hold unless told otherwise.
pub const DEFAULT_DEVICE_BUDGET: u64 = 512 * 1024 * 1024;

/// What a node produced in this scan, for the nodes that read from it.
struct Outcome {
    outputs: Option<Values>,
}

type Outcomes = BTreeMap<NodeId, Outcome>;

/// Which threads run the nodes of a scan.
enum Threads {
    /// The threads of the global rayon pool, one per core.
    All,
    /// The calling thread only.
    Serial,
    /// A pool of this executor's own.
    Pool(rayon::ThreadPool),
}

/// Runs a job, one scan at a time. Nodes that do not read from each other run at the same
/// time on several threads (see [`Executor::with_threads`]), and a result cache per node means
/// a node whose inputs did not change does not run again.
pub struct Executor<'a> {
    job: &'a Job,
    registry: &'a Registry,
    environment: &'a dyn Environment,
    scripts: Option<&'a dyn crate::script::ScriptEngine>,
    /// Each node's state is taken out of the map while the node runs, so nodes on different
    /// threads never wait for each other.
    state: Mutex<BTreeMap<NodePath, NodeState>>,
    threads: Threads,
    scans: u64,
    device_budget: u64,
}

/// What the nodes of a scan collect.
#[derive(Default)]
struct Got {
    /// The events not yet handed to the listener.
    events: Vec<Event>,
    failed: usize,
    first_failure: Option<(String, String)>,
    writes: BTreeMap<TagId, Value>,
}

/// What every node of a scan needs to read and where it reports.
struct Scan<'s> {
    tags: &'s TagSnapshot,
    options: ScanOptions,
    /// When set, only the node at this path and the nodes it reads from run.
    until: Option<&'s [NodeId]>,
    /// Where events go at once. A node on a worker thread has none: its events wait in `got`
    /// until its level is done, and the scan then hands them on in wire order.
    sink: Option<&'s mut dyn FnMut(&Event)>,
    got: Got,
}

impl<'s> Scan<'s> {
    fn worker(tags: &'s TagSnapshot, options: ScanOptions, until: Option<&'s [NodeId]>) -> Self {
        Self {
            tags,
            options,
            until,
            sink: None,
            got: Got::default(),
        }
    }

    fn emit(&mut self, event: Event) {
        match self.sink.as_mut() {
            Some(sink) => sink(&event),
            None => self.got.events.push(event),
        }
    }

    /// Takes over what a node on a worker thread collected.
    fn absorb(&mut self, got: Got) {
        for event in got.events {
            self.emit(event);
        }
        self.got.failed += got.failed;
        if self.got.first_failure.is_none() {
            self.got.first_failure = got.first_failure;
        }
        self.got.writes.extend(got.writes);
    }
}

impl<'a> Executor<'a> {
    /// An executor for a job. Run [`crate::validate`] first: the executor reports
    /// problems it meets as failed nodes but does not look for them in advance.
    pub fn new(job: &'a Job, registry: &'a Registry) -> Self {
        Self {
            job,
            registry,
            environment: &NoEnvironment,
            scripts: None,
            state: Mutex::new(BTreeMap::new()),
            threads: Threads::All,
            scans: 0,
            device_budget: DEFAULT_DEVICE_BUDGET,
        }
    }

    /// Starts with what an earlier executor of the same program remembered.
    #[must_use]
    pub fn with_memory(mut self, memory: Memory) -> Self {
        self.state = Mutex::new(memory.states);
        self.scans = memory.scans;
        self
    }

    /// What this executor remembers, to give to the executor of the next version of the program.
    #[must_use]
    pub fn into_memory(self) -> Memory {
        Memory {
            states: self.state.into_inner(),
            scans: self.scans,
        }
    }

    /// Gives the tools access to devices, such as cameras. Without it a tool that grabs
    /// images fails.
    #[must_use]
    pub fn with_environment(mut self, environment: &'a dyn Environment) -> Self {
        self.environment = environment;
        self
    }

    /// Gives script nodes an engine to run their scripts. Without one a script node fails.
    #[must_use]
    pub fn with_script_engine(mut self, engine: &'a dyn crate::script::ScriptEngine) -> Self {
        self.scripts = Some(engine);
        self
    }

    /// Sets how many threads run nodes at the same time. One runs the nodes one after the other
    /// on the calling thread. Without this call an executor uses every core.
    #[must_use]
    pub fn with_threads(mut self, threads: usize) -> Self {
        self.threads = match threads.max(1) {
            1 => Threads::Serial,
            count => rayon::ThreadPoolBuilder::new()
                .num_threads(count)
                .build()
                .map_or(Threads::All, Threads::Pool),
        };
        self
    }

    /// Sets how many bytes of accelerator memory (GPU images) the result caches may hold. When a
    /// scan leaves them over the budget, the nodes that ran longest ago lose their cached
    /// results first, and run again when next needed.
    #[must_use]
    pub fn with_device_budget(mut self, bytes: u64) -> Self {
        self.device_budget = bytes;
        self
    }

    /// Bytes of accelerator memory the result caches hold now. An image that several nodes hold
    /// counts once.
    pub fn device_bytes(&self) -> u64 {
        let mut seen: BTreeMap<usize, u64> = BTreeMap::new();
        for state in self.states().values() {
            seen.extend(state.device_images());
        }
        seen.values().sum()
    }

    fn states(&self) -> MutexGuard<'_, BTreeMap<NodePath, NodeState>> {
        self.state.lock()
    }

    /// Changes one node's state. The state is out of the map while `change` runs.
    fn with_state<R>(&self, path: &NodePath, change: impl FnOnce(&mut NodeState) -> R) -> R {
        let mut state = self.states().remove(path).unwrap_or_default();
        let result = change(&mut state);
        self.states().insert(path.clone(), state);
        result
    }

    /// Runs `work` on this executor's pool, when it has one.
    fn on_pool<R: Send>(&self, work: impl FnOnce() -> R + Send) -> R {
        match &self.threads {
            Threads::Pool(pool) => pool.install(work),
            Threads::All | Threads::Serial => work(),
        }
    }

    fn runs_in_parallel(&self, scan: &Scan) -> bool {
        !scan.options.serial && !matches!(self.threads, Threads::Serial)
    }

    /// Drops the cached results of the least recently used nodes until the accelerator images
    /// they hold fit the budget.
    fn enforce_device_budget(&mut self) {
        while self.device_bytes() > self.device_budget {
            let states = self.state.get_mut();
            let oldest = states
                .iter()
                .filter(|(_, state)| !state.device_images().is_empty())
                .min_by_key(|(_, state)| state.used)
                .map(|(path, _)| path.clone());
            let Some(path) = oldest else { break };
            if let Some(state) = states.get_mut(&path) {
                state.cache = None;
                state.last = None;
            }
        }
    }

    /// Runs one scan and reports through `sink`.
    pub fn scan(
        &mut self,
        tags: &TagSnapshot,
        options: ScanOptions,
        sink: &mut dyn FnMut(&Event),
    ) -> ScanSummary {
        self.scan_until(tags, options, None, sink)
    }

    /// Runs one scan that goes no further than the node at `until` (a path from the top graph):
    /// that node and the nodes it reads from run, the others do not and are not reported. A person
    /// who drags a parameter sees the node's result change without the tools after it running.
    pub fn scan_until(
        &mut self,
        tags: &TagSnapshot,
        options: ScanOptions,
        until: Option<&[NodeId]>,
        sink: &mut dyn FnMut(&Event),
    ) -> ScanSummary {
        let started = Instant::now();
        self.scans += 1;
        let mut scan = Scan {
            tags,
            options,
            until,
            sink: Some(sink),
            got: Got::default(),
        };
        scan.emit(Event::ScanStarted);
        let job = self.job;
        self.graph(&job.graph, &[], &BTreeMap::new(), &mut scan);
        let summary = ScanSummary {
            duration: started.elapsed(),
            failed_nodes: scan.got.failed,
            first_failure: scan.got.first_failure.take(),
            writes: std::mem::take(&mut scan.got.writes),
        };
        scan.emit(Event::ScanEnded(summary.clone()));
        self.enforce_device_budget();
        summary
    }

    /// Runs the nodes of a graph and returns what each produced. A level of nodes that read
    /// only from earlier levels runs at the same time on several threads; the events and
    /// tag writes of a level are then taken over in wire order, so a run reports the same
    /// whatever the threads did.
    fn graph(
        &self,
        graph: &Graph,
        prefix: &[NodeId],
        pins: &BTreeMap<String, Value>,
        scan: &mut Scan,
    ) -> Outcomes {
        let path_of = |id: NodeId| {
            let mut path = prefix.to_vec();
            path.push(id);
            path
        };
        let wanted = scan
            .until
            .filter(|target| target.starts_with(prefix))
            .and_then(|target| target.get(prefix.len()))
            .map(|first| upstream_of(graph, *first));
        let mut outcomes = Outcomes::new();
        for mut level in wire_levels(graph) {
            if let Some(wanted) = &wanted {
                level.retain(|id| wanted.contains(id));
            }
            if level.len() > 1 && self.runs_in_parallel(scan) {
                let (tags, options, until) = (scan.tags, scan.options, scan.until);
                let ran: Vec<(NodeId, Outcome, Got)> = self.on_pool(|| {
                    level
                        .par_iter()
                        .filter_map(|id| {
                            let node = graph.nodes.get(id)?;
                            let mut worker = Scan::worker(tags, options, until);
                            let outcome =
                                self.node(node, path_of(*id), &outcomes, pins, &mut worker);
                            Some((*id, outcome, worker.got))
                        })
                        .collect()
                });
                for (id, outcome, got) in ran {
                    scan.absorb(got);
                    outcomes.insert(id, outcome);
                }
            } else {
                for id in level {
                    let Some(node) = graph.nodes.get(&id) else {
                        continue;
                    };
                    let outcome = self.node(node, path_of(id), &outcomes, pins, scan);
                    outcomes.insert(id, outcome);
                }
            }
        }
        outcomes
    }

    fn node(
        &self,
        node: &Node,
        path: NodePath,
        outcomes: &Outcomes,
        pins: &BTreeMap<String, Value>,
        scan: &mut Scan,
    ) -> Outcome {
        let reader = Reader {
            outcomes,
            pins,
            tags: scan.tags,
        };
        let enabled = match reader.read(&node.enabled) {
            Read::Literal(flag) => *flag,
            Read::Value(Value::Bool(flag)) => flag,
            Read::Value(_) | Read::Missing => true,
        };
        if !enabled {
            let held = self.with_state(&path, |state| state.last.clone());
            let outputs = held.or_else(|| self.defaults(node));
            let report = report(node, path, NodeStatus::Disabled, outputs.clone());
            finish(scan, report);
            return Outcome { outputs };
        }
        let result = match &node.kind {
            NodeKind::Tool(tool) => self.tool_node(tool, &path, &reader, scan),
            NodeKind::Block(instance) => {
                let job = self.job;
                match job.blocks.get(&instance.block) {
                    Some(block) => {
                        self.subgraph(&block.body, &instance.inputs, &path, &reader, scan)
                    }
                    None => Err(Stop::Failed("the function block does not exist".to_owned())),
                }
            }
            NodeKind::Folder(folder) => {
                self.subgraph(&folder.body, &folder.inputs, &path, &reader, scan)
            }
            NodeKind::Script(script) => self.script_node(script, &path, &reader, scan),
        };
        let (status, outputs, overlay, duration, cached) = match result {
            Ok(done) => (
                NodeStatus::Ok,
                done.outputs,
                done.overlay,
                done.duration,
                done.cached,
            ),
            Err(Stop::Skipped) => (NodeStatus::Skipped, None, Vec::new(), Duration::ZERO, false),
            Err(Stop::Failed(message)) => {
                let policy = node.on_failure.unwrap_or(self.job.on_failure);
                let held = self.with_state(&path, |state| state.last.clone());
                let outputs = if policy == FailurePolicy::KeepLast {
                    held
                } else {
                    None
                };
                (
                    NodeStatus::Failed(message),
                    outputs,
                    Vec::new(),
                    Duration::ZERO,
                    false,
                )
            }
        };
        if status == NodeStatus::Ok
            && let Some(values) = &outputs
        {
            self.with_state(&path, |state| state.last = Some(values.clone()));
        }
        if status == NodeStatus::Ok
            && let Some(values) = &outputs
        {
            for (output, tag) in &node.writes {
                if let Some(value) = values.get(output) {
                    scan.got.writes.insert(*tag, value.clone());
                }
            }
        }
        let mut node_report = report(node, path, status, outputs.clone());
        node_report.overlay = overlay;
        node_report.duration = duration;
        node_report.cached = cached;
        finish(scan, node_report);
        Outcome { outputs }
    }

    fn tool_node(
        &self,
        tool: &ToolNode,
        path: &NodePath,
        reader: &Reader,
        scan: &mut Scan,
    ) -> Result<Done, Stop> {
        let registry = self.registry;
        let found = registry
            .get(&tool.tool, tool.version)
            .map_err(|error| Stop::Failed(error.to_string()))?;
        let descriptor = found.descriptor();
        let mut inputs = Values::new();
        for port in &descriptor.inputs {
            match tool
                .inputs
                .get(&port.name)
                .map(|binding| reader.read(binding))
            {
                Some(Read::Literal(value)) => inputs.insert(&port.name, value.clone()),
                Some(Read::Value(value)) => inputs.insert(&port.name, value),
                Some(Read::Missing) if port.optional => {}
                Some(Read::Missing) => return Err(Stop::Skipped),
                None if port.optional => {}
                None => {
                    return Err(Stop::Failed(format!(
                        "input '{}' is not connected",
                        port.name
                    )));
                }
            }
        }
        let mut params = Params::new();
        for (name, binding) in &tool.params {
            let Some(spec) = descriptor.params.iter().find(|spec| &spec.name == name) else {
                return Err(Stop::Failed(format!("the tool has no parameter '{name}'")));
            };
            match reader.read(binding) {
                Read::Literal(value) => params.insert(name, value.clone()),
                Read::Value(value) => {
                    let converted = param_from_value(spec, &value).map_err(Stop::Failed)?;
                    params.insert(name, converted);
                }
                Read::Missing => return Err(Stop::Skipped),
            }
        }
        let cacheable = found.cacheable();
        let reusable = cacheable || scan.options.reuse_devices;
        let key = format!("{}@{}", tool.tool, tool.version);
        let now = self.scans;
        let overlays = scan.options.overlays;
        let hit = self.with_state(path, |state| {
            state.used = now;
            match &state.cache {
                Some((old_inputs, old_params, output))
                    if reusable
                        && state.tool == key
                        && *old_inputs == inputs
                        && *old_params == params =>
                {
                    let overlay = if overlays {
                        output.overlay.clone()
                    } else {
                        Vec::new()
                    };
                    Some((output.values.clone(), overlay))
                }
                _ => None,
            }
        });
        if let Some((values, overlay)) = hit {
            return Ok(Done {
                outputs: Some(values),
                overlay,
                duration: Duration::ZERO,
                cached: true,
            });
        }
        scan.emit(Event::NodeStarted(path.clone()));
        let started = Instant::now();
        let output = execute_in(found.as_ref(), &inputs, &params, self.environment)
            .map_err(|error| Stop::Failed(error.to_string()))?;
        let duration = started.elapsed();
        let overlay = if scan.options.overlays {
            output.overlay.clone()
        } else {
            Vec::new()
        };
        let values = output.values.clone();
        self.with_state(path, |state| {
            state.cache = Some((inputs, params, output));
            state.tool = key;
        });
        Ok(Done {
            outputs: Some(values),
            overlay,
            duration,
            cached: false,
        })
    }

    /// Runs a script node that keeps state: it runs in every scan, whatever its inputs, with the
    /// state its last successful run gave. A run that fails keeps the old state.
    fn script_with_state(
        &self,
        engine: &dyn crate::script::ScriptEngine,
        script: &crate::graph::ScriptNode,
        path: &NodePath,
        given: &BTreeMap<String, Value>,
        key: String,
        scan: &mut Scan,
    ) -> Result<Done, Stop> {
        let now = self.scans;
        let before = self.with_state(path, |state| {
            state.used = now;
            match (&state.script_state, state.tool == key) {
                (Some(kept), true) => kept.clone(),
                _ => serde_json::Value::Object(serde_json::Map::new()),
            }
        });
        scan.emit(Event::NodeStarted(path.clone()));
        let started = Instant::now();
        let (produced, after) = engine
            .run_with_state(
                &crate::script::ScriptRequest {
                    code: &script.code,
                    inputs: given,
                    outputs: &script.output_pins,
                    time_limit: script
                        .time_limit_ms
                        .map(|ms| Duration::from_millis(u64::from(ms))),
                },
                &before,
            )
            .map_err(Stop::Failed)?;
        let duration = started.elapsed();
        let mut values = Values::new();
        for pin in &script.output_pins {
            match produced.get(&pin.name) {
                Some(value) => values.insert(&pin.name, value.clone()),
                None => {
                    return Err(Stop::Failed(format!(
                        "the script gave no value for the output pin '{}'",
                        pin.name
                    )));
                }
            }
        }
        self.with_state(path, |state| {
            state.script_state = Some(after);
            state.cache = None;
            state.tool = key;
        });
        Ok(Done {
            outputs: Some(values),
            overlay: Vec::new(),
            duration,
            cached: false,
        })
    }

    /// Runs a script node: its inputs are read like those of a tool, and a script that was run
    /// with the same inputs before gives the same outputs without running again.
    fn script_node(
        &self,
        script: &crate::graph::ScriptNode,
        path: &NodePath,
        reader: &Reader,
        scan: &mut Scan,
    ) -> Result<Done, Stop> {
        let formulas = crate::formula::FormulaEngine;
        let engine: &dyn crate::script::ScriptEngine = match script.language {
            crate::graph::ScriptLanguage::Formula => &formulas,
            crate::graph::ScriptLanguage::Python => {
                let Some(engine) = self.scripts else {
                    return Err(Stop::Failed(
                        "this program cannot run scripts: it has no script engine".to_owned(),
                    ));
                };
                engine
            }
        };
        let mut given = BTreeMap::new();
        let mut inputs = Values::new();
        for pin in &script.input_pins {
            let Some(binding) = script.inputs.get(&pin.name) else {
                return Err(Stop::Failed(format!(
                    "input pin '{}' is not connected",
                    pin.name
                )));
            };
            let value = match reader.read(binding) {
                Read::Literal(value) => value.clone(),
                Read::Value(value) => value,
                Read::Missing => return Err(Stop::Skipped),
            };
            inputs.insert(&pin.name, value.clone());
            given.insert(pin.name.clone(), value);
        }
        let params = Params::new();
        // A result is the script's own: another code gives another result.
        let key = match script.language {
            crate::graph::ScriptLanguage::Formula => format!("formula:{}", script.code),
            crate::graph::ScriptLanguage::Python => format!("script:{}", script.code),
        };
        let now = self.scans;
        if script.keeps_state {
            return self.script_with_state(engine, script, path, &given, key, scan);
        }
        let hit = self.with_state(path, |state| {
            state.used = now;
            match &state.cache {
                Some((old_inputs, old_params, output))
                    if state.tool == key && *old_inputs == inputs && *old_params == params =>
                {
                    Some(output.values.clone())
                }
                _ => None,
            }
        });
        if let Some(values) = hit {
            return Ok(Done {
                outputs: Some(values),
                overlay: Vec::new(),
                duration: Duration::ZERO,
                cached: true,
            });
        }
        scan.emit(Event::NodeStarted(path.clone()));
        let started = Instant::now();
        let produced = engine
            .run(&crate::script::ScriptRequest {
                code: &script.code,
                inputs: &given,
                outputs: &script.output_pins,
                time_limit: script
                    .time_limit_ms
                    .map(|ms| Duration::from_millis(u64::from(ms))),
            })
            .map_err(Stop::Failed)?;
        let duration = started.elapsed();
        let mut values = Values::new();
        for pin in &script.output_pins {
            match produced.get(&pin.name) {
                Some(value) => values.insert(&pin.name, value.clone()),
                None => {
                    return Err(Stop::Failed(format!(
                        "the script gave no value for the output pin '{}'",
                        pin.name
                    )));
                }
            }
        }
        self.with_state(path, |state| {
            state.cache = Some((
                inputs,
                params,
                tool_api::ToolOutput {
                    values: values.clone(),
                    overlay: Vec::new(),
                },
            ));
            state.tool = key;
        });
        Ok(Done {
            outputs: Some(values),
            overlay: Vec::new(),
            duration,
            cached: false,
        })
    }

    /// Runs the body of a function block instance or a folder.
    fn subgraph(
        &self,
        body: &Subgraph,
        bindings: &BTreeMap<String, crate::graph::InputBinding>,
        path: &NodePath,
        reader: &Reader,
        scan: &mut Scan,
    ) -> Result<Done, Stop> {
        let mut pins = BTreeMap::new();
        for pin in &body.inputs {
            let Some(binding) = bindings.get(&pin.name) else {
                return Err(Stop::Failed(format!(
                    "input pin '{}' is not connected",
                    pin.name
                )));
            };
            match reader.read(binding) {
                Read::Literal(value) => pins.insert(pin.name.clone(), value.clone()),
                Read::Value(value) => pins.insert(pin.name.clone(), value),
                Read::Missing => return Err(Stop::Skipped),
            };
        }
        let outcomes = self.graph(&body.graph, path, &pins, scan);
        let inner = Reader {
            outcomes: &outcomes,
            pins: &pins,
            tags: scan.tags,
        };
        let mut outputs = Values::new();
        for pin in &body.outputs {
            let value = body
                .output_bindings
                .get(&pin.name)
                .map(|binding| inner.read(binding));
            match value {
                Some(Read::Literal(value)) => outputs.insert(&pin.name, value.clone()),
                Some(Read::Value(value)) => outputs.insert(&pin.name, value),
                Some(Read::Missing) | None => {}
            }
        }
        Ok(Done {
            outputs: Some(outputs),
            overlay: Vec::new(),
            duration: Duration::ZERO,
            cached: false,
        })
    }

    /// The outputs of a node that has never run: the type default for numbers, flags and
    /// text, and nothing for everything else.
    fn defaults(&self, node: &Node) -> Option<Values> {
        let ports: Vec<Pin> = match &node.kind {
            NodeKind::Tool(tool) => self
                .registry
                .get(&tool.tool, tool.version)
                .map(|found| {
                    found
                        .descriptor()
                        .outputs
                        .iter()
                        .map(|port| Pin {
                            name: port.name.clone(),
                            port_type: port.port_type.clone(),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            NodeKind::Block(instance) => self
                .job
                .blocks
                .get(&instance.block)
                .map(|block| block.body.outputs.clone())
                .unwrap_or_default(),
            NodeKind::Folder(folder) => folder.body.outputs.clone(),
            NodeKind::Script(script) => script.output_pins.clone(),
        };
        let mut values = Values::new();
        for pin in ports {
            if let Some(value) = default_value(&pin.port_type) {
                values.insert(&pin.name, value);
            }
        }
        let has_values = values.iter().next().is_some();
        has_values.then_some(values)
    }
}

fn default_value(port_type: &PortType) -> Option<Value> {
    match port_type {
        PortType::Bool => Some(Value::Bool(false)),
        PortType::Text => Some(Value::Text(String::new())),
        PortType::Real => Some(Value::Real(0.0)),
        PortType::LReal => Some(Value::LReal(0.0)),
        PortType::Integer(kind) => Value::integer(*kind, 0).ok(),
        _ => None,
    }
}

fn report(node: &Node, path: NodePath, status: NodeStatus, outputs: Option<Values>) -> NodeReport {
    NodeReport {
        path,
        name: node.name.clone(),
        status,
        duration: Duration::ZERO,
        cached: false,
        outputs,
        overlay: Vec::new(),
    }
}

fn finish(scan: &mut Scan, report: NodeReport) {
    if let NodeStatus::Failed(message) = &report.status {
        scan.got.failed += 1;
        if scan.got.first_failure.is_none() {
            scan.got.first_failure = Some((report.name.clone(), message.clone()));
        }
    }
    scan.emit(Event::NodeFinished(Box::new(report)));
}

/// Why a node did not produce a result.
enum Stop {
    Skipped,
    Failed(String),
}

/// A node's result.
struct Done {
    outputs: Option<Values>,
    overlay: Vec<OverlayItem>,
    duration: Duration,
    cached: bool,
}

/// What reading a binding gave.
enum Read<'b, Literal> {
    Literal(&'b Literal),
    Value(Value),
    /// A wire, tag or pin with no value.
    Missing,
}

/// Reads bindings from the nodes already run in this graph, the pins and the tags.
struct Reader<'r> {
    outcomes: &'r Outcomes,
    pins: &'r BTreeMap<String, Value>,
    tags: &'r TagSnapshot,
}

impl Reader<'_> {
    fn read<'b, Literal>(&self, binding: &'b Binding<Literal>) -> Read<'b, Literal> {
        let found = match binding {
            Binding::Literal(literal) => return Read::Literal(literal),
            Binding::Wire { node, output } => self
                .outcomes
                .get(node)
                .and_then(|outcome| outcome.outputs.as_ref())
                .and_then(|values| values.get(output))
                .cloned(),
            Binding::Tag(id) => self.tags.get(id).cloned(),
            Binding::Pin(name) => self.pins.get(name).cloned(),
        };
        found.map_or(Read::Missing, Read::Value)
    }
}

/// Turns a value that arrived through a wire, tag or pin into a parameter value.
fn param_from_value(spec: &ParamSpec, value: &Value) -> Result<ParamValue, String> {
    let converted = match (&spec.kind, value) {
        (ParamKind::Number { .. }, Value::LReal(number)) => ParamValue::Number(*number),
        (ParamKind::Number { .. }, Value::Real(number)) => ParamValue::Number(f64::from(*number)),
        (ParamKind::Number { .. }, Value::Integer(integer)) => {
            ParamValue::Number(integer.value() as f64)
        }
        (ParamKind::Integer { .. }, Value::Integer(integer)) => {
            let number = i64::try_from(integer.value())
                .map_err(|_| "the integer is too large".to_owned())?;
            ParamValue::Integer(number)
        }
        (ParamKind::Bool, Value::Bool(flag)) => ParamValue::Bool(*flag),
        (ParamKind::Text, Value::Text(text)) => ParamValue::Text(text.clone()),
        (ParamKind::Choice { .. }, Value::Text(text)) => ParamValue::Choice(text.clone()),
        (ParamKind::Point, Value::Point(point)) => ParamValue::Point(*point),
        (ParamKind::Line, Value::Line(line)) => ParamValue::Line(*line),
        (ParamKind::Circle, Value::Circle(circle)) => ParamValue::Circle(*circle),
        (ParamKind::Region, Value::Region(region)) => ParamValue::Region(region.clone()),
        _ => {
            return Err(format!(
                "parameter '{}' cannot take a {}",
                spec.name,
                value.port_type()
            ));
        }
    };
    Ok(converted)
}

/// `id` and every node of the graph it reads from, directly or not.
fn upstream_of(graph: &Graph, id: NodeId) -> BTreeSet<NodeId> {
    let mut found = BTreeSet::from([id]);
    let mut open = vec![id];
    while let Some(next) = open.pop() {
        let Some(node) = graph.nodes.get(&next) else {
            continue;
        };
        for source in node.wire_sources() {
            if graph.nodes.contains_key(&source) && found.insert(source) {
                open.push(source);
            }
        }
    }
    found
}

/// The node ids in levels: every node reads only from nodes in earlier levels, so the nodes of
/// one level can run at the same time. Nodes caught in a wire loop make the last level, and read
/// nothing from each other. Inside a level the ids keep the order of the graph.
fn wire_levels(graph: &Graph) -> Vec<Vec<NodeId>> {
    let sources = |id: &NodeId| -> Vec<NodeId> {
        graph
            .nodes
            .get(id)
            .map(|node| {
                node.wire_sources()
                    .into_iter()
                    .filter(|source| graph.nodes.contains_key(source) && source != id)
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut levels = Vec::new();
    let mut done = BTreeSet::new();
    loop {
        let ready: Vec<NodeId> = graph
            .nodes
            .keys()
            .filter(|id| {
                !done.contains(*id) && sources(id).iter().all(|source| done.contains(source))
            })
            .copied()
            .collect();
        if ready.is_empty() {
            break;
        }
        done.extend(ready.iter().copied());
        levels.push(ready);
    }
    let looped: Vec<NodeId> = graph
        .nodes
        .keys()
        .filter(|id| !done.contains(*id))
        .copied()
        .collect();
    if !looped.is_empty() {
        levels.push(looped);
    }
    levels
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use tool_api::{Descriptor, PortSpec, Tool, ToolError, ToolOutput};

    use super::*;
    use crate::graph::{BlockNode, FolderNode, FunctionBlock, InputBinding};
    use crate::id::BlockId;

    /// Adds `a` and `b`, counting how often it ran. Fails while `broken` is set.
    struct Add {
        descriptor: Descriptor,
        runs: Arc<AtomicUsize>,
        broken: Arc<AtomicBool>,
    }

    impl Add {
        fn new(runs: &Arc<AtomicUsize>, broken: &Arc<AtomicBool>) -> Self {
            let port = |name: &str| PortSpec::required(name, PortType::LReal);
            let descriptor = Descriptor {
                id: "math.add".to_owned(),
                version: 1,
                name: "Add".to_owned(),
                category: "Math".to_owned(),
                keywords: Vec::new(),
                inputs: vec![port("a"), port("b")],
                outputs: vec![port("sum")],
                params: Vec::new(),
                sheet: Vec::new(),
                changelog: String::new(),
            };
            Self {
                descriptor,
                runs: runs.clone(),
                broken: broken.clone(),
            }
        }
    }

    impl Tool for Add {
        fn descriptor(&self) -> &Descriptor {
            &self.descriptor
        }

        fn run(
            &self,
            inputs: &Values,
            _: &Params,
            _: &dyn Environment,
        ) -> Result<ToolOutput, ToolError> {
            self.runs.fetch_add(1, Ordering::SeqCst);
            if self.broken.load(Ordering::SeqCst) {
                return Err(ToolError::Failed("broken".to_owned()));
            }
            let sum = inputs.number("a")? + inputs.number("b")?;
            Ok(ToolOutput {
                values: Values::new().with("sum", Value::LReal(sum)),
                overlay: Vec::new(),
            })
        }
    }

    struct Fixture {
        registry: Registry,
        runs: Arc<AtomicUsize>,
        broken: Arc<AtomicBool>,
    }

    fn fixture() -> Result<Fixture, ToolError> {
        let runs = Arc::new(AtomicUsize::new(0));
        let broken = Arc::new(AtomicBool::new(false));
        let mut registry = Registry::new();
        registry.register(Arc::new(Add::new(&runs, &broken)))?;
        Ok(Fixture {
            registry,
            runs,
            broken,
        })
    }

    fn number(value: f64) -> InputBinding {
        Binding::Literal(Value::LReal(value))
    }

    fn wire(node: NodeId) -> InputBinding {
        Binding::Wire {
            node,
            output: "sum".to_owned(),
        }
    }

    fn add(name: &str, a: InputBinding, b: InputBinding) -> Node {
        let mut tool = ToolNode {
            tool: "math.add".to_owned(),
            version: 1,
            ..ToolNode::default()
        };
        tool.inputs.insert("a".to_owned(), a);
        tool.inputs.insert("b".to_owned(), b);
        Node::new(name, NodeKind::Tool(tool))
    }

    /// Runs a scan and returns the reports by node name (the last one wins).
    fn scan(
        executor: &mut Executor,
        tags: &TagSnapshot,
    ) -> (ScanSummary, BTreeMap<String, NodeReport>, Vec<Event>) {
        let mut events = Vec::new();
        let summary = executor.scan(tags, ScanOptions::default(), &mut |event| {
            events.push(event.clone())
        });
        let mut reports = BTreeMap::new();
        for event in &events {
            if let Event::NodeFinished(report) = event {
                reports.insert(report.name.clone(), (**report).clone());
            }
        }
        (summary, reports, events)
    }

    fn sum(report: &NodeReport) -> Option<f64> {
        report
            .outputs
            .as_ref()
            .and_then(|values| values.number("sum").ok())
    }

    #[test]
    fn nodes_run_in_wire_order_and_pass_values() -> Result<(), ToolError> {
        let fixture = fixture()?;
        let mut job = Job::new("order");
        // Added in the wrong order on purpose: the executor sorts by wires.
        let first = add("first", number(1.0), number(2.0));
        let second = add("second", wire(first.id), number(10.0));
        job.graph.add(second);
        job.graph.add(first);
        let mut executor = Executor::new(&job, &fixture.registry);
        let (summary, reports, events) = scan(&mut executor, &TagSnapshot::new());
        assert_eq!(sum(&reports["first"]), Some(3.0));
        assert_eq!(sum(&reports["second"]), Some(13.0));
        assert_eq!(summary.failed_nodes, 0);
        assert_eq!(events.first(), Some(&Event::ScanStarted));
        assert!(matches!(events.last(), Some(Event::ScanEnded(_))));
        Ok(())
    }

    #[test]
    fn unchanged_inputs_use_the_cache() -> Result<(), ToolError> {
        let fixture = fixture()?;
        let mut job = Job::new("cache");
        job.graph.add(add("sum", number(1.0), number(2.0)));
        let mut executor = Executor::new(&job, &fixture.registry);
        let (_, first, _) = scan(&mut executor, &TagSnapshot::new());
        let (_, second, _) = scan(&mut executor, &TagSnapshot::new());
        assert_eq!(fixture.runs.load(Ordering::SeqCst), 1);
        assert!(!first["sum"].cached);
        assert!(second["sum"].cached);
        assert_eq!(sum(&second["sum"]), Some(3.0));

        // A tag-bound input that changes makes the node run again.
        let tag = TagId::new();
        let mut job = Job::new("cache");
        job.graph.add(add("sum", Binding::Tag(tag), number(2.0)));
        let mut executor = Executor::new(&job, &fixture.registry);
        let mut tags = TagSnapshot::new();
        tags.insert(tag, Value::LReal(1.0));
        scan(&mut executor, &tags);
        tags.insert(tag, Value::LReal(5.0));
        let (_, reports, _) = scan(&mut executor, &tags);
        assert_eq!(sum(&reports["sum"]), Some(7.0));
        assert_eq!(fixture.runs.load(Ordering::SeqCst), 3);
        Ok(())
    }

    #[test]
    fn a_failed_node_skips_its_readers_but_not_independent_nodes() -> Result<(), ToolError> {
        let fixture = fixture()?;
        fixture.broken.store(true, Ordering::SeqCst);
        let mut job = Job::new("failure");
        let bad = add("bad", number(1.0), number(1.0));
        let reader = add("reader", wire(bad.id), number(1.0));
        job.graph.add(bad);
        job.graph.add(reader);
        let mut executor = Executor::new(&job, &fixture.registry);
        let (summary, reports, _) = scan(&mut executor, &TagSnapshot::new());
        assert_eq!(
            reports["bad"].status,
            NodeStatus::Failed("broken".to_owned())
        );
        assert_eq!(reports["reader"].status, NodeStatus::Skipped);
        assert_eq!(summary.failed_nodes, 1);
        assert_eq!(
            summary.first_failure,
            Some(("bad".to_owned(), "broken".to_owned()))
        );
        Ok(())
    }

    #[test]
    fn keep_last_holds_the_old_outputs_after_a_failure() -> Result<(), ToolError> {
        let fixture = fixture()?;
        let mut job = Job::new("keep");
        let mut node = add("node", Binding::Tag(TagId::new()), number(0.0));
        node.on_failure = Some(FailurePolicy::KeepLast);
        let tag = match &node.kind {
            NodeKind::Tool(tool) => match tool.inputs.get("a") {
                Some(Binding::Tag(tag)) => *tag,
                _ => TagId::new(),
            },
            _ => TagId::new(),
        };
        job.graph.add(node);
        let mut executor = Executor::new(&job, &fixture.registry);
        let mut tags = TagSnapshot::new();
        tags.insert(tag, Value::LReal(4.0));
        let (_, good, _) = scan(&mut executor, &tags);
        assert_eq!(sum(&good["node"]), Some(4.0));
        fixture.broken.store(true, Ordering::SeqCst);
        tags.insert(tag, Value::LReal(9.0));
        let (_, bad, _) = scan(&mut executor, &tags);
        assert!(matches!(bad["node"].status, NodeStatus::Failed(_)));
        assert_eq!(sum(&bad["node"]), Some(4.0));
        Ok(())
    }

    #[test]
    fn a_missing_tag_skips_the_node() -> Result<(), ToolError> {
        let fixture = fixture()?;
        let mut job = Job::new("tag");
        job.graph
            .add(add("node", Binding::Tag(TagId::new()), number(1.0)));
        let mut executor = Executor::new(&job, &fixture.registry);
        let (_, reports, _) = scan(&mut executor, &TagSnapshot::new());
        assert_eq!(reports["node"].status, NodeStatus::Skipped);
        assert_eq!(fixture.runs.load(Ordering::SeqCst), 0);
        Ok(())
    }

    #[test]
    fn a_disabled_node_holds_its_outputs_and_starts_with_defaults() -> Result<(), ToolError> {
        let fixture = fixture()?;
        let mut job = Job::new("disabled");
        let switch = TagId::new();
        let mut node = add("node", number(2.0), number(3.0));
        node.enabled = Binding::Tag(switch);
        job.graph.add(node);
        let mut executor = Executor::new(&job, &fixture.registry);
        let mut tags = TagSnapshot::new();
        tags.insert(switch, Value::Bool(false));
        let (_, never, _) = scan(&mut executor, &tags);
        assert_eq!(never["node"].status, NodeStatus::Disabled);
        assert_eq!(sum(&never["node"]), Some(0.0));
        assert_eq!(fixture.runs.load(Ordering::SeqCst), 0);
        tags.insert(switch, Value::Bool(true));
        let (_, ran, _) = scan(&mut executor, &tags);
        assert_eq!(sum(&ran["node"]), Some(5.0));
        tags.insert(switch, Value::Bool(false));
        let (_, held, _) = scan(&mut executor, &tags);
        assert_eq!(held["node"].status, NodeStatus::Disabled);
        assert_eq!(sum(&held["node"]), Some(5.0));
        Ok(())
    }

    #[test]
    fn function_block_instances_and_folders_run_their_bodies() -> Result<(), ToolError> {
        let fixture = fixture()?;
        let pin = |name: &str| Pin {
            name: name.to_owned(),
            port_type: PortType::LReal,
        };
        let mut body = Subgraph {
            inputs: vec![pin("in")],
            outputs: vec![pin("out")],
            ..Subgraph::default()
        };
        let inner = body
            .graph
            .add(add("inner", Binding::Pin("in".to_owned()), number(100.0)));
        body.output_bindings.insert("out".to_owned(), wire(inner));
        let block = FunctionBlock {
            id: BlockId::new(),
            name: "Plus100".to_owned(),
            body: body.clone(),
        };

        let mut job = Job::new("blocks");
        let instance = |value: f64| BlockNode {
            block: block.id,
            inputs: BTreeMap::from([("in".to_owned(), number(value))]),
        };
        job.blocks.insert(block.id, block.clone());
        let one = job
            .graph
            .add(Node::new("one", NodeKind::Block(instance(1.0))));
        job.graph
            .add(Node::new("two", NodeKind::Block(instance(2.0))));
        let folder = FolderNode {
            inputs: BTreeMap::from([("in".to_owned(), number(3.0))]),
            body,
        };
        job.graph.add(Node::new("folder", NodeKind::Folder(folder)));
        let read = add(
            "read",
            Binding::Wire {
                node: one,
                output: "out".to_owned(),
            },
            number(0.0),
        );
        job.graph.add(read);

        let mut executor = Executor::new(&job, &fixture.registry);
        let (summary, reports, _) = scan(&mut executor, &TagSnapshot::new());
        let out = |name: &str| {
            reports[name]
                .outputs
                .as_ref()
                .and_then(|v| v.number("out").ok())
        };
        assert_eq!(out("one"), Some(101.0));
        assert_eq!(out("two"), Some(102.0));
        assert_eq!(out("folder"), Some(103.0));
        assert_eq!(sum(&reports["read"]), Some(101.0));
        assert_eq!(summary.failed_nodes, 0);
        // Each instance has its own cache: a second scan runs nothing again.
        let before = fixture.runs.load(Ordering::SeqCst);
        scan(&mut executor, &TagSnapshot::new());
        assert_eq!(fixture.runs.load(Ordering::SeqCst), before);
        Ok(())
    }

    #[test]
    fn wire_loops_do_not_hang_the_scan() -> Result<(), ToolError> {
        let fixture = fixture()?;
        let mut job = Job::new("loop");
        let mut first = add("first", number(0.0), number(0.0));
        let second = add("second", wire(first.id), number(0.0));
        if let NodeKind::Tool(tool) = &mut first.kind {
            tool.inputs.insert("a".to_owned(), wire(second.id));
        }
        job.graph.add(first);
        job.graph.add(second);
        let mut executor = Executor::new(&job, &fixture.registry);
        let (_, reports, _) = scan(&mut executor, &TagSnapshot::new());
        assert_eq!(reports["first"].status, NodeStatus::Skipped);
        assert_eq!(reports["second"].status, NodeStatus::Skipped);
        Ok(())
    }

    #[test]
    fn tag_writes_and_system_tags_are_published_at_the_end_of_a_scan() -> Result<(), ToolError> {
        use crate::tags::{Tag, TagStore, system};
        use crate::types::DataType;

        let fixture = fixture()?;
        let result = Tag {
            id: TagId::new(),
            name: "Result".to_owned(),
            folder: None,
            data_type: DataType::Scalar(PortType::LReal),
            retentive: false,
            initial: None,
            comment: String::new(),
        };
        let result_id = result.id;
        let mut job = Job::new("writes");
        job.tags.tags.insert(result.id, result);
        let mut node = add("sum", number(1.0), number(2.0));
        node.writes.insert("sum".to_owned(), result_id);
        job.graph.add(node);
        let mut store = TagStore::new(&job.tags, &job.types);
        let mut executor = Executor::new(&job, &fixture.registry);

        let (summary, _, _) = scan(&mut executor, store.snapshot());
        assert_eq!(
            store.get(&result_id),
            Some(&Value::LReal(0.0)),
            "not published yet"
        );
        assert!(store.end_scan(&job.tags, &job.types, &summary).is_empty());
        assert_eq!(store.get(&result_id), Some(&Value::LReal(3.0)));
        // The heartbeat is not the scans' business: a scan leaves it alone.
        assert_eq!(store.get(&system::HEARTBEAT), Some(&Value::Bool(false)));
        store.beat();
        assert_eq!(store.get(&system::HEARTBEAT), Some(&Value::Bool(true)));
        assert_eq!(store.get(&system::FAULT), Some(&Value::Bool(false)));

        fixture.broken.store(true, Ordering::SeqCst);
        // Change an input so the cache does not hide the failure.
        let mut job = job.clone();
        if let Some(node) = job.graph.nodes.values_mut().next()
            && let NodeKind::Tool(tool) = &mut node.kind
        {
            tool.inputs.insert("a".to_owned(), number(5.0));
        }
        let mut executor = Executor::new(&job, &fixture.registry);
        let (summary, _, _) = scan(&mut executor, store.snapshot());
        store.end_scan(&job.tags, &job.types, &summary);
        store.beat();
        assert_eq!(store.get(&system::HEARTBEAT), Some(&Value::Bool(false)));
        assert_eq!(store.get(&system::FAULT), Some(&Value::Bool(true)));
        assert_eq!(
            store.get(&system::FIRST_FAILED_NODE),
            Some(&Value::Text("sum".to_owned()))
        );
        assert_eq!(
            store.get(&system::FAILED_SCANS),
            Value::integer(tool_api::IntKind::UDInt, 1).ok().as_ref()
        );
        assert_eq!(
            store.get(&result_id),
            Some(&Value::LReal(3.0)),
            "a failed node writes nothing"
        );
        Ok(())
    }

    /// A tool that reads from a device: it gives a new result every time it runs.
    struct Counter(Descriptor, Arc<AtomicUsize>);

    impl Tool for Counter {
        fn descriptor(&self) -> &Descriptor {
            &self.0
        }

        fn cacheable(&self) -> bool {
            false
        }

        fn run(
            &self,
            _: &Values,
            _: &Params,
            _: &dyn Environment,
        ) -> Result<ToolOutput, ToolError> {
            let count = self.1.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(ToolOutput {
                values: Values::new().with("sum", Value::LReal(count as f64)),
                overlay: Vec::new(),
            })
        }
    }

    #[test]
    fn a_tool_that_is_not_cacheable_runs_in_every_scan() -> Result<(), ToolError> {
        let runs = Arc::new(AtomicUsize::new(0));
        let mut descriptor = fixture()?
            .registry
            .descriptors()
            .next()
            .cloned()
            .ok_or(ToolError::UnknownTool("add".to_owned()))?;
        descriptor.id = "test.counter".to_owned();
        descriptor.inputs.clear();
        let mut registry = Registry::new();
        registry.register(Arc::new(Counter(descriptor, runs.clone())))?;
        let mut job = Job::new("source");
        let tool = ToolNode {
            tool: "test.counter".to_owned(),
            version: 1,
            ..ToolNode::default()
        };
        job.graph.add(Node::new("source", NodeKind::Tool(tool)));
        let mut executor = Executor::new(&job, &registry);
        let (_, first, _) = scan(&mut executor, &TagSnapshot::new());
        let (_, second, _) = scan(&mut executor, &TagSnapshot::new());
        assert_eq!(runs.load(Ordering::SeqCst), 2);
        assert_eq!(sum(&first["source"]), Some(1.0));
        assert_eq!(sum(&second["source"]), Some(2.0));
        assert!(!second["source"].cached);
        Ok(())
    }

    #[test]
    fn a_device_tool_gives_its_last_result_when_the_scan_says_so() -> Result<(), ToolError> {
        let runs = Arc::new(AtomicUsize::new(0));
        let mut descriptor = fixture()?
            .registry
            .descriptors()
            .next()
            .cloned()
            .ok_or(ToolError::UnknownTool("add".to_owned()))?;
        descriptor.id = "test.counter".to_owned();
        descriptor.inputs.clear();
        let mut registry = Registry::new();
        registry.register(Arc::new(Counter(descriptor, runs.clone())))?;
        let mut job = Job::new("source");
        let tool = ToolNode {
            tool: "test.counter".to_owned(),
            version: 1,
            ..ToolNode::default()
        };
        job.graph.add(Node::new("source", NodeKind::Tool(tool)));
        let mut executor = Executor::new(&job, &registry);
        let held = ScanOptions {
            reuse_devices: true,
            ..ScanOptions::default()
        };
        for _ in 0..3 {
            executor.scan(&TagSnapshot::new(), held, &mut |_| {});
        }
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        // A plain scan still reads the device again.
        executor.scan(&TagSnapshot::new(), ScanOptions::default(), &mut |_| {});
        assert_eq!(runs.load(Ordering::SeqCst), 2);
        Ok(())
    }

    #[test]
    fn an_edited_program_runs_the_edited_node_first_and_the_nodes_after_it_later()
    -> Result<(), ToolError> {
        let fixture = fixture()?;
        let build = |middle: f64| {
            let mut job = Job::new("chain");
            let first = add("first", number(1.0), number(2.0));
            let second = add("second", wire(first.id), number(middle));
            let third = add("third", wire(second.id), number(100.0));
            let ids = (first.id, second.id, third.id);
            job.graph.add(first);
            job.graph.add(second);
            job.graph.add(third);
            (job, ids)
        };
        let (job, (_, second, _)) = build(10.0);
        let mut executor = Executor::new(&job, &fixture.registry);
        let (_, reports, _) = scan(&mut executor, &TagSnapshot::new());
        assert_eq!(sum(&reports["third"]), Some(113.0));
        assert_eq!(fixture.runs.load(Ordering::SeqCst), 3);
        let memory = executor.into_memory();

        // The user changes the middle node: the new program starts with what the old one knew.
        let mut edited = job.clone();
        let Some(node) = edited.graph.nodes.get_mut(&second) else {
            return Err(ToolError::UnknownTool("second".to_owned()));
        };
        if let NodeKind::Tool(tool) = &mut node.kind {
            tool.inputs.insert("b".to_owned(), number(20.0));
        }
        let mut executor = Executor::new(&edited, &fixture.registry).with_memory(memory);
        let mut seen = Vec::new();
        executor.scan_until(
            &TagSnapshot::new(),
            ScanOptions::default(),
            Some(&[second]),
            &mut |event| {
                if let Event::NodeFinished(report) = event {
                    seen.push((report.name.clone(), report.cached, sum(report)));
                }
            },
        );
        // Only the nodes up to the edited one are reported: the first is cached, the second ran.
        assert_eq!(
            seen,
            vec![
                ("first".to_owned(), true, Some(3.0)),
                ("second".to_owned(), false, Some(23.0))
            ]
        );
        assert_eq!(fixture.runs.load(Ordering::SeqCst), 4);

        // When the edit is done, the whole program runs and only the third node runs again.
        let (_, reports, _) = scan(&mut executor, &TagSnapshot::new());
        assert!(reports["first"].cached);
        assert!(reports["second"].cached);
        assert!(!reports["third"].cached);
        assert_eq!(sum(&reports["third"]), Some(123.0));
        assert_eq!(fixture.runs.load(Ordering::SeqCst), 5);
        Ok(())
    }

    #[test]
    fn a_result_is_not_used_for_another_tool_at_the_same_path() -> Result<(), ToolError> {
        let fixture = fixture()?;
        let mut job = Job::new("swap");
        job.graph.add(add("sum", number(1.0), number(2.0)));
        let mut executor = Executor::new(&job, &fixture.registry);
        scan(&mut executor, &TagSnapshot::new());
        let mut memory = executor.into_memory();
        // The same node, remembered as made by another tool, runs again.
        for state in memory.states.values_mut() {
            state.tool = "other.tool@1".to_owned();
        }
        let mut executor = Executor::new(&job, &fixture.registry).with_memory(memory);
        let (_, reports, _) = scan(&mut executor, &TagSnapshot::new());
        assert!(!reports["sum"].cached);
        Ok(())
    }

    /// A stand-in for an image on a GPU: it only has a size.
    struct Stand(u64);

    impl tool_api::DeviceImage for Stand {
        fn width(&self) -> u32 {
            1
        }

        fn height(&self) -> u32 {
            1
        }

        fn format(&self) -> tool_api::PixelFormat {
            tool_api::PixelFormat::MONO8
        }

        fn device_bytes(&self) -> u64 {
            self.0
        }

        fn as_any(&self) -> &dyn std::any::Any {
            self
        }

        fn read_back(&self) -> Result<tool_api::Image, ToolError> {
            tool_api::Image::from_u8(1, 1, tool_api::Layout::Mono, vec![0])
        }
    }

    /// A tool that makes a new 100-byte image on the "GPU" every time it runs.
    struct Producer(Descriptor, Arc<AtomicUsize>);

    impl Tool for Producer {
        fn descriptor(&self) -> &Descriptor {
            &self.0
        }

        fn run(
            &self,
            _: &Values,
            _: &Params,
            _: &dyn Environment,
        ) -> Result<ToolOutput, ToolError> {
            self.1.fetch_add(1, Ordering::SeqCst);
            Ok(ToolOutput {
                values: Values::new().with(
                    "image",
                    Value::Device(tool_api::DeviceValue::new(Arc::new(Stand(100)))),
                ),
                overlay: Vec::new(),
            })
        }
    }

    #[test]
    fn gpu_images_in_the_cache_stay_within_the_budget() -> Result<(), ToolError> {
        let runs = Arc::new(AtomicUsize::new(0));
        let mut descriptor = fixture()?
            .registry
            .descriptors()
            .next()
            .cloned()
            .ok_or(ToolError::UnknownTool("add".to_owned()))?;
        descriptor.id = "test.producer".to_owned();
        descriptor.inputs.clear();
        descriptor.outputs = vec![tool_api::PortSpec::required(
            "image",
            tool_api::PortType::Image,
        )];
        descriptor.sheet.clear();
        let mut registry = Registry::new();
        registry.register(Arc::new(Producer(descriptor, runs.clone())))?;
        let mut job = Job::new("images");
        for name in ["a", "b", "c"] {
            let tool = ToolNode {
                tool: "test.producer".to_owned(),
                version: 1,
                ..ToolNode::default()
            };
            job.graph.add(Node::new(name, NodeKind::Tool(tool)));
        }
        let mut executor = Executor::new(&job, &registry).with_device_budget(250);
        scan(&mut executor, &TagSnapshot::new());
        assert_eq!(runs.load(Ordering::SeqCst), 3);
        // Three images of 100 bytes do not fit in 250: the oldest result is dropped.
        assert_eq!(executor.device_bytes(), 200);
        // The nodes that kept their results do not run again; the dropped one does.
        scan(&mut executor, &TagSnapshot::new());
        assert_eq!(runs.load(Ordering::SeqCst), 4);
        assert!(executor.device_bytes() <= 250);
        // With room for all of them nothing is dropped.
        let mut roomy = Executor::new(&job, &registry).with_device_budget(1000);
        scan(&mut roomy, &TagSnapshot::new());
        assert_eq!(roomy.device_bytes(), 300);
        Ok(())
    }

    /// Sleeps a little and counts how many copies of it run at the same moment.
    struct Nap {
        descriptor: Descriptor,
        active: Arc<AtomicUsize>,
        peak: Arc<AtomicUsize>,
    }

    impl Tool for Nap {
        fn descriptor(&self) -> &Descriptor {
            &self.descriptor
        }

        fn run(
            &self,
            _: &Values,
            _: &Params,
            _: &dyn Environment,
        ) -> Result<ToolOutput, ToolError> {
            let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(100));
            self.active.fetch_sub(1, Ordering::SeqCst);
            Ok(ToolOutput {
                values: Values::new().with("sum", Value::LReal(1.0)),
                overlay: Vec::new(),
            })
        }
    }

    /// A registry with `Add` and `Nap`, and the most naps seen running together.
    fn napping() -> Result<(Registry, Arc<AtomicUsize>), ToolError> {
        let fixture = fixture()?;
        let mut registry = fixture.registry;
        let peak = Arc::new(AtomicUsize::new(0));
        let descriptor = Descriptor {
            id: "test.nap".to_owned(),
            version: 1,
            name: "Nap".to_owned(),
            category: "Test".to_owned(),
            keywords: Vec::new(),
            inputs: Vec::new(),
            outputs: vec![PortSpec::required("sum", PortType::LReal)],
            params: Vec::new(),
            sheet: Vec::new(),
            changelog: String::new(),
        };
        registry.register(Arc::new(Nap {
            descriptor,
            active: Arc::new(AtomicUsize::new(0)),
            peak: peak.clone(),
        }))?;
        Ok((registry, peak))
    }

    fn nap(name: &str) -> Node {
        let tool = ToolNode {
            tool: "test.nap".to_owned(),
            version: 1,
            ..ToolNode::default()
        };
        Node::new(name, NodeKind::Tool(tool))
    }

    fn two_naps_and_a_reader() -> Job {
        let mut job = Job::new("naps");
        let (left, right) = (nap("left"), nap("right"));
        let reader = add("reader", wire(left.id), wire(right.id));
        job.graph.add(left);
        job.graph.add(right);
        job.graph.add(reader);
        job
    }

    #[test]
    fn nodes_that_do_not_read_from_each_other_run_at_the_same_time() -> Result<(), ToolError> {
        let (registry, peak) = napping()?;
        let job = two_naps_and_a_reader();
        let mut executor = Executor::new(&job, &registry).with_threads(2);
        let (summary, reports, _) = scan(&mut executor, &TagSnapshot::new());
        assert_eq!(peak.load(Ordering::SeqCst), 2);
        assert_eq!(
            sum(&reports["reader"]),
            Some(2.0),
            "the reader waited for both"
        );
        assert_eq!(summary.failed_nodes, 0);
        Ok(())
    }

    #[test]
    fn one_thread_or_a_serial_scan_runs_one_node_at_a_time() -> Result<(), ToolError> {
        let job = two_naps_and_a_reader();
        let (registry, peak) = napping()?;
        let mut executor = Executor::new(&job, &registry).with_threads(1);
        scan(&mut executor, &TagSnapshot::new());
        assert_eq!(peak.load(Ordering::SeqCst), 1);

        let (registry, peak) = napping()?;
        let mut executor = Executor::new(&job, &registry).with_threads(2);
        let options = ScanOptions {
            serial: true,
            ..ScanOptions::default()
        };
        executor.scan(&TagSnapshot::new(), options, &mut |_| {});
        assert_eq!(peak.load(Ordering::SeqCst), 1);
        Ok(())
    }

    /// What a listener hears, without the times.
    fn heard(events: &[Event]) -> Vec<String> {
        events
            .iter()
            .map(|event| match event {
                Event::ScanStarted => "scan started".to_owned(),
                Event::NodeStarted(path) => format!("started {path:?}"),
                Event::NodeFinished(report) => {
                    format!(
                        "finished {:?} {:?} {:?}",
                        report.path,
                        report.status,
                        sum(report)
                    )
                }
                Event::ScanEnded(summary) => format!(
                    "scan ended {} {:?} {:?}",
                    summary.failed_nodes, summary.first_failure, summary.writes
                ),
            })
            .collect()
    }

    #[test]
    fn several_threads_report_what_one_thread_reports() -> Result<(), ToolError> {
        let job = two_naps_and_a_reader();
        let (registry, _) = napping()?;
        let mut one = Executor::new(&job, &registry).with_threads(1);
        let (_, _, serial) = scan(&mut one, &TagSnapshot::new());
        let mut many = Executor::new(&job, &registry).with_threads(4);
        let (_, _, parallel) = scan(&mut many, &TagSnapshot::new());
        assert_eq!(heard(&parallel), heard(&serial));
        Ok(())
    }
}

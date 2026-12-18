//! The runtime runs a deployed program: a folder camera feeds acquire, threshold and blob, the
//! blob count is written to a tag, and the GPU kernels come from the package.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Path, PathBuf};

use devices::{CameraConfig, ProtocolConfig};
use driver_api::DriverRegistry;
use driver_api::Mapping;
use image::{GrayImage, Luma};
use package::{Hash, PackageBuilder};
use runtime::{GpuChoice, Runtime, RuntimeConfig, RuntimeError, State};
use tool_api::{IntKind, ParamValue, Params, PortType, Registry, Value};
use vision_gpu::{BUNDLE_PATH, KernelBundle};
use visioncore::{Binding, DataType, Job, Node, NodeKind, Tag, TagId, ToolNode, Trigger, system};

type TestResult = Result<(), Box<dyn Error>>;

/// A folder with two pictures: one white square, then two.
fn recording(name: &str) -> Result<PathBuf, image::ImageError> {
    let path = std::env::temp_dir().join(format!("runtime-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path)?;
    let square = |picture: &mut GrayImage, x: u32, y: u32| {
        for dy in 0..6 {
            for dx in 0..6 {
                picture.put_pixel(x + dx, y + dy, Luma([220]));
            }
        }
    };
    let mut first = GrayImage::from_pixel(40, 30, Luma([20]));
    square(&mut first, 5, 5);
    first.save(path.join("a.png"))?;
    let mut second = GrayImage::from_pixel(40, 30, Luma([20]));
    square(&mut second, 5, 5);
    square(&mut second, 25, 15);
    second.save(path.join("b.png"))?;
    Ok(path)
}

fn tools() -> Result<Registry, Box<dyn Error>> {
    let mut tools = Registry::new();
    for tool in [
        tool_acquire::tool(),
        tool_threshold::tool(),
        tool_blob::tool(),
        tool_log::tool(),
        tool_dataset::tool(),
    ] {
        tools.register(tool)?;
    }
    Ok(tools)
}

fn node(
    name: &str,
    tool: &str,
    inputs: Vec<(&str, Binding<Value>)>,
    params: Vec<(&str, ParamValue)>,
) -> Node {
    let mut found = ToolNode {
        tool: tool.to_owned(),
        version: 1,
        ..ToolNode::default()
    };
    for (port, binding) in inputs {
        found.inputs.insert(port.to_owned(), binding);
    }
    for (param, value) in params {
        found
            .params
            .insert(param.to_owned(), Binding::Literal(value));
    }
    Node::new(name, NodeKind::Tool(found))
}

/// The program, and the tag the blob count goes to.
fn program() -> (Job, TagId) {
    let mut job = Job::new("count squares");
    let tag = Tag {
        id: TagId::new(),
        name: "Squares".to_owned(),
        folder: None,
        data_type: DataType::Scalar(PortType::Integer(IntKind::DInt)),
        retentive: false,
        initial: None,
        comment: String::new(),
    };
    let tag_id = tag.id;
    job.tags.tags.insert(tag.id, tag);
    let grab = node(
        "grab",
        tool_acquire::ID,
        vec![],
        vec![("device", ParamValue::Text("cam".to_owned()))],
    );
    let wire = |from: &Node, output: &str| Binding::Wire {
        node: from.id,
        output: output.to_owned(),
    };
    let binarize = node(
        "binarize",
        tool_threshold::ID,
        vec![("image", wire(&grab, "image"))],
        vec![],
    );
    let mut count = node(
        "count",
        tool_blob::ID,
        vec![("image", wire(&binarize, "image"))],
        vec![],
    );
    count.writes.insert("count".to_owned(), tag_id);
    for node in [grab, binarize, count] {
        job.graph.add(node);
    }
    (job, tag_id)
}

fn runtime(folder: &Path, data: &str, gpu: GpuChoice) -> Result<Runtime, Box<dyn Error>> {
    let data_dir = std::env::temp_dir().join(format!("runtime-data-{data}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data_dir);
    let mut drivers = DriverRegistry::new();
    drivers.register(driver_file_camera::driver())?;
    let mut config = RuntimeConfig::new(data_dir);
    config.gpu = gpu;
    config.cameras = BTreeMap::from([(
        "cam".to_owned(),
        CameraConfig {
            driver: driver_file_camera::ID.to_owned(),
            version: 1,
            config: Params::new().with(
                "path",
                ParamValue::Text(folder.to_string_lossy().into_owned()),
            ),
        },
    )]);
    Ok(Runtime::open(config, tools()?, &drivers)?)
}

fn deploy(runtime: &Runtime, job: &Job, kernels: bool) -> Result<Hash, Box<dyn Error>> {
    let mut builder = PackageBuilder::new();
    builder.add_job(job)?;
    if kernels {
        builder.add_file(BUNDLE_PATH, KernelBundle::compile()?.to_bytes()?)?;
    }
    let (manifest, objects) = builder.build();
    let id = runtime.store().add_package(&manifest, &objects)?;
    runtime.activate_package(&id)?;
    Ok(id)
}

#[test]
fn a_deployed_program_runs_scan_by_scan_and_writes_its_tag() -> TestResult {
    let folder = recording("scan")?;
    let runtime = runtime(&folder, "scan", GpuChoice::Software)?;
    let (job, tag) = program();
    let id = deploy(&runtime, &job, true)?;
    assert_eq!(runtime.active_program(), Some(id));
    assert!(!runtime.gpu_name().is_empty());
    assert!(
        runtime.kernels_prepared(),
        "the kernels come from the package"
    );
    // The runtime boots deactivated; a manual scan still runs.
    assert_eq!(runtime.state(), State::Deactivated);
    let mut counts = Vec::new();
    for expected in 1..=3_u64 {
        let report = runtime.scan_now()?;
        assert_eq!(
            (report.number, report.failed_nodes),
            (expected, 0),
            "{:?}",
            report.first_failure
        );
        counts.push(runtime.tag(&tag));
        // Every node reports how it ended, in the order they ran.
        let names: Vec<&str> = report.nodes.iter().map(|node| node.name.as_str()).collect();
        assert_eq!(names, ["grab", "binarize", "count"]);
        assert!(
            report
                .nodes
                .iter()
                .all(|node| node.status == visioncore::NodeStatus::Ok)
        );
        assert!(report.nodes.iter().all(|node| node.path.len() == 1));
        // The count node shows its outputs as text for a result cell; the images are left out.
        let shown = |name: &str| {
            report
                .nodes
                .iter()
                .find(|node| node.name == name)
                .map(|node| node.shown.clone())
                .unwrap_or_default()
        };
        let tag_text = runtime.tag(&tag).map(|value| value.summary());
        assert_eq!(shown("count").get("count").cloned(), tag_text);
        assert!(shown("count").contains_key("count"), "{:?}", shown("count"));
        assert!(!shown("grab").contains_key("image"));
    }
    // One square, two squares, one again: the folder camera starts over.
    let count = |n: i128| Value::integer(IntKind::DInt, n).ok();
    assert_eq!(counts, vec![count(1), count(2), count(1)]);
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn states_gate_continuous_scanning() -> TestResult {
    let folder = recording("state")?;
    let runtime = runtime(&folder, "state", GpuChoice::Software)?;
    let (mut job, tag) = program();
    job.trigger = Trigger::Continuous;
    deploy(&runtime, &job, true)?;
    // Deactivated: the job scans continuously but nothing runs on its own.
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(runtime.tag(&tag) == Value::integer(IntKind::DInt, 0).ok());
    runtime.set_state(State::Activated);
    let started = std::time::Instant::now();
    while runtime.tag(&tag) == Value::integer(IntKind::DInt, 0).ok() {
        assert!(
            started.elapsed().as_secs() < 20,
            "no scan ran after activation"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    runtime.set_state(State::Deactivated);
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn a_new_program_replaces_the_old_one_between_scans_and_bad_programs_are_refused() -> TestResult {
    let folder = recording("swap")?;
    let runtime = runtime(&folder, "swap", GpuChoice::Software)?;
    assert!(matches!(runtime.scan_now(), Err(RuntimeError::NoProgram)));
    let (job, _) = program();
    let first = deploy(&runtime, &job, false)?;
    runtime.scan_now()?;
    let (other, tag) = program();
    let second = deploy(&runtime, &other, false)?;
    assert_ne!(first, second);
    assert_eq!(runtime.active_program(), Some(second));
    assert_eq!(runtime.store().active()?, Some(second));
    assert_eq!(
        runtime.scan_now()?.number,
        1,
        "a new program starts counting again"
    );
    assert!(runtime.tag(&tag).is_some());
    // A program that names a tool nobody has is refused and the old one keeps running.
    let mut broken = Job::new("broken");
    broken
        .graph
        .add(node("nothing", "vision.does-not-exist", vec![], vec![]));
    let mut builder = PackageBuilder::new();
    builder.add_job(&broken)?;
    let (manifest, objects) = builder.build();
    let bad = runtime.store().add_package(&manifest, &objects)?;
    assert!(matches!(
        runtime.activate_package(&bad),
        Err(RuntimeError::Program(_))
    ));
    assert_eq!(runtime.active_program(), Some(second));
    // Tags can be written, with their type checked.
    runtime.set_tag(tag, Value::integer(IntKind::DInt, 7)?)?;
    assert_eq!(runtime.tag(&tag), Value::integer(IntKind::DInt, 7).ok());
    assert!(runtime.set_tag(tag, Value::Bool(true)).is_err());
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

/// A program whose one tag is retentive.
fn retentive_program() -> (Job, TagId) {
    let (mut job, tag) = program();
    if let Some(found) = job.tags.tags.get_mut(&tag) {
        found.retentive = true;
    }
    (job, tag)
}

#[test]
fn a_restart_goes_back_to_the_program_and_keeps_retentive_values() -> TestResult {
    let folder = recording("restart")?;
    let (job, tag) = retentive_program();
    let id = {
        let runtime = runtime(&folder, "restart", GpuChoice::Software)?;
        let id = deploy(&runtime, &job, true)?;
        runtime.set_tag(tag, Value::integer(IntKind::DInt, 42)?)?;
        id
        // Dropping the runtime stops the scan thread, which saves the retentive values.
    };
    // The same data directory again: a new runtime process.
    let data_dir =
        std::env::temp_dir().join(format!("runtime-data-restart-{}", std::process::id()));
    let mut drivers = DriverRegistry::new();
    drivers.register(driver_file_camera::driver())?;
    let mut config = RuntimeConfig::new(data_dir);
    config.gpu = GpuChoice::Software;
    config.cameras = BTreeMap::from([(
        "cam".to_owned(),
        CameraConfig {
            driver: driver_file_camera::ID.to_owned(),
            version: 1,
            config: Params::new().with(
                "path",
                ParamValue::Text(folder.to_string_lossy().into_owned()),
            ),
        },
    )]);
    let again = Runtime::open(config, tools()?, &drivers)?;
    assert_eq!(again.fault(), None);
    assert_eq!(again.active_program(), Some(id));
    assert!(again.kernels_prepared());
    // It boots deactivated, and the value is back.
    assert_eq!(again.state(), State::Deactivated);
    assert_eq!(again.tag(&tag), Value::integer(IntKind::DInt, 42).ok());
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

/// Waits until `done` holds, or fails after 20 seconds.
fn wait_for(what: &str, done: impl Fn() -> bool) -> TestResult {
    let started = std::time::Instant::now();
    while !done() {
        if started.elapsed().as_secs() >= 20 {
            return Err(format!("timed out waiting for {what}").into());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Ok(())
}

#[test]
fn a_timer_trigger_scans_on_its_own_only_while_activated_and_counts_dropped_triggers() -> TestResult
{
    let folder = recording("timer")?;
    let runtime = runtime(&folder, "timer", GpuChoice::Software)?;
    let (mut job, tag) = program();
    job.trigger = Trigger::Timer { interval_ms: 50 };
    deploy(&runtime, &job, true)?;
    // Deactivated: the timer does not run the program.
    std::thread::sleep(std::time::Duration::from_millis(250));
    assert_eq!(runtime.tag(&tag), Value::integer(IntKind::DInt, 0).ok());
    runtime.set_state(State::Activated);
    wait_for("the first timed scan", || {
        runtime.tag(&tag) != Value::integer(IntKind::DInt, 0).ok()
    })?;
    // Scans keep coming: the picture changes between one and two squares.
    let first = runtime.tag(&tag);
    wait_for("another timed scan", || runtime.tag(&tag) != first)?;
    runtime.set_state(State::Deactivated);
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn a_timer_faster_than_the_scan_drops_triggers_and_counts_them() -> TestResult {
    let folder = recording("missed")?;
    let runtime = runtime(&folder, "missed", GpuChoice::Software)?;
    let (mut job, _) = program();
    // One millisecond is shorter than any scan here.
    job.trigger = Trigger::Timer { interval_ms: 1 };
    deploy(&runtime, &job, true)?;
    runtime.set_state(State::Activated);
    let missed = || match runtime.tags().get(&system::MISSED_TRIGGERS) {
        Some(Value::Integer(count)) => count.value(),
        _ => 0,
    };
    wait_for("a dropped trigger to be counted", || missed() > 0)?;
    runtime.set_state(State::Deactivated);
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn a_rising_edge_on_a_bool_tag_starts_one_scan() -> TestResult {
    let folder = recording("edge")?;
    let runtime = runtime(&folder, "edge", GpuChoice::Software)?;
    let (mut job, tag) = program();
    let go = Tag {
        id: TagId::new(),
        name: "Go".to_owned(),
        folder: None,
        data_type: DataType::Scalar(PortType::Bool),
        retentive: false,
        initial: None,
        comment: String::new(),
    };
    let go_id = go.id;
    job.tags.tags.insert(go_id, go);
    job.trigger = Trigger::TagRising { tag: go_id };
    deploy(&runtime, &job, true)?;
    runtime.set_state(State::Activated);
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(
        runtime.tag(&tag),
        Value::integer(IntKind::DInt, 0).ok(),
        "nothing runs without an edge"
    );
    runtime.set_tag(go_id, Value::Bool(true))?;
    wait_for("the scan the edge starts", || {
        runtime.tag(&tag) == Value::integer(IntKind::DInt, 1).ok()
    })?;
    // Writing true again is not an edge, and neither is going low.
    runtime.set_tag(go_id, Value::Bool(true))?;
    runtime.set_tag(go_id, Value::Bool(false))?;
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(runtime.tag(&tag), Value::integer(IntKind::DInt, 1).ok());
    // The next rise scans again.
    runtime.set_tag(go_id, Value::Bool(true))?;
    wait_for("the second edge's scan", || {
        runtime.tag(&tag) == Value::integer(IntKind::DInt, 2).ok()
    })?;
    runtime.set_state(State::Deactivated);
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn the_heartbeat_ticks_on_its_own_timer_even_with_no_scans() -> TestResult {
    let folder = recording("beat")?;
    let runtime = runtime(&folder, "beat", GpuChoice::Software)?;
    let (job, _) = program();
    deploy(&runtime, &job, true)?;
    let beat = || runtime.tags().get(&system::HEARTBEAT).cloned();
    let first = beat();
    wait_for("the heartbeat to change", || beat() != first)?;
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn a_plc_over_modbus_starts_a_scan_with_a_coil_and_reads_the_result() -> TestResult {
    use tokio_modbus::client::{Reader, Writer, tcp};
    let folder = recording("modbus")?;
    let data_dir = std::env::temp_dir().join(format!("runtime-data-modbus-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data_dir);
    let mut drivers = DriverRegistry::new();
    drivers.register(driver_file_camera::driver())?;
    drivers.register_protocol(driver_modbus_tcp::driver())?;
    let address = |area: &str, number: i64| {
        Params::new()
            .with("area", ParamValue::Choice(area.to_owned()))
            .with("address", ParamValue::Integer(number))
    };
    let mapping = |tag: &str, area: &str, number: i64, writable: bool| Mapping {
        tag: tag.to_owned(),
        address: address(area, number),
        writable,
    };
    let config_on = |port: u16| {
        let mut config = RuntimeConfig::new(data_dir.clone());
        config.gpu = GpuChoice::Software;
        config.cameras = BTreeMap::from([(
            "cam".to_owned(),
            CameraConfig {
                driver: driver_file_camera::ID.to_owned(),
                version: 1,
                config: Params::new().with(
                    "path",
                    ParamValue::Text(folder.to_string_lossy().into_owned()),
                ),
            },
        )]);
        config.protocols = vec![ProtocolConfig {
            driver: driver_modbus_tcp::ID.to_owned(),
            version: 1,
            config: Params::new().with("listen", ParamValue::Text(format!("127.0.0.1:{port}"))),
            mappings: vec![
                mapping("Squares", "holding register", 0, false),
                mapping("Go", "coil", 0, true),
                mapping("System/Heartbeat", "discrete input", 0, false),
                // A tag the program does not have is reported, not fatal.
                mapping("Missing", "holding register", 9, false),
            ],
        }];
        config
    };
    // A free port: bind to 0, note it, let go. Another test may take it before the server does
    // (all tests of a run ask for free ports at once), so a server that did not start is tried
    // again on a new port.
    let mut tries = 0;
    let (runtime, port) = loop {
        let port = std::net::TcpListener::bind("127.0.0.1:0")?
            .local_addr()?
            .port();
        let runtime = Runtime::open(config_on(port), tools()?, &drivers)?;
        let (statuses, _) = runtime.links();
        let listening = statuses
            .iter()
            .all(|(_, status)| *status == driver_api::DeviceStatus::Connected);
        tries += 1;
        if listening || tries == 5 {
            break (runtime, port);
        }
    };
    let (mut job, tag) = program();
    let go = Tag {
        id: TagId::new(),
        name: "Go".to_owned(),
        folder: None,
        data_type: DataType::Scalar(PortType::Bool),
        retentive: false,
        initial: None,
        comment: String::new(),
    };
    let go_id = go.id;
    job.tags.tags.insert(go_id, go);
    job.trigger = Trigger::TagRising { tag: go_id };
    deploy(&runtime, &job, true)?;
    runtime.set_state(State::Activated);
    let (statuses, problems) = runtime.links();
    assert!(
        statuses
            .iter()
            .all(|(_, status)| *status == driver_api::DeviceStatus::Connected)
    );
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("'Missing' is not in this program")),
        "{problems:?}"
    );
    // The System/Heartbeat tag every job has can be shared too: only the missing one is reported.
    assert_eq!(problems.len(), 1, "{problems:?}");

    let waiter = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    waiter.block_on(async {
        let mut plc = tcp::connect(format!("127.0.0.1:{port}").parse()?).await?;
        // Nothing has run: the count is zero.
        assert_eq!(plc.read_holding_registers(0, 2).await??, vec![0, 0]);
        // The PLC sets the coil; the rising edge starts a scan, which counts one square.
        plc.write_single_coil(0, true).await??;
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let words = plc.read_holding_registers(0, 2).await??;
            if words == vec![0, 1] {
                break;
            }
            assert!(
                std::time::Instant::now() < end,
                "the scan did not run: {words:?}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        // The count is read-only for the PLC, and the heartbeat is there to be read.
        assert!(plc.write_single_register(0, 5).await?.is_err());
        plc.read_discrete_inputs(0, 1).await??;
        Ok::<(), Box<dyn Error>>(())
    })?;
    assert_eq!(runtime.tag(&tag), Value::integer(IntKind::DInt, 1).ok());
    runtime.set_state(State::Deactivated);
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn devices_set_at_run_time_replace_the_old_ones_and_are_kept_across_a_restart() -> TestResult {
    use devices::DevicesConfig;
    let folder = recording("devices")?;
    let data_dir =
        std::env::temp_dir().join(format!("runtime-data-devices-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data_dir);
    let mut drivers = DriverRegistry::new();
    drivers.register(driver_file_camera::driver())?;
    drivers.register_protocol(driver_modbus_tcp::driver())?;
    let camera = |path: &Path| CameraConfig {
        driver: driver_file_camera::ID.to_owned(),
        version: 1,
        config: Params::new().with(
            "path",
            ParamValue::Text(path.to_string_lossy().into_owned()),
        ),
    };
    let mut config = RuntimeConfig::new(data_dir.clone());
    config.gpu = GpuChoice::Software;
    // The runtime starts with no camera: the grab fails.
    let runtime = Runtime::open(config.clone(), tools()?, &drivers)?;
    let (job, tag) = program();
    deploy(&runtime, &job, true)?;
    let report = runtime.scan_now()?;
    assert_eq!(report.failed_nodes, 1, "no camera named cam");
    assert!(runtime.camera_status().is_empty());

    // Set the devices while a program runs: the camera and a Modbus link on a free port.
    let port = std::net::TcpListener::bind("127.0.0.1:0")?
        .local_addr()?
        .port();
    let wanted = DevicesConfig {
        cameras: BTreeMap::from([("cam".to_owned(), camera(&folder))]),
        protocols: vec![ProtocolConfig {
            driver: driver_modbus_tcp::ID.to_owned(),
            version: 1,
            config: Params::new().with("listen", ParamValue::Text(format!("127.0.0.1:{port}"))),
            mappings: vec![],
        }],
    };
    runtime.set_devices(wanted.clone())?;
    assert_eq!(runtime.devices_config(), wanted);
    assert_eq!(
        runtime.camera_status().get("cam"),
        Some(&driver_api::DeviceStatus::Connected)
    );
    let (links, _) = runtime.links();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].1, driver_api::DeviceStatus::Connected);
    // The same program now has its camera, and its tag keeps its place across the change.
    let report = runtime.scan_now()?;
    assert_eq!(report.failed_nodes, 0, "{:?}", report.first_failure);
    assert_eq!(runtime.tag(&tag), Value::integer(IntKind::DInt, 1).ok());
    drop(runtime);

    // After a restart the saved devices win over the start-up configuration (which had none).
    let runtime = Runtime::open(config, tools()?, &drivers)?;
    assert_eq!(runtime.devices_config(), wanted);
    assert_eq!(
        runtime.camera_status().get("cam"),
        Some(&driver_api::DeviceStatus::Connected)
    );
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn after_a_crash_the_runtime_boots_deactivated_until_the_reports_are_acknowledged() -> TestResult {
    let folder = recording("crash")?;
    let data_dir = std::env::temp_dir().join(format!("runtime-data-crash-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data_dir);
    let mut config = RuntimeConfig::new(data_dir.clone());
    config.gpu = GpuChoice::Software;
    config.boot_state = State::Activated;
    // A clean start follows the boot state.
    let runtime = Runtime::open(config.clone(), tools()?, &DriverRegistry::new())?;
    assert_eq!(runtime.state(), State::Activated);
    assert!(runtime.fault().is_none());
    drop(runtime);

    // A crash report is left behind.
    runtime::crash::write_report(
        &data_dir,
        &runtime::crash::CrashInfo {
            version: "test".to_owned(),
            when: 1,
            thread: "scan".to_owned(),
            message: "boom".to_owned(),
            location: "somewhere:1".to_owned(),
            context: "scan 3, node count".to_owned(),
            backtrace: String::new(),
        },
    )?;
    let runtime = Runtime::open(config.clone(), tools()?, &DriverRegistry::new())?;
    assert_eq!(
        runtime.state(),
        State::Deactivated,
        "the boot state is not trusted after a crash"
    );
    let fault = runtime.fault().ok_or("the crash is a fault")?;
    assert!(
        fault.contains("crashed") && fault.contains("acknowledge"),
        "{fault}"
    );
    assert_eq!(runtime.crash_reports().len(), 1);
    // Acknowledging clears the fault; the next start follows the boot state again.
    assert_eq!(runtime.acknowledge_crashes()?, 1);
    assert!(runtime.fault().is_none());
    drop(runtime);
    let runtime = Runtime::open(config, tools()?, &DriverRegistry::new())?;
    assert_eq!(runtime.state(), State::Activated);
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn a_program_name_written_to_program_request_switches_the_program() -> TestResult {
    let folder = recording("request")?;
    let runtime = runtime(&folder, "request", GpuChoice::Software)?;
    let (first, _) = program();
    let (mut second, _) = program();
    second.name = "other program".to_owned();
    let first_id = deploy(&runtime, &first, true)?;
    let second_id = deploy(&runtime, &second, true)?;
    assert_eq!(runtime.active_program(), Some(second_id));
    // Ask for the first by name: the runtime switches.
    runtime.set_tag(system::PROGRAM_REQUEST, Value::Text(first.name.clone()))?;
    assert_eq!(runtime.active_program(), Some(first_id));
    runtime.set_tag(
        system::PROGRAM_REQUEST,
        Value::Text("other program".to_owned()),
    )?;
    assert_eq!(runtime.active_program(), Some(second_id));
    // A name nobody deployed is an error, and the program keeps running.
    let refused = runtime.set_tag(system::PROGRAM_REQUEST, Value::Text("nope".to_owned()));
    assert!(matches!(refused, Err(RuntimeError::NoSuchProgram(name)) if name == "nope"));
    assert_eq!(runtime.active_program(), Some(second_id));
    // An empty request means nothing.
    runtime.set_tag(system::PROGRAM_REQUEST, Value::Text(String::new()))?;
    assert_eq!(runtime.active_program(), Some(second_id));
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn a_manual_scan_stops_at_breakpoints_and_steps_and_an_activated_runtime_never_waits() -> TestResult
{
    let folder = recording("debug")?;
    let runtime = std::sync::Arc::new(runtime(&folder, "debug", GpuChoice::Software)?);
    let (job, tag) = program();
    deploy(&runtime, &job, true)?;
    let id_of = |name: &str| {
        job.graph
            .nodes
            .iter()
            .find(|(_, node)| node.name == name)
            .map(|(id, _)| *id)
            .ok_or_else(|| format!("no node {name}"))
    };
    let (grab, binarize, count) = (id_of("grab")?, id_of("binarize")?, id_of("count")?);
    let paused = |runtime: &Runtime| runtime.paused_at();
    let start_scan = |runtime: &std::sync::Arc<Runtime>| {
        let runtime = std::sync::Arc::clone(runtime);
        std::thread::spawn(move || runtime.scan_now().map(|report| report.failed_nodes))
    };

    // A breakpoint stops the scan before that node: the count has not been written yet.
    runtime.set_breakpoints(std::collections::BTreeSet::from([binarize]));
    let scan = start_scan(&runtime);
    wait_for("the stop before binarize", || {
        paused(&runtime) == Some(binarize)
    })?;
    assert!(!scan.is_finished());
    assert_eq!(runtime.tag(&tag), Value::integer(IntKind::DInt, 0).ok());
    runtime.resume(false);
    assert_eq!(scan.join().map_err(|_| "scan thread panicked")??, 0);
    assert_eq!(runtime.tag(&tag), Value::integer(IntKind::DInt, 1).ok());
    assert_eq!(runtime.paused_at(), None);

    // Stepping stops before each node in turn.
    runtime.set_breakpoints(std::collections::BTreeSet::new());
    runtime.step_next();
    let scan = start_scan(&runtime);
    for expected in [grab, binarize, count] {
        wait_for("the next stop", || paused(&runtime) == Some(expected))?;
        runtime.resume(true);
    }
    // After the last node the step has nothing left to stop before.
    assert_eq!(scan.join().map_err(|_| "scan thread panicked")??, 0);
    // The next scan runs through: the step ended with the scan.
    runtime.set_breakpoints(std::collections::BTreeSet::new());
    assert_eq!(runtime.scan_now()?.failed_nodes, 0);

    // An activated runtime is running a process: breakpoints do not stop it.
    runtime.set_breakpoints(std::collections::BTreeSet::from([binarize]));
    runtime.set_state(State::Activated);
    assert_eq!(runtime.scan_now()?.failed_nodes, 0);
    runtime.set_state(State::Deactivated);
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn a_script_node_runs_in_the_runtime_and_writes_its_result_to_a_tag() -> TestResult {
    let folder = recording("script")?;
    let runtime = runtime(&folder, "script", GpuChoice::Software)?;
    let mut job = Job::new("script");
    let tag = Tag {
        id: TagId::new(),
        name: "Sum".to_owned(),
        folder: None,
        data_type: DataType::Scalar(PortType::LReal),
        retentive: false,
        initial: None,
        comment: String::new(),
    };
    let tag_id = tag.id;
    job.tags.tags.insert(tag.id, tag);
    let pin = |name: &str| visioncore::Pin {
        name: name.to_owned(),
        port_type: PortType::LReal,
    };
    let mut script = Node::new(
        "Add up",
        NodeKind::Script(visioncore::ScriptNode {
            input_pins: vec![pin("a"), pin("b")],
            output_pins: vec![pin("sum")],
            inputs: BTreeMap::from([
                ("a".to_owned(), Binding::Literal(Value::LReal(3.0))),
                ("b".to_owned(), Binding::Literal(Value::LReal(4.5))),
            ]),
            code: "{'sum': a + b}".to_owned(),
            // The test machine may be busy with other tests: the default 50 ms is too tight.
            time_limit_ms: Some(1000),
            keeps_state: false,
            ..visioncore::ScriptNode::default()
        }),
    );
    script.writes.insert("sum".to_owned(), tag_id);
    job.graph.add(script);
    deploy(&runtime, &job, true)?;
    let report = runtime.scan_now()?;
    assert_eq!(report.failed_nodes, 0, "{:?}", report.first_failure);
    assert_eq!(runtime.tag(&tag_id), Some(Value::LReal(7.5)));
    // The result cell shows it as text.
    assert_eq!(
        report.nodes[0].shown.get("sum").map(String::as_str),
        Some("7.500000")
    );

    // A script that fails fails its node with the reason, and the runtime goes on.
    let mut broken = job.clone();
    if let Some(node) = broken.graph.nodes.values_mut().next()
        && let NodeKind::Script(script) = &mut node.kind
    {
        script.code = "{'sum': 1 / 0}".to_owned();
    }
    deploy(&runtime, &broken, true)?;
    let report = runtime.scan_now()?;
    assert_eq!(report.failed_nodes, 1);
    assert!(
        report
            .first_failure
            .is_some_and(|(_, message)| message.contains("ZeroDivisionError")),
    );
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn a_log_node_writes_to_the_log_folder_of_the_runtime_and_nowhere_else() -> TestResult {
    let folder = recording("log")?;
    let runtime = runtime(&folder, "log", GpuChoice::Software)?;
    let log_file = |name: &str| {
        std::env::temp_dir()
            .join(format!("runtime-data-log-{}", std::process::id()))
            .join("logs")
            .join(name)
    };
    let log_node = |file: &str| {
        let mut job = Job::new("log");
        job.graph.add(node(
            "Log",
            "vision.log",
            vec![(
                "message",
                Binding::Literal(Value::Text("part ok".to_owned())),
            )],
            vec![("file", ParamValue::Text(file.to_owned()))],
        ));
        job
    };
    deploy(&runtime, &log_node("line1/results.log"), true)?;
    for _ in 0..2 {
        let report = runtime.scan_now()?;
        assert_eq!(report.failed_nodes, 0, "{:?}", report.first_failure);
    }
    // Every scan writes a line: the node is never served from the last result.
    let text = std::fs::read_to_string(log_file("line1/results.log"))?;
    assert_eq!(text.lines().count(), 2, "{text}");
    assert!(
        text.lines().all(|line| line.ends_with("Z part ok")),
        "{text}"
    );

    // A name that leaves the log folder fails the node and writes nothing.
    deploy(&runtime, &log_node("../escape.log"), true)?;
    let report = runtime.scan_now()?;
    assert_eq!(report.failed_nodes, 1);
    assert!(
        report
            .first_failure
            .is_some_and(|(_, message)| message.contains("relative path")),
    );
    assert!(!log_file("../escape.log").exists());
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn a_dataset_node_saves_each_scans_picture_in_the_library_of_the_runtime() -> TestResult {
    let folder = recording("dataset")?;
    let runtime = runtime(&folder, "dataset", GpuChoice::Software)?;
    let mut job = Job::new("capture");
    let grab = node(
        "Acquire",
        "vision.acquire",
        vec![],
        vec![("device", ParamValue::Text("cam".to_owned()))],
    );
    let capture = node(
        "Dataset",
        "vision.dataset",
        vec![(
            "image",
            Binding::Wire {
                node: grab.id,
                output: "image".to_owned(),
            },
        )],
        vec![("folder", ParamValue::Text("line 1".to_owned()))],
    );
    job.graph.add(grab);
    job.graph.add(capture);
    deploy(&runtime, &job, true)?;
    for _ in 0..3 {
        let report = runtime.scan_now()?;
        assert_eq!(report.failed_nodes, 0, "{:?}", report.first_failure);
    }
    // The folder camera plays a.png, b.png, then a.png again: two different pictures, and the
    // repeat is stored once.
    let library = dataset::Dataset::open(
        &std::env::temp_dir()
            .join(format!("runtime-data-dataset-{}", std::process::id()))
            .join("dataset"),
    )?;
    assert_eq!(library.len(), 2);
    let all = library.list(&dataset::Filter::default());
    assert!(all.iter().all(|id| {
        library
            .meta(*id)
            .is_some_and(|meta| meta.folder == "line 1" && (meta.width, meta.height) == (40, 30))
    }));
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

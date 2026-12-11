//! End to end: a folder camera feeds a program (acquire, threshold, blob) that the executor
//! runs scan by scan, with no hardware.

use std::collections::BTreeMap;
use std::path::PathBuf;

use devices::{CameraConfig, Devices};
use driver_api::DriverRegistry;
use image::{GrayImage, Luma};
use tool_api::{ParamValue, Params, Registry, Value};
use visioncore::{
    Binding, Event, Executor, Job, Node, NodeKind, NodeStatus, ScanOptions, TagSnapshot, ToolNode,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A folder with two pictures: one white square, then two.
fn recording() -> Result<PathBuf, image::ImageError> {
    let path = std::env::temp_dir().join(format!("pipeline-{}", std::process::id()));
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

fn tool_node(
    name: &str,
    tool: &str,
    inputs: Vec<(&str, Binding<Value>)>,
    params: Vec<(&str, ParamValue)>,
) -> Node {
    let mut node = ToolNode {
        tool: tool.to_owned(),
        version: 1,
        ..ToolNode::default()
    };
    for (port, binding) in inputs {
        node.inputs.insert(port.to_owned(), binding);
    }
    for (param, value) in params {
        node.params
            .insert(param.to_owned(), Binding::Literal(value));
    }
    Node::new(name, NodeKind::Tool(node))
}

#[test]
fn a_folder_camera_drives_a_program_scan_by_scan() -> TestResult {
    let folder = recording()?;
    let mut drivers = DriverRegistry::new();
    drivers.register(driver_file_camera::driver())?;
    let cameras = BTreeMap::from([(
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
    // The tools run on the GPU: the software adapter, the same on every machine.
    let gpu = vision_gpu::Gpu::new(vision_gpu::Preference::Software)?;
    let devices = Devices::open(&drivers, &cameras).with_accelerator(std::sync::Arc::new(gpu));

    let mut tools = Registry::new();
    for tool in [
        tool_acquire::tool(),
        tool_threshold::tool(),
        tool_blob::tool(),
    ] {
        tools.register(tool)?;
    }
    let mut job = Job::new("pipeline");
    let acquire = tool_node(
        "grab",
        tool_acquire::ID,
        vec![],
        vec![("device", ParamValue::Text("cam".to_owned()))],
    );
    let wire = |node: &Node, output: &str| Binding::Wire {
        node: node.id,
        output: output.to_owned(),
    };
    let threshold = tool_node(
        "binarize",
        tool_threshold::ID,
        vec![("image", wire(&acquire, "image"))],
        vec![],
    );
    let blob = tool_node(
        "count",
        tool_blob::ID,
        vec![("image", wire(&threshold, "image"))],
        vec![],
    );
    let blob_id = blob.id;
    for node in [acquire, threshold, blob] {
        job.graph.add(node);
    }
    let problems = visioncore::validate(&job, &tools);
    assert!(problems.is_empty(), "{problems:?}");

    let mut executor = Executor::new(&job, &tools).with_environment(&devices);
    let mut counts = Vec::new();
    for _ in 0..3 {
        let mut finished = Vec::new();
        let summary = executor.scan(&TagSnapshot::new(), ScanOptions::default(), &mut |event| {
            if let Event::NodeFinished(report) = event {
                finished.push(report.as_ref().clone());
            }
        });
        assert_eq!(summary.failed_nodes, 0, "{:?}", summary.first_failure);
        let report = finished.iter().find(|report| report.path == [blob_id]);
        let report = report.ok_or("the blob node did not finish")?;
        assert_eq!(report.status, NodeStatus::Ok);
        counts.push(
            report
                .outputs
                .as_ref()
                .map(|values| values.integer("count"))
                .transpose()?,
        );
    }
    // The folder has two pictures and starts over: 1 blob, 2 blobs, 1 blob.
    assert_eq!(counts, vec![Some(1), Some(2), Some(1)]);
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn a_program_that_needs_a_camera_fails_cleanly_without_one() -> TestResult {
    let mut tools = Registry::new();
    tools.register(tool_acquire::tool())?;
    let mut job = Job::new("nocamera");
    job.graph
        .add(tool_node("grab", tool_acquire::ID, vec![], vec![]));
    let mut executor = Executor::new(&job, &tools);
    let summary = executor.scan(&TagSnapshot::new(), ScanOptions::default(), &mut |_| {});
    assert_eq!(summary.failed_nodes, 1);
    assert!(
        summary
            .first_failure
            .is_some_and(|(_, message)| message.contains("no device"))
    );
    Ok(())
}

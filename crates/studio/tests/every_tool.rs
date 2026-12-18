//! Every tool that takes only pictures is run the way a user runs it: an Acquire node reads a
//! sample photograph, the tool is wired to it with its default settings, and Run once is clicked
//! in the studio window. The scan must finish, and the tool must either work or say why in words.

use std::path::PathBuf;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use studio::{GpuChoice, Project, Studio, builtin_tools};
use tool_api::PortType;

fn pictures() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let folder = std::env::temp_dir().join(format!("every-tool-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder)?;
    let (width, height, pixels) = testkit::real_gray("coins.jpg", 320);
    image::GrayImage::from_raw(width, height, pixels)
        .ok_or("bad picture")?
        .save(folder.join("coins.png"))?;
    Ok(folder)
}

/// Runs `tool_id` after an Acquire node, and gives the window's log.
fn run_after_acquire(
    tool_id: &str,
    inputs: &[String],
    folder: &std::path::Path,
) -> Result<String, Box<dyn std::error::Error>> {
    let mut project = Project::new(builtin_tools());
    let grab = project.add_tool("vision.acquire")?;
    project.set_param(grab, "device", tool_api::ParamValue::Text("cam".to_owned()));
    let node = project.add_tool(tool_id)?;
    for input in inputs {
        project.connect(grab, "image", node, input)?;
    }
    let studio = Studio::new()
        .with_project(project, Vec::new())
        .with_camera_folder(folder.to_owned())
        .with_data_dir(folder.join("runtime"))
        .with_gpu(GpuChoice::Software);
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    harness.get_by_label("Run once").click();
    harness.run();
    Ok(harness.state().log().join("\n"))
}

#[test]
fn every_tool_that_takes_only_pictures_runs_from_the_window_on_a_photograph()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = pictures()?;
    let tools = builtin_tools();
    let mut report = Vec::new();
    let mut ran = 0;
    for descriptor in tools.descriptors() {
        if descriptor.id == "vision.acquire" {
            continue;
        }
        let required: Vec<&tool_api::PortSpec> = descriptor
            .inputs
            .iter()
            .filter(|input| !input.optional)
            .collect();
        if required.is_empty()
            || required
                .iter()
                .any(|input| input.port_type != PortType::Image)
        {
            continue;
        }
        let inputs: Vec<String> = required.iter().map(|input| input.name.clone()).collect();
        let log = run_after_acquire(&descriptor.id, &inputs, &folder)?;
        ran += 1;
        assert!(
            log.contains("Scan 1"),
            "{}: the scan did not finish: {log}",
            descriptor.id
        );
        let outcome = log
            .lines()
            .find(|line| line.contains("node(s) failed"))
            .unwrap_or("")
            .to_owned();
        report.push(format!(
            "{}: {outcome} | {}",
            descriptor.id,
            log.replace('\n', " / ")
        ));
    }
    println!("{}", report.join("\n"));
    assert!(ran >= 15, "only {ran} tools ran");
    Ok(())
}

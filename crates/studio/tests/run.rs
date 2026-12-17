//! Running the program from the studio: the project is deployed to a local runtime, one scan runs,
//! and its image and overlays show in the image pane.

use std::path::PathBuf;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use studio::{GpuChoice, Studio};

mod common;

/// A folder with a real photograph (CC0, see `testdata/README.md`) as a PNG.
fn pictures(name: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let folder = std::env::temp_dir().join(format!("studio-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder)?;
    let (width, height, pixels) = testkit::real_gray("washers.jpg", 480);
    image::GrayImage::from_raw(width, height, pixels)
        .ok_or("bad picture")?
        .save(folder.join("washers.png"))?;
    Ok(folder)
}

#[test]
fn run_once_shows_the_image_and_the_blobs_the_program_found()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = pictures("run")?;
    let studio = Studio::new()
        .with_example()
        .with_camera_folder(folder.clone())
        .with_data_dir(folder.join("runtime"))
        .with_gpu(GpuChoice::Software);
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    assert!(!harness.state().has_image());
    harness.get_by_label("Run once").click();
    // The first run starts the runtime, compiles the kernels and runs the scan.
    harness.run();
    let log = harness.state().log().join("\n");
    assert!(
        log.contains("Scan 1") && log.contains("0 node(s) failed"),
        "{log}"
    );
    assert!(harness.state().has_image(), "{log}");
    assert!(
        !harness.state().overlay().is_empty(),
        "the blob tool outlines what it found"
    );
    // The numbers of the outputs show next to the node, outside it.
    harness.snapshot_options("node_outputs", &text_tolerant());
    // Every node of the example ran: the timings pane lists them with their times.
    let timings = harness.state().timings();
    for node in harness.state().project().job.graph.nodes.keys() {
        let timing = timings.of(node).ok_or("a node has no timing")?;
        assert_eq!(timing.status, visioncore::NodeStatus::Ok, "{}", timing.name);
    }
    // The count the blob node wrote to its tag shows in the tag table.
    let count = harness
        .state()
        .project()
        .job
        .tags
        .tags
        .values()
        .find(|tag| tag.name == "Blob count")
        .map(|tag| tag.id)
        .ok_or("the example has a Blob count tag")?;
    let value = harness
        .state()
        .tag_values()
        .get(&count)
        .map(studio::value_text)
        .ok_or("the run wrote the tag")?;
    assert!(value.parse::<i64>()? > 0, "{value}");
    harness.get_by_label("Timings").click();
    harness.run();
    harness.get_by_label("Average ms");
    harness.get_by_label("Tags").click();
    harness.run();
    harness.get_by_label(&value);
    // The wheel over the picture zooms it.
    assert!((harness.state().image_zoom() - 1.0).abs() < 1e-6);
    let over_image = eframe::egui::pos2(350.0, 140.0);
    harness.hover_at(over_image);
    harness.run();
    harness.event(eframe::egui::Event::MouseWheel {
        unit: eframe::egui::MouseWheelUnit::Point,
        delta: eframe::egui::vec2(0.0, 120.0),
        phase: eframe::egui::TouchPhase::Move,
        source: eframe::egui::MouseWheelSource::Wheel,
        modifiers: eframe::egui::Modifiers::NONE,
    });
    harness.run();
    assert!(
        harness.state().image_zoom() > 1.2,
        "{}",
        harness.state().image_zoom()
    );
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

/// The number of the last scan the toolbar reports.
fn last_scan(studio: &Studio) -> u64 {
    studio
        .status()
        .strip_prefix("Scan ")
        .and_then(|rest| rest.split(':').next())
        .and_then(|number| number.parse().ok())
        .unwrap_or(0)
}

#[test]
fn run_continuously_keeps_scanning_until_it_is_switched_off()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = pictures("continuous")?;
    let studio = Studio::new()
        .with_example()
        .with_camera_folder(folder.clone())
        .with_data_dir(folder.join("runtime"))
        .with_gpu(GpuChoice::Software);
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    harness.get_by_label("Run continuously").click();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while last_scan(harness.state()) < 5 && std::time::Instant::now() < end {
        harness.step();
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    assert!(
        last_scan(harness.state()) >= 5,
        "{}",
        harness.state().status()
    );
    // Only failures reach the log while it runs continuously.
    assert!(
        harness
            .state()
            .log()
            .iter()
            .all(|line| !line.starts_with("Scan "))
    );
    harness.get_by_label("Run continuously").click();
    harness.step();
    let stopped_at = last_scan(harness.state());
    for _ in 0..5 {
        harness.step();
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    assert!(!harness.state().continuous());
    assert_eq!(last_scan(harness.state()), stopped_at);
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn the_test_pictures_are_chosen_on_the_acquire_node() -> Result<(), Box<dyn std::error::Error>> {
    use eframe::egui::accesskit::Role;
    let folder = pictures("camera-choice")?;
    // No folder is set: the camera does not exist and the grab fails.
    let studio = Studio::new()
        .with_example()
        .with_data_dir(folder.join("runtime"))
        .with_gpu(GpuChoice::Software);
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    harness.get_by_label("Run once").click();
    harness.run();
    assert!(!harness.state().has_image(), "{:?}", harness.state().log());
    // The grab failed, and the failed node says why.
    let grab = harness
        .state()
        .project()
        .job
        .graph
        .nodes
        .iter()
        .find(|(_, node)| node.name == "Acquire")
        .map(|(id, _)| *id)
        .ok_or("the example has an Acquire node")?;
    match harness
        .state()
        .timings()
        .of(&grab)
        .map(|timing| &timing.status)
    {
        Some(visioncore::NodeStatus::Failed(message)) => {
            assert!(message.contains("cam"), "{message}");
        }
        other => return Err(format!("expected a failed grab, got {other:?}").into()),
    }
    // The test pictures are set on the Acquire node.
    common::click_at(&mut harness, common::ACQUIRE_TITLE);
    harness
        .get_by_role_and_label(Role::TextInput, "Picture folder")
        .focus();
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, "Picture folder")
        .type_text(&folder.display().to_string());
    // The text cursor blinks, so the window never settles: draw a few frames.
    harness.run_steps(8);
    harness.get_by_label("Run once").click();
    harness.run_steps(8);
    assert!(harness.state().has_image(), "{:?}", harness.state().log());
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn a_breakpoint_stops_the_scan_before_its_node_until_the_user_goes_on()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = pictures("breakpoint")?;
    let studio = Studio::new()
        .with_example()
        .with_camera_folder(folder.clone())
        .with_data_dir(folder.join("runtime"))
        .with_gpu(GpuChoice::Software);
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    // Select the threshold node and put a breakpoint before it.
    let title = eframe::egui::pos2(713.0, 287.0);
    harness.hover_at(title);
    harness.run();
    harness.drag_at(title);
    harness.run();
    harness.drop_at(title);
    harness.run();
    harness.get_by_label("Breakpoint before this node").click();
    harness.run();
    harness.get_by_label("Run once").click();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while harness.state().paused_at().is_none() && std::time::Instant::now() < end {
        harness.step();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let paused = harness.state().paused_at().ok_or("the scan did not stop")?;
    let name = harness
        .state()
        .project()
        .job
        .graph
        .nodes
        .get(&paused)
        .map(|node| node.name.clone());
    assert_eq!(name.as_deref(), Some("Threshold"));
    harness.step();
    harness.get_by_label("Stopped before Threshold");
    assert!(harness.state().running() && !harness.state().has_image());
    harness.get_by_label("Continue").click();
    while harness.state().running() && std::time::Instant::now() < end {
        harness.step();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(!harness.state().running());
    assert!(harness.state().has_image(), "{:?}", harness.state().log());
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn a_breakpoint_inside_a_folder_stops_there_and_the_timings_list_the_inner_node()
-> Result<(), Box<dyn std::error::Error>> {
    use studio::Project;
    use visioncore::{Binding, NodeKind};
    // A folder with one math node inside, which adds 3 and 4.
    let mut project = Project::new(studio::builtin_tools());
    let folder = project.add_folder("Calc");
    project.enter(folder)?;
    let inner = project.add_tool("vision.math")?;
    if let Some(visioncore::Node {
        kind: NodeKind::Tool(tool),
        ..
    }) = project.graph_mut().nodes.get_mut(&inner)
    {
        for (input, value) in [("a", 3.0), ("b", 4.0)] {
            tool.inputs.insert(
                input.to_owned(),
                Binding::Literal(tool_api::Value::LReal(value)),
            );
        }
    }
    project.leave_to(0);
    let dir = std::env::temp_dir().join(format!("studio-folder-run-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    project.save(&dir, &std::collections::BTreeMap::new())?;

    let mut studio = Studio::new()
        .with_example()
        .with_data_dir(dir.join("runtime"))
        .with_gpu(GpuChoice::Software);
    studio.open_project(&dir)?;
    studio.set_breakpoint(inner, true);
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    harness.get_by_label("Run once").click();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while harness.state().paused_path().is_none() && std::time::Instant::now() < end {
        harness.step();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // The scan waits before the node inside the folder, and the path says which folder it is in.
    assert_eq!(
        harness.state().paused_path(),
        Some(vec![folder, inner]),
        "{:?}",
        harness.state().log()
    );
    harness.step();
    harness.get_by_label("Stopped before Math");
    harness.get_by_label("Continue").click();
    while harness.state().running() && std::time::Instant::now() < end {
        harness.step();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(!harness.state().running());
    let timings = harness.state().timings();
    let inside = timings
        .at(&[folder], false, &inner)
        .ok_or("no timing for the node inside the folder")?;
    assert_eq!(inside.status, visioncore::NodeStatus::Ok);
    assert!(timings.at(&[], false, &folder).is_some());
    assert!(
        timings.at(&[], false, &inner).is_none(),
        "it is not at the top level"
    );
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn the_test_pictures_are_saved_with_the_project_and_not_deployed()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = pictures("saved-pictures")?;
    let project = folder.join("project");
    let mut first = Studio::new()
        .with_example()
        .with_camera_folder(folder.clone());
    first.save_project_as(&project)?;
    // The program file does not name the pictures: they stay in the studio's own file.
    let program = std::fs::read_dir(&project)?
        .filter_map(Result::ok)
        .map(|entry| std::fs::read_to_string(entry.path()).unwrap_or_default())
        .any(|text| text.contains(&folder.display().to_string()) && text.contains("\"nodes\""));
    assert!(!program);
    assert!(project.join("test-pictures.json").is_file());
    let mut second = Studio::new()
        .with_example()
        .with_data_dir(folder.join("runtime"))
        .with_gpu(GpuChoice::Software);
    second.open_project(&project)?;
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), second);
    harness.run();
    harness.get_by_label("Run once").click();
    harness.run();
    assert!(harness.state().has_image(), "{:?}", harness.state().log());
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn clicking_a_node_shows_that_nodes_image_and_overlay() -> Result<(), Box<dyn std::error::Error>> {
    let folder = pictures("node-image")?;
    let studio = Studio::new()
        .with_example()
        .with_camera_folder(folder.clone())
        .with_data_dir(folder.join("runtime"))
        .with_gpu(GpuChoice::Software);
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    harness.get_by_label("Run once").click();
    harness.run();
    assert!(harness.state().has_image());
    // With nothing selected the image is the last one, with the blobs the program found.
    let blobs = harness.state().overlay().len();
    assert!(blobs > 0);
    // The Acquire node's image is the raw picture: it draws nothing.
    common::click_at(&mut harness, common::ACQUIRE_TITLE);
    assert_eq!(harness.state().overlay().len(), 0);
    // The Blob node's image comes with the blobs it found.
    common::click_at(&mut harness, common::BLOB_TITLE);
    assert_eq!(harness.state().overlay().len(), blobs);
    // Pinned, the pane keeps the Blob node's image when the Acquire node is selected.
    harness.get_by_label("Pin").click();
    harness.run();
    common::click_at(&mut harness, common::ACQUIRE_TITLE);
    assert_eq!(harness.state().overlay().len(), blobs);
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn each_node_with_an_image_shows_a_small_picture_until_preferences_hide_it()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = pictures("node-previews")?;
    let studio = Studio::new()
        .with_example()
        .with_camera_folder(folder.clone())
        .with_data_dir(folder.join("runtime"))
        .with_settings_dir(folder.join("settings"))
        .with_gpu(GpuChoice::Software);
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    assert_eq!(harness.state().node_picture_count(), 0);
    harness.get_by_label("Run once").click();
    harness.run();
    // The example program has an Acquire node and a Blob node that both make an image.
    assert!(harness.state().node_picture_count() >= 2);
    harness.get_by_label("Edit").click();
    harness.run();
    harness.get_by_label_contains("Preferences...").click();
    harness.run();
    harness
        .get_by_label("Show a small picture of its output under each node")
        .click();
    harness.run();
    assert_eq!(harness.state().node_picture_count(), 0);
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn the_film_strip_shows_the_test_pictures_of_the_selected_acquire_node()
-> Result<(), Box<dyn std::error::Error>> {
    // A fixed name: the folder is written on screen, and the picture is compared.
    let folder = std::env::temp_dir().join("studio-film-strip-snapshot");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder)?;
    let (width, height, pixels) = testkit::real_gray("washers.jpg", 480);
    image::GrayImage::from_raw(width, height, pixels)
        .ok_or("bad picture")?
        .save(folder.join("washers.png"))?;
    let studio = Studio::new()
        .with_example()
        .with_camera_folder(folder.clone())
        .with_data_dir(folder.join("runtime"))
        .with_gpu(GpuChoice::Software);
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    common::click_at(&mut harness, common::ACQUIRE_TITLE);
    // The thumbnails are made on a thread: wait until the strip has the picture.
    for _ in 0..100 {
        harness.step();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    harness.snapshot_options("film_strip", &text_tolerant());
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn the_film_strip_stays_on_the_pictures_while_another_node_is_selected()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = pictures("film-strip-stays")?;
    let studio = Studio::new()
        .with_example()
        .with_camera_folder(folder.clone())
        .with_data_dir(folder.join("runtime"))
        .with_gpu(GpuChoice::Software);
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    common::click_at(&mut harness, common::ACQUIRE_TITLE);
    common::click_at(&mut harness, common::BLOB_TITLE);
    // The Blob node is selected, and the strip still offers the Acquire node's pictures.
    for _ in 0..50 {
        harness.step();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    harness.get_by_label("All");
    harness.get_by_label("Properties");
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn picking_a_picture_on_the_film_strip_runs_the_program_with_it()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = pictures("film-strip-pick")?;
    let studio = Studio::new()
        .with_example()
        .with_camera_folder(folder.clone())
        .with_data_dir(folder.join("runtime"))
        .with_gpu(GpuChoice::Software);
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    harness.get_by_label("Run once").click();
    harness.run();
    assert_eq!(last_scan(harness.state()), 1);
    // The thumbnails are made on a thread: wait until the strip has the picture.
    for _ in 0..100 {
        harness.step();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // The first picture of the strip is under the Image pane, at the left.
    common::click_at(&mut harness, eframe::egui::pos2(330.0, 500.0));
    for _ in 0..100 {
        harness.step();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // The camera was opened again on the one picture, so the scan count starts over: the log
    // tells that a second scan ran.
    let scans = harness
        .state()
        .log()
        .iter()
        .filter(|line| line.starts_with("Scan "))
        .count();
    assert_eq!(scans, 2, "{:?}", harness.state().log());
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

/// The node of the example program with this name.
fn node_named(studio: &Studio, name: &str) -> visioncore::NodeId {
    studio
        .project()
        .graph()
        .nodes
        .iter()
        .find(|(_, node)| node.name == name)
        .map(|(id, _)| *id)
        .unwrap_or_else(|| panic!("no node named {name}"))
}

fn timing_of(studio: &Studio, name: &str) -> runtime::NodeTiming {
    studio
        .timings()
        .of(&node_named(studio, name))
        .cloned()
        .unwrap_or_else(|| panic!("no timing for {name}"))
}

fn edit_level(harness: &mut Harness<'static, Studio>, level: i64) {
    let threshold = node_named(harness.state(), "Threshold");
    harness.state_mut().project_mut().set_param(
        threshold,
        "level",
        tool_api::ParamValue::Integer(level),
    );
}

#[test]
fn a_change_runs_the_edited_tool_and_the_tools_after_it_but_not_the_camera()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = pictures("edit-runs")?;
    let studio = Studio::new()
        .with_example()
        .with_camera_folder(folder.clone())
        .with_data_dir(folder.join("runtime"))
        .with_gpu(GpuChoice::Software);
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    // Before the first run, a change does not run anything.
    edit_level(&mut harness, 90);
    harness.run();
    assert_eq!(harness.state().timings().scan_average_ms(), 0.0);
    harness.get_by_label("Run once").click();
    harness.run();
    assert!(!timing_of(harness.state(), "Acquire").cached);
    // The change runs at once, with the camera's picture as it was.
    edit_level(&mut harness, 200);
    harness.run();
    assert!(timing_of(harness.state(), "Acquire").cached);
    assert!(!timing_of(harness.state(), "Threshold").cached);
    assert!(!timing_of(harness.state(), "Blob").cached);
    // Nothing changed since: no new scan.
    let before = timing_of(harness.state(), "Blob");
    harness.run();
    assert_eq!(timing_of(harness.state(), "Blob"), before);
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn the_acquire_node_edits_the_settings_of_the_file_camera() -> Result<(), Box<dyn std::error::Error>>
{
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, studio: &mut Studio| studio.show(ui),
            Studio::new().with_example(),
        );
    harness.run();
    common::click_at(&mut harness, common::ACQUIRE_TITLE);
    harness.get_by_label("Camera settings");
    harness.get_by_label("Convert to gray").click();
    harness.run();
    let acquire = node_named(harness.state(), "Acquire");
    let node = &harness.state().project().graph().nodes[&acquire];
    let visioncore::NodeKind::Tool(tool) = &node.kind else {
        return Err("Acquire is a tool".into());
    };
    let expected = tool_api::ParamValue::Map(
        [("gray".to_owned(), tool_api::ParamValue::Bool(true))]
            .into_iter()
            .collect(),
    );
    assert_eq!(
        tool.params.get("settings"),
        Some(&visioncore::Binding::Literal(expected))
    );
    Ok(())
}

#[test]
fn a_program_that_fails_its_checks_is_not_run_again_until_it_changes()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = pictures("edit-fails")?;
    let studio = Studio::new()
        .with_example()
        .with_camera_folder(folder.clone())
        .with_data_dir(folder.join("runtime"))
        .with_gpu(GpuChoice::Software);
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    harness.get_by_label("Run once").click();
    harness.run();
    // The Threshold node loses its picture: the program no longer passes the checks.
    let threshold = node_named(harness.state(), "Threshold");
    let image = harness.state().project().graph().nodes[&threshold].clone();
    let visioncore::NodeKind::Tool(tool) = &image.kind else {
        return Err("Threshold is a tool".into());
    };
    let mut broken = tool.clone();
    broken.inputs.remove("image");
    harness
        .state_mut()
        .project_mut()
        .graph_mut()
        .nodes
        .get_mut(&threshold)
        .ok_or("the node is there")?
        .kind = visioncore::NodeKind::Tool(broken);
    for _ in 0..5 {
        harness.run();
    }
    let failures = |harness: &Harness<'static, Studio>| {
        harness
            .state()
            .log()
            .iter()
            .filter(|line| line.starts_with("Run failed"))
            .count()
    };
    assert_eq!(failures(&harness), 1);
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn while_the_user_drags_only_the_edited_tool_runs_and_the_tools_after_it_run_at_the_end()
-> Result<(), Box<dyn std::error::Error>> {
    use eframe::egui::{Event, Modifiers, PointerButton, pos2};
    let folder = pictures("edit-live")?;
    std::fs::create_dir_all(folder.join("settings"))?;
    std::fs::write(
        folder.join("settings").join("editor.json"),
        r#"{"live_edit":"WhileEditing"}"#,
    )?;
    let studio = Studio::new()
        .with_example()
        .with_camera_folder(folder.clone())
        .with_data_dir(folder.join("runtime"))
        .with_settings_dir(folder.join("settings"))
        .with_gpu(GpuChoice::Software);
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    harness.get_by_label("Run once").click();
    harness.run();
    // The Threshold node is the one being edited.
    common::click_at(&mut harness, eframe::egui::pos2(713.0, 287.0));
    let blob_before = timing_of(harness.state(), "Blob");
    let threshold_before = timing_of(harness.state(), "Threshold");
    // The mouse button is down, as when a slider is dragged.
    let at = pos2(350.0, 700.0);
    harness.event(Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    harness.run();
    edit_level(&mut harness, 200);
    harness.run();
    assert_ne!(timing_of(harness.state(), "Threshold"), threshold_before);
    assert_eq!(timing_of(harness.state(), "Blob"), blob_before);
    // Let go: the tools after the edited one run.
    harness.event(Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    harness.run();
    assert_ne!(timing_of(harness.state(), "Blob"), blob_before);
    assert!(timing_of(harness.state(), "Acquire").cached);
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn an_output_offers_a_new_tag_of_its_type() -> Result<(), Box<dyn std::error::Error>> {
    use eframe::egui::accesskit::Role;
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, studio: &mut Studio| studio.show(ui),
            Studio::new().with_example(),
        );
    harness.run();
    common::click_at(&mut harness, common::BLOB_TITLE);
    let tags = harness.state().project().job.tags.tags.len();
    harness
        .get_by_role_and_label(Role::ComboBox, "count")
        .click();
    harness.run();
    harness.get_by_label("New tag of this type").click();
    harness.run();
    assert_eq!(harness.state().project().job.tags.tags.len(), tags + 1);
    let written = harness
        .state()
        .project()
        .job
        .graph
        .nodes
        .values()
        .find(|node| node.name == "Blob")
        .and_then(|node| node.writes.get("count"))
        .and_then(|tag| harness.state().project().job.tags.tags.get(tag))
        .map(|tag| tag.name.clone());
    assert_eq!(written.as_deref(), Some("Blob count 2"));
    Ok(())
}

#[test]
fn draw_and_render_overlay_burn_a_label_into_the_picture_of_the_camera()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = pictures("draw")?;
    let mut studio = Studio::new()
        .with_example()
        .with_camera_folder(folder.clone())
        .with_data_dir(folder.join("runtime"))
        .with_gpu(GpuChoice::Software);
    let grab = studio
        .project()
        .graph()
        .nodes
        .iter()
        .find(|(_, node)| matches!(&node.kind, visioncore::NodeKind::Tool(tool) if tool.tool == "vision.acquire"))
        .map(|(id, _)| *id)
        .ok_or("the example has an acquire node")?;
    let project = studio.project_mut();
    let draw = project.add_tool("vision.draw")?;
    let render = project.add_tool("vision.render-overlay")?;
    project.set_param(draw, "text_height", tool_api::ParamValue::Number(24.0));
    if let Some(visioncore::Node {
        kind: visioncore::NodeKind::Tool(tool),
        ..
    }) = project.graph_mut().nodes.get_mut(&draw)
    {
        tool.inputs.insert(
            "text".to_owned(),
            visioncore::Binding::Literal(tool_api::Value::Text("HELLO".to_owned())),
        );
    }
    project.connect(draw, "overlay", render, "overlay")?;
    project.connect(grab, "image", render, "image")?;
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    harness.get_by_label("Run once").click();
    harness.run();
    let log = harness.state().log().join("\n");
    assert!(log.contains("0 node(s) failed"), "{log}");
    let timings = harness.state().timings();
    for node in [draw, render] {
        let timing = timings.of(&node).ok_or("a new node has no timing")?;
        assert_eq!(timing.status, visioncore::NodeStatus::Ok, "{}", timing.name);
    }
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn a_tool_added_from_the_list_lands_inside_the_node_view() -> Result<(), Box<dyn std::error::Error>>
{
    let studio = Studio::new();
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    harness
        .get_by_role_and_label(eframe::egui::accesskit::Role::TextInput, "Search tools")
        .focus();
    harness.run();
    harness
        .get_by_role_and_label(eframe::egui::accesskit::Role::TextInput, "Search tools")
        .type_text("draw");
    harness.run();
    harness.get_by_label_contains("Draw  (").click();
    harness.run();
    // The node view lies right of the tool list and below its own tab, which is the "Nodes" label.
    let tab = harness.get_by_label("Nodes").rect();
    let positions = harness.state().node_positions();
    let at = positions.values().next().ok_or("no node was added")?;
    assert!(
        at.x >= tab.min.x && at.y >= tab.max.y,
        "the node is at ({}, {}), the node view starts at {tab:?}",
        at.x,
        at.y
    );
    Ok(())
}

/// Snapshot options for pictures with numbers and timings in them: the text
/// differs by about a hundred pixels between this machine's renderer and CI's.
fn text_tolerant() -> egui_kittest::SnapshotOptions {
    egui_kittest::SnapshotOptions::new().max_failed_pixels(400)
}

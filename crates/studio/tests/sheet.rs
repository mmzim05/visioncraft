//! The spreadsheet view of the program.

use std::path::PathBuf;

use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use studio::{GpuChoice, Studio};
use visioncore::{Binding, CellPos, NodeKind};

fn pictures(name: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let folder = std::env::temp_dir().join(format!("studio-sheet-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder)?;
    let (width, height, pixels) = testkit::real_gray("washers.jpg", 480);
    image::GrayImage::from_raw(width, height, pixels)
        .ok_or("bad picture")?
        .save(folder.join("washers.png"))?;
    Ok(folder)
}

fn open_sheet(studio: Studio, height: f32) -> Harness<'static, Studio> {
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, height))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    harness.get_by_label("Sheet").click();
    harness.run();
    harness
}

/// Chooses a cell by its name, scrolling it into view first.
fn choose(harness: &mut Harness<'_, Studio>, label: &str) {
    harness
        .get_by_role_and_label(Role::Button, label)
        .scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(Role::Button, label).click();
    harness.run();
}

#[test]
fn the_sheet_places_the_example_program() {
    let mut harness = open_sheet(Studio::new(), 800.0);
    harness.snapshot_options(
        "sheet_example",
        &egui_kittest::SnapshotOptions::new().max_failed_pixels(200),
    );
    // Each node of the program has its function cell, in the order the wires need, and the tools
    // that ask for result cells have them next to the function.
    harness.get_by_label("A1 Acquire");
    harness.get_by_label("A2 Threshold");
    harness.get_by_label("A3 Blob");
    harness.get_by_label_contains("B3 Blobs:");
    let sheet = &harness.state().project().sheet;
    assert_eq!(sheet.cells.len(), 3);
    assert!(sheet.readouts.len() >= 2);
}

#[test]
fn a_run_fills_the_result_cells() -> Result<(), Box<dyn std::error::Error>> {
    let folder = pictures("results")?;
    let studio = Studio::new()
        .with_camera_folder(folder.clone())
        .with_data_dir(folder.join("runtime"))
        .with_gpu(GpuChoice::Software);
    let mut harness = open_sheet(studio, 1400.0);
    harness.get_by_label("B3 Blobs: -");
    harness.get_by_label("Run once").click();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while harness.state().running() || harness.state().timings().scan_average_ms() == 0.0 {
        harness.step();
        if std::time::Instant::now() > end {
            return Err("the scan did not finish".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    harness.run();
    // The blob count the tool found is in its result cell, as text.
    let cell = harness
        .query_all_by_label_contains("B3 Blobs: ")
        .next()
        .ok_or("no result cell")?;
    let label = cell.accesskit_node().label().unwrap_or_default();
    let count = label.trim_start_matches("B3 Blobs: ");
    assert!(
        count.parse::<u32>().is_ok_and(|found| found > 0),
        "the result cell says '{label}'"
    );
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn cells_get_tools_wires_results_and_moves() -> Result<(), Box<dyn std::error::Error>> {
    let mut harness = open_sheet(Studio::new(), 1400.0);

    // An empty cell gets a tool: the bar offers it for the chosen cell.
    choose(&mut harness, "A5 empty");
    harness.get_by_label("Cell A5");
    harness.get_by_label("Add a tool here").click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Image preparation")
        .click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Equalize")
        .click();
    harness.run();
    assert_eq!(harness.state().project().job.graph.nodes.len(), 4);
    harness.get_by_label_contains("A5 Equalize");
    let equalize = harness
        .state()
        .project()
        .sheet
        .function_at(CellPos::new(0, 4))
        .ok_or("the new function cell")?;
    // The new node is selected: its properties show.
    harness.get_by_label_contains("Node name");

    // Its input is wired from the output of the right type of another function.
    choose(&mut harness, "A5 Equalize");
    harness.get_by_label("Input image").click();
    harness.run();
    harness.get_by_label("Acquire image").click();
    harness.run();
    let wired = match &harness.state().project().job.graph.nodes[&equalize].kind {
        NodeKind::Tool(tool) => tool.inputs.get("image").cloned(),
        _ => None,
    };
    assert!(matches!(wired, Some(Binding::Wire { .. })), "{wired:?}");

    // A result cell shows an output of a node chosen from the empty cell.
    choose(&mut harness, "C1 empty");
    harness.get_by_label("Show a result here").click();
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Blob").click();
    harness.run();
    harness.get_by_role_and_label(Role::Button, "count").click();
    harness.run();
    harness.get_by_label_contains("C1 count: -");
    assert!(
        harness
            .state()
            .project()
            .sheet
            .readouts
            .iter()
            .any(|readout| readout.at == CellPos::new(2, 0) && readout.output == "count")
    );
    // The result cell goes away again.
    choose(&mut harness, "C1 count: -");
    harness.get_by_label("Remove the result cell").click();
    harness.run();
    harness.get_by_label("C1 empty");

    // The function moves with its result cells to an empty cell, and a taken cell refuses it.
    choose(&mut harness, "A3 Blob");
    harness.get_by_label("Move").click();
    harness.run();
    harness.get_by_label("Click the cell the function should move to.");
    choose(&mut harness, "A1 Acquire");
    assert!(
        harness
            .state()
            .project()
            .sheet
            .function_at(CellPos::new(0, 2))
            .is_some(),
        "A1 is taken, so Blob stays in A3"
    );
    choose(&mut harness, "D8 empty");
    assert!(
        harness
            .state()
            .project()
            .sheet
            .function_at(CellPos::new(3, 7))
            .is_some()
    );
    harness.get_by_label_contains("E8 Blobs:");

    // Deleting a function takes its cells with it.
    choose(&mut harness, "D8 Blob");
    harness.get_by_label("Delete the function").click();
    harness.run();
    assert_eq!(harness.state().project().job.graph.nodes.len(), 3);
    assert!(harness.query_by_label_contains("Blobs:").is_none());
    Ok(())
}

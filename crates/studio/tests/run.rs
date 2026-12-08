//! Running the program from the studio: the project is deployed to a local runtime, one scan runs,
//! and its image and overlays show in the image pane.

use std::path::PathBuf;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use studio::{GpuChoice, Studio};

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
    // The scan time in the log differs from run to run: a few dozen pixels may change.
    harness.snapshot_options(
        "run_once",
        &egui_kittest::SnapshotOptions::new().max_failed_pixels(200),
    );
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
    harness.get_by_label("Tags").click();
    harness.run();
    harness.get_by_label(&value);
    harness.snapshot_options(
        "run_tags",
        &egui_kittest::SnapshotOptions::new().max_failed_pixels(200),
    );
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

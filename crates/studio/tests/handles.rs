//! Dragging a region's handles on the image changes the selected node's parameter.

use std::error::Error;

use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use studio::{GpuChoice, Studio};
use tool_api::{ParamValue, Region};
use visioncore::{Binding, NodeKind};

#[test]
fn dragging_a_handle_changes_the_region_of_the_selected_node() -> Result<(), Box<dyn Error>> {
    let folder = std::env::temp_dir().join(format!("studio-handles-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder)?;
    let (width, height, pixels) = testkit::real_gray("washers.jpg", 480);
    image::GrayImage::from_raw(width, height, pixels)
        .ok_or("bad picture")?
        .save(folder.join("washers.png"))?;
    let studio = Studio::new()
        .with_camera_folder(folder.clone())
        .with_data_dir(folder.join("runtime"))
        .with_gpu(GpuChoice::Software);
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    // Run the example so there is a picture, then add a crop, which has a region parameter.
    harness.get_by_label("Run once").click();
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, "Search tools")
        .focus();
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, "Search tools")
        .type_text("crop");
    harness.run();
    harness.get_by_label_contains("Crop  (").click();
    harness.run();
    let region = |studio: &Studio| -> Option<Region> {
        studio.project().job.graph.nodes.values().find_map(|node| {
            let NodeKind::Tool(tool) = &node.kind else {
                return None;
            };
            match tool.params.get("region") {
                Some(Binding::Literal(ParamValue::Region(region))) => Some(region.clone()),
                _ => None,
            }
        })
    };
    // The crop has not been edited yet: its region is the default, which the pane draws.
    assert!(region(harness.state()).is_none());
    // The width handle sits at the right edge of the default region (the picture is shown at
    // about half size here): drag it 40 points to the right.
    let handle = eframe::egui::pos2(266.0, 249.0);
    harness.hover_at(handle);
    harness.run();
    harness.drag_at(handle);
    harness.run();
    harness.hover_at(handle + eframe::egui::vec2(20.0, 0.0));
    harness.run();
    harness.hover_at(handle + eframe::egui::vec2(40.0, 0.0));
    harness.run();
    harness.drop_at(handle + eframe::egui::vec2(40.0, 0.0));
    harness.run();
    let Some(Region::Rect(rect)) = region(harness.state()) else {
        return Err("dragging the handle did not set the region".into());
    };
    // 40 points on screen are about 80 picture pixels, doubled for both sides.
    assert!(rect.width > 100.0, "{rect:?}");
    // The same numbers are editable in the properties pane, for exact values.
    for name in ["center x", "width", "height", "angle"] {
        harness.get_by_role_and_label(Role::SpinButton, name);
    }
    harness.snapshot_options(
        "handles_after",
        &egui_kittest::SnapshotOptions::new().max_failed_pixels(800),
    );
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

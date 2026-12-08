//! The studio window drawn headless: the layout is checked against stored pictures.
//!
//! Set `UPDATE_SNAPSHOTS=1` to write a new picture, and look at it before committing it.

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use studio::{Mode, Studio};

fn harness(studio: Studio) -> Harness<'static, Studio> {
    Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio)
}

#[test]
fn the_default_workspace_is_drawn_in_dark_and_light() {
    let mut dark = harness(Studio::new());
    dark.run();
    dark.snapshot("shell_dark");
    let mut studio = Studio::new();
    studio.set_mode(Mode::Light);
    let mut light = harness(studio);
    light.run();
    light.snapshot("shell_light");
    // Both pictures are judged together.
    let mut results = dark.take_snapshot_results();
    results.extend(light.take_snapshot_results());
}

#[test]
fn every_pane_has_a_tab_or_a_title() {
    let mut harness = harness(Studio::new());
    harness.run();
    // Tabbed panes show their titles; the others show what they hold.
    for text in [
        "Tools",
        "Project",
        "Log",
        "Tags",
        "The Image pane",
        "The Properties pane",
        "Threshold",
        "Blob",
    ] {
        assert!(
            harness.query_all_by_label_contains(text).next().is_some(),
            "no '{text}' on screen"
        );
    }
}

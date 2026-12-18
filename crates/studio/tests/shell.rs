//! The studio window drawn headless: the layout is checked against stored pictures.
//!
//! Set `UPDATE_SNAPSHOTS=1` to write a new picture, and look at it before committing it.

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use studio::{Mode, Studio};

mod common;
use common::click_at;

fn harness(studio: Studio) -> Harness<'static, Studio> {
    Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio)
}

#[test]
fn the_default_workspace_is_drawn_in_dark_and_light() {
    let mut dark = harness(Studio::new().with_example());
    dark.run();
    dark.snapshot("shell_dark");
    let mut studio = Studio::new().with_example();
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
    let mut harness = harness(Studio::new().with_example());
    harness.run();
    // Tabbed panes show their titles; the others show what they hold.
    for text in [
        "Tools",
        "Project",
        "Log",
        "Tags",
        "Run the program to see",
        "Select a node",
        "Threshold",
        "Blob",
    ] {
        assert!(
            harness.query_all_by_label_contains(text).next().is_some(),
            "no '{text}' on screen"
        );
    }
}

#[test]
fn selecting_a_node_shows_its_parameters_from_the_descriptor() {
    let mut harness = harness(Studio::new().with_example());
    harness.run();
    assert!(
        harness
            .query_all_by_label_contains("Select a node")
            .next()
            .is_some()
    );
    // Click the title of the threshold node, where the default workspace draws it.
    let title = eframe::egui::pos2(713.0, 287.0);
    harness.hover_at(title);
    harness.run();
    harness.drag_at(title);
    harness.run();
    harness.drop_at(title);
    harness.run();
    // The parameters of the threshold tool, from its descriptor.
    for label in ["Mode", "Level", "Invert"] {
        assert!(
            harness.query_all_by_label_contains(label).next().is_some(),
            "no '{label}' in the properties"
        );
    }
}

#[test]
fn a_selected_node_has_an_outline() {
    let mut harness = harness(Studio::new().with_example());
    harness.run();
    // Clicking a node selects it. The Threshold node's body is at (713, 303) in this window.
    click_at(&mut harness, eframe::egui::pos2(713.0, 303.0));
    harness.snapshot("selected_node_outline");
}

#[test]
fn a_pane_is_switched_off_and_on_in_the_view_menu() {
    let mut harness = harness(Studio::new().with_example());
    harness.run();
    assert!(harness.query_by_label("Search tools").is_some());
    for expect_shown in [false, true] {
        harness.get_by_label("View").click();
        harness.run();
        harness.get_by_label("Panes").click();
        harness.run();
        harness
            .get_by_role_and_label(eframe::egui::accesskit::Role::CheckBox, "Tools")
            .click();
        harness.run();
        // Close the menu so the next round opens it again.
        harness.key_press(eframe::egui::Key::Escape);
        harness.run();
        assert_eq!(
            harness.query_by_label("Search tools").is_some(),
            expect_shown
        );
    }
}

fn drag(harness: &mut Harness<'static, Studio>, button: eframe::egui::PointerButton) {
    use eframe::egui::{Event, Modifiers, pos2};
    let (from, to) = (pos2(700.0, 200.0), pos2(700.0, 120.0));
    harness.event(Event::PointerMoved(from));
    harness.step();
    harness.event(Event::PointerButton {
        pos: from,
        button,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    harness.step();
    harness.event(Event::PointerMoved(to));
    harness.step();
    harness.event(Event::PointerButton {
        pos: to,
        button,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    harness.step();
}

#[test]
fn only_the_middle_button_moves_the_view_of_the_node_editor() {
    use eframe::egui::PointerButton;
    let mut harness = harness(Studio::new().with_example());
    harness.run();
    drag(&mut harness, PointerButton::Primary);
    harness.snapshot("nodes_left_button_drag");
    drag(&mut harness, PointerButton::Middle);
    harness.snapshot("nodes_middle_button_drag");
}

#[test]
fn the_scroll_wheel_zooms_the_node_editor() {
    use eframe::egui::{Event, Modifiers, MouseWheelUnit, pos2, vec2};
    let mut harness = harness(Studio::new().with_example());
    harness.run();
    harness.event(Event::PointerMoved(pos2(720.0, 340.0)));
    harness.step();
    harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, -100.0),
        modifiers: Modifiers::NONE,
        phase: eframe::egui::TouchPhase::Move,
        source: eframe::egui::MouseWheelSource::Wheel,
    });
    harness.run_steps(40);
    // The wheel's smoothing depends on frame times, so a few pixels may differ between runs.
    harness.snapshot_options(
        "nodes_wheel_zoom_out",
        &egui_kittest::SnapshotOptions::new().max_failed_pixels(200),
    );
}

#[test]
fn the_tag_table_looks_like_a_spreadsheet() {
    let mut harness = harness(Studio::new().with_example());
    harness.run();
    harness.get_by_label("Tags").click();
    harness.run();
    // The rows follow the tags' ids, which are random: the example's single tag keeps the picture
    // the same every run.
    harness.snapshot("tag_table");
}

#[test]
fn a_wire_let_go_on_the_canvas_offers_the_tools_that_fit_it() {
    use eframe::egui::{Event, Modifiers, PointerButton, pos2};
    let mut harness = harness(Studio::new().with_example());
    harness.run();
    // The image output pin of the Acquire node, dragged to an empty place and let go.
    let (pin, empty) = (pos2(594.0, 310.0), pos2(640.0, 480.0));
    harness.event(Event::PointerMoved(pin));
    harness.step();
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    harness.event(button(pin, true));
    harness.step();
    harness.event(Event::PointerMoved(empty));
    harness.step();
    harness.event(button(empty, false));
    harness.run_steps(6);
    harness.snapshot("dropped_wire_menu");
    assert!(
        harness
            .query_by_label_contains("Add a tool that takes or gives")
            .is_some()
    );
    // Choosing a tool adds it and wires the image to it.
    let nodes = harness.state().project().job.graph.nodes.len();
    // The tool list pane has a "Image preparation" too: the menu's comes last.
    harness
        .get_all_by_label("Image preparation")
        .last()
        .ok_or("the menu has the category")
        .map(|entry| entry.click())
        .ok();
    harness.run_steps(4);
    harness
        .get_by_label_contains("Blur and sharpen  (image)")
        .click();
    harness.run_steps(4);
    let graph = &harness.state().project().job.graph;
    assert_eq!(graph.nodes.len(), nodes + 1);
    let blur = graph
        .nodes
        .values()
        .find(|node| node.name == "Blur and sharpen")
        .and_then(|node| match &node.kind {
            visioncore::NodeKind::Tool(tool) => tool.inputs.get("image"),
            _ => None,
        });
    assert!(
        matches!(blur, Some(visioncore::Binding::Wire { output, .. }) if output == "image"),
        "{blur:?}"
    );
}

#[test]
fn the_studio_starts_with_an_empty_project() {
    let studio = Studio::new();
    assert!(studio.project().job.graph.nodes.is_empty());
    assert_eq!(
        studio.project().job.name,
        studio::Project::new(studio::builtin_tools()).job.name
    );
}

#[test]
fn a_pane_can_fill_the_window_and_go_back() {
    let mut harness = harness(Studio::new().with_example());
    harness.run();
    assert!(harness.query_by_label("Restore the layout").is_none());
    // The first tab bar belongs to the tools pane.
    if let Some(menu) = harness.get_all_by_label("Pane").next() {
        menu.click();
    }
    harness.run();
    harness.get_by_label("Maximize").click();
    harness.run();
    harness.get_by_label("Restore the layout").click();
    harness.run();
    assert!(harness.query_by_label("Restore the layout").is_none());
    // The node editor is back with the other panes.
    harness.get_by_label("Run once");
}

#[test]
fn a_popped_out_pane_leaves_a_note_in_its_dock() {
    let mut harness = harness(Studio::new().with_example());
    harness.run();
    if let Some(menu) = harness.get_all_by_label("Pane").next() {
        menu.click();
    }
    harness.run();
    harness.get_by_label("Pop out into a window").click();
    harness.run();
    assert!(
        harness
            .query_by_label_contains("is in its own window")
            .is_some()
    );
    // The test window draws a pop-out inside itself, over its dock, so only the note is checked.
}

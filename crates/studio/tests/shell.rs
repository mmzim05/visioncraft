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
    let mut harness = harness(Studio::new());
    harness.run();
    assert!(
        harness
            .query_all_by_label_contains("Select a node")
            .next()
            .is_some()
    );
    // Click the title of the threshold node, where the default workspace draws it.
    let title = eframe::egui::pos2(791.0, 317.0);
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

fn click_at(harness: &mut Harness<'static, Studio>, pos: eframe::egui::Pos2) {
    use eframe::egui::{Event, Modifiers, PointerButton};
    harness.event(Event::PointerMoved(pos));
    harness.run();
    for pressed in [true, false] {
        harness.event(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        harness.run();
    }
}

#[test]
fn a_selected_node_has_an_outline() {
    let mut harness = harness(Studio::new());
    harness.run();
    // Clicking a node selects it. The Threshold node's body is at (780, 345) in this window.
    click_at(&mut harness, eframe::egui::pos2(780.0, 345.0));
    harness.snapshot("selected_node_outline");
}

#[test]
fn a_pane_is_switched_off_and_on_in_the_view_menu() {
    let mut harness = harness(Studio::new());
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

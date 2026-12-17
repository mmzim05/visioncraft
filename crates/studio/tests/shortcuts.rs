//! The keys of the Keybinds page do what they say: file and run commands anywhere, node editing
//! keys only while the pointer is over the node editor.

use eframe::egui::{Key, Modifiers, Pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use studio::Studio;
use visioncore::Binding;

fn harness() -> Harness<'static, Studio> {
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, studio: &mut Studio| studio.show(ui),
            Studio::new().with_example(),
        );
    harness.run();
    harness
}

fn nodes(harness: &Harness<'static, Studio>) -> usize {
    harness.state().project().graph().nodes.len()
}

/// A point inside the node editor, below its tab.
fn over_editor(harness: &Harness<'static, Studio>) -> Pos2 {
    let tab = harness.get_by_label("Nodes").rect();
    Pos2::new(tab.min.x + 300.0, tab.max.y + 300.0)
}

fn press(harness: &mut Harness<'static, Studio>, modifiers: Modifiers, key: Key) {
    harness.key_press_modifiers(modifiers, key);
    harness.run();
}

#[test]
fn select_all_then_delete_clears_the_graph_only_over_the_editor() {
    let mut harness = harness();
    let before = nodes(&harness);
    assert!(before > 1);
    // The pointer is in the menu bar: the keys keep their other meanings.
    harness.hover_at(Pos2::new(5.0, 5.0));
    harness.run();
    press(&mut harness, Modifiers::COMMAND, Key::A);
    press(&mut harness, Modifiers::NONE, Key::Delete);
    assert_eq!(nodes(&harness), before);
    let at = over_editor(&harness);
    harness.hover_at(at);
    harness.run();
    press(&mut harness, Modifiers::COMMAND, Key::A);
    press(&mut harness, Modifiers::NONE, Key::Delete);
    assert_eq!(nodes(&harness), 0);
    // Undo brings them back.
    press(&mut harness, Modifiers::COMMAND, Key::Z);
    assert_eq!(nodes(&harness), before);
}

#[test]
fn duplicate_and_copy_paste_add_copies() {
    let mut harness = harness();
    let before = nodes(&harness);
    let at = over_editor(&harness);
    harness.hover_at(at);
    harness.run();
    press(&mut harness, Modifiers::COMMAND, Key::A);
    press(&mut harness, Modifiers::COMMAND, Key::D);
    assert!(nodes(&harness) > before, "duplicate adds copies");
    let after_duplicate = nodes(&harness);
    press(&mut harness, Modifiers::COMMAND, Key::A);
    press(&mut harness, Modifiers::COMMAND, Key::C);
    press(&mut harness, Modifiers::COMMAND, Key::V);
    assert!(nodes(&harness) > after_duplicate, "paste adds copies");
}

#[test]
fn ctrl_e_switches_the_selected_nodes_off() {
    let mut harness = harness();
    let at = over_editor(&harness);
    harness.hover_at(at);
    harness.run();
    press(&mut harness, Modifiers::COMMAND, Key::A);
    press(&mut harness, Modifiers::COMMAND, Key::E);
    assert!(
        harness
            .state()
            .project()
            .graph()
            .nodes
            .values()
            .all(|node| matches!(node.enabled, Binding::Literal(false)))
    );
}

#[test]
fn file_and_window_keys_work_anywhere() {
    let mut harness = harness();
    // Found now: the Keybinds window has a "Nodes" heading too.
    let at = over_editor(&harness);
    harness.hover_at(Pos2::new(5.0, 5.0));
    harness.run();
    press(&mut harness, Modifiers::COMMAND, Key::K);
    assert!(harness.query_by_label("Reset all keybinds").is_some());
    assert!(!harness.state().continuous());
    press(&mut harness, Modifiers::NONE, Key::F6);
    assert!(harness.state().continuous());
    press(&mut harness, Modifiers::NONE, Key::F6);
    assert!(!harness.state().continuous());
    // A new project is the example again, whatever was done to the open one.
    let example = nodes(&harness);
    harness.hover_at(at);
    harness.run();
    press(&mut harness, Modifiers::COMMAND, Key::A);
    press(&mut harness, Modifiers::NONE, Key::Delete);
    assert_eq!(nodes(&harness), 0);
    press(&mut harness, Modifiers::COMMAND, Key::N);
    assert_eq!(nodes(&harness), example);
}

#[test]
fn the_clipboard_events_of_a_real_window_copy_and_paste_nodes() {
    use eframe::egui::Event;
    let mut harness = harness();
    let before = nodes(&harness);
    let at = over_editor(&harness);
    harness.hover_at(at);
    harness.run();
    press(&mut harness, Modifiers::COMMAND, Key::A);
    // A window sends these two events for Ctrl+C and Ctrl+V, and no key press.
    harness.event(Event::Copy);
    harness.run();
    harness.event(Event::Paste(String::new()));
    harness.run();
    assert!(nodes(&harness) > before);
}

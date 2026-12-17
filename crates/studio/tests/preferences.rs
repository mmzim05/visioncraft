//! The Edit menu opens Settings and Preferences; every control can be set again.

use std::error::Error;

use eframe::egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use studio::{Binding, Button, Control, Controls, Studio};

fn harness(studio: Studio) -> Harness<'static, Studio> {
    Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio)
}

fn open_keybinds(harness: &mut Harness<'static, Studio>) {
    harness.run();
    harness.get_by_label("Edit").click();
    harness.run();
    harness.get_by_label_contains("Keybinds...").click();
    harness.run();
}

/// The place of a control among the "Change" buttons of the Keybinds window.
fn row_of(control: Control) -> usize {
    Control::ALL
        .iter()
        .position(|each| {
            *each == control && !matches!(each, Control::ZoomNodes | Control::ZoomImage)
        })
        .map_or(0, |at| {
            at - Control::ALL[..at]
                .iter()
                .filter(|each| matches!(each, Control::ZoomNodes | Control::ZoomImage))
                .count()
        })
}

fn open_preferences(harness: &mut Harness<'static, Studio>) {
    harness.run();
    harness.get_by_label("Edit").click();
    harness.run();
    harness.get_by_label_contains("Preferences...").click();
    harness.run();
}

#[test]
fn a_control_is_changed_by_pressing_its_new_key_and_the_change_is_saved()
-> Result<(), Box<dyn Error>> {
    let dir = std::env::temp_dir().join(format!("studio-prefs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let file = dir.join("controls.json");
    let studio = Studio::new().with_example().with_settings_dir(dir.clone());
    let mut harness = harness(studio);
    open_keybinds(&mut harness);
    // The rows are in the order of `Control::ALL`.
    harness
        .get_all_by_label("Change")
        .nth(row_of(Control::Save))
        .ok_or("no Change button for Save")?
        .click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::W);
    harness.run();
    let saved = Controls::load(&file);
    assert!(matches!(
        saved.binding(Control::Save),
        Binding::Key(chord) if chord.label() == "Ctrl+Shift+W"
    ));
    // A key another control already has is refused, and says which.
    harness
        .get_all_by_label("Change")
        .nth(row_of(Control::Save))
        .ok_or("no Change button for Save")?
        .click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(
        harness
            .query_by_label_contains("Undo already uses it")
            .is_some()
    );
    // Reset all brings the defaults back, in memory and in the file.
    harness.get_by_label("Reset all keybinds").click();
    harness.run();
    assert_eq!(Controls::load(&file), Controls::default());
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn the_pan_button_is_pressed_in_and_kept() -> Result<(), Box<dyn Error>> {
    use eframe::egui::{Event, PointerButton, pos2};
    let dir = std::env::temp_dir().join(format!("studio-prefs-pan-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let file = dir.join("controls.json");
    let mut harness = harness(Studio::new().with_example().with_settings_dir(dir.clone()));
    open_keybinds(&mut harness);
    // Only the row of the pan button is left, so it is on show.
    harness.get_by_label("Find").click();
    harness.run();
    harness.get_by_label("Find").type_text("Move the view");
    harness.run();
    harness
        .get_all_by_label("Change")
        .next()
        .ok_or("no Change button for the pan")?
        .click();
    harness.run();
    assert!(
        harness
            .query_by_label_contains("Press the new mouse button")
            .is_some()
    );
    // The next mouse button pressed anywhere becomes the pan button.
    let at = pos2(40.0, 780.0);
    for pressed in [true, false] {
        harness.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        harness.run();
    }
    assert_eq!(Controls::load(&file).pan_button(), Button::Secondary);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn the_theme_is_a_preference_and_settings_show_the_folders() {
    let mut harness = harness(Studio::new().with_example());
    harness.run();
    harness.get_by_label("Edit").click();
    harness.run();
    harness.get_by_label("Settings...").click();
    harness.run();
    assert!(harness.query_by_label("Studio files").is_some());
    assert!(harness.query_by_label("VisionCraft dark").is_none());
    let harness = harness_with_preferences();
    assert!(harness.query_by_label("VisionCraft light").is_some());
    assert!(harness.query_by_label("VisionCraft dark").is_some());
}

fn harness_with_preferences() -> Harness<'static, Studio> {
    let mut harness = harness(Studio::new().with_example());
    open_preferences(&mut harness);
    harness
}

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

fn open_preferences(harness: &mut Harness<'static, Studio>) {
    harness.run();
    harness.get_by_label("Edit").click();
    harness.run();
    harness.get_by_label("Preferences...").click();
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
    open_preferences(&mut harness);
    // The rows are in the order of `Control::ALL`: Save is the fourth "Change" button.
    harness
        .get_all_by_label("Change")
        .nth(3)
        .ok_or("no Change button for Save")?
        .click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::S);
    harness.run();
    let saved = Controls::load(&file);
    assert!(matches!(
        saved.binding(Control::Save),
        Binding::Key(chord) if chord.label() == "Ctrl+Shift+S"
    ));
    // A key another control already has is refused, and says which.
    harness
        .get_all_by_label("Change")
        .nth(3)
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
    harness.get_by_label("Reset all").click();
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
    open_preferences(&mut harness);
    harness
        .get_all_by_label("Change")
        .nth(4)
        .ok_or("no Change button for the pan")?
        .click();
    harness.run();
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

//! The Settings and Preferences windows (Edit menu).
//!
//! Settings show where the studio keeps its files. Preferences are personal choices: the theme,
//! what each key, mouse button and the wheel does, and the node editor.

use eframe::egui;

use crate::menu::Command;
use crate::{Background, Binding, Button, Chord, Control, EditorPrefs, LiveEdit, Studio};

const CONTROLS_FILE: &str = "controls.json";
const EDITOR_FILE: &str = "editor.json";

impl Studio {
    /// Where the controls and the node editor preferences are saved. They are read now.
    #[must_use]
    pub fn with_settings_dir(mut self, dir: std::path::PathBuf) -> Self {
        self.behavior.controls = crate::Controls::load(&dir.join(CONTROLS_FILE));
        self.behavior.editor = crate::settings_file::load(&dir.join(EDITOR_FILE));
        self.settings_dir = Some(dir);
        self
    }

    /// Draws the Settings and Preferences windows, when they are open.
    pub(crate) fn show_preference_windows(&mut self, ctx: &egui::Context) {
        self.show_settings(ctx);
        self.show_preferences(ctx);
    }

    fn show_settings(&mut self, ctx: &egui::Context) {
        if !self.chrome.settings_open {
            return;
        }
        let mut open = true;
        egui::Window::new("Settings")
            .open(&mut open)
            .collapsible(false)
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.heading("Where things are kept");
                egui::Grid::new("settings folders")
                    .num_columns(2)
                    .show(ui, |ui| {
                        let none = "not set".to_owned();
                        let show = |path: Option<&std::path::Path>| {
                            path.map_or_else(|| none.clone(), |path| path.display().to_string())
                        };
                        ui.label("Preferences");
                        ui.label(show(self.settings_dir.as_deref()));
                        ui.end_row();
                        ui.label("Studio files");
                        ui.label(show(Some(&self.behavior.studio_dir)));
                        ui.end_row();
                        ui.label("Project");
                        ui.label(show(self.behavior.folder.as_deref()));
                        ui.end_row();
                    });
            });
        self.chrome.settings_open = open;
    }

    /// The theme choices. Gives the command of the one the user clicked.
    fn theme_section(&self, ui: &mut egui::Ui) -> Option<Command> {
        let mut chosen = None;
        ui.heading("Theme");
        if ui.button("VisionCraft dark").clicked() {
            chosen = Some(Command::DarkTheme);
        }
        if ui.button("VisionCraft light").clicked() {
            chosen = Some(Command::LightTheme);
        }
        egui::ComboBox::from_label("Other themes")
            .selected_text("Choose one")
            .show_ui(ui, |ui| {
                for name in self.themes() {
                    if ui.selectable_label(false, &name).clicked() {
                        chosen = Some(Command::UseTheme(name));
                    }
                }
            });
        let omarchy = self.omarchy_themes();
        if !omarchy.is_empty() {
            ui.menu_button("Add an Omarchy theme", |ui| {
                for name in omarchy {
                    if ui.button(&name).clicked() {
                        chosen = Some(Command::ImportOmarchyTheme(name));
                        ui.close();
                    }
                }
            });
        }
        ui.weak(
            "The Omarchy themes ship with the studio (credits in crates/studio/themes/CREDITS.md). \
             The studio does not follow the theme Omarchy shows.",
        );
        chosen
    }

    fn show_preferences(&mut self, ctx: &egui::Context) {
        if !self.chrome.preferences_open {
            return;
        }
        if let Some(control) = self.chrome.capturing {
            self.capture(ctx, control);
        }
        let mut open = true;
        let mut changed = false;
        let mut chosen = None;
        egui::Window::new("Preferences")
            .open(&mut open)
            .collapsible(false)
            .default_width(480.0)
            .show(ctx, |ui| {
                chosen = self.theme_section(ui);
                ui.separator();
                ui.heading("Controls");
                egui::Grid::new("controls")
                    .num_columns(4)
                    .striped(true)
                    .show(ui, |ui| {
                        for control in Control::ALL {
                            changed |= self.control_row(ui, control);
                            ui.end_row();
                        }
                    });
                ui.separator();
                ui.heading("Node editor");
                changed |= editor_section(ui, &mut self.behavior.editor);
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Reset all").clicked() {
                        self.behavior.controls.reset_all();
                        self.behavior.editor = EditorPrefs::default();
                        self.chrome.capturing = None;
                        self.chrome.preferences_note.clear();
                        changed = true;
                    }
                    if !self.chrome.preferences_note.is_empty() {
                        ui.colored_label(
                            egui::Color32::from_rgb(0xff, 0xb4, 0xa8),
                            &self.chrome.preferences_note,
                        );
                    }
                });
            });
        self.chrome.preferences_open = open;
        if !open {
            self.chrome.capturing = None;
        }
        if changed {
            self.save_controls();
        }
        if let Some(command) = chosen {
            self.run_command(command, ctx);
        }
    }

    /// One row: what the control does, what it is set to, and the buttons that change it.
    /// Gives `true` when the setting changed.
    fn control_row(&mut self, ui: &mut egui::Ui, control: Control) -> bool {
        let mut changed = false;
        ui.label(control.label());
        let binding = self.behavior.controls.binding(control);
        if self.chrome.capturing == Some(control) {
            ui.strong(if control.is_key() {
                "Press the new key (Esc cancels)"
            } else {
                "Press the new mouse button (Esc cancels)"
            });
        } else {
            ui.label(binding.label());
        }
        if matches!(control, Control::ZoomNodes | Control::ZoomImage) {
            let mut ctrl = matches!(binding, Binding::Wheel { ctrl: true });
            let before = ctrl;
            egui::ComboBox::new(("zoom wheel", control), "turned")
                .selected_text(if ctrl { "Ctrl + wheel" } else { "Wheel" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut ctrl, false, "Wheel");
                    ui.selectable_value(&mut ctrl, true, "Ctrl + wheel");
                });
            if ctrl != before {
                changed |= self.set_control(control, Binding::Wheel { ctrl });
            }
        } else if ui.button("Change").clicked() {
            self.chrome.capturing = Some(control);
            self.chrome.preferences_note.clear();
        }
        if ui.button("Reset").clicked() {
            self.behavior.controls.reset(control);
            self.chrome.preferences_note.clear();
            changed = true;
        }
        changed
    }

    fn set_control(&mut self, control: Control, binding: Binding) -> bool {
        match self.behavior.controls.set(control, binding) {
            Ok(()) => {
                self.chrome.preferences_note.clear();
                true
            }
            Err(note) => {
                self.chrome.preferences_note = note;
                false
            }
        }
    }

    /// Reads the next key press or mouse button press as the new setting of `control`.
    fn capture(&mut self, ctx: &egui::Context, control: Control) {
        let events = ctx.input(|input| input.events.clone());
        for event in events {
            let binding = match event {
                egui::Event::Key {
                    key: egui::Key::Escape,
                    pressed: true,
                    ..
                } => {
                    self.chrome.capturing = None;
                    return;
                }
                egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } if control.is_key() => Binding::Key(Chord::from_press(key, modifiers)),
                egui::Event::PointerButton {
                    button,
                    pressed: true,
                    ..
                } if !control.is_key() => Binding::Drag(Button::from_pointer(button)),
                _ => continue,
            };
            self.chrome.capturing = None;
            if self.set_control(control, binding) {
                self.save_controls();
            }
            return;
        }
    }

    fn save_controls(&mut self) {
        let Some(dir) = self.settings_dir.clone() else {
            return;
        };
        let saved = crate::settings_file::save(&dir.join(CONTROLS_FILE), &self.behavior.controls)
            .and_then(|()| {
                crate::settings_file::save(&dir.join(EDITOR_FILE), &self.behavior.editor)
            });
        if let Err(error) = saved {
            self.behavior.log.push(format!(
                "Cannot save the preferences in {}: {error}",
                dir.display()
            ));
        }
    }
}

/// The background and snapping choices. Gives `true` when one changed.
fn editor_section(ui: &mut egui::Ui, editor: &mut EditorPrefs) -> bool {
    let before = *editor;
    egui::ComboBox::new("editor background", "Background")
        .selected_text(editor.background.label())
        .show_ui(ui, |ui| {
            for background in Background::ALL {
                ui.selectable_value(&mut editor.background, background, background.label());
            }
        });
    ui.checkbox(
        &mut editor.snap,
        "Snap nodes to the background when they are moved",
    );
    ui.add(
        egui::Slider::new(&mut editor.spacing, EditorPrefs::SPACING)
            .text("Spacing")
            .suffix(" pt"),
    );
    ui.checkbox(
        &mut editor.previews,
        "Show a small picture of its output under each node",
    );
    ui.separator();
    ui.heading("Editing");
    ui.label(
        "After a change to a tool, the program runs again. Tools before it keep their results.",
    );
    for choice in LiveEdit::ALL {
        ui.radio_value(&mut editor.live_edit, choice, choice.label());
    }
    *editor != before
}

//! The Settings and Preferences windows (Edit menu).
//!
//! Settings are studio-wide choices (the theme). Preferences are personal behaviour: what each
//! key, mouse button and the wheel does.

use eframe::egui;

use crate::menu::Command;
use crate::{Binding, Button, Chord, Control, Studio};

impl Studio {
    /// Where the controls are saved, once the studio has a settings folder.
    #[must_use]
    pub fn with_controls_file(mut self, file: std::path::PathBuf) -> Self {
        self.behavior.controls = crate::Controls::load(&file);
        self.controls_file = Some(file);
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
        let mut chosen = None;
        egui::Window::new("Settings")
            .open(&mut open)
            .collapsible(false)
            .default_width(320.0)
            .show(ctx, |ui| {
                ui.heading("Theme");
                if ui.button("VisionCraft dark").clicked() {
                    chosen = Some(Command::DarkTheme);
                }
                if ui.button("VisionCraft light").clicked() {
                    chosen = Some(Command::LightTheme);
                }
                for name in self.saved_themes() {
                    if ui.button(&name).clicked() {
                        chosen = Some(Command::UseTheme(name));
                    }
                }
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
                ui.weak("A theme added from Omarchy is copied once; the studio does not follow Omarchy.");
            });
        self.chrome.settings_open = open;
        if let Some(command) = chosen {
            self.run_command(command, ctx);
        }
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
        egui::Window::new("Preferences")
            .open(&mut open)
            .collapsible(false)
            .default_width(480.0)
            .show(ctx, |ui| {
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
                ui.horizontal(|ui| {
                    if ui.button("Reset all").clicked() {
                        self.behavior.controls.reset_all();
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
        if control == Control::ZoomNodes {
            let mut ctrl = matches!(binding, Binding::Wheel { ctrl: true });
            let before = ctrl;
            egui::ComboBox::new("zoom wheel", "turned")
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
        let Some(file) = self.controls_file.clone() else {
            return;
        };
        if let Err(error) = self.behavior.controls.save(&file) {
            self.behavior.log.push(format!(
                "Cannot save the controls in {}: {error}",
                file.display()
            ));
        }
    }
}

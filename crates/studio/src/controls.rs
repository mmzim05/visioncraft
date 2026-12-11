//! The controls: what each key, mouse button and wheel does. One table, changed on the
//! Preferences page and saved next to the other settings. A control with no entry has its default.

use std::collections::BTreeMap;

use eframe::egui;
use serde::{Deserialize, Serialize};

/// Something the user can do with the keyboard, the mouse or the wheel.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, std::hash::Hash, Serialize, Deserialize,
)]
pub enum Control {
    /// Takes back the last change.
    Undo,
    /// Does the last undone change again.
    Redo,
    /// A second way to redo.
    RedoAlternative,
    /// Saves the project.
    Save,
    /// Drag with this mouse button to move the node editor's view.
    PanNodes,
    /// Turn the wheel to zoom the node editor.
    ZoomNodes,
    /// Drag with this mouse button to move the picture in the image pane.
    PanImage,
    /// Turn the wheel to zoom the picture in the image pane.
    ZoomImage,
}

/// Where a control works. Two controls that work in the same place may not share a binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// Everywhere in the window.
    Window,
    /// The node editor.
    NodeEditor,
    /// The image pane.
    Image,
}

/// A mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Button {
    /// The left button.
    Primary,
    /// The right button.
    Secondary,
    /// The wheel pressed down.
    Middle,
    /// The first side button.
    Extra1,
    /// The second side button.
    Extra2,
}

impl Button {
    /// Every button, in the order the Preferences page lists them.
    pub const ALL: [Self; 5] = [
        Self::Primary,
        Self::Secondary,
        Self::Middle,
        Self::Extra1,
        Self::Extra2,
    ];

    /// The button's name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Primary => "Left button",
            Self::Secondary => "Right button",
            Self::Middle => "Middle button",
            Self::Extra1 => "Side button 1",
            Self::Extra2 => "Side button 2",
        }
    }

    /// The button as egui's `PointerButton`.
    #[must_use]
    pub const fn as_pointer(self) -> egui::PointerButton {
        match self {
            Self::Primary => egui::PointerButton::Primary,
            Self::Secondary => egui::PointerButton::Secondary,
            Self::Middle => egui::PointerButton::Middle,
            Self::Extra1 => egui::PointerButton::Extra1,
            Self::Extra2 => egui::PointerButton::Extra2,
        }
    }

    /// The button egui reports, as one of ours.
    #[must_use]
    pub const fn from_pointer(button: egui::PointerButton) -> Self {
        match button {
            egui::PointerButton::Primary => Self::Primary,
            egui::PointerButton::Secondary => Self::Secondary,
            egui::PointerButton::Middle => Self::Middle,
            egui::PointerButton::Extra1 => Self::Extra1,
            egui::PointerButton::Extra2 => Self::Extra2,
        }
    }

    const fn pan_flag(self) -> egui::containers::DragPanButtons {
        match self {
            Self::Primary => egui::containers::DragPanButtons::PRIMARY,
            Self::Secondary => egui::containers::DragPanButtons::SECONDARY,
            Self::Middle => egui::containers::DragPanButtons::MIDDLE,
            Self::Extra1 => egui::containers::DragPanButtons::EXTRA_1,
            Self::Extra2 => egui::containers::DragPanButtons::EXTRA_2,
        }
    }
}

/// A key with the modifiers that must be held.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chord {
    /// Ctrl (Command on a Mac) is held.
    pub ctrl: bool,
    /// Shift is held.
    pub shift: bool,
    /// Alt is held.
    pub alt: bool,
    /// The key's name, as egui spells it (`Z`, `F5`, `Delete`).
    pub key: String,
}

impl Chord {
    fn new(ctrl: bool, shift: bool, key: egui::Key) -> Self {
        Self {
            ctrl,
            shift,
            alt: false,
            key: key.name().to_owned(),
        }
    }

    /// The chord for a key press with these modifiers.
    #[must_use]
    pub fn from_press(key: egui::Key, modifiers: egui::Modifiers) -> Self {
        Self {
            ctrl: modifiers.command,
            shift: modifiers.shift,
            alt: modifiers.alt,
            key: key.name().to_owned(),
        }
    }

    /// The shortcut egui matches, or `None` when the key's name is not one egui knows.
    #[must_use]
    pub fn shortcut(&self) -> Option<egui::KeyboardShortcut> {
        let mut modifiers = egui::Modifiers::NONE;
        modifiers.command = self.ctrl;
        modifiers.shift = self.shift;
        modifiers.alt = self.alt;
        Some(egui::KeyboardShortcut::new(
            modifiers,
            egui::Key::from_name(&self.key)?,
        ))
    }

    /// How the chord reads on the Preferences page: `Ctrl+Shift+Z`.
    #[must_use]
    pub fn label(&self) -> String {
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.alt {
            parts.push("Alt");
        }
        parts.push(&self.key);
        parts.join("+")
    }

    fn weight(&self) -> usize {
        usize::from(self.ctrl) + usize::from(self.shift) + usize::from(self.alt)
    }
}

/// What a control is set to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Binding {
    /// A key press.
    Key(Chord),
    /// Dragging with a mouse button.
    Drag(Button),
    /// The wheel, with Ctrl held or not.
    Wheel {
        /// Whether Ctrl must be held.
        ctrl: bool,
    },
}

impl Binding {
    /// How the binding reads on the Preferences page.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Key(chord) => chord.label(),
            Self::Drag(button) => format!("Drag with the {}", button.label().to_lowercase()),
            Self::Wheel { ctrl: false } => "Scroll wheel".to_owned(),
            Self::Wheel { ctrl: true } => "Ctrl + scroll wheel".to_owned(),
        }
    }
}

impl Control {
    /// Every control, in the order the Preferences page lists them.
    pub const ALL: [Self; 8] = [
        Self::Undo,
        Self::Redo,
        Self::RedoAlternative,
        Self::Save,
        Self::PanNodes,
        Self::ZoomNodes,
        Self::PanImage,
        Self::ZoomImage,
    ];

    const fn place(self) -> Place {
        match self {
            Self::Undo | Self::Redo | Self::RedoAlternative | Self::Save => Place::Window,
            Self::PanNodes | Self::ZoomNodes => Place::NodeEditor,
            Self::PanImage | Self::ZoomImage => Place::Image,
        }
    }

    /// Whether the control is a drag with a mouse button.
    const fn is_drag(self) -> bool {
        matches!(self, Self::PanNodes | Self::PanImage)
    }

    /// What the control does, for the Preferences page.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::RedoAlternative => "Redo (second shortcut)",
            Self::Save => "Save the project",
            Self::PanNodes => "Move the view of the node editor",
            Self::ZoomNodes => "Zoom the node editor",
            Self::PanImage => "Move the picture in the image pane",
            Self::ZoomImage => "Zoom the picture in the image pane",
        }
    }

    /// What the control is set to until the user changes it.
    #[must_use]
    pub fn default_binding(self) -> Binding {
        match self {
            Self::Undo => Binding::Key(Chord::new(true, false, egui::Key::Z)),
            Self::Redo => Binding::Key(Chord::new(true, true, egui::Key::Z)),
            Self::RedoAlternative => Binding::Key(Chord::new(true, false, egui::Key::Y)),
            Self::Save => Binding::Key(Chord::new(true, false, egui::Key::S)),
            Self::PanNodes => Binding::Drag(Button::Middle),
            Self::PanImage => Binding::Drag(Button::Primary),
            Self::ZoomNodes | Self::ZoomImage => Binding::Wheel { ctrl: false },
        }
    }

    /// Whether the control is a key press (as opposed to a drag or the wheel).
    #[must_use]
    pub const fn is_key(self) -> bool {
        matches!(
            self,
            Self::Undo | Self::Redo | Self::RedoAlternative | Self::Save
        )
    }
}

/// The settings of every control that differs from its default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Controls {
    set: BTreeMap<Control, Binding>,
}

impl Controls {
    /// What a control is set to now.
    #[must_use]
    pub fn binding(&self, control: Control) -> Binding {
        self.set
            .get(&control)
            .cloned()
            .unwrap_or_else(|| control.default_binding())
    }

    /// Sets a control. A binding of the wrong kind for the control is ignored, and so is one
    /// another control already has: the other control is named in the error.
    ///
    /// # Errors
    ///
    /// The binding is not of the control's kind, or another control uses it.
    pub fn set(&mut self, control: Control, binding: Binding) -> Result<(), String> {
        let fits = match &binding {
            Binding::Key(_) => control.is_key(),
            Binding::Drag(_) => control.is_drag(),
            Binding::Wheel { .. } => !control.is_key() && !control.is_drag(),
        };
        if !fits {
            return Err(format!("{} cannot be set to that", control.label()));
        }
        if let Some(other) = Control::ALL.into_iter().find(|other| {
            let near = other.place() == control.place()
                || other.place() == Place::Window
                || control.place() == Place::Window;
            *other != control && near && self.binding(*other) == binding
        }) {
            return Err(format!("{} already uses it", other.label()));
        }
        if binding == control.default_binding() {
            self.set.remove(&control);
        } else {
            self.set.insert(control, binding);
        }
        Ok(())
    }

    /// Puts one control back to its default.
    pub fn reset(&mut self, control: Control) {
        self.set.remove(&control);
    }

    /// Puts every control back to its default.
    pub fn reset_all(&mut self) {
        self.set.clear();
    }

    /// The keys that do something, longest chord first, so Ctrl+Shift+Z is read before Ctrl+Z.
    #[must_use]
    pub fn shortcuts(&self) -> Vec<(Control, egui::KeyboardShortcut)> {
        let mut found: Vec<(usize, Control, egui::KeyboardShortcut)> = Control::ALL
            .into_iter()
            .filter_map(|control| match self.binding(control) {
                Binding::Key(chord) => Some((chord.weight(), control, chord.shortcut()?)),
                _ => None,
            })
            .collect();
        found.sort_by_key(|(weight, ..)| std::cmp::Reverse(*weight));
        found
            .into_iter()
            .map(|(_, control, shortcut)| (control, shortcut))
            .collect()
    }

    /// The mouse button that moves the node editor's view.
    #[must_use]
    pub fn pan_button(&self) -> Button {
        match self.binding(Control::PanNodes) {
            Binding::Drag(button) => button,
            _ => Button::Middle,
        }
    }

    /// Whether the wheel alone zooms the node editor (otherwise Ctrl and the wheel do).
    #[must_use]
    pub fn wheel_zooms(&self) -> bool {
        !matches!(
            self.binding(Control::ZoomNodes),
            Binding::Wheel { ctrl: true }
        )
    }

    /// The mouse button that moves the picture of the image pane.
    #[must_use]
    pub fn image_pan_button(&self) -> Button {
        match self.binding(Control::PanImage) {
            Binding::Drag(button) => button,
            _ => Button::Middle,
        }
    }

    /// Whether the wheel needs Ctrl to zoom the picture of the image pane.
    #[must_use]
    pub fn image_zoom_needs_ctrl(&self) -> bool {
        matches!(
            self.binding(Control::ZoomImage),
            Binding::Wheel { ctrl: true }
        )
    }

    /// The pan buttons as the bits `egui-snarl`'s style takes.
    #[must_use]
    pub fn pan_bits(&self) -> u8 {
        self.pan_button().pan_flag().bits()
    }

    /// The controls saved in `file`; the defaults when there is no file or it cannot be read.
    #[must_use]
    pub fn load(file: &std::path::Path) -> Self {
        crate::settings_file::load(file)
    }

    /// Saves the controls to `file`, making its folder.
    ///
    /// # Errors
    ///
    /// The file cannot be written.
    pub fn save(&self, file: &std::path::Path) -> std::io::Result<()> {
        crate::settings_file::save(file, self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_the_old_shortcuts_and_the_wheel_and_middle_button() {
        let controls = Controls::default();
        assert_eq!(controls.pan_button(), Button::Middle);
        assert!(controls.wheel_zooms());
        let shortcuts = controls.shortcuts();
        assert_eq!(shortcuts.len(), 4);
        // The longest chord comes first.
        assert_eq!(shortcuts[0].0, Control::Redo);
        assert_eq!(
            Binding::Key(Chord::new(true, true, egui::Key::Z)).label(),
            "Ctrl+Shift+Z"
        );
    }

    #[test]
    fn a_change_is_kept_a_default_is_not_stored_and_a_clash_is_refused() -> Result<(), String> {
        let mut controls = Controls::default();
        controls.set(Control::PanNodes, Binding::Drag(Button::Secondary))?;
        assert_eq!(controls.pan_button(), Button::Secondary);
        controls.set(Control::ZoomNodes, Binding::Wheel { ctrl: true })?;
        assert!(!controls.wheel_zooms());
        let clash = controls.set(
            Control::Save,
            Binding::Key(Chord::new(true, false, egui::Key::Z)),
        );
        assert_eq!(clash, Err("Undo already uses it".to_owned()));
        // The wrong kind of binding for a control is refused.
        assert!(
            controls
                .set(Control::Undo, Binding::Drag(Button::Middle))
                .is_err()
        );
        controls.set(Control::PanNodes, Binding::Drag(Button::Middle))?;
        assert_eq!(controls.pan_button(), Button::Middle);
        controls.reset_all();
        assert_eq!(controls, Controls::default());
        Ok(())
    }

    #[test]
    fn controls_of_different_places_may_share_a_binding_but_not_with_a_key() -> Result<(), String> {
        let mut controls = Controls::default();
        // The node editor pans with the middle button by default, the image pane with the left.
        assert_eq!(controls.image_pan_button(), Button::Primary);
        assert_eq!(controls.pan_button(), Button::Middle);
        controls.set(Control::PanImage, Binding::Drag(Button::Secondary))?;
        controls.set(Control::PanNodes, Binding::Drag(Button::Secondary))?;
        // Two controls of one place may not.
        controls.set(Control::PanImage, Binding::Drag(Button::Primary))?;
        assert_eq!(controls.image_pan_button(), Button::Primary);
        assert!(!controls.image_zoom_needs_ctrl());
        controls.set(Control::ZoomImage, Binding::Wheel { ctrl: true })?;
        assert!(controls.image_zoom_needs_ctrl());
        assert!(controls.wheel_zooms());
        Ok(())
    }

    #[test]
    fn controls_are_saved_and_read_back() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("studio-controls-{}", std::process::id()));
        let file = dir.join("settings").join("controls.json");
        let mut controls = Controls::default();
        controls.set(
            Control::Save,
            Binding::Key(Chord::new(true, true, egui::Key::S)),
        )?;
        controls.save(&file)?;
        assert_eq!(Controls::load(&file), controls);
        // A missing or damaged file gives the defaults.
        std::fs::write(&file, "{ not json")?;
        assert_eq!(Controls::load(&file), Controls::default());
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}

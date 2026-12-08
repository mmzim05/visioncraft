//! Colors. The default is a blue dark theme and a blue light theme; custom themes in the
//! Omarchy `colors.toml` format come later.

use eframe::egui::{self, Color32};

/// Dark or light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Light text on a dark window.
    Dark,
    /// Dark text on a light window.
    Light,
}

/// The few colors everything else is derived from.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    /// Dark or light.
    pub mode: Mode,
    /// The color of selections, links and the active tab.
    pub accent: Color32,
    /// The background behind the panes.
    pub background: Color32,
    /// The background of a pane.
    pub panel: Color32,
    /// Text.
    pub foreground: Color32,
    /// Quieter text, such as labels.
    pub muted: Color32,
}

impl Palette {
    /// The blue VisionCraft theme.
    #[must_use]
    pub const fn visioncraft(mode: Mode) -> Self {
        match mode {
            Mode::Dark => Self {
                mode,
                accent: Color32::from_rgb(0x6e, 0xa8, 0xfe),
                background: Color32::from_rgb(0x14, 0x17, 0x1c),
                panel: Color32::from_rgb(0x1d, 0x23, 0x30),
                foreground: Color32::from_rgb(0xe6, 0xe9, 0xee),
                muted: Color32::from_rgb(0x9f, 0xb3, 0xd1),
            },
            Mode::Light => Self {
                mode,
                accent: Color32::from_rgb(0x1f, 0x6f, 0xeb),
                background: Color32::from_rgb(0xe9, 0xed, 0xf3),
                panel: Color32::from_rgb(0xff, 0xff, 0xff),
                foreground: Color32::from_rgb(0x1b, 0x20, 0x2b),
                muted: Color32::from_rgb(0x55, 0x63, 0x7a),
            },
        }
    }

    /// Sets the egui style from the palette.
    pub fn apply(&self, ctx: &egui::Context) {
        let mut visuals = match self.mode {
            Mode::Dark => egui::Visuals::dark(),
            Mode::Light => egui::Visuals::light(),
        };
        visuals.panel_fill = self.background;
        visuals.window_fill = self.panel;
        visuals.extreme_bg_color = self.background;
        visuals.override_text_color = Some(self.foreground);
        visuals.selection.bg_fill = self.accent.gamma_multiply(0.45);
        visuals.selection.stroke = egui::Stroke::new(1.0, self.accent);
        visuals.hyperlink_color = self.accent;
        visuals.widgets.active.bg_fill = self.accent.gamma_multiply(0.6);
        visuals.widgets.hovered.bg_fill = self.accent.gamma_multiply(0.3);
        ctx.set_visuals(visuals);
    }
}

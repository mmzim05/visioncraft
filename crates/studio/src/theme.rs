//! Colors. The default is a blue dark theme and a blue light theme; a theme in the Omarchy
//! `colors.toml` format can be followed too.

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

/// Reads `#rrggbb`.
fn hex(text: &str) -> Option<Color32> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 {
        return None;
    }
    let channel = |at: usize| u8::from_str_radix(digits.get(at..at + 2)?, 16).ok();
    Some(Color32::from_rgb(channel(0)?, channel(2)?, channel(4)?))
}

impl Palette {
    /// A palette from an Omarchy theme's `colors.toml`. The theme's `background` is the color of
    /// a pane, the darker (or, in a light theme, lighter) shade of it is what lies behind the
    /// panes, and `dark_foreground` is the quiet text.
    ///
    /// # Errors
    ///
    /// The text is not TOML, or a color the studio needs is missing or not `#rrggbb`.
    pub fn from_omarchy(text: &str) -> Result<Self, String> {
        let table: toml::Table = text
            .parse()
            .map_err(|error: toml::de::Error| error.to_string())?;
        let color = |key: &str| {
            table
                .get(key)
                .and_then(toml::Value::as_str)
                .and_then(hex)
                .ok_or_else(|| format!("the theme has no color '{key}' as #rrggbb"))
        };
        let mode = match table.get("mode").and_then(toml::Value::as_str) {
            Some("light") => Mode::Light,
            _ => Mode::Dark,
        };
        let behind = if mode == Mode::Light {
            "darker_background"
        } else {
            "dark_background"
        };
        Ok(Self {
            mode,
            accent: color("accent")?,
            background: color(behind)?,
            panel: color("background")?,
            foreground: color("foreground")?,
            muted: color("dark_foreground")?,
        })
    }
}

/// The folders where Omarchy keeps its themes, each a folder with a `colors.toml`: the ones the
/// system ships and the user's own. They are read only when the user picks a theme to import.
#[must_use]
pub fn omarchy_theme_dirs() -> Vec<std::path::PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config"))
        })
        .unwrap_or_default();
    vec![
        std::path::PathBuf::from("/usr/share/omarchy/themes"),
        config.join("omarchy/themes"),
    ]
}

/// The colors in use, and where the studio keeps its themes.
pub(crate) struct Appearance {
    pub(crate) palette: Palette,
    /// The file that remembers which theme the user chose.
    pub(crate) theme_file: Option<std::path::PathBuf>,
}

impl Appearance {
    /// These colors, with no file that remembers the choice.
    pub(crate) const fn new(palette: Palette) -> Self {
        Self {
            palette,
            theme_file: None,
        }
    }
}

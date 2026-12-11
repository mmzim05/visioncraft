//! How the node editor looks and behaves, as the user set it on the Preferences page.

use serde::{Deserialize, Serialize};

/// What the node editor's background shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Background {
    /// Nothing.
    None,
    /// Lines.
    #[default]
    Grid,
    /// A dot at every crossing.
    Points,
}

impl Background {
    /// Every background, in the order the Preferences page lists them.
    pub const ALL: [Self; 3] = [Self::None, Self::Grid, Self::Points];

    /// The background's name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "Plain",
            Self::Grid => "Grid",
            Self::Points => "Points",
        }
    }
}

/// When the program runs again after the user changed a tool's parameters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LiveEdit {
    /// Once, when the edit ends: the edited tool and the tools after it run.
    #[default]
    WhenDone,
    /// The edited tool runs over and over while the user drags or types, and the tools after it
    /// run when the edit ends.
    WhileEditing,
}

impl LiveEdit {
    /// Every choice, in the order the Preferences page lists them.
    pub const ALL: [Self; 2] = [Self::WhenDone, Self::WhileEditing];

    /// The choice's name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::WhenDone => "When the edit ends",
            Self::WhileEditing => "While editing, and the tools after it when the edit ends",
        }
    }
}

/// The node editor's background, whether nodes snap to it, and whether they show pictures.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorPrefs {
    /// What the background shows.
    pub background: Background,
    /// Whether nodes snap to the crossings of the grid when they are moved.
    pub snap: bool,
    /// The distance between two lines or points, in points.
    pub spacing: f32,
    /// Whether each node shows a small picture of its output under it.
    pub previews: bool,
    /// When the program runs again after a change.
    pub live_edit: LiveEdit,
}

impl Default for EditorPrefs {
    fn default() -> Self {
        Self {
            background: Background::default(),
            snap: false,
            spacing: 25.0,
            previews: true,
            live_edit: LiveEdit::default(),
        }
    }
}

impl EditorPrefs {
    /// The smallest and largest spacing the Preferences page offers.
    pub const SPACING: std::ops::RangeInclusive<f32> = 10.0..=100.0;

    /// The spacing, kept inside [`Self::SPACING`], for a file that was edited by hand.
    #[must_use]
    pub fn spacing(&self) -> f32 {
        self.spacing
            .clamp(*Self::SPACING.start(), *Self::SPACING.end())
    }

    /// `position` moved to the nearest crossing of the grid.
    #[must_use]
    pub fn snapped(&self, position: eframe::egui::Pos2) -> eframe::egui::Pos2 {
        let step = self.spacing();
        eframe::egui::pos2(
            (position.x / step).round() * step,
            (position.y / step).round() * step,
        )
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::pos2;

    use super::*;

    #[test]
    fn a_position_snaps_to_the_nearest_crossing() {
        let prefs = EditorPrefs {
            spacing: 20.0,
            ..EditorPrefs::default()
        };
        assert_eq!(prefs.snapped(pos2(29.0, 31.0)), pos2(20.0, 40.0));
        assert_eq!(prefs.snapped(pos2(-9.0, -11.0)), pos2(-0.0, -20.0));
    }

    #[test]
    fn a_spacing_outside_the_range_is_pulled_in() {
        let prefs = EditorPrefs {
            spacing: 0.0,
            ..EditorPrefs::default()
        };
        assert!((prefs.spacing() - 10.0).abs() < f32::EPSILON);
    }
}

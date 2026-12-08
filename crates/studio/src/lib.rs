//! The VisionCraft studio: a Blender-style window of panes.
//!
//! [`Studio`] holds everything the window shows. Its [`Studio::show`] draws one frame into an
//! `egui::Ui`, so the same code runs in the real window and in the headless tests that
//! render it to a picture.

mod graph_editor;
mod panes;
mod project;
mod properties;
mod theme;

pub use graph_editor::{GraphEditor, type_color};
pub use panes::Pane;
pub use project::{EditError, Project};
pub use theme::{Mode, Palette};

use eframe::egui;
use egui_tiles::{Tiles, Tree};

/// The studio window's state.
pub struct Studio {
    tree: Tree<Pane>,
    palette: Palette,
    behavior: panes::Behavior,
}

impl Studio {
    /// A studio with the default workspace and theme.
    #[must_use]
    pub fn new() -> Self {
        Self {
            tree: default_workspace(),
            palette: Palette::visioncraft(Mode::Dark),
            behavior: panes::Behavior::new(),
        }
    }

    /// The colors in use.
    #[must_use]
    pub const fn palette(&self) -> &Palette {
        &self.palette
    }

    /// Switches between the blue dark and the blue light theme.
    pub fn set_mode(&mut self, mode: Mode) {
        self.palette = Palette::visioncraft(mode);
    }

    /// Draws one frame into `ui`: the menu bar, and the panes below it.
    pub fn show(&mut self, ui: &mut egui::Ui) {
        self.palette.apply(&ui.ctx().clone());
        self.behavior.set_palette(&self.palette);
        egui::Panel::top("menu").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    let _ = ui.button("New project");
                    let _ = ui.button("Open project...");
                    ui.separator();
                    let _ = ui.button("Quit");
                });
                ui.menu_button("View", |ui| {
                    if ui.button("Dark theme").clicked() {
                        self.set_mode(Mode::Dark);
                    }
                    if ui.button("Light theme").clicked() {
                        self.set_mode(Mode::Light);
                    }
                    ui.separator();
                    if ui.button("Reset layout").clicked() {
                        self.tree = default_workspace();
                    }
                });
                ui.menu_button("Help", |ui| {
                    let _ = ui.button("About VisionCraft");
                });
            });
        });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(2.0))
            .show(ui, |ui| {
                self.tree.ui(&mut self.behavior, ui);
            });
    }
}

impl Default for Studio {
    fn default() -> Self {
        Self::new()
    }
}

impl eframe::App for Studio {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

/// The layout a new user starts with: tools and project on the left, the image and node editor
/// in the middle over the log, properties on the right.
#[must_use]
pub fn default_workspace() -> Tree<Pane> {
    let mut tiles = Tiles::default();
    let tools = tiles.insert_pane(Pane::Tools);
    let project = tiles.insert_pane(Pane::Project);
    let left = tiles.insert_tab_tile(vec![tools, project]);
    let viewer = tiles.insert_pane(Pane::Viewer);
    let nodes = tiles.insert_pane(Pane::NodeEditor);
    let middle_top = tiles.insert_horizontal_tile(vec![viewer, nodes]);
    let log = tiles.insert_pane(Pane::Log);
    let tags = tiles.insert_pane(Pane::Tags);
    let bottom = tiles.insert_tab_tile(vec![log, tags]);
    let middle = tiles.insert_vertical_tile(vec![middle_top, bottom]);
    let properties = tiles.insert_pane(Pane::Properties);
    let root = tiles.insert_horizontal_tile(vec![left, middle, properties]);
    // Widths: a narrow tool list, a wide middle, a medium properties pane.
    for (container, shares) in [
        (root, vec![(left, 1.3), (middle, 4.5), (properties, 1.8)]),
        (middle_top, vec![(viewer, 1.0), (nodes, 2.0)]),
        (middle, vec![(middle_top, 3.0), (bottom, 1.0)]),
    ] {
        if let Some(egui_tiles::Tile::Container(egui_tiles::Container::Linear(linear))) =
            tiles.get_mut(container)
        {
            for (tile, share) in shares {
                linear.shares.set_share(tile, share);
            }
        }
    }
    Tree::new(egui::Id::unique("studio"), root, tiles)
}

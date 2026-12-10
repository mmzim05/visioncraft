//! The VisionCraft studio: a Blender-style window of panes.
//!
//! [`Studio`] holds everything the window shows. Its [`Studio::show`] draws one frame into an
//! `egui::Ui`, so the same code runs in the real window and in the headless tests that
//! render it to a picture.

mod accounts_pane;
mod chrome;
mod data_types;
mod deploy;
mod devices_pane;
mod dialogs;
mod feedback;
mod graph_editor;
mod local_run;
mod panes;
mod picker;
mod project_ops;
mod properties;
mod runs;
mod runtimes;
mod session;
mod sheet;
mod tags;
mod theme;
mod theming;
mod timings;
mod update;
mod viewer;
mod workspace;

pub use feedback::{ISSUES_URL, install_crash_hook};
pub use graph_editor::{GraphEditor, type_color};
pub use panes::Pane;
pub use runtime::GpuChoice;
pub use runtimes::{KnownRuntime, Runtimes};
pub use studio_core::{EditError, FileError, Project, type_name_in};
pub use tags::value_text;
pub use theme::{Mode, Palette, omarchy_colors_path};
pub use timings::Timings;
pub use update::{Fetch, curl_latest};
pub use workspace::Workspaces;

/// Every built-in tool: what a new project can use.
#[must_use]
pub fn builtin_tools() -> tool_api::Registry {
    let mut tools = tool_api::Registry::new();
    // The tools are known to register (a test in `visiontools` checks it): a failure here is a
    // bug in the build, and the tool list is then short, which the first test that needs a tool shows.
    let _ = visiontools::register_all(&mut tools);
    tools
}

use std::sync::Arc;
use std::sync::mpsc::TryRecvError;

use chrome::{Dialog, DialogKind};
use eframe::egui;
use egui_tiles::{Tiles, Tree};
use session::PendingRun;

/// The studio window's state, in groups: what each group holds and does lives in its own module.
pub struct Studio {
    tree: Tree<Pane>,
    behavior: panes::Behavior,
    /// The local runtime, the runs made on it and where they put their files.
    run: session::Session,
    /// Colors, and the theme file being followed.
    look: theme::Appearance,
    /// Windows the studio opens over the panes, and the signs that it is closing.
    chrome: chrome::Chrome,
    /// The check for a newer version.
    updater: Option<update::Updater>,
    workspaces: Option<Workspaces>,
    history: studio_core::history::History,
    status: String,
}

impl Studio {
    /// A studio with the default workspace and theme.
    #[must_use]
    pub fn new() -> Self {
        let behavior = panes::Behavior::new();
        let history = studio_core::history::History::new(&behavior.project.job);
        Self {
            tree: default_workspace(),
            behavior,
            run: session::Session::new(default_data_dir()),
            look: theme::Appearance::new(Palette::visioncraft(Mode::Dark)),
            chrome: chrome::Chrome::default(),
            updater: None,
            workspaces: None,
            history,
            status: String::new(),
        }
    }

    /// The folder the local camera reads its pictures from.
    #[must_use]
    pub fn with_camera_folder(mut self, folder: std::path::PathBuf) -> Self {
        self.behavior.camera_folder = folder.display().to_string();
        self
    }

    /// Where the local runtime keeps its files.
    #[must_use]
    pub fn with_data_dir(mut self, folder: std::path::PathBuf) -> Self {
        self.run.data_dir = folder;
        self
    }

    /// Which GPU runs use.
    #[must_use]
    pub const fn with_gpu(mut self, gpu: GpuChoice) -> Self {
        self.run.gpu = gpu;
        self
    }

    /// What the runs reported.
    #[must_use]
    pub fn log(&self) -> &[String] {
        &self.behavior.log
    }

    /// Whether the image pane has a picture.
    #[must_use]
    pub const fn has_image(&self) -> bool {
        self.behavior.viewer.has_image()
    }

    /// Where the known runtimes are saved and loaded from.
    #[must_use]
    pub fn with_runtimes_file(mut self, file: std::path::PathBuf) -> Self {
        self.behavior.runtimes = Runtimes::load(file);
        self
    }

    /// Where named workspaces (layouts) are saved. The layout of the last session is loaded now,
    /// and saved again by [`Studio::save_last_workspace`].
    #[must_use]
    pub fn with_workspaces_dir(mut self, dir: std::path::PathBuf) -> Self {
        let workspaces = Workspaces::new(dir);
        if let Some(tree) = workspaces.load(workspace::LAST) {
            self.tree = tree;
        }
        self.workspaces = Some(workspaces);
        self
    }

    /// Saves the current layout as the one the next session starts with.
    ///
    /// # Errors
    ///
    /// The layout cannot be written.
    pub fn save_last_workspace(&self) -> std::io::Result<()> {
        match &self.workspaces {
            Some(workspaces) => workspaces.save(workspace::LAST, &self.tree),
            None => Ok(()),
        }
    }

    /// Replaces the layout of the panes.
    pub fn set_layout(&mut self, tree: Tree<Pane>) {
        self.tree = tree;
    }

    /// The layout as data, to compare layouts (the order of the tiles in the text varies, the
    /// data does not).
    #[must_use]
    pub fn layout(&self) -> serde_json::Value {
        serde_json::to_value(&self.tree).unwrap_or_default()
    }

    /// The runtimes pane's state.
    #[must_use]
    pub const fn runtimes(&self) -> &Runtimes {
        &self.behavior.runtimes
    }

    /// Shows what a scan on a runtime left: the image with its overlay in the image pane, the tag
    /// values in the tag table and how each node did.
    fn show_remote_frame(&mut self, ctx: &egui::Context, frame: runtimes::RemoteFrame) {
        self.behavior
            .viewer
            .set_rgb(ctx, frame.size, &frame.rgb, frame.overlay, frame.scan);
        for entry in frame.tags {
            if let Ok(id) = entry.id.parse() {
                self.behavior.tag_values.insert(id, entry.value);
            }
        }
        self.behavior.timings.record_remote(&frame.scan_answer);
    }

    /// Ctrl+Z, Ctrl+Shift+Z and Ctrl+Y, Ctrl+S. Not while a text field has the keyboard, where
    /// Ctrl+Z belongs to the field.
    fn shortcuts(&mut self, ui: &egui::Ui) {
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let (undo, redo, save) = ui.input_mut(|input| {
            let ctrl = egui::Modifiers::COMMAND;
            let shifted = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
            // The shifted combination is taken first so it is not read as a plain Ctrl+Z.
            let redo =
                input.consume_key(shifted, egui::Key::Z) | input.consume_key(ctrl, egui::Key::Y);
            let undo = input.consume_key(ctrl, egui::Key::Z);
            (undo, redo, input.consume_key(ctrl, egui::Key::S))
        });
        if undo {
            self.undo();
        }
        if redo {
            self.redo();
        }
        if save {
            if self.behavior.folder.is_some() {
                let saved = self.save_project();
                self.report(saved);
            } else {
                self.chrome.dialog = Some(self.dialog_for(DialogKind::SaveAs));
            }
        }
    }

    /// Draws one frame into `ui`: the menu bar, and the panes below it.
    pub fn show(&mut self, ui: &mut egui::Ui) {
        self.refresh_theme();
        if self.look.follow_theme.is_some() {
            // Look at the file again in a second even when nothing else moves.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        }
        self.look.palette.apply(&ui.ctx().clone());
        self.behavior.set_palette(&self.look.palette);
        egui::Panel::top("menu").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if ui.button("New project").clicked() {
                        self.new_project();
                        ui.close();
                    }
                    if ui.button("Open project...").clicked() {
                        self.chrome.dialog = Some(self.dialog_for(DialogKind::Open));
                        ui.close();
                    }
                    if ui.button("Save").clicked() {
                        match self.behavior.folder {
                            Some(_) => {
                                let saved = self.save_project();
                                self.report(saved);
                            }
                            None => self.chrome.dialog = Some(self.dialog_for(DialogKind::SaveAs)),
                        }
                        ui.close();
                    }
                    if ui.button("Save as...").clicked() {
                        self.chrome.dialog = Some(self.dialog_for(DialogKind::SaveAs));
                        ui.close();
                    }
                    ui.separator();
                    let blocks: Vec<_> = self
                        .behavior
                        .project
                        .job
                        .blocks
                        .values()
                        .map(|block| (block.id, block.name.clone()))
                        .collect();
                    if !blocks.is_empty() {
                        ui.menu_button("Export function block", |ui| {
                            for (id, name) in blocks {
                                if ui.button(name).clicked() {
                                    self.chrome.dialog =
                                        Some(self.dialog_for(DialogKind::ExportBlock(id)));
                                    ui.close();
                                }
                            }
                        });
                    }
                    if ui.button("Import function block...").clicked() {
                        self.chrome.dialog = Some(self.dialog_for(DialogKind::ImportBlock));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Quit").clicked() {
                        self.chrome.quit = true;
                        ui.close();
                    }
                });
                ui.menu_button("Edit", |ui| {
                    if ui
                        .add_enabled(self.history.can_undo(), egui::Button::new("Undo"))
                        .clicked()
                    {
                        self.undo();
                        ui.close();
                    }
                    if ui
                        .add_enabled(self.history.can_redo(), egui::Button::new("Redo"))
                        .clicked()
                    {
                        self.redo();
                        ui.close();
                    }
                });
                ui.menu_button("View", |ui| {
                    if ui.button("Dark theme").clicked() {
                        self.stop_following_theme();
                        self.set_mode(Mode::Dark);
                        self.remember_theme("dark");
                    }
                    if ui.button("Light theme").clicked() {
                        self.stop_following_theme();
                        self.set_mode(Mode::Light);
                        self.remember_theme("light");
                    }
                    if ui.button("Follow the Omarchy theme").clicked() {
                        self.look.follow_theme = Some((omarchy_colors_path(), None));
                        self.refresh_theme();
                        self.remember_theme("omarchy");
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Reset layout").clicked() {
                        self.tree = default_workspace();
                    }
                    if ui.button("Save layout as workspace...").clicked() {
                        self.chrome.dialog = Some(Dialog {
                            kind: DialogKind::SaveWorkspace,
                            path: String::new(),
                        });
                        ui.close();
                    }
                    let names = self
                        .workspaces
                        .as_ref()
                        .map(Workspaces::names)
                        .unwrap_or_default();
                    if !names.is_empty() {
                        ui.menu_button("Workspaces", |ui| {
                            for name in &names {
                                if ui.button(name).clicked() {
                                    if let Some(tree) =
                                        self.workspaces.as_ref().and_then(|w| w.load(name))
                                    {
                                        self.tree = tree;
                                    }
                                    ui.close();
                                }
                            }
                        });
                        ui.menu_button("Delete workspace", |ui| {
                            for name in &names {
                                if ui.button(name).clicked() {
                                    let deleted = self
                                        .workspaces
                                        .as_ref()
                                        .map(|workspaces| workspaces.delete(name));
                                    if let Some(Err(error)) = deleted {
                                        self.behavior.log.push(format!(
                                            "Cannot delete workspace {name}: {error}"
                                        ));
                                    }
                                    ui.close();
                                }
                            }
                        });
                    }
                });
                ui.menu_button("Help", |ui| {
                    if ui.button("Report a problem...").clicked() {
                        self.write_problem_report();
                        ui.close();
                    }
                    if ui.button("Check for updates...").clicked() {
                        if let Some(updater) = &mut self.updater {
                            updater.check_now(ui.ctx());
                        }
                        ui.close();
                    }
                    if ui.button("About VisionCraft").clicked() {
                        self.chrome.about_open = true;
                        ui.close();
                    }
                });
            });
        });
        let mut run = false;
        let mut step = false;
        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                run = ui
                    .add_enabled(self.run.pending.is_none(), egui::Button::new("Run once"))
                    .clicked();
                step = ui
                    .add_enabled(self.run.pending.is_none(), egui::Button::new("Step"))
                    .on_hover_text("Run once and stop before each node")
                    .clicked();
                ui.toggle_value(&mut self.run.continuous, "Run continuously");
                if self.run.pending.is_some() {
                    let paused = self.paused_at();
                    let name = paused.and_then(|id| self.behavior.project.node_name(id));
                    match &name {
                        Some(name) => ui.label(format!("Stopped before {name}")),
                        None => ui.label("Running..."),
                    };
                    if ui
                        .add_enabled(paused.is_some(), egui::Button::new("Continue"))
                        .clicked()
                    {
                        self.resume(false);
                    }
                    if ui
                        .add_enabled(paused.is_some(), egui::Button::new("Step on"))
                        .clicked()
                    {
                        self.resume(true);
                    }
                }
                if !self.status.is_empty() {
                    ui.weak(&self.status);
                }
                if let Some(updater) = &mut self.updater {
                    updater.badge(ui);
                }
            });
        });
        let ctx = ui.ctx().clone();
        self.poll_pending(&ctx);
        self.behavior.graph.paused = if self.run.pending.is_some() {
            self.paused_path()
        } else {
            None
        };
        if step {
            self.step_once(&ctx);
        } else if run {
            self.run_once(&ctx);
        } else if self.run.continuous {
            // About 30 scans a second at most.
            let wait = std::time::Duration::from_millis(33);
            let due = self.run.last_run.is_none_or(|last| last.elapsed() >= wait);
            if due {
                self.run(&ctx, true);
            }
            ctx.request_repaint_after(wait);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(2.0))
            .show(ui, |ui| {
                self.tree.ui(&mut self.behavior, ui);
            });
        self.show_dialog(ui);
        self.show_help_windows(&ui.ctx().clone());
        if let Some(updater) = &mut self.updater {
            updater.poll(ui.ctx());
            updater.show(&ui.ctx().clone());
        }
        // Sent once: a command every frame would keep the window repainting.
        if self.chrome.quit && !self.chrome.quit_sent {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            self.chrome.quit_sent = true;
        }
        self.shortcuts(ui);
        let pointer_down = ui.input(|input| input.pointer.any_down());
        self.history
            .observe(&self.behavior.project.job, pointer_down);
        let title = format!(
            "{}{} - VisionCraft studio",
            if self.unsaved() { "* " } else { "" },
            self.behavior.project.job.name
        );
        // Only when it changes: a viewport command makes the window repaint.
        if title != self.chrome.title {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.chrome.title = title;
        }
        if let Some(frame) = self.behavior.runtimes.take_frame() {
            self.show_remote_frame(ui.ctx(), frame);
        }
        let lines = self.behavior.runtimes.take_messages();
        self.behavior.log.extend(lines);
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

    fn on_exit(&mut self) {
        if let Err(error) = self.save_last_workspace() {
            eprintln!("visioncraft-studio: cannot save the layout: {error}");
        }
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
    let runtimes = tiles.insert_pane(Pane::Runtimes);
    let timings = tiles.insert_pane(Pane::Timings);
    let devices = tiles.insert_pane(Pane::Devices);
    let sheet = tiles.insert_pane(Pane::Sheet);
    let bottom = tiles.insert_tab_tile(vec![log, tags, timings, sheet, runtimes, devices]);
    let middle = tiles.insert_vertical_tile(vec![middle_top, bottom]);
    let properties = tiles.insert_pane(Pane::Properties);
    let root = tiles.insert_horizontal_tile(vec![left, middle, properties]);
    // Widths: a narrow tool list, a wide middle, a medium properties pane.
    for (container, shares) in [
        (root, vec![(left, 1.3), (middle, 4.5), (properties, 1.8)]),
        (middle_top, vec![(viewer, 1.0), (nodes, 2.0)]),
        (middle, vec![(middle_top, 2.2), (bottom, 1.0)]),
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

/// Where the studio keeps what is its own (sample pictures, problem and crash reports): a folder in
/// the user's data folder.
#[must_use]
pub fn default_studio_dir() -> std::path::PathBuf {
    default_data_dir()
        .parent()
        .map_or_else(std::env::temp_dir, std::path::Path::to_path_buf)
        .join("studio")
}

/// Where the local runtime keeps its files: the user's data folder.
fn default_data_dir() -> std::path::PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".local/share"))
        })
        .unwrap_or_else(std::env::temp_dir);
    base.join("visioncraft-studio").join("local-runtime")
}

/// Where the studio saves named workspaces: a folder next to the saved runtimes.
#[must_use]
pub fn default_workspaces_dir() -> std::path::PathBuf {
    default_runtimes_file().parent().map_or_else(
        || std::path::PathBuf::from("workspaces"),
        |dir| dir.join("workspaces"),
    )
}

/// Where the studio remembers the theme the user chose: next to the saved runtimes.
#[must_use]
pub fn default_theme_file() -> std::path::PathBuf {
    default_runtimes_file().parent().map_or_else(
        || std::path::PathBuf::from("theme"),
        |dir| dir.join("theme"),
    )
}

/// Where the studio saves the runtimes it knows: a file in the user's config folder. The real
/// window passes it to [`Studio::with_runtimes_file`]; tests leave it out and start empty.
#[must_use]
pub fn default_runtimes_file() -> std::path::PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config"))
        })
        .unwrap_or_else(std::env::temp_dir);
    base.join("visioncraft-studio").join("runtimes.json")
}

/// Where new projects are suggested: a folder in the user's home.
fn default_projects_dir() -> std::path::PathBuf {
    std::env::var_os("HOME")
        .map_or_else(std::env::temp_dir, std::path::PathBuf::from)
        .join("VisionCraft")
}

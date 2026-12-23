//! The VisionCraft studio: a Blender-style window of panes.
//!
//! [`Studio`] holds everything the window shows. Its [`Studio::show`] draws one frame into an
//! `egui::Ui`, so the same code runs in the real window and in the headless tests that
//! render it to a picture.

mod accounts_pane;
mod agent;
mod annotator;
mod builtin_themes;
mod chrome;
mod controls;
mod data_types;
mod deploy;
mod devices_pane;
mod dialogs;
mod editor_prefs;
mod feedback;
mod filmstrip;
mod gallery;
mod graph_editor;
mod help;
mod local_run;
mod menu;
mod panes;
mod picker;
mod preferences;
mod previews;
mod project_ops;
mod properties;
mod runs;
mod runtimes;
mod session;
mod settings_file;
mod sheet_editor;
mod tags;
mod theme;
mod theming;
mod timings;
mod training;
mod update;
mod viewer;
mod workspace;

pub use controls::{Binding, Button, Chord, Control, Controls};
pub use editor_prefs::{Background, EditorPrefs, LiveEdit};
pub use feedback::{ISSUES_URL, install_crash_hook};
pub use graph_editor::{EditorAction, GraphEditor, LastRun, type_color};
pub use panes::Pane;
pub use previews::NodePreviews;
pub use runtime::GpuChoice;
pub use runtimes::{KnownRuntime, Runtimes};
pub use sheet_editor::{SheetAction, SheetEditor};
pub use studio_core::{EditError, FileError, Project, ToolSocket, type_name_in};
pub use tags::value_text;
pub use theme::{Mode, Palette, omarchy_theme_dirs};
pub use timings::{Study, Timings, study};
pub use update::{Fetch, curl_latest};
pub use viewer::Detail as OverlayDetail;
pub use workspace::{Layout, Workspaces};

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
    /// The folder the controls and the node editor preferences are saved in.
    settings_dir: Option<std::path::PathBuf>,
    history: studio_core::history::History<Step>,
    status: String,
}

/// One step of the undo history: the program and the sheet that goes with it.
#[derive(Clone, PartialEq)]
pub(crate) struct Step {
    job: visioncore::Job,
    sheet: visioncore::Sheet,
}

impl Step {
    pub(crate) fn of(project: &Project) -> Self {
        Self {
            job: project.job.clone(),
            sheet: project.sheet.clone(),
        }
    }
}

impl Studio {
    /// A studio with the default workspace and theme.
    #[must_use]
    pub fn new() -> Self {
        let behavior = panes::Behavior::new();
        let history = studio_core::history::History::new(&Step::of(&behavior.project));
        Self {
            tree: default_workspace(),
            behavior,
            run: session::Session::new(default_data_dir()),
            look: theme::Appearance::new(Palette::visioncraft(Mode::Dark)),
            chrome: chrome::Chrome::default(),
            updater: None,
            workspaces: None,
            settings_dir: None,
            history,
            status: String::new(),
        }
    }

    /// Starts with the example program (grab, threshold, count blobs) in place of an empty
    /// project, to try the studio or to test it.
    #[must_use]
    pub fn with_example(self) -> Self {
        let (project, placed) = Project::example(builtin_tools());
        self.with_project(project, placed)
    }

    /// Starts with `project`, its nodes at the given places, in place of an empty project.
    #[must_use]
    pub fn with_project(
        mut self,
        project: Project,
        placed: Vec<(visioncore::NodeId, visioncore::NodePosition)>,
    ) -> Self {
        self.history = studio_core::history::History::new(&Step::of(&project));
        self.behavior
            .graph
            .rebuild(&project, &placed.into_iter().collect());
        self.behavior.project = project;
        self
    }

    /// The folder the local camera reads its pictures from.
    #[must_use]
    pub fn with_camera_folder(mut self, folder: std::path::PathBuf) -> Self {
        self.behavior
            .test_pictures
            .insert(local_run::CAMERA.to_owned(), folder.display().to_string());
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
        if let Some(layout) = workspaces.load(workspace::LAST) {
            self.set_layout(layout);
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
            Some(workspaces) => workspaces.save(workspace::LAST, &self.current_layout()),
            None => Ok(()),
        }
    }

    /// Replaces the layout of the panes. The overlay levels it names are set; other nodes keep
    /// theirs, since a named workspace is used with more than one project.
    pub fn set_layout(&mut self, layout: impl Into<Layout>) {
        let layout = layout.into();
        self.tree = layout.tree;
        self.behavior.maximized = layout.maximized;
        self.behavior.popped = layout.popped;
        self.behavior.node_detail.extend(layout.node_overlay);
    }

    /// The layout as it is now, to save it.
    pub(crate) fn current_layout(&self) -> Layout {
        Layout {
            tree: self.tree.clone(),
            maximized: self.behavior.maximized,
            popped: self.behavior.popped.clone(),
            node_overlay: self.behavior.node_detail.clone(),
        }
    }

    /// The layout as data, to compare layouts (the order of the tiles in the text varies, the
    /// data does not).
    #[must_use]
    pub fn layout(&self) -> serde_json::Value {
        serde_json::to_value(self.current_layout()).unwrap_or_default()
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

    /// The run buttons and the status line. Says whether Run once or Step was pressed.
    fn show_toolbar(&mut self, ui: &mut egui::Ui) -> (bool, bool) {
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
        (run, step)
    }

    /// Takes the result of a scan that ran on its own thread, and starts the scan that was asked
    /// for (or, while running continuously, the next one).
    fn drive_runs(&mut self, ctx: &egui::Context, run: bool, step: bool) {
        self.poll_pending(ctx);
        self.behavior.graph.paused = if self.run.pending.is_some() {
            self.paused_path()
        } else {
            None
        };
        if step {
            self.step_once(ctx);
        } else if run {
            self.run_once(ctx);
        } else if self.run.continuous {
            // About 30 scans a second at most.
            let wait = std::time::Duration::from_millis(33);
            let due = self.run.last_run.is_none_or(|last| last.elapsed() >= wait);
            if due {
                self.run(ctx, true);
            }
            ctx.request_repaint_after(wait);
        }
    }

    /// The window title: the project name, starred while there are unsaved changes.
    fn update_title(&mut self, ctx: &egui::Context) {
        let title = format!(
            "{}{} - VisionCraft studio",
            if self.unsaved() { "* " } else { "" },
            self.behavior.project.job.name
        );
        // Only when it changes: a viewport command makes the window repaint.
        if title != self.chrome.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.chrome.title = title;
        }
    }

    /// Draws one frame into `ui`: the menu bar, and the panes below it.
    pub fn show(&mut self, ui: &mut egui::Ui) {
        self.look.palette.apply(&ui.ctx().clone());
        self.behavior.set_palette(&self.look.palette);
        self.show_menu_bar(ui);
        let (run, step) = self.show_toolbar(ui);
        self.drive_runs(&ui.ctx().clone(), run, step);
        let editing =
            ui.input(|input| input.pointer.any_down()) || ui.ctx().egui_wants_keyboard_input();
        self.follow_edits(&ui.ctx().clone(), editing);
        self.sync_viewer(&ui.ctx().clone(), false);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(2.0))
            .show(ui, |ui| {
                if let Some(pane) = self.behavior.maximized {
                    if ui.button("Restore the layout").clicked() {
                        self.behavior.maximized = None;
                    }
                    self.behavior.show_alone(ui, pane, false);
                } else {
                    self.tree.ui(&mut self.behavior, ui);
                }
            });
        self.show_pane_windows(&ui.ctx().clone());
        // A new test picture on the film strip runs the program at once, so the result follows it.
        if self.behavior.pick_changed && self.run.pending.is_none() {
            self.behavior.pick_changed = false;
            self.run_once(&ui.ctx().clone());
        }
        self.show_dialog(ui);
        self.show_help_windows(&ui.ctx().clone());
        self.behavior.training.show_window(ui.ctx());
        if let Some(agent) = &mut self.chrome.agent {
            agent.show(ui.ctx());
        }
        self.show_preference_windows(&ui.ctx().clone());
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
        // A node added in the node editor gets its cell now, so it is one step with the node.
        self.behavior.project.sheet_place_missing();
        self.behavior.project.sync_formulas();
        self.history
            .observe(&Step::of(&self.behavior.project), pointer_down);
        self.update_title(ui.ctx());
        if let Some(frame) = self.behavior.runtimes.take_frame() {
            self.show_remote_frame(ui.ctx(), frame);
        }
        let lines = self.behavior.runtimes.take_messages();
        self.behavior.log.extend(lines);
    }
}

impl Studio {
    /// The panes the user popped out, each in a window of its own.
    fn show_pane_windows(&mut self, ctx: &egui::Context) {
        for pane in self.behavior.popped.clone() {
            let mut close = false;
            let behavior = &mut self.behavior;
            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of(("pane", pane.title())),
                egui::ViewportBuilder::default()
                    .with_title(pane.title())
                    .with_inner_size([520.0, 420.0]),
                |ctx, _class| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        behavior.show_alone(ui, pane, true);
                    });
                    close = ctx.input(|input| input.viewport().close_requested());
                },
            );
            if close {
                self.behavior.popped.retain(|other| *other != pane);
            }
        }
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
    let strip = tiles.insert_pane(Pane::FilmStrip);
    let picture = tiles.insert_vertical_tile(vec![viewer, strip]);
    let node_editor = tiles.insert_pane(Pane::NodeEditor);
    // The sheet is a workspace like the node editor: a tab beside it.
    let sheet = tiles.insert_pane(Pane::Sheet);
    let nodes = tiles.insert_tab_tile(vec![node_editor, sheet]);
    let middle_top = tiles.insert_horizontal_tile(vec![picture, nodes]);
    let log = tiles.insert_pane(Pane::Log);
    let tags = tiles.insert_pane(Pane::Tags);
    let runtimes = tiles.insert_pane(Pane::Runtimes);
    let timings = tiles.insert_pane(Pane::Timings);
    let devices = tiles.insert_pane(Pane::Devices);
    let dataset = tiles.insert_pane(Pane::Dataset);
    let bottom = tiles.insert_tab_tile(vec![log, tags, timings, runtimes, devices, dataset]);
    let middle = tiles.insert_vertical_tile(vec![middle_top, bottom]);
    let properties = tiles.insert_pane(Pane::Properties);
    let root = tiles.insert_horizontal_tile(vec![left, middle, properties]);
    // Widths: a narrow tool list, a wide middle, a medium properties pane.
    for (container, shares) in [
        (root, vec![(left, 1.3), (middle, 4.5), (properties, 1.8)]),
        (middle_top, vec![(picture, 1.0), (nodes, 2.0)]),
        (picture, vec![(viewer, 3.0), (strip, 1.0)]),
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

/// A folder of the user's, by the XDG variable that names it, or under the home folder when the
/// variable is not set.
pub(crate) fn xdg_dir(variable: &str, under_home: &str) -> Option<std::path::PathBuf> {
    std::env::var_os(variable)
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(under_home))
        })
}

/// Where the local runtime keeps its files: the user's data folder.
fn default_data_dir() -> std::path::PathBuf {
    xdg_dir("XDG_DATA_HOME", ".local/share")
        .unwrap_or_else(std::env::temp_dir)
        .join("visioncraft-studio")
        .join("local-runtime")
}

/// The folder of the studio's settings: the saved runtimes, the controls, the node editor
/// preferences, the remembered theme and its themes, and the named workspaces.
#[must_use]
pub fn default_settings_dir() -> std::path::PathBuf {
    xdg_dir("XDG_CONFIG_HOME", ".config")
        .unwrap_or_else(std::env::temp_dir)
        .join("visioncraft-studio")
}

/// Where the studio saves named workspaces.
#[must_use]
pub fn default_workspaces_dir() -> std::path::PathBuf {
    default_settings_dir().join("workspaces")
}

/// Where the studio remembers the theme the user chose.
#[must_use]
pub fn default_theme_file() -> std::path::PathBuf {
    default_settings_dir().join("theme")
}

/// Where the studio saves the runtimes it knows. The real window passes it to
/// [`Studio::with_runtimes_file`]; tests leave it out and start empty.
#[must_use]
pub fn default_runtimes_file() -> std::path::PathBuf {
    default_settings_dir().join("runtimes.json")
}

/// Where new projects are suggested: a folder in the user's home.
fn default_projects_dir() -> std::path::PathBuf {
    std::env::var_os("HOME")
        .map_or_else(std::env::temp_dir, std::path::PathBuf::from)
        .join("VisionCraft")
}

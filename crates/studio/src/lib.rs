//! The VisionCraft studio: a Blender-style window of panes.
//!
//! [`Studio`] holds everything the window shows. Its [`Studio::show`] draws one frame into an
//! `egui::Ui`, so the same code runs in the real window and in the headless tests that
//! render it to a picture.

mod accounts_pane;
mod data_types;
mod deploy;
mod devices_pane;
mod feedback;
mod graph_editor;
mod local_run;
mod panes;
mod picker;
mod properties;
mod runtimes;
mod sheet;
mod tags;
mod theme;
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
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui;
use egui_tiles::{Tiles, Tree};

/// The studio window's state.
pub struct Studio {
    tree: Tree<Pane>,
    palette: Palette,
    behavior: panes::Behavior,
    local: Option<Arc<local_run::LocalRun>>,
    /// A run that may stop at a breakpoint is made on its own thread so the window stays alive.
    pending: Option<PendingRun>,
    /// The camera folder the local runtime was started with.
    started_with: Option<std::path::PathBuf>,
    data_dir: std::path::PathBuf,
    gpu: GpuChoice,
    dialog: Option<Dialog>,
    /// The folder dialog of the Open and Save as window.
    dialog_picker: picker::FolderPicker,
    about_open: bool,
    /// The check for a newer version.
    updater: Option<update::Updater>,
    /// Set when the user chose Quit.
    quit: bool,
    /// Whether the window has been asked to close.
    quit_sent: bool,
    /// The problem report just written, while its window is open.
    report: Option<std::path::PathBuf>,
    workspaces: Option<Workspaces>,
    /// The Omarchy colors file being followed, and its modification time when last read.
    follow_theme: Option<(std::path::PathBuf, Option<std::time::SystemTime>)>,
    /// The file that remembers which theme the user chose.
    theme_file: Option<std::path::PathBuf>,
    history: studio_core::history::History,
    /// The window title last sent.
    title: String,
    continuous: bool,
    last_run: Option<std::time::Instant>,
    status: String,
}

/// A scan under way on its own thread.
struct PendingRun {
    done: Receiver<Result<local_run::RunResult, String>>,
    quiet: bool,
}

/// A question the window asks: which folder to open or save to.
struct Dialog {
    kind: DialogKind,
    path: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DialogKind {
    Open,
    SaveAs,
    SaveWorkspace,
    /// Write the function block to a file.
    ExportBlock(visioncore::BlockId),
    /// Read a function block from a file.
    ImportBlock,
}

impl Studio {
    /// A studio with the default workspace and theme.
    #[must_use]
    pub fn new() -> Self {
        let behavior = panes::Behavior::new();
        let history = studio_core::history::History::new(&behavior.project.job);
        Self {
            tree: default_workspace(),
            palette: Palette::visioncraft(Mode::Dark),
            behavior,
            local: None,
            pending: None,
            started_with: None,
            data_dir: default_data_dir(),
            gpu: GpuChoice::Fastest,
            dialog: None,
            dialog_picker: picker::FolderPicker::default(),
            about_open: false,
            updater: None,
            quit: false,
            quit_sent: false,
            report: None,
            workspaces: None,
            follow_theme: None,
            theme_file: None,
            history,
            title: String::new(),
            continuous: false,
            last_run: None,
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
        self.data_dir = folder;
        self
    }

    /// Which GPU runs use.
    #[must_use]
    pub const fn with_gpu(mut self, gpu: GpuChoice) -> Self {
        self.gpu = gpu;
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

    /// The folder the project is saved in, once it has one.
    #[must_use]
    pub fn project_folder(&self) -> Option<&std::path::Path> {
        self.behavior.folder.as_deref()
    }

    /// Starts a new example project that has no folder yet.
    pub fn new_project(&mut self) {
        let (project, placed) = Project::example(builtin_tools());
        self.behavior
            .graph
            .rebuild(&project, &placed.into_iter().collect());
        self.history.reset(&project.job, false);
        self.behavior.timings.clear();
        self.behavior.project = project;
        self.behavior.tag_values.clear();
        self.behavior.folder = None;
        self.behavior.log.push("New project.".to_owned());
    }

    /// Saves the project into its folder.
    ///
    /// # Errors
    ///
    /// The project has no folder yet, or a file could not be written.
    pub fn save_project(&mut self) -> Result<(), FileError> {
        let Some(folder) = self.behavior.folder.clone() else {
            return Err(FileError::Io(
                std::path::PathBuf::new(),
                std::io::Error::other("the project has no folder yet: use Save as"),
            ));
        };
        self.save_project_as(&folder)
    }

    /// Saves the project into `folder` and keeps working there.
    ///
    /// # Errors
    ///
    /// A file could not be written.
    pub fn save_project_as(&mut self, folder: &std::path::Path) -> Result<(), FileError> {
        self.behavior
            .project
            .save(folder, &self.behavior.graph.positions())?;
        self.behavior.folder = Some(folder.to_owned());
        self.history.mark_saved(&self.behavior.project.job);
        self.behavior
            .log
            .push(format!("Saved the project to {}.", folder.display()));
        Ok(())
    }

    /// Opens the project in `folder`.
    ///
    /// # Errors
    ///
    /// The program file is missing or not valid. The open project stays as it was.
    pub fn open_project(&mut self, folder: &std::path::Path) -> Result<(), FileError> {
        let (project, positions) = Project::open(folder, builtin_tools())?;
        self.behavior.graph.rebuild(&project, &positions);
        self.behavior.graph.selected = None;
        self.history.reset(&project.job, true);
        self.behavior.timings.clear();
        self.behavior.project = project;
        self.behavior.tag_values.clear();
        self.behavior.folder = Some(folder.to_owned());
        self.behavior
            .log
            .push(format!("Opened the project in {}.", folder.display()));
        Ok(())
    }

    /// Takes back the last edit.
    pub fn undo(&mut self) {
        if let Some(job) = self.history.undo(&self.behavior.project.job) {
            self.show_job(job);
        }
    }

    /// Does the last undone edit again.
    pub fn redo(&mut self) {
        if let Some(job) = self.history.redo(&self.behavior.project.job) {
            self.show_job(job);
        }
    }

    /// Whether the program differs from what was last saved.
    #[must_use]
    pub fn unsaved(&self) -> bool {
        self.history.unsaved(&self.behavior.project.job)
    }

    /// Puts a job from the history in place and redraws the node editor, keeping the positions.
    fn show_job(&mut self, job: visioncore::Job) {
        let positions = self.behavior.graph.positions();
        self.behavior.project.job = job;
        self.behavior
            .graph
            .rebuild(&self.behavior.project, &positions);
        if self
            .behavior
            .graph
            .selected
            .is_some_and(|id| !self.behavior.project.graph().nodes.contains_key(&id))
        {
            self.behavior.graph.selected = None;
        }
    }

    /// The program being edited.
    #[must_use]
    pub const fn project(&self) -> &Project {
        &self.behavior.project
    }

    /// The tag values the last run left, by tag.
    #[must_use]
    pub const fn tag_values(
        &self,
    ) -> &std::collections::BTreeMap<visioncore::TagId, tool_api::Value> {
        &self.behavior.tag_values
    }

    /// The zoom of the image pane, 1 being the picture fitted to the pane.
    #[must_use]
    pub const fn image_zoom(&self) -> f32 {
        self.behavior.viewer.zoom()
    }

    /// How each node did in the recent scans.
    #[must_use]
    pub const fn timings(&self) -> &Timings {
        &self.behavior.timings
    }

    /// The overlay items on show in the image pane.
    #[must_use]
    pub fn overlay(&self) -> &[tool_api::OverlayItem] {
        self.behavior.viewer.overlay()
    }

    /// Deploys the program to the local runtime and runs one scan, then shows the result.
    pub fn run_once(&mut self, ctx: &egui::Context) {
        self.run(ctx, false);
    }

    /// The result of the last run as one line, for the toolbar.
    #[must_use]
    pub fn status(&self) -> &str {
        &self.status
    }

    /// Whether the studio keeps running the program on its own.
    #[must_use]
    pub const fn continuous(&self) -> bool {
        self.continuous
    }

    /// Starts or stops running the program over and over.
    pub fn set_continuous(&mut self, on: bool) {
        self.continuous = on;
    }

    /// Runs the program once and steps through it: the scan stops before the first node.
    pub fn step_once(&mut self, ctx: &egui::Context) {
        self.run_with(ctx, false, true);
    }

    /// Whether a scan is under way on its own thread (it may be stopped at a breakpoint).
    #[must_use]
    pub const fn running(&self) -> bool {
        self.pending.is_some()
    }

    /// The node a running scan is stopped before.
    #[must_use]
    pub fn paused_at(&self) -> Option<visioncore::NodeId> {
        self.local.as_ref().and_then(|local| local.paused_at())
    }

    /// Puts a breakpoint before a node at any depth, or takes it away.
    pub fn set_breakpoint(&mut self, node: visioncore::NodeId, on: bool) {
        if on {
            self.behavior.graph.breakpoints.insert(node);
        } else {
            self.behavior.graph.breakpoints.remove(&node);
        }
    }

    /// The path to the node a running scan is stopped before: the folders and function block
    /// instances it is inside, then the node.
    #[must_use]
    pub fn paused_path(&self) -> Option<Vec<visioncore::NodeId>> {
        self.local.as_ref().and_then(|local| local.paused_path())
    }

    /// Lets a stopped scan go on; with `step` it stops again before the next node.
    pub fn resume(&mut self, step: bool) {
        if let Some(local) = &self.local {
            local.resume(step);
        }
    }

    /// One run. A continuous run does not write a log line for every scan, only for failures.
    fn run(&mut self, ctx: &egui::Context, quiet: bool) {
        self.run_with(ctx, quiet, false);
    }

    fn run_with(&mut self, ctx: &egui::Context, quiet: bool, step: bool) {
        if self.pending.is_some() {
            return;
        }
        self.last_run = Some(std::time::Instant::now());
        let wanted = self.behavior.camera_path();
        // A new camera folder needs a new local runtime: the camera is opened when it starts.
        if self.local.is_some() && self.started_with != wanted {
            self.local = None;
        }
        if self.local.is_none() {
            match local_run::LocalRun::start(self.data_dir.clone(), wanted.clone(), self.gpu) {
                Ok(local) => {
                    self.local = Some(Arc::new(local));
                    self.started_with = wanted;
                }
                Err(error) => {
                    self.behavior
                        .log
                        .push(format!("Cannot start the local runtime: {error}"));
                    self.continuous = false;
                    return;
                }
            }
        }
        let Some(local) = self.local.clone() else {
            return;
        };
        local.set_breakpoints(self.behavior.graph.breakpoints.clone());
        if step {
            local.step_next();
        }
        if step || !self.behavior.graph.breakpoints.is_empty() {
            // The scan may wait for the user, so it runs on its own thread.
            let (send, done) = std::sync::mpsc::channel();
            let (job, ctx) = (self.behavior.project.job.clone(), ctx.clone());
            std::thread::spawn(move || {
                // The window may be closed by the time the scan ends, and nobody then waits for
                // the answer.
                let _ = send.send(local.run_once(&job));
                ctx.request_repaint();
            });
            self.pending = Some(PendingRun { done, quiet });
            return;
        }
        let result = local.run_once(&self.behavior.project.job);
        self.finish_run(ctx, result, quiet);
    }

    /// Takes the result of a scan that ran on its own thread, when it is there.
    fn poll_pending(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending else {
            return;
        };
        let quiet = pending.quiet;
        match pending.done.try_recv() {
            Ok(result) => {
                self.pending = None;
                self.finish_run(ctx, result, quiet);
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(50))
            }
            Err(TryRecvError::Disconnected) => {
                self.pending = None;
                self.behavior
                    .log
                    .push("The run ended without an answer.".to_owned());
            }
        }
    }

    /// Shows what a scan left in the window.
    fn finish_run(
        &mut self,
        ctx: &egui::Context,
        result: Result<local_run::RunResult, String>,
        quiet: bool,
    ) {
        match result {
            Ok(result) => {
                if let Some(local) = &self.local {
                    self.behavior.tag_values = local.tags();
                }
                let report = &result.report;
                self.behavior.timings.record(report);
                let mut line = format!(
                    "Scan {}: {:.1} ms, {} node(s) failed",
                    report.number,
                    report.duration.as_secs_f64() * 1000.0,
                    report.failed_nodes
                );
                if let Some((name, message)) = &report.first_failure {
                    line.push_str(&format!(" ({name}: {message})"));
                }
                self.status.clone_from(&line);
                if !quiet || report.failed_nodes > 0 {
                    self.behavior.log.push(line);
                }
                if let Some(frame) = result.frame {
                    let shown = frame.image().and_then(|image| {
                        self.behavior
                            .viewer
                            .set(ctx, image, frame.overlay.clone(), frame.scan)
                    });
                    if let Err(error) = shown {
                        self.behavior
                            .log
                            .push(format!("Cannot show the image: {error}"));
                    }
                }
            }
            Err(error) => {
                self.behavior.log.push(format!("Run failed: {error}"));
                self.continuous = false;
            }
        }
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

    /// Follows the colors in an Omarchy `colors.toml`: they are applied now and again whenever the
    /// file changes (Omarchy rewrites it when the user picks another theme). A file that cannot be
    /// read leaves the colors as they are.
    #[must_use]
    pub fn following_theme(mut self, path: std::path::PathBuf) -> Self {
        self.follow_theme = Some((path, None));
        self.refresh_theme();
        self
    }

    /// Where the choice of theme is remembered. The saved choice is applied now: `dark`, `light` or
    /// `omarchy`. With no saved choice the studio follows the Omarchy theme when the system has
    /// one,
    /// and is dark otherwise. A choice made in the View menu is saved again.
    #[must_use]
    pub fn with_theme_file(mut self, file: std::path::PathBuf) -> Self {
        let saved = std::fs::read_to_string(&file).unwrap_or_default();
        let choice = match saved.trim() {
            "dark" => "dark",
            "light" => "light",
            "omarchy" => "omarchy",
            _ if omarchy_colors_path().is_file() => "omarchy",
            _ => "dark",
        };
        self.theme_file = Some(file);
        match choice {
            "light" => self.set_mode(Mode::Light),
            "omarchy" => {
                self.follow_theme = Some((omarchy_colors_path(), None));
                self.refresh_theme();
            }
            _ => self.set_mode(Mode::Dark),
        }
        self
    }

    /// Saves the theme the user chose, when a file for it is set. A failure goes to the log: the
    /// choice then holds for this session only.
    fn remember_theme(&mut self, choice: &str) {
        let Some(file) = self.theme_file.clone() else {
            return;
        };
        let saved = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&file, choice));
        if let Err(error) = saved {
            self.behavior.log.push(format!(
                "Cannot remember the theme in {}: {error}",
                file.display()
            ));
        }
    }

    /// Stops following the Omarchy theme.
    pub fn stop_following_theme(&mut self) {
        self.follow_theme = None;
    }

    /// Whether the colors follow an Omarchy theme.
    #[must_use]
    pub const fn follows_theme(&self) -> bool {
        self.follow_theme.is_some()
    }

    /// Reads the followed colors file when it changed.
    fn refresh_theme(&mut self) {
        let Some((path, seen)) = &mut self.follow_theme else {
            return;
        };
        let modified = std::fs::metadata(&*path)
            .and_then(|meta| meta.modified())
            .ok();
        if modified == *seen {
            return;
        }
        *seen = modified;
        let loaded = std::fs::read_to_string(&*path)
            .map_err(|error| error.to_string())
            .and_then(|text| Palette::from_omarchy(&text));
        match loaded {
            Ok(palette) => self.palette = palette,
            Err(error) => self.behavior.log.push(format!(
                "Cannot follow the theme in {}: {error}",
                path.display()
            )),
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

    /// Types a path into the open dialog, for tests that cannot select the text field's content.
    #[doc(hidden)]
    pub fn set_dialog_path(&mut self, path: &str) {
        if let Some(dialog) = &mut self.dialog {
            dialog.path = path.to_owned();
        }
    }

    fn dialog_for(&self, kind: DialogKind) -> Dialog {
        let path = self.behavior.folder.as_ref().map_or_else(
            || default_projects_dir().join("example").display().to_string(),
            |folder| folder.display().to_string(),
        );
        let path = match kind {
            DialogKind::ExportBlock(block) => {
                let name = self
                    .behavior
                    .project
                    .job
                    .blocks
                    .get(&block)
                    .map_or("block", |found| found.name.as_str())
                    .replace(['/', '\\'], "_");
                format!("{path}/{name}.block.json")
            }
            DialogKind::ImportBlock => format!("{path}/block.block.json"),
            _ => path,
        };
        Dialog { kind, path }
    }

    /// Logs the failure of a file operation.
    fn report(&mut self, result: Result<(), FileError>) {
        if let Err(error) = result {
            self.behavior.log.push(format!("Failed: {error}"));
        }
    }

    /// The Open and Save as window.
    fn show_dialog(&mut self, ui: &mut egui::Ui) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let mut keep = true;
        let mut confirmed = false;
        let mut browse = false;
        if let Some(folder) = self.dialog_picker.take() {
            dialog.path = folder.display().to_string();
        }
        let title = match dialog.kind {
            DialogKind::Open => "Open project",
            DialogKind::SaveAs => "Save project as",
            DialogKind::SaveWorkspace => "Save the layout as a workspace",
            DialogKind::ExportBlock(_) => "Export the function block",
            DialogKind::ImportBlock => "Import a function block",
        };
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                let (heading, field) = match dialog.kind {
                    DialogKind::SaveWorkspace => ("Name of the workspace", "Workspace name"),
                    DialogKind::ExportBlock(_) | DialogKind::ImportBlock => {
                        ("Function block file", "File path")
                    }
                    DialogKind::Open | DialogKind::SaveAs => ("Project folder", "Folder path"),
                };
                ui.label(heading);
                let label = ui.label(field).id;
                ui.add(egui::TextEdit::singleline(&mut dialog.path).desired_width(420.0))
                    .labelled_by(label);
                let is_folder = matches!(dialog.kind, DialogKind::Open | DialogKind::SaveAs);
                ui.horizontal(|ui| {
                    if is_folder
                        && ui
                            .add_enabled(!self.dialog_picker.busy(), egui::Button::new("Browse..."))
                            .clicked()
                    {
                        browse = true;
                    }
                    let action = match dialog.kind {
                        DialogKind::Open => "Open",
                        DialogKind::ImportBlock => "Import",
                        DialogKind::ExportBlock(_) => "Export",
                        DialogKind::SaveAs | DialogKind::SaveWorkspace => "Save",
                    };
                    confirmed = ui.button(action).clicked();
                    if ui.button("Cancel").clicked() {
                        keep = false;
                    }
                });
            });
        if browse {
            let start = std::path::PathBuf::from(dialog.path.trim());
            self.dialog_picker.open(ui.ctx(), title, &start);
        }
        if confirmed {
            let folder = std::path::PathBuf::from(dialog.path.trim());
            let result = match dialog.kind {
                DialogKind::Open => self.open_project(&folder),
                DialogKind::SaveAs => self.save_project_as(&folder),
                DialogKind::SaveWorkspace => self.save_workspace(dialog.path.trim()),
                DialogKind::ExportBlock(block) => self.export_block(block, &folder),
                DialogKind::ImportBlock => self.import_block(&folder),
            };
            match result {
                Ok(()) => keep = false,
                Err(error) => self.behavior.log.push(format!("Failed: {error}")),
            }
        }
        if keep {
            self.dialog = Some(dialog);
        }
    }

    /// Writes a function block of the program to a file, to use in other programs.
    ///
    /// # Errors
    ///
    /// The block is not there, or the file cannot be written.
    pub fn export_block(
        &mut self,
        block: visioncore::BlockId,
        file: &std::path::Path,
    ) -> Result<(), FileError> {
        let io = |error| FileError::Io(file.to_owned(), error);
        let text = self
            .behavior
            .project
            .export_block(block)
            .map_err(|error| io(std::io::Error::other(error.to_string())))?;
        if let Some(folder) = file
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
        {
            std::fs::create_dir_all(folder).map_err(io)?;
        }
        std::fs::write(file, text).map_err(io)?;
        self.behavior.log.push(format!(
            "Exported the function block to {}.",
            file.display()
        ));
        Ok(())
    }

    /// Adds the function block in a file to the program.
    ///
    /// # Errors
    ///
    /// The file cannot be read, is not a function block, or needs tools the studio lacks.
    pub fn import_block(&mut self, file: &std::path::Path) -> Result<(), FileError> {
        let io = |error| FileError::Io(file.to_owned(), error);
        let text = std::fs::read_to_string(file).map_err(io)?;
        let id = self
            .behavior
            .project
            .import_block(&text)
            .map_err(|error| io(std::io::Error::other(error.to_string())))?;
        let name = self
            .behavior
            .project
            .job
            .blocks
            .get(&id)
            .map_or_else(String::new, |block| block.name.clone());
        self.behavior.log.push(format!(
            "Imported the function block {name} from {}.",
            file.display()
        ));
        Ok(())
    }

    /// Saves the current layout under a name.
    fn save_workspace(&mut self, name: &str) -> Result<(), FileError> {
        let Some(workspaces) = &self.workspaces else {
            return Err(FileError::Io(
                std::path::PathBuf::new(),
                std::io::Error::other("this studio has nowhere to keep workspaces"),
            ));
        };
        workspaces
            .save(name, &self.tree)
            .map_err(|error| FileError::Io(std::path::PathBuf::from(name), error))?;
        self.behavior
            .log
            .push(format!("Saved the layout as '{name}'."));
        Ok(())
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
                self.dialog = Some(self.dialog_for(DialogKind::SaveAs));
            }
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
        self.refresh_theme();
        if self.follow_theme.is_some() {
            // Look at the file again in a second even when nothing else moves.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        }
        self.palette.apply(&ui.ctx().clone());
        self.behavior.set_palette(&self.palette);
        egui::Panel::top("menu").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if ui.button("New project").clicked() {
                        self.new_project();
                        ui.close();
                    }
                    if ui.button("Open project...").clicked() {
                        self.dialog = Some(self.dialog_for(DialogKind::Open));
                        ui.close();
                    }
                    if ui.button("Save").clicked() {
                        match self.behavior.folder {
                            Some(_) => {
                                let saved = self.save_project();
                                self.report(saved);
                            }
                            None => self.dialog = Some(self.dialog_for(DialogKind::SaveAs)),
                        }
                        ui.close();
                    }
                    if ui.button("Save as...").clicked() {
                        self.dialog = Some(self.dialog_for(DialogKind::SaveAs));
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
                                    self.dialog =
                                        Some(self.dialog_for(DialogKind::ExportBlock(id)));
                                    ui.close();
                                }
                            }
                        });
                    }
                    if ui.button("Import function block...").clicked() {
                        self.dialog = Some(self.dialog_for(DialogKind::ImportBlock));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Quit").clicked() {
                        self.quit = true;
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
                        self.follow_theme = Some((omarchy_colors_path(), None));
                        self.refresh_theme();
                        self.remember_theme("omarchy");
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Reset layout").clicked() {
                        self.tree = default_workspace();
                    }
                    if ui.button("Save layout as workspace...").clicked() {
                        self.dialog = Some(Dialog {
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
                        self.about_open = true;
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
                    .add_enabled(self.pending.is_none(), egui::Button::new("Run once"))
                    .clicked();
                step = ui
                    .add_enabled(self.pending.is_none(), egui::Button::new("Step"))
                    .on_hover_text("Run once and stop before each node")
                    .clicked();
                ui.toggle_value(&mut self.continuous, "Run continuously");
                if self.pending.is_some() {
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
        self.behavior.graph.paused = if self.pending.is_some() {
            self.paused_path()
        } else {
            None
        };
        if step {
            self.step_once(&ctx);
        } else if run {
            self.run_once(&ctx);
        } else if self.continuous {
            // About 30 scans a second at most.
            let wait = std::time::Duration::from_millis(33);
            let due = self.last_run.is_none_or(|last| last.elapsed() >= wait);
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
        if self.quit && !self.quit_sent {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            self.quit_sent = true;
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
        if title != self.title {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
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

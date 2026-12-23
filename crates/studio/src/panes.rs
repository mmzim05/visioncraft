//! The kinds of pane, and how a tile tree shows them.

use eframe::egui;
use serde::{Deserialize, Serialize};
use tool_api::ParamKind;
use visioncore::{Binding, Node, NodeKind};

/// What a pane shows. The user can change what an area shows, so a layout stores only these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pane {
    /// The searchable list of tools.
    Tools,
    /// The project's programs and files.
    Project,
    /// The image with its overlays.
    Viewer,
    /// The graph.
    NodeEditor,
    /// The parameters of the selected node.
    Properties,
    /// What the executor reports.
    Log,
    /// The tag table.
    Tags,
    /// How long each node took.
    Timings,
    /// The cameras and protocols of the connected runtime.
    Devices,
    /// The runtimes the studio can deploy to.
    Runtimes,
    /// The program as a spreadsheet.
    Sheet,
    /// The test pictures of a camera, to pick the one it reads.
    FilmStrip,
    /// The image library of the project, as a gallery.
    Dataset,
}

impl Pane {
    /// Every kind of pane, in the order the View menu lists them.
    pub const ALL: [Self; 13] = [
        Self::Tools,
        Self::Project,
        Self::Viewer,
        Self::NodeEditor,
        Self::Properties,
        Self::Log,
        Self::Tags,
        Self::Timings,
        Self::Devices,
        Self::Runtimes,
        Self::Sheet,
        Self::FilmStrip,
        Self::Dataset,
    ];

    /// The pane's title.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Tools => "Tools",
            Self::Project => "Project",
            Self::Viewer => "Image",
            Self::NodeEditor => "Nodes",
            Self::Properties => "Properties",
            Self::Log => "Log",
            Self::Tags => "Tags",
            Self::Timings => "Timings",
            Self::Devices => "Devices",
            Self::Runtimes => "Runtimes",
            Self::Sheet => "Sheet",
            Self::FilmStrip => "Film strip",
            Self::Dataset => "Dataset",
        }
    }
}

/// How the tile tree draws its panes and tabs.
pub struct Behavior {
    /// Id and list label of each tool, sorted by label.
    tools: Vec<studio_core::tool_list::ToolEntry>,
    tool_filter: String,
    palette: crate::Palette,
    /// The program being edited.
    pub project: crate::Project,
    /// The node editor's view of it.
    pub graph: crate::GraphEditor,
    /// The sheet editor's view.
    pub sheet: crate::SheetEditor,
    /// The image of the last run.
    pub viewer: crate::viewer::ImageViewer,
    /// What the runs reported, oldest first.
    pub log: Vec<String>,
    /// The runtimes the studio knows.
    pub runtimes: crate::Runtimes,
    /// How each node did in the recent scans.
    pub timings: crate::Timings,
    /// The folder the project is saved in, once it has one.
    pub folder: Option<std::path::PathBuf>,
    /// The folder of test pictures of each camera the local runtime opens, by camera name, as
    /// typed. They are set on the Acquire node that names the camera.
    pub test_pictures: std::collections::BTreeMap<String, String>,
    /// The folder dialog of the picture folder, and the camera it is choosing for.
    picker: crate::picker::FolderPicker,
    picking: Option<String>,
    /// Where the studio keeps its own files, the sample pictures among them.
    pub studio_dir: std::path::PathBuf,
    /// The test picture each camera is set to read alone, picked on the film strip.
    pub picked: std::collections::BTreeMap<String, std::path::PathBuf>,
    strip: crate::filmstrip::FilmStrip,
    gallery: crate::gallery::Gallery,
    /// What the last training of each node gave, and the window with the pictures it was checked on.
    pub(crate) training: crate::training::Training,
    /// The camera of the Acquire node selected last: the film strip stays on it while the user
    /// works on the parameters of other nodes.
    strip_camera: Option<String>,
    /// Set when the user picked another test picture: the studio runs once with it.
    pub(crate) pick_changed: bool,
    /// The pane that fills the whole window, until the user restores it.
    pub(crate) maximized: Option<Pane>,
    /// Panes shown in a window of their own, which leave a note in their dock.
    pub(crate) popped: Vec<Pane>,
    /// Whether the pane being drawn is the one in its own window.
    in_window: bool,
    /// The node whose image the image pane keeps showing whatever is selected.
    pub viewer_pin: Option<visioncore::NodeId>,
    /// The overlay level chosen for single nodes, which wins over the global one.
    pub(crate) node_detail: std::collections::BTreeMap<visioncore::NodeId, crate::viewer::Detail>,
    /// What each key, mouse button and the wheel does.
    pub controls: crate::Controls,
    /// The node editor's background and snapping.
    pub editor: crate::EditorPrefs,
    /// The small pictures under the nodes.
    pub previews: crate::previews::NodePreviews,
    /// The tag values the last run left.
    pub tag_values: std::collections::BTreeMap<visioncore::TagId, tool_api::Value>,
}

/// A button that adds a tool. Gives the tool's id when it was clicked.
fn tool_button(ui: &mut egui::Ui, id: &str, text: &str) -> Option<String> {
    ui.selectable_label(false, text)
        .on_hover_text("Click to add this tool to the program")
        .clicked()
        .then(|| id.to_owned())
}

impl Behavior {
    pub fn new() -> Self {
        let mut registry = tool_api::Registry::new();
        let tools = if visiontools::register_all(&mut registry).is_ok() {
            let mut entries: Vec<studio_core::tool_list::ToolEntry> = registry
                .descriptors()
                .map(|descriptor| studio_core::tool_list::ToolEntry {
                    id: descriptor.id.clone(),
                    name: descriptor.name.clone(),
                    category: descriptor.category.clone(),
                    keywords: descriptor.keywords.clone(),
                })
                .collect();
            entries.sort_by(|a, b| a.name.cmp(&b.name));
            entries
        } else {
            Vec::new()
        };
        let project = crate::Project::new(crate::builtin_tools());
        let mut graph = crate::GraphEditor::new();
        graph.rebuild(&project, &std::collections::BTreeMap::new());
        Self {
            tools,
            tool_filter: String::new(),
            palette: crate::Palette::visioncraft(crate::Mode::Dark),
            picked: std::collections::BTreeMap::new(),
            strip: crate::filmstrip::FilmStrip::default(),
            gallery: crate::gallery::Gallery::default(),
            training: crate::training::Training::default(),
            strip_camera: None,
            pick_changed: false,
            maximized: None,
            popped: Vec::new(),
            in_window: false,
            viewer_pin: None,
            node_detail: std::collections::BTreeMap::new(),
            controls: crate::Controls::default(),
            editor: crate::EditorPrefs::default(),
            previews: crate::previews::NodePreviews::default(),
            project,
            graph,
            sheet: crate::SheetEditor::new(),
            viewer: crate::viewer::ImageViewer::default(),
            log: Vec::new(),
            runtimes: crate::Runtimes::default(),
            timings: crate::Timings::default(),
            folder: None,
            test_pictures: std::collections::BTreeMap::new(),
            picker: crate::picker::FolderPicker::default(),
            picking: None,
            studio_dir: crate::default_studio_dir(),
            tag_values: std::collections::BTreeMap::new(),
        }
    }

    /// The geometry parameters of the selected node, which the image pane lets the user drag.
    fn edit_targets(&self) -> Vec<studio_core::geometry::Target> {
        let Some(node) = self
            .graph
            .selected
            .and_then(|id| self.project.graph().nodes.get(&id))
        else {
            return Vec::new();
        };
        let (Some(descriptor), NodeKind::Tool(tool)) =
            (self.project.descriptor_of(node), &node.kind)
        else {
            return Vec::new();
        };
        descriptor
            .params
            .iter()
            .filter(|spec| {
                matches!(
                    spec.kind,
                    ParamKind::Point | ParamKind::Line | ParamKind::Circle | ParamKind::Region
                )
            })
            .map(|spec| studio_core::geometry::Target {
                param: spec.name.clone(),
                value: match tool.params.get(&spec.name) {
                    Some(Binding::Literal(value)) => value.clone(),
                    _ => spec.default.clone(),
                },
            })
            .collect()
    }

    /// Applies a handle the user dragged to the selected node's parameter.
    fn apply_handle_edit(&mut self, edit: &studio_core::geometry::HandleEdit) {
        let Some(id) = self.graph.selected else {
            return;
        };
        let Some(node) = self.project.graph().nodes.get(&id) else {
            return;
        };
        let default = self
            .project
            .descriptor_of(node)
            .and_then(|descriptor| {
                descriptor
                    .params
                    .iter()
                    .find(|spec| spec.name == edit.param)
            })
            .map(|spec| spec.default.clone());
        if let Some(Node {
            kind: NodeKind::Tool(tool),
            ..
        }) = self.project.graph_mut().nodes.get_mut(&id)
        {
            let mut value = match tool.params.get(&edit.param) {
                Some(Binding::Literal(value)) => value.clone(),
                _ => match default {
                    Some(value) => value,
                    None => return,
                },
            };
            studio_core::geometry::move_handle(&mut value, edit.handle, edit.to);
            tool.params
                .insert(edit.param.clone(), Binding::Literal(value));
        }
    }

    /// The tool list: a search box, and a click on a tool adds it to the program.
    fn show_tools(&mut self, ui: &mut egui::Ui) {
        let label = ui.label("Search tools").id;
        ui.add(
            egui::TextEdit::singleline(&mut self.tool_filter)
                .hint_text("Search")
                .desired_width(f32::INFINITY),
        )
        .labelled_by(label);
        let mut add = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            if self.tool_filter.trim().is_empty() {
                for (category, tools) in studio_core::tool_list::by_category(&self.tools) {
                    egui::CollapsingHeader::new(category).show(ui, |ui| {
                        for tool in tools {
                            add = tool_button(ui, &tool.id, &tool.name).or(add.take());
                        }
                    });
                }
            } else {
                for tool in studio_core::tool_list::search(&self.tools, &self.tool_filter) {
                    add = tool_button(ui, &tool.id, &tool.label()).or(add.take());
                }
            }
        });
        if let Some(id) = add
            && let Err(error) = self.graph.add_tool(&mut self.project, &id)
        {
            self.log.push(format!("Cannot add the tool: {error}"));
        }
    }

    /// What starts a scan on an activated runtime.
    fn show_trigger(&mut self, ui: &mut egui::Ui) {
        use tool_api::PortType;
        use visioncore::{DataType, Trigger};
        ui.strong("Trigger");
        ui.weak("What starts a scan while a runtime is activated. Run once always works.");
        let name = |trigger: &Trigger| match trigger {
            Trigger::Manual => "Manual only",
            Trigger::Continuous => "Continuous",
            Trigger::Timer { .. } => "Timer",
            Trigger::TagRising { .. } => "Tag goes true",
        };
        let flags: Vec<_> = self
            .project
            .job
            .tags
            .tags
            .values()
            .filter(|tag| tag.data_type == DataType::Scalar(PortType::Bool))
            .map(|tag| (tag.id, tag.name.clone()))
            .collect();
        let mut wanted = None;
        let label = ui.label("Trigger kind").id;
        let combo = egui::ComboBox::from_id_salt("trigger")
            .selected_text(name(&self.project.job.trigger))
            .show_ui(ui, |ui| {
                let current = &self.project.job.trigger;
                for (text, trigger) in [
                    ("Manual only", Some(Trigger::Manual)),
                    ("Continuous", Some(Trigger::Continuous)),
                    ("Timer", Some(Trigger::Timer { interval_ms: 100 })),
                    (
                        "Tag goes true",
                        flags.first().map(|(id, _)| Trigger::TagRising { tag: *id }),
                    ),
                ] {
                    let Some(trigger) = trigger else {
                        ui.add_enabled(false, egui::Button::selectable(false, text))
                            .on_disabled_hover_text("Add a BOOL tag first.");
                        continue;
                    };
                    let selected =
                        std::mem::discriminant(current) == std::mem::discriminant(&trigger);
                    if ui.selectable_label(selected, text).clicked() && !selected {
                        wanted = Some(trigger);
                    }
                }
            });
        combo.response.labelled_by(label);
        if let Some(trigger) = wanted {
            self.project.job.trigger = trigger;
        }
        match &mut self.project.job.trigger {
            Trigger::Timer { interval_ms } => {
                let mut every = f64::from(*interval_ms);
                let response = ui.add(
                    egui::DragValue::new(&mut every)
                        .range(1.0..=3_600_000.0)
                        .suffix(" ms"),
                );
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::SpinButton,
                        true,
                        "Timer period".to_owned(),
                    )
                });
                *interval_ms = every as u32;
            }
            Trigger::TagRising { tag } => {
                let current = flags
                    .iter()
                    .find(|(id, _)| id == tag)
                    .map_or("(missing)", |(_, name)| name.as_str())
                    .to_owned();
                let label = ui.label("Watched tag").id;
                let combo = egui::ComboBox::from_id_salt("trigger-tag")
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        for (id, name) in &flags {
                            ui.selectable_value(tag, *id, name);
                        }
                    });
                combo.response.labelled_by(label);
            }
            Trigger::Manual | Trigger::Continuous => {}
        }
    }

    /// The paths and types of the program's tags (and the System tags), for the mappings.
    fn tag_paths(&self) -> Vec<(String, tool_api::PortType)> {
        self.project
            .job
            .tags
            .all()
            .filter_map(|tag| match &tag.data_type {
                visioncore::DataType::Scalar(port) => {
                    Some((self.project.job.tags.path(tag), port.clone()))
                }
                _ => None,
            })
            .collect()
    }

    /// The test picture folders that are typed, by camera name.
    pub fn camera_folders(&self) -> std::collections::BTreeMap<String, std::path::PathBuf> {
        self.test_pictures
            .iter()
            .filter(|(_, folder)| !folder.trim().is_empty())
            .map(|(camera, folder)| {
                let folder = std::path::PathBuf::from(folder.trim());
                // A picture picked on the film strip is read alone, if it is in the folder.
                let alone = self
                    .picked
                    .get(camera)
                    .filter(|file| file.parent() == Some(folder.as_path()) && file.is_file());
                (camera.clone(), alone.cloned().unwrap_or(folder))
            })
            .collect()
    }

    /// The cameras of a local run: each one reads its test pictures with the file camera.
    pub fn test_cameras(&self) -> std::collections::BTreeMap<String, devices::CameraConfig> {
        self.camera_folders()
            .into_iter()
            .map(|(name, path)| {
                let camera = devices::CameraConfig {
                    driver: driver_file_camera::ID.to_owned(),
                    version: 1,
                    config: tool_api::Params::new().with(
                        "path",
                        tool_api::ParamValue::Text(path.to_string_lossy().into_owned()),
                    ),
                };
                (name, camera)
            })
            .collect()
    }

    /// The camera the film strip shows: the one the selected Acquire node names, else the one of
    /// the Acquire node selected last, else the first camera that has test pictures.
    fn strip_camera(&mut self) -> Option<String> {
        if let Some(camera) = self.selected_camera() {
            self.strip_camera = Some(camera);
        }
        self.strip_camera.clone().or_else(|| {
            self.test_pictures
                .iter()
                .find(|(_, folder)| !folder.trim().is_empty())
                .map(|(camera, _)| camera.clone())
        })
    }

    fn show_film_strip(&mut self, ui: &mut egui::Ui) {
        let camera = self.strip_camera();
        let folder = camera
            .as_ref()
            .and_then(|camera| self.test_pictures.get(camera))
            .filter(|folder| !folder.trim().is_empty())
            .map(|folder| std::path::PathBuf::from(folder.trim()));
        let picked = camera
            .as_ref()
            .and_then(|camera| self.picked.get(camera))
            .cloned();
        let chosen = self.strip.show(ui, folder.as_deref(), picked.as_deref());
        let Some(camera) = camera else {
            return;
        };
        match chosen {
            Some(crate::filmstrip::Pick::One(file)) => {
                self.pick_changed |= self.picked.insert(camera, file.clone()) != Some(file);
            }
            Some(crate::filmstrip::Pick::All) => {
                self.pick_changed |= self.picked.remove(&camera).is_some();
            }
            None => {}
        }
    }

    /// The camera the selected node names, when it is an Acquire node.
    fn selected_camera(&self) -> Option<String> {
        let node = self.project.graph().nodes.get(&self.graph.selected?)?;
        let NodeKind::Tool(tool) = &node.kind else {
            return None;
        };
        if tool.tool != "vision.acquire" {
            return None;
        }
        match tool.params.get("device") {
            Some(Binding::Literal(tool_api::ParamValue::Text(name))) => Some(name.clone()),
            _ => Some("camera1".to_owned()),
        }
    }

    /// The test pictures of the camera an Acquire node names: the folder its camera reads while the
    /// program runs on this PC. Shown under the node's parameters.
    fn show_test_pictures(&mut self, ui: &mut egui::Ui) {
        let Some(camera) = self.selected_camera() else {
            return;
        };
        ui.separator();
        ui.strong("Test pictures");
        ui.weak(format!(
            "The camera named {camera} reads the pictures in this folder, one after the other, \
             when the program runs on this PC."
        ));
        let label = ui.label("Picture folder").id;
        let typed = self.test_pictures.entry(camera.clone()).or_default();
        ui.add(egui::TextEdit::singleline(typed).desired_width(f32::INFINITY))
            .labelled_by(label);
        let typed = typed.clone();
        if !typed.trim().is_empty() && !std::path::Path::new(typed.trim()).is_dir() {
            ui.colored_label(egui::Color32::LIGHT_RED, "That folder does not exist.");
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!self.picker.busy(), egui::Button::new("Browse..."))
                .clicked()
            {
                let start = std::path::PathBuf::from(typed.trim());
                self.picker
                    .open(ui.ctx(), "Pictures for the local camera", &start);
                self.picking = Some(camera.clone());
            }
            if ui.button("Use the sample pictures").clicked() {
                self.use_sample_pictures(&camera);
            }
        });
        if let Some(folder) = self.picker.take()
            && let Some(camera) = self.picking.take()
        {
            self.test_pictures
                .insert(camera, folder.display().to_string());
        }
    }

    /// The Project pane: the program's name, where it is saved and how big it is.
    fn show_project(&mut self, ui: &mut egui::Ui) {
        let label = ui.label("Program name").id;
        ui.add(egui::TextEdit::singleline(&mut self.project.job.name).desired_width(200.0))
            .labelled_by(label);
        ui.separator();
        match &self.folder {
            Some(folder) => ui.label(format!("Saved in {}", folder.display())),
            None => ui.weak("Not saved yet. File, Save as..."),
        };
        ui.label(format!(
            "{} node(s), {} tag(s)",
            self.project.graph().nodes.len(),
            self.project.job.tags.tags.len()
        ));
        ui.separator();
        self.show_trigger(ui);
    }

    /// Points a camera's test pictures at three test photos, which are written to the studio's
    /// folder first.
    fn use_sample_pictures(&mut self, camera: &str) {
        let folder = self.studio_dir.join("sample-pictures");
        match crate::feedback::sample_pictures(&folder) {
            Ok(()) => {
                self.test_pictures
                    .insert(camera.to_owned(), folder.display().to_string());
                self.log.push(format!(
                    "The camera {camera} now reads the sample pictures in {}.",
                    folder.display()
                ));
            }
            Err(error) => self
                .log
                .push(format!("Cannot write the sample pictures: {error}")),
        }
    }

    /// Draws `pane` on its own, outside the tiles: for the maximized pane and the windows.
    pub(crate) fn show_alone(&mut self, ui: &mut egui::Ui, pane: Pane, in_window: bool) {
        use egui_tiles::Behavior as _;
        self.in_window = in_window;
        let mut pane = pane;
        let _ = self.pane_ui(ui, egui_tiles::TileId::from_u64(0), &mut pane);
        self.in_window = false;
    }

    /// Tells the panes which colors to paint with.
    pub fn set_palette(&mut self, palette: &crate::Palette) {
        self.palette = palette.clone();
    }
}

impl egui_tiles::Behavior<Pane> for Behavior {
    fn gap_width(&self, _style: &egui::Style) -> f32 {
        2.0
    }

    /// Every pane keeps a tab bar, even alone: the bar is the handle that moves it to another tile.
    fn simplification_options(&self) -> egui_tiles::SimplificationOptions {
        egui_tiles::SimplificationOptions {
            all_panes_must_have_tabs: true,
            prune_single_child_tabs: false,
            ..egui_tiles::SimplificationOptions::default()
        }
    }

    fn tab_title_for_pane(&mut self, pane: &Pane) -> egui::WidgetText {
        pane.title().into()
    }

    /// A menu at the right end of each tab bar: make the selected pane fill the window, or move
    /// it into a window of its own.
    fn top_bar_right_ui(
        &mut self,
        tiles: &egui_tiles::Tiles<Pane>,
        ui: &mut egui::Ui,
        _tile_id: egui_tiles::TileId,
        tabs: &egui_tiles::Tabs,
        _scroll_offset: &mut f32,
    ) {
        let Some(pane) = tabs
            .active
            .and_then(|tile| tiles.get(tile))
            .and_then(|tile| match tile {
                egui_tiles::Tile::Pane(pane) => Some(*pane),
                egui_tiles::Tile::Container(_) => None,
            })
        else {
            return;
        };
        ui.menu_button("Pane", |ui| {
            if ui.button("Maximize").clicked() {
                self.maximized = Some(pane);
                ui.close();
            }
            if ui.button("Pop out into a window").clicked() {
                if !self.popped.contains(&pane) {
                    self.popped.push(pane);
                }
                ui.close();
            }
        });
    }

    fn pane_ui(
        &mut self,
        ui: &mut egui::Ui,
        _tile: egui_tiles::TileId,
        pane: &mut Pane,
    ) -> egui_tiles::UiResponse {
        ui.painter()
            .rect_filled(ui.max_rect(), 0.0, self.palette.panel);
        if self.popped.contains(pane) && !self.in_window {
            ui.label(format!("{} is in its own window.", pane.title()));
            if ui.button("Return it to the window").clicked() {
                self.popped.retain(|other| other != pane);
            }
            return egui_tiles::UiResponse::None;
        }
        egui::Frame::new()
            .inner_margin(8.0)
            .show(ui, |ui| match pane {
                Pane::Tools => self.show_tools(ui),
                Pane::NodeEditor => {
                    self.graph.show(
                        ui,
                        &mut self.project,
                        &crate::LastRun {
                            timings: &self.timings,
                            tag_values: &self.tag_values,
                        },
                        &self.controls,
                        &self.editor,
                        &self.previews,
                    );
                }
                Pane::Viewer => {
                    let mut pinned = self.viewer_pin.is_some();
                    ui.horizontal_wrapped(|ui| {
                        let pin = ui
                            .checkbox(&mut pinned, "Pin")
                            .on_hover_text("Keep showing the image of the selected node");
                        if pin.changed() {
                            self.viewer_pin = if pinned { self.graph.selected } else { None };
                        }
                        let label = ui.label("Overlay");
                        egui::ComboBox::from_id_salt("overlay-detail")
                            .selected_text(self.viewer.detail.name())
                            .show_ui(ui, |ui| {
                                for level in crate::viewer::Detail::ALL {
                                    ui.selectable_value(
                                        &mut self.viewer.detail,
                                        level,
                                        level.name(),
                                    );
                                }
                            })
                            .response
                            .labelled_by(label.id);
                        // The node on show may have a level of its own.
                        if let Some(node) = self.viewer_pin.or(self.graph.selected) {
                            let own = self.node_detail.get(&node).copied();
                            ui.end_row();
                            let label = ui.label("This node");
                            let mut chosen = own;
                            egui::ComboBox::from_id_salt("overlay-detail-node")
                                .selected_text(
                                    own.map_or("Same as all", crate::viewer::Detail::name),
                                )
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut chosen, None, "Same as all");
                                    for level in crate::viewer::Detail::ALL {
                                        ui.selectable_value(&mut chosen, Some(level), level.name());
                                    }
                                })
                                .response
                                .labelled_by(label.id);
                            match chosen {
                                Some(level) => self.node_detail.insert(node, level),
                                None => self.node_detail.remove(&node),
                            };
                        }
                        self.viewer.node_detail = self
                            .viewer_pin
                            .or(self.graph.selected)
                            .and_then(|node| self.node_detail.get(&node).copied());
                    });
                    let targets = self.edit_targets();
                    if let Some(edit) =
                        self.viewer
                            .show(ui, &self.palette, &targets, &self.controls)
                    {
                        self.apply_handle_edit(&edit);
                    }
                }
                Pane::Log => {
                    egui::ScrollArea::vertical()
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            if self.log.is_empty() {
                                ui.weak("Nothing has run yet.");
                            }
                            for line in &self.log {
                                ui.label(line);
                            }
                        });
                }
                Pane::Timings => {
                    let names = self.project.all_node_names();
                    self.timings.show(ui, &names, &self.palette);
                }
                Pane::Properties => {
                    let selected = self.graph.selected;
                    crate::properties::show(
                        ui,
                        &mut self.project,
                        selected,
                        &self.timings,
                        &mut self.graph.breakpoints,
                        self.runtimes.devices(),
                        crate::training::Bench {
                            library: self.gallery.dataset(),
                            training: &mut self.training,
                        },
                    );
                    self.show_test_pictures(ui);
                }
                Pane::Project => self.show_project(ui),
                Pane::FilmStrip => self.show_film_strip(ui),
                Pane::Dataset => {
                    self.gallery
                        .show(ui, self.folder.as_deref(), &self.controls);
                }
                Pane::Tags => crate::tags::show(ui, &mut self.project, &self.tag_values),
                Pane::Devices => {
                    let tags = self.tag_paths();
                    egui::ScrollArea::both().show(ui, |ui| {
                        self.runtimes.show_devices(ui, &tags);
                    });
                }
                Pane::Sheet => {
                    let mut selected = self.graph.selected;
                    self.sheet.show(
                        ui,
                        &mut self.project,
                        &mut self.graph,
                        &self.timings,
                        &mut selected,
                        &self.palette,
                    );
                    self.graph.selected = selected;
                }
                Pane::Runtimes => {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        self.runtimes.show(ui, &self.project.job);
                    });
                }
            });
        egui_tiles::UiResponse::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_picked_on_the_film_strip_is_read_alone_and_all_again_when_cleared()
    -> Result<(), std::io::Error> {
        let folder = std::env::temp_dir().join(format!("studio-picked-{}", std::process::id()));
        std::fs::create_dir_all(&folder)?;
        let one = folder.join("a.png");
        std::fs::write(&one, b"x")?;
        let mut behavior = Behavior::new();
        behavior
            .test_pictures
            .insert("cam".to_owned(), folder.display().to_string());
        assert_eq!(behavior.camera_folders().get("cam"), Some(&folder));
        behavior.picked.insert("cam".to_owned(), one.clone());
        assert_eq!(behavior.camera_folders().get("cam"), Some(&one));
        // A picture that left the folder, or is gone, is not used.
        std::fs::remove_file(&one)?;
        assert_eq!(behavior.camera_folders().get("cam"), Some(&folder));
        behavior.picked.insert(
            "cam".to_owned(),
            std::path::PathBuf::from("/elsewhere/b.png"),
        );
        assert_eq!(behavior.camera_folders().get("cam"), Some(&folder));
        let _ = std::fs::remove_dir_all(&folder);
        Ok(())
    }
}

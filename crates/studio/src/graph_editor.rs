//! The node editor: a view of the project's graph, built on `egui-snarl`.
//!
//! The project's job is the truth. The snarl graph only holds what the widget needs: which
//! node sits where, and which pins are wired. Every change goes through [`Project`] first and
//! is copied into the snarl graph when the project accepts it.

use std::collections::BTreeMap;

use eframe::egui::{self, Color32, Pos2, Ui};
use egui_snarl::ui::{AnyPins, BackgroundPattern, PinInfo, SnarlStyle, SnarlViewer, SnarlWidget};
use egui_snarl::{InPin, InPinId, NodeId as SnarlId, OutPin, OutPinId, Snarl};
use tool_api::PortType;
use visioncore::{Binding, NodeId, NodeKind, NodePosition};

use studio_core::project::{Ports, Project};

mod actions;
pub use actions::EditorAction;

/// The view's stand-in for the input pins of the open folder: a node whose outputs are the pins.
pub const PINS_IN: NodeId = visioncore::PINS_IN;
/// The view's stand-in for the output pins of the open folder: a node whose inputs are the pins.
pub const PINS_OUT: NodeId = visioncore::PINS_OUT;

/// A wire of the view in the project's terms.
fn wire_key(
    project: &Project,
    snarl: &Snarl<NodeId>,
    from: OutPinId,
    to: InPinId,
) -> Option<visioncore::WireKey> {
    let source = *snarl.get_node(from.node)?;
    let target = *snarl.get_node(to.node)?;
    let output = node_ports(project, source)?
        .outputs
        .get(from.output)?
        .0
        .clone();
    let input = node_ports(project, target)?.inputs.get(to.input)?.0.clone();
    Some(visioncore::WireKey {
        from: source,
        output,
        to: target,
        input,
    })
}

/// What one end of a wire is, in the project's terms.
enum End {
    /// A port of a node of the open graph.
    Port(NodeId, String),
    /// A pin of the open folder.
    Pin(String),
}

/// The node editor's state.
pub struct GraphEditor {
    snarl: Snarl<NodeId>,
    /// The last thing that went wrong, such as a wire between two types that do not match.
    pub message: Option<String>,
    /// The node the user selected last.
    pub selected: Option<NodeId>,
    /// The nodes a scan stops before.
    pub breakpoints: std::collections::BTreeSet<NodeId>,
    /// The path to the node a running scan is stopped before.
    pub paused: Option<Vec<NodeId>>,
    /// Where nodes of other folders sit, so a layout keeps them while one folder is open.
    remembered: BTreeMap<NodeId, NodePosition>,
    /// What the pins of the open graph looked like when the view was built. The view numbers a
    /// wire's
    /// ends by pin position, so when pins come or go (in the properties pane) it is built again.
    pins_seen: u64,
    /// Where each node was after the last snap, and where it would be without the rounding.
    snap_seen: BTreeMap<SnarlId, egui::Pos2>,
    snap_free: BTreeMap<SnarlId, egui::Pos2>,
    /// The top left corner of the node view on the screen the last time it was drawn. The view
    /// starts with its graph position (0, 0) at the corner of the window, not of the view, so a
    /// node placed from the tool list is offset by this to land inside the view.
    view_origin: egui::Pos2,
    /// What the shortcuts asked for since the editor was last drawn.
    requests: Vec<EditorAction>,
    /// The nodes copied with Ctrl+C or Ctrl+X.
    clipboard: actions::Clipboard,
    /// Whether the pointer was over the editor when it was last drawn.
    hovered: bool,
    /// Counts the times the view was reset. The view keeps its pan and zoom under an id, so a new
    /// id gives a fresh view that fits the nodes.
    view_generation: u32,
}

/// What the last run left, for the numbers shown next to the nodes.
pub struct LastRun<'a> {
    /// How each node did, with its outputs as short text.
    pub timings: &'a crate::Timings,
    /// The tag values.
    pub tag_values: &'a BTreeMap<visioncore::TagId, tool_api::Value>,
}

impl GraphEditor {
    /// An editor with no nodes.
    #[must_use]
    pub fn new() -> Self {
        Self {
            snarl: Snarl::new(),
            message: None,
            selected: None,
            breakpoints: std::collections::BTreeSet::new(),
            paused: None,
            remembered: BTreeMap::new(),
            pins_seen: 0,
            snap_seen: BTreeMap::new(),
            snap_free: BTreeMap::new(),
            view_origin: Pos2::ZERO,
            requests: Vec::new(),
            clipboard: actions::Clipboard::default(),
            hovered: false,
            view_generation: 0,
        }
    }

    /// Builds the view from the project: a node for each node of the open graph, at the given
    /// position or in a row, and a wire for each wire binding. Inside a folder the pins of the
    /// folder are two more nodes, at the left and the right.
    pub fn rebuild(&mut self, project: &Project, positions: &BTreeMap<NodeId, NodePosition>) {
        self.remembered.clone_from(positions);
        self.pins_seen = pins_signature(project);
        self.snarl = Snarl::new();
        self.snap_seen.clear();
        self.snap_free.clear();
        let mut placed: BTreeMap<NodeId, SnarlId> = BTreeMap::new();
        let inside = project.scope_pins().is_some();
        let count = project.graph().nodes.len();
        if inside {
            placed.insert(
                PINS_IN,
                self.snarl.insert_node(Pos2::new(20.0, 60.0), PINS_IN),
            );
        }
        let first = usize::from(inside);
        // A formula of the sheet is a node of the job, but it is the sheet's: not drawn here.
        let shown = project
            .graph()
            .nodes
            .iter()
            .filter(|(id, _)| !project.is_formula_node(**id));
        for (index, (id, _)) in shown.enumerate() {
            let at = positions.get(id).map_or_else(
                || Pos2::new(20.0 + 150.0 * (index + first) as f32, 60.0),
                |at| Pos2::new(at.x, at.y),
            );
            placed.insert(*id, self.snarl.insert_node(at, *id));
        }
        if inside {
            placed.insert(
                PINS_OUT,
                self.snarl.insert_node(
                    Pos2::new(20.0 + 150.0 * (count + first) as f32, 60.0),
                    PINS_OUT,
                ),
            );
        }
        let ports = |id: NodeId| node_ports(project, id);
        let wire = |this: &mut Self, from: (NodeId, &str), to: (NodeId, &str)| {
            let from_index = ports(from.0)
                .and_then(|ports| ports.outputs.iter().position(|(name, _)| name == from.1));
            let to_index = ports(to.0)
                .and_then(|ports| ports.inputs.iter().position(|(name, _)| name == to.1));
            if let (Some(from_node), Some(to_node), Some(output), Some(input)) =
                (placed.get(&from.0), placed.get(&to.0), from_index, to_index)
            {
                this.snarl.connect(
                    OutPinId {
                        node: *from_node,
                        output,
                    },
                    InPinId {
                        node: *to_node,
                        input,
                    },
                );
            }
        };
        for (id, node) in &project.graph().nodes {
            let inputs = match &node.kind {
                NodeKind::Tool(tool) => &tool.inputs,
                NodeKind::Folder(folder) => &folder.inputs,
                NodeKind::Block(block) => &block.inputs,
                NodeKind::Script(script) => &script.inputs,
            };
            for (input, binding) in inputs {
                match binding {
                    Binding::Wire {
                        node: source,
                        output,
                    } => wire(self, (*source, output), (*id, input)),
                    Binding::Pin(pin) => wire(self, (PINS_IN, pin), (*id, input)),
                    _ => {}
                }
            }
        }
        if let Some(body) = project.scope_pins() {
            for (pin, binding) in &body.output_bindings {
                if let Binding::Wire { node, output } = binding {
                    wire(self, (*node, output), (PINS_OUT, pin));
                }
            }
        }
        // The bends the user gave wires of this graph.
        for (key, points) in project.bends.all() {
            let from_pin = |node: &NodeId, name: &str| {
                let index = ports(*node)?
                    .outputs
                    .iter()
                    .position(|(output, _)| output == name)?;
                Some(OutPinId {
                    node: *placed.get(node)?,
                    output: index,
                })
            };
            let to_pin = |node: &NodeId, name: &str| {
                let index = ports(*node)?
                    .inputs
                    .iter()
                    .position(|(input, _)| input == name)?;
                Some(InPinId {
                    node: *placed.get(node)?,
                    input: index,
                })
            };
            if let (Some(from), Some(to)) = (
                from_pin(&key.from, &key.output),
                to_pin(&key.to, &key.input),
            ) {
                self.snarl.set_wire_bends(
                    from,
                    to,
                    points.iter().map(|at| Pos2::new(at.x, at.y)).collect(),
                );
            }
        }
    }

    /// Copies the bends the user made in the view into the project, where they are saved, and
    /// snaps them when snapping is on and nothing is being dragged. A wire of the open graph that
    /// is no longer bent loses its entry.
    fn keep_bends(&mut self, project: &mut Project, editor: &crate::EditorPrefs, dragging: bool) {
        let mut now: BTreeMap<visioncore::WireKey, Vec<NodePosition>> = BTreeMap::new();
        let mut snapped: Vec<(OutPinId, InPinId, Vec<Pos2>)> = Vec::new();
        for (from, to, points) in self.snarl.all_wire_bends() {
            let Some(key) = wire_key(project, &self.snarl, from, to) else {
                continue;
            };
            let points = if editor.snap && !dragging {
                let moved: Vec<Pos2> = points.iter().map(|at| editor.snapped(*at)).collect();
                if moved != points {
                    snapped.push((from, to, moved.clone()));
                }
                moved
            } else {
                points.to_vec()
            };
            now.insert(
                key,
                points
                    .iter()
                    .map(|at| NodePosition { x: at.x, y: at.y })
                    .collect(),
            );
        }
        for (from, to, points) in snapped {
            self.snarl.set_wire_bends(from, to, points);
        }
        let in_graph = |node: &NodeId| {
            *node == PINS_IN || *node == PINS_OUT || project.graph().nodes.contains_key(node)
        };
        let gone: Vec<visioncore::WireKey> = project
            .bends
            .all()
            .map(|(key, _)| key)
            .filter(|key| in_graph(&key.from) && in_graph(&key.to) && !now.contains_key(key))
            .cloned()
            .collect();
        for key in gone {
            project.bends.set(key, Vec::new());
        }
        for (key, points) in now {
            if project.bends.get(&key) != points.as_slice() {
                project.bends.set(key, points);
            }
        }
    }

    /// Forgets the pan and zoom of the view, so the next draw fits the nodes. For a program that
    /// replaces the one on show: its nodes may sit where the old view does not look.
    pub fn reset_view(&mut self) {
        self.view_generation += 1;
    }

    /// Opens a folder of the graph being edited and shows its inside.
    pub fn enter(&mut self, project: &mut Project, folder: NodeId) {
        self.leave_view();
        if project.enter(folder).is_ok() {
            self.selected = None;
        }
        let remembered = self.remembered.clone();
        self.rebuild(project, &remembered);
    }

    /// Moves the nodes into a new folder, which takes the place of the first of them.
    pub fn group(&mut self, project: &mut Project, nodes: &[NodeId]) {
        self.leave_view();
        let members: std::collections::BTreeSet<NodeId> = nodes.iter().copied().collect();
        let at = nodes
            .iter()
            .filter_map(|id| self.remembered.get(id))
            .fold((0.0, 0.0, 0), |(x, y, n), at| (x + at.x, y + at.y, n + 1));
        match project.group(&members, "Folder") {
            Ok(folder) => {
                if at.2 > 0 {
                    let count = at.2 as f32;
                    self.remembered.insert(
                        folder,
                        NodePosition {
                            x: at.0 / count,
                            y: at.1 / count,
                        },
                    );
                }
                self.selected = Some(folder);
                self.message = None;
            }
            Err(error) => self.message = Some(error.to_string()),
        }
        let remembered = self.remembered.clone();
        self.rebuild(project, &remembered);
    }

    /// Opens the definition of a function block and shows its inside.
    pub fn enter_block(&mut self, project: &mut Project, block: visioncore::BlockId) {
        self.leave_view();
        if project.enter_block(block).is_ok() {
            self.selected = None;
        }
        let remembered = self.remembered.clone();
        self.rebuild(project, &remembered);
    }

    /// Goes out to the folder at `depth` (0 is the top level).
    pub fn leave_to(&mut self, project: &mut Project, depth: usize) {
        self.leave_view();
        project.leave_to(depth);
        self.selected = None;
        let remembered = self.remembered.clone();
        self.rebuild(project, &remembered);
    }

    /// Keeps where the nodes of the graph on show sit, before another graph replaces it.
    fn leave_view(&mut self) {
        self.remembered = self.positions();
    }

    /// How many wires the view shows.
    #[must_use]
    pub fn wire_count(&self) -> usize {
        self.snarl.wires().count()
    }

    /// Adds a node for a tool to the project and draws it in the next free place of the grid.
    ///
    /// # Errors
    ///
    /// [`crate::EditError::Unknown`] when there is no such tool.
    pub fn add_tool(
        &mut self,
        project: &mut Project,
        tool_id: &str,
    ) -> Result<NodeId, crate::EditError> {
        let node = project.add_tool(tool_id)?;
        // A grid of three columns, which is what the editor shows at first, filled from the top so
        // the new node is in view while there is room.
        // The first place no node is near: a node with a picture under it is about 170 tall.
        let taken: Vec<Pos2> = self
            .snarl
            .nodes_pos_ids()
            .map(|(_, position, _)| position)
            .collect();
        let place = |slot: usize| {
            Pos2::new(
                self.view_origin.x + 20.0 + 230.0 * (slot % 3) as f32,
                self.view_origin.y + 60.0 + 90.0 * ((slot / 3) % 12) as f32,
            )
        };
        let free = |at: Pos2| {
            taken
                .iter()
                .all(|other| (other.x - at.x).abs() >= 220.0 || (other.y - at.y).abs() >= 190.0)
        };
        let at = (0..36)
            .map(place)
            .find(|at| free(*at))
            .unwrap_or_else(|| place(taken.len()));
        self.snarl.insert_node(at, node);
        self.selected = Some(node);
        Ok(node)
    }

    /// Where each node is, so a layout can be saved.
    #[must_use]
    pub fn positions(&self) -> BTreeMap<NodeId, NodePosition> {
        let mut all = self.remembered.clone();
        all.extend(
            self.snarl
                .nodes_pos_ids()
                .filter(|(_, _, id)| **id != PINS_IN && **id != PINS_OUT)
                .map(|(_, position, id)| {
                    (
                        *id,
                        NodePosition {
                            x: position.x,
                            y: position.y,
                        },
                    )
                }),
        );
        all
    }

    /// The path of open folders above the editor, when one is open: each name goes back out to it.
    pub(crate) fn show_path(&mut self, ui: &mut Ui, project: &mut Project) {
        let names = project.scope_names();
        if names.is_empty() {
            return;
        }
        let mut go: Option<usize> = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Top level").clicked() {
                go = Some(0);
            }
            for (index, name) in names.iter().enumerate() {
                ui.label(">");
                if index + 1 == names.len() {
                    ui.strong(name);
                } else if ui.button(name).clicked() {
                    go = Some(index + 1);
                }
            }
        });
        if let Some(depth) = go {
            self.leave_to(project, depth);
        }
    }

    /// Puts the nodes that were moved on the crossings of the grid, when snapping is on. A drag
    /// is followed in `snap_free` without the rounding, so a slow drag still moves the node from
    /// one crossing to the next.
    fn snap_nodes(&mut self, editor: &crate::EditorPrefs) {
        if !editor.snap {
            self.snap_seen.clear();
            self.snap_free.clear();
            return;
        }
        let ids: Vec<SnarlId> = self.snarl.node_ids().map(|(id, _)| id).collect();
        for id in ids {
            let Some(node) = self.snarl.get_node_info_mut(id) else {
                continue;
            };
            let free = match (self.snap_seen.get(&id), self.snap_free.get(&id)) {
                (Some(seen), Some(free)) => *free + (node.pos - *seen),
                _ => node.pos,
            };
            let snapped = editor.snapped(free);
            node.pos = snapped;
            self.snap_seen.insert(id, snapped);
            self.snap_free.insert(id, free);
        }
    }

    /// The node whose frame was clicked or dragged in this frame. egui-snarl selects a node on a
    /// click only with Shift, so the frame's own response is read back by the id it gives it.
    fn node_under_click(&self, ui: &Ui, editor_id: egui::Id) -> Option<NodeId> {
        self.snarl.node_ids().find_map(|(snarl_id, node)| {
            let frame = editor_id.with(("snarl-node", snarl_id)).with("frame");
            let response = ui.ctx().read_response(frame)?;
            (response.clicked_by(egui::PointerButton::Primary)
                || response.drag_started_by(egui::PointerButton::Primary))
            .then_some(*node)
        })
    }

    /// Draws the editor.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        project: &mut Project,
        last_run: &LastRun,
        controls: &crate::Controls,
        editor: &crate::EditorPrefs,
        previews: &crate::previews::NodePreviews,
    ) {
        if self.pins_seen != pins_signature(project) {
            self.leave_view();
            let remembered = self.remembered.clone();
            self.rebuild(project, &remembered);
        }
        self.show_path(ui, project);
        let depth = project.depth();
        let mut clicked: Option<NodeId> = None;
        let mut open: Option<NodeId> = None;
        let mut open_block: Option<visioncore::BlockId> = None;
        let mut group = false;
        let editor_id = ui
            .scope_id()
            .with(("studio-node-editor", depth, self.view_generation));
        let selection: Vec<NodeId> = SnarlWidget::new()
            .id(editor_id)
            .get_selected_nodes(ui)
            .iter()
            .filter_map(|selected| self.snarl.get_node(*selected).copied())
            .filter(|id| *id != PINS_IN && *id != PINS_OUT)
            .collect();
        if !self.requests.is_empty() {
            self.do_requests(ui, project, editor_id, &selection);
        }
        let mut viewer = Viewer {
            project,
            timings: last_run.timings,
            tag_values: last_run.tag_values,
            breakpoints: &self.breakpoints,
            paused: self.paused.as_deref(),
            message: &mut self.message,
            clicked: &mut clicked,
            open: &mut open,
            open_block: &mut open_block,
            selection: &selection,
            current: self.selected,
            outline: egui::Stroke::new(2.0, ui.visuals().selection.stroke.color),
            group: &mut group,
            previews: editor.previews.then_some(previews),
        };
        let grid = egui_snarl::ui::Grid::new(egui::vec2(editor.spacing(), editor.spacing()), 0.0);
        let style = SnarlStyle {
            drag_pan_buttons: Some(controls.pan_bits()),
            scroll_zooms: Some(controls.wheel_zooms()),
            bg_pattern: match editor.background {
                crate::Background::None => None,
                crate::Background::Grid => Some(BackgroundPattern::Grid(grid)),
                crate::Background::Points => Some(BackgroundPattern::Points(grid)),
            },
            bg_pattern_stroke: Some(ui.visuals().widgets.noninteractive.bg_stroke),
            ..SnarlStyle::new()
        };
        let widget = || SnarlWidget::new().id(editor_id).style(style);
        self.view_origin = ui.max_rect().min;
        self.hovered = ui.rect_contains_pointer(ui.max_rect());
        widget().show(&mut self.snarl, &mut viewer, ui);
        self.snap_nodes(editor);
        let dragging = ui.input(|input| input.pointer.any_down());
        self.keep_bends(project, editor, dragging);
        if clicked.is_none() {
            clicked = self.node_under_click(ui, editor_id);
        }
        if let Some(folder) = open {
            self.enter(project, folder);
            return;
        }
        if let Some(block) = open_block {
            self.enter_block(project, block);
            return;
        }
        if group {
            self.group(project, &selection);
            return;
        }
        // The properties pane follows a click on a node's title, or a selection by rectangle.
        if clicked.is_some() {
            self.selected = clicked;
        } else if let Some(first) = widget().get_selected_nodes(ui).first() {
            self.selected = self.snarl.get_node(*first).copied();
        }
        if self
            .selected
            .is_some_and(|id| !project.graph().nodes.contains_key(&id))
        {
            self.selected = None;
        }
        if let Some(message) = &self.message {
            ui.colored_label(Color32::from_rgb(0xff, 0xb4, 0xa8), message);
        }
    }
}

impl Default for GraphEditor {
    fn default() -> Self {
        Self::new()
    }
}

/// The color of a wire and its pins: one hue per kind of value.
#[must_use]
pub fn type_color(port: &PortType) -> Color32 {
    match port {
        PortType::Image => Color32::from_rgb(0x6e, 0xa8, 0xfe),
        PortType::Bool => Color32::from_rgb(0xe0, 0x7a, 0x7a),
        PortType::Integer(_) | PortType::Real | PortType::LReal => {
            Color32::from_rgb(0x7a, 0xd0, 0x8a)
        }
        PortType::Text => Color32::from_rgb(0xd8, 0xb0, 0x6a),
        PortType::List(_) => Color32::from_rgb(0xb0, 0x8a, 0xe0),
        _ => Color32::from_rgb(0xe0, 0xc0, 0x60),
    }
}

/// A number that changes when the pins of any node of the open graph, or of the open folder,
/// change.
fn pins_signature(project: &Project) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    project.depth().hash(&mut hasher);
    for (id, node) in &project.graph().nodes {
        id.hash(&mut hasher);
        if let Some(ports) = project.ports_of(node) {
            format!("{ports:?}").hash(&mut hasher);
        }
    }
    for id in [PINS_IN, PINS_OUT] {
        if let Some(ports) = node_ports(project, id) {
            format!("{ports:?}").hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// The ports of a node of the open graph, or of the stand-ins for the folder's pins.
fn node_ports(project: &Project, id: NodeId) -> Option<Ports> {
    if id == PINS_IN || id == PINS_OUT {
        let body = project.scope_pins()?;
        let pins = |pins: &[visioncore::Pin]| -> Vec<(String, PortType)> {
            pins.iter()
                .map(|pin| (pin.name.clone(), pin.port_type.clone()))
                .collect()
        };
        return Some(if id == PINS_IN {
            Ports {
                inputs: Vec::new(),
                outputs: pins(&body.inputs),
            }
        } else {
            Ports {
                inputs: pins(&body.outputs),
                outputs: Vec::new(),
            }
        });
    }
    project.ports_of(project.graph().nodes.get(&id)?)
}

/// The longest side of a node's picture on screen, in points.
const PREVIEW_SIDE: f32 = 96.0;

struct Viewer<'a> {
    project: &'a mut Project,
    timings: &'a crate::Timings,
    /// The tag values of the last run, for the outputs that write to a tag.
    tag_values: &'a BTreeMap<visioncore::TagId, tool_api::Value>,
    breakpoints: &'a std::collections::BTreeSet<NodeId>,
    paused: Option<&'a [NodeId]>,
    message: &'a mut Option<String>,
    /// The node whose title was clicked in this frame.
    clicked: &'a mut Option<NodeId>,
    /// The folder the user asked to open in this frame.
    open: &'a mut Option<NodeId>,
    /// The function block definition the user asked to open in this frame.
    open_block: &'a mut Option<visioncore::BlockId>,
    /// The nodes that are selected, for the menu that groups them.
    selection: &'a [NodeId],
    /// The node whose properties show: it is outlined like the selected nodes.
    current: Option<NodeId>,
    /// The outline of a selected node.
    outline: egui::Stroke,
    /// Set when the user asked to group the selected nodes into a folder.
    group: &'a mut bool,
    /// The pictures under the nodes, or none when the user hid them.
    previews: Option<&'a crate::previews::NodePreviews>,
}

impl Viewer<'_> {
    /// The type of a pin of a node of the view, none for the stand-in pin nodes of a folder.
    fn pin_type(
        &self,
        snarl: &Snarl<NodeId>,
        node: SnarlId,
        index: usize,
        output: bool,
    ) -> Option<PortType> {
        let ports = node_ports(self.project, self.job_node(snarl, node)?)?;
        let list = if output {
            &ports.outputs
        } else {
            &ports.inputs
        };
        list.get(index).map(|(_, port_type)| port_type.clone())
    }

    /// Adds the tool of `socket` at `pos` and wires it to the pin the wire came from.
    fn add_and_wire(
        &mut self,
        snarl: &mut Snarl<NodeId>,
        pos: Pos2,
        socket: &studio_core::ToolSocket,
        from_output: Option<OutPinId>,
        from_input: Option<InPinId>,
    ) {
        let Ok(new_node) = self.project.add_tool(&socket.tool) else {
            return;
        };
        let new_pin = |names: Vec<String>| names.iter().position(|name| *name == socket.port);
        let Some(ports) = node_ports(self.project, new_node) else {
            return;
        };
        let added = snarl.insert_node(pos, new_node);
        let result = if let Some(out) = from_output {
            let (Some(source), Some(index)) = (
                self.job_node(snarl, out.node),
                new_pin(ports.inputs.iter().map(|(name, _)| name.clone()).collect()),
            ) else {
                return;
            };
            let Some(output_name) = node_ports(self.project, source)
                .and_then(|ports| ports.outputs.get(out.output).map(|(name, _)| name.clone()))
            else {
                return;
            };
            self.project
                .connect(source, &output_name, new_node, &socket.port)
                .map(|()| {
                    snarl.connect(
                        out,
                        InPinId {
                            node: added,
                            input: index,
                        },
                    );
                })
        } else if let Some(input) = from_input {
            let (Some(target), Some(index)) = (
                self.job_node(snarl, input.node),
                new_pin(ports.outputs.iter().map(|(name, _)| name.clone()).collect()),
            ) else {
                return;
            };
            let Some(input_name) = node_ports(self.project, target)
                .and_then(|ports| ports.inputs.get(input.input).map(|(name, _)| name.clone()))
            else {
                return;
            };
            self.project
                .connect(new_node, &socket.port, target, &input_name)
                .map(|()| {
                    snarl.drop_inputs(input);
                    snarl.connect(
                        OutPinId {
                            node: added,
                            output: index,
                        },
                        input,
                    );
                })
        } else {
            return;
        };
        if let Err(error) = result {
            // The wire does not fit after all (the pin of a folder, say): no node is left over.
            self.project.remove_node(new_node);
            snarl.remove_node(added);
            *self.message = Some(error.to_string());
        }
    }

    /// Whether the scan is stopped before this node, or before something inside it: a folder shows
    /// the arrow while the scan waits at a node within it.
    fn is_paused_at(&self, id: NodeId) -> bool {
        let Some(path) = self.paused else {
            return false;
        };
        if self.project.open_block().is_some() {
            // The definition is shared by its instances, whose ids come first in the path.
            return path.last() == Some(&id);
        }
        let scope = self.project.scope();
        path.len() > scope.len() && path[..scope.len()] == *scope && path[scope.len()] == id
    }

    fn job_node(&self, snarl: &Snarl<NodeId>, id: SnarlId) -> Option<NodeId> {
        snarl.get_node(id).copied()
    }

    /// What shows next to an output: the value of the tag the output writes to, or else the
    /// output's value in the last scan. Images have no short form and show nothing.
    fn output_text(&self, snarl: &Snarl<NodeId>, pin: OutPinId, output: &str) -> Option<String> {
        let id = self.job_node(snarl, pin.node)?;
        if let Some(tag) = self
            .project
            .graph()
            .nodes
            .get(&id)
            .and_then(|node| node.writes.get(output))
        {
            return Some(
                self.tag_values
                    .get(tag)
                    .map_or_else(|| "-".to_owned(), tool_api::Value::summary),
            );
        }
        self.timings
            .at(
                self.project.scope(),
                self.project.open_block().is_some(),
                &id,
            )?
            .shown
            .get(output)
            .cloned()
    }

    /// What the two ends of a wire are.
    fn ends(&self, snarl: &Snarl<NodeId>, from: OutPinId, to: InPinId) -> Option<(End, End)> {
        let source = self.job_node(snarl, from.node)?;
        let target = self.job_node(snarl, to.node)?;
        let output = node_ports(self.project, source)?
            .outputs
            .get(from.output)?
            .0
            .clone();
        let input = node_ports(self.project, target)?
            .inputs
            .get(to.input)?
            .0
            .clone();
        Some((
            if source == PINS_IN {
                End::Pin(output)
            } else {
                End::Port(source, output)
            },
            if target == PINS_OUT {
                End::Pin(input)
            } else {
                End::Port(target, input)
            },
        ))
    }

    /// Takes away the wire into the input that `to` ends in.
    fn cut(&mut self, target: End) {
        match target {
            End::Port(node, input) => self.project.disconnect(node, &input),
            End::Pin(pin) => self.project.disconnect_output_pin(&pin),
        }
    }
}

impl SnarlViewer<NodeId> for Viewer<'_> {
    fn title(&mut self, node: &NodeId) -> String {
        if *node == PINS_IN {
            return "Inputs".to_owned();
        }
        if *node == PINS_OUT {
            return "Outputs".to_owned();
        }
        self.project
            .graph()
            .nodes
            .get(node)
            .map_or_else(|| "?".to_owned(), |node| node.name.clone())
    }

    fn node_frame(
        &mut self,
        default: egui::Frame,
        node: SnarlId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        snarl: &Snarl<NodeId>,
    ) -> egui::Frame {
        match self.job_node(snarl, node) {
            Some(id) if self.current == Some(id) || self.selection.contains(&id) => {
                default.stroke(self.outline)
            }
            _ => default,
        }
    }

    fn show_header(
        &mut self,
        node: SnarlId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut Ui,
        snarl: &mut Snarl<NodeId>,
    ) {
        let Some(id) = self.job_node(snarl, node) else {
            return;
        };
        let title = self.title(&id);
        if id == PINS_IN || id == PINS_OUT {
            ui.label(title);
            return;
        }
        // A breakpoint is a red ring; a scan stopped before the node adds a yellow arrow.
        if self.breakpoints.contains(&id) {
            let (ring, _) = ui.allocate_exact_size(egui::Vec2::splat(10.0), egui::Sense::hover());
            ui.painter().circle_stroke(
                ring.center(),
                4.5,
                egui::Stroke::new(1.5, Color32::from_rgb(0xff, 0x5a, 0x5a)),
            );
        }
        if self.is_paused_at(id) {
            let (arrow, _) = ui.allocate_exact_size(egui::Vec2::splat(10.0), egui::Sense::hover());
            let c = arrow.center();
            ui.painter().add(egui::Shape::convex_polygon(
                vec![
                    c + egui::vec2(-3.0, -4.5),
                    c + egui::vec2(4.5, 0.0),
                    c + egui::vec2(-3.0, 4.5),
                ],
                Color32::from_rgb(0xe0, 0xc0, 0x60),
                egui::Stroke::NONE,
            ));
        }
        // A dot in the color of the node's status in the last scan; the time is in the hover text
        // and
        // the Timings pane, so the header does not grow.
        if let Some(timing) = self.timings.at(
            self.project.scope(),
            self.project.open_block().is_some(),
            &id,
        ) {
            let (dot, _) = ui.allocate_exact_size(egui::Vec2::splat(8.0), egui::Sense::hover());
            ui.painter().circle_filled(
                dot.center(),
                4.0,
                crate::timings::status_color(&timing.status),
            );
        }
        let label = egui::Label::new(title)
            .selectable(false)
            .sense(egui::Sense::click());
        let response = ui.add(label);
        if response.clicked() {
            *self.clicked = Some(id);
        }
        let is_folder = self
            .project
            .graph()
            .nodes
            .get(&id)
            .is_some_and(|node| matches!(node.kind, NodeKind::Folder(_)));
        if is_folder && ui.small_button("Open").clicked() {
            *self.open = Some(id);
        }
        let instance_of = self
            .project
            .graph()
            .nodes
            .get(&id)
            .and_then(|node| match &node.kind {
                NodeKind::Block(instance) => Some(instance.block),
                _ => None,
            });
        if let Some(block) = instance_of
            && ui.small_button("Open").clicked()
        {
            *self.open_block = Some(block);
        }
        if let Some(timing) = self.timings.at(
            self.project.scope(),
            self.project.open_block().is_some(),
            &id,
        ) {
            let ms = timing.duration.as_secs_f64() * 1000.0;
            response.on_hover_text(match &timing.status {
                visioncore::NodeStatus::Failed(message) => format!("Failed: {message}"),
                visioncore::NodeStatus::Skipped => "Skipped: an input has no value".to_owned(),
                visioncore::NodeStatus::Disabled => "Disabled".to_owned(),
                visioncore::NodeStatus::Ok => format!("{ms:.2} ms"),
            });
        }
    }

    fn inputs(&mut self, node: &NodeId) -> usize {
        node_ports(self.project, *node).map_or(0, |ports| ports.inputs.len())
    }

    fn outputs(&mut self, node: &NodeId) -> usize {
        node_ports(self.project, *node).map_or(0, |ports| ports.outputs.len())
    }

    fn has_footer(&mut self, node: &NodeId) -> bool {
        self.previews
            .is_some_and(|previews| previews.get(*node).is_some())
    }

    fn show_footer(
        &mut self,
        node: SnarlId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut Ui,
        snarl: &mut Snarl<NodeId>,
    ) {
        let texture = self
            .job_node(snarl, node)
            .and_then(|id| self.previews?.get(id));
        if let Some(texture) = texture {
            let size = texture.size_vec2();
            let scale = PREVIEW_SIDE / size.max_elem();
            ui.add(egui::Image::new(texture).fit_to_exact_size(size * scale));
        }
    }

    fn show_input(
        &mut self,
        pin: &InPin,
        ui: &mut Ui,
        snarl: &mut Snarl<NodeId>,
    ) -> impl egui_snarl::ui::SnarlPin + 'static {
        let port = self
            .job_node(snarl, pin.id.node)
            .and_then(|id| node_ports(self.project, id))
            .and_then(|ports| ports.inputs.get(pin.id.input).cloned());
        match port {
            Some((name, port_type)) => {
                ui.label(&name);
                PinInfo::circle().with_fill(type_color(&port_type))
            }
            None => PinInfo::circle(),
        }
    }

    fn show_output(
        &mut self,
        pin: &OutPin,
        ui: &mut Ui,
        snarl: &mut Snarl<NodeId>,
    ) -> impl egui_snarl::ui::SnarlPin + 'static {
        let port = self
            .job_node(snarl, pin.id.node)
            .and_then(|id| node_ports(self.project, id))
            .and_then(|ports| ports.outputs.get(pin.id.output).cloned());
        match port {
            Some((name, port_type)) => {
                ui.label(&name);
                if let Some(text) = self.output_text(snarl, pin.id, &name) {
                    // Next to the pin, outside the node: the layer's painter is not clipped
                    // to the node.
                    let at = ui.max_rect().right_center() + egui::vec2(18.0, 0.0);
                    let painter = ui.ctx().layer_painter(ui.layer_id());
                    let galley = painter.layout_no_wrap(
                        text,
                        egui::FontId::monospace(12.0),
                        ui.visuals().text_color(),
                    );
                    let rect = egui::Align2::LEFT_CENTER.anchor_size(at, galley.size());
                    painter.rect_filled(
                        rect.expand(2.0),
                        3.0,
                        ui.visuals().extreme_bg_color.gamma_multiply(0.85),
                    );
                    painter.galley(rect.min, galley, ui.visuals().text_color());
                }
                PinInfo::circle().with_fill(type_color(&port_type))
            }
            None => PinInfo::circle(),
        }
    }

    fn connect(&mut self, from: &OutPin, to: &InPin, snarl: &mut Snarl<NodeId>) {
        let Some((source, target)) = self.ends(snarl, from.id, to.id) else {
            return;
        };
        let result = match (source, target) {
            (End::Port(node, output), End::Port(to_node, input)) => {
                self.project.connect(node, &output, to_node, &input)
            }
            (End::Pin(pin), End::Port(to_node, input)) => {
                self.project.connect_pin(&pin, to_node, &input)
            }
            (End::Port(node, output), End::Pin(pin)) => {
                self.project.connect_output_pin(node, &output, &pin)
            }
            (End::Pin(_), End::Pin(_)) => Err(crate::EditError::Unknown(
                "a node between the input and the output pin".to_owned(),
            )),
        };
        match result {
            Ok(()) => {
                // An input has one source.
                snarl.drop_inputs(to.id);
                snarl.connect(from.id, to.id);
                *self.message = None;
            }
            Err(error) => *self.message = Some(error.to_string()),
        }
    }

    fn disconnect(&mut self, from: &OutPin, to: &InPin, snarl: &mut Snarl<NodeId>) {
        if let Some((_, target)) = self.ends(snarl, from.id, to.id) {
            self.cut(target);
        }
        snarl.disconnect(from.id, to.id);
    }

    fn drop_inputs(&mut self, pin: &InPin, snarl: &mut Snarl<NodeId>) {
        for remote in &pin.remotes {
            if let Some((_, target)) = self.ends(snarl, *remote, pin.id) {
                self.cut(target);
            }
        }
        snarl.drop_inputs(pin.id);
    }

    fn has_graph_menu(&mut self, _pos: Pos2, _snarl: &mut Snarl<NodeId>) -> bool {
        true
    }

    fn show_graph_menu(&mut self, pos: Pos2, ui: &mut Ui, snarl: &mut Snarl<NodeId>) {
        if ui.button("Add a script").clicked() {
            let node = self.project.add_script("Script");
            snarl.insert_node(pos, node);
            ui.close();
        }
        if ui.button("Add a folder").clicked() {
            let node = self.project.add_folder("Folder");
            snarl.insert_node(pos, node);
            ui.close();
        }
        // A function block holds no function blocks, so inside a definition there is no way to
        // add an instance.
        if self.project.open_block().is_none() {
            if ui.button("New function block").clicked() {
                let block = self.project.add_block("Function block");
                *self.open_block = Some(block);
                ui.close();
            }
            let blocks: Vec<_> = self
                .project
                .job
                .blocks
                .values()
                .map(|block| (block.id, block.name.clone()))
                .collect();
            if !blocks.is_empty() {
                ui.menu_button("Add a function block", |ui| {
                    for (id, name) in blocks {
                        if ui.button(name).clicked() {
                            if let Ok(node) = self.project.add_block_instance(id) {
                                snarl.insert_node(pos, node);
                            }
                            ui.close();
                        }
                    }
                });
            }
        }
        if ui
            .add_enabled(
                !self.selection.is_empty(),
                egui::Button::new("Group the selected nodes into a folder"),
            )
            .clicked()
        {
            *self.group = true;
            ui.close();
        }
        ui.separator();
        ui.label("Add a tool");
        let tools = crate::menu::tool_items(&self.project.tools);
        if let Some(id) = crate::menu::show_items(ui, &tools)
            && let Ok(node) = self.project.add_tool(&id)
        {
            snarl.insert_node(pos, node);
        }
    }

    fn has_dropped_wire_menu(&mut self, _src_pins: AnyPins, _snarl: &mut Snarl<NodeId>) -> bool {
        true
    }

    /// A wire let go on the canvas: the tools it can plug into (or, from an input, the tools that
    /// can feed it), grouped by category. Choosing one adds the node there and wires it up.
    fn show_dropped_wire_menu(
        &mut self,
        pos: Pos2,
        ui: &mut Ui,
        src_pins: AnyPins,
        snarl: &mut Snarl<NodeId>,
    ) {
        let (from_output, from_input) = match src_pins {
            AnyPins::Out(pins) => (pins.first().copied(), None),
            AnyPins::In(pins) => (None, pins.first().copied()),
        };
        // The type of the pin the wire came from, and the tools that fit it.
        let (port_type, sockets) = if let Some(pin) = from_output {
            let Some(port_type) = self.pin_type(snarl, pin.node, pin.output, true) else {
                ui.label("This pin has no wire to continue.");
                return;
            };
            (port_type.clone(), self.project.tools_with_input(&port_type))
        } else if let Some(pin) = from_input {
            let Some(port_type) = self.pin_type(snarl, pin.node, pin.input, false) else {
                ui.label("This pin has no wire to continue.");
                return;
            };
            (
                port_type.clone(),
                self.project.tools_with_output(&port_type),
            )
        } else {
            return;
        };
        ui.label(format!("Add a tool that takes or gives {port_type}"));
        if sockets.is_empty() {
            ui.weak("No tool fits.");
            return;
        }
        let mut by_category: std::collections::BTreeMap<&str, Vec<&studio_core::ToolSocket>> =
            std::collections::BTreeMap::new();
        for socket in &sockets {
            by_category
                .entry(&socket.category)
                .or_default()
                .push(socket);
        }
        for (category, group) in by_category {
            ui.menu_button(category, |ui| {
                for socket in group {
                    let label = format!("{}  ({})", socket.name, socket.port);
                    if ui.button(label).clicked() {
                        self.add_and_wire(snarl, pos, socket, from_output, from_input);
                        ui.close();
                    }
                }
            });
        }
    }

    fn has_node_menu(&mut self, node: &NodeId) -> bool {
        *node != PINS_IN && *node != PINS_OUT
    }

    fn show_node_menu(
        &mut self,
        node: SnarlId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut Ui,
        snarl: &mut Snarl<NodeId>,
    ) {
        if ui.button("Delete").clicked() {
            if let Some(id) = self.job_node(snarl, node) {
                self.project.remove_node(id);
            }
            snarl.remove_node(node);
            ui.close();
        }
    }
}

/// Keeps the compiler honest about the egui type used in signatures above.
const _: fn(&egui::Context) = |_| {};

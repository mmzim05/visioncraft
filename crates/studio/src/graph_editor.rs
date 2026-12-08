//! The node editor: a view of the project's graph, built on `egui-snarl`.
//!
//! The project's job is the truth. The snarl graph only holds what the widget needs: which
//! node sits where, and which pins are wired. Every change goes through [`Project`] first and
//! is copied into the snarl graph when the project accepts it.

use std::collections::BTreeMap;

use eframe::egui::{self, Color32, Pos2, Ui};
use egui_snarl::ui::{PinInfo, SnarlViewer, SnarlWidget};
use egui_snarl::{InPin, InPinId, NodeId as SnarlId, OutPin, OutPinId, Snarl};
use tool_api::PortType;
use visioncore::{Binding, NodeId, NodeKind};

use crate::project::Project;

/// The node editor's state.
pub struct GraphEditor {
    snarl: Snarl<NodeId>,
    /// The last thing that went wrong, such as a wire between two types that do not match.
    pub message: Option<String>,
    /// The node the user selected last.
    pub selected: Option<NodeId>,
    /// The nodes a scan stops before.
    pub breakpoints: std::collections::BTreeSet<NodeId>,
    /// The node a running scan is stopped before.
    pub paused: Option<NodeId>,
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
        }
    }

    /// Builds the view from the project: a node for each node of the job, at the given position
    /// or in a row, and a wire for each wire binding.
    pub fn rebuild(&mut self, project: &Project, positions: &BTreeMap<NodeId, Pos2>) {
        self.snarl = Snarl::new();
        let mut placed: BTreeMap<NodeId, SnarlId> = BTreeMap::new();
        for (index, (id, _)) in project.job.graph.nodes.iter().enumerate() {
            let at = positions
                .get(id)
                .copied()
                .unwrap_or_else(|| Pos2::new(20.0 + 150.0 * index as f32, 60.0));
            placed.insert(*id, self.snarl.insert_node(at, *id));
        }
        for (id, node) in &project.job.graph.nodes {
            let (Some(descriptor), NodeKind::Tool(tool)) =
                (project.descriptor_of(node), &node.kind)
            else {
                continue;
            };
            for (input, binding) in &tool.inputs {
                let Binding::Wire {
                    node: source,
                    output,
                } = binding
                else {
                    continue;
                };
                let source_node = project.job.graph.nodes.get(source);
                let source_descriptor = source_node.and_then(|node| project.descriptor_of(node));
                let from = source_descriptor
                    .and_then(|d| d.outputs.iter().position(|port| &port.name == output));
                let to = descriptor
                    .inputs
                    .iter()
                    .position(|port| &port.name == input);
                if let (Some(from_node), Some(to_node), Some(from), Some(to)) =
                    (placed.get(source), placed.get(id), from, to)
                {
                    self.snarl.connect(
                        OutPinId {
                            node: *from_node,
                            output: from,
                        },
                        InPinId {
                            node: *to_node,
                            input: to,
                        },
                    );
                }
            }
        }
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
        // A grid of three columns and three rows, which is what the editor shows at first, so the
        // new node is always in view.
        let slot = self.snarl.nodes_pos_ids().count();
        let (column, row) = (slot % 3, (slot / 3) % 3);
        let at = Pos2::new(20.0 + 150.0 * column as f32, 60.0 + 90.0 * row as f32);
        self.snarl.insert_node(at, node);
        self.selected = Some(node);
        Ok(node)
    }

    /// Where each node is, so a layout can be saved.
    #[must_use]
    pub fn positions(&self) -> BTreeMap<NodeId, Pos2> {
        self.snarl
            .nodes_pos_ids()
            .map(|(_, position, id)| (*id, position))
            .collect()
    }

    /// Draws the editor.
    pub fn show(&mut self, ui: &mut Ui, project: &mut Project, timings: &crate::Timings) {
        let mut clicked: Option<NodeId> = None;
        let mut viewer = Viewer {
            project,
            timings,
            breakpoints: &self.breakpoints,
            paused: self.paused,
            message: &mut self.message,
            clicked: &mut clicked,
        };
        let widget = || SnarlWidget::new().id_salt("studio-node-editor");
        widget().show(&mut self.snarl, &mut viewer, ui);
        // The properties pane follows a click on a node's title, or a selection by rectangle.
        if clicked.is_some() {
            self.selected = clicked;
        } else if let Some(first) = widget().get_selected_nodes(ui).first() {
            self.selected = self.snarl.get_node(*first).copied();
        }
        if self
            .selected
            .is_some_and(|id| !project.job.graph.nodes.contains_key(&id))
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

struct Viewer<'a> {
    project: &'a mut Project,
    timings: &'a crate::Timings,
    breakpoints: &'a std::collections::BTreeSet<NodeId>,
    paused: Option<NodeId>,
    message: &'a mut Option<String>,
    /// The node whose title was clicked in this frame.
    clicked: &'a mut Option<NodeId>,
}

impl Viewer<'_> {
    fn job_node(&self, snarl: &Snarl<NodeId>, id: SnarlId) -> Option<NodeId> {
        snarl.get_node(id).copied()
    }

    /// The names of the output and input a wire joins.
    fn pin_names(
        &self,
        snarl: &Snarl<NodeId>,
        from: OutPinId,
        to: InPinId,
    ) -> Option<(NodeId, String, NodeId, String)> {
        let (source, target) = (
            self.job_node(snarl, from.node)?,
            self.job_node(snarl, to.node)?,
        );
        let output = self
            .project
            .descriptor_of(self.project.job.graph.nodes.get(&source)?)?
            .outputs
            .get(from.output)?
            .name
            .clone();
        let input = self
            .project
            .descriptor_of(self.project.job.graph.nodes.get(&target)?)?
            .inputs
            .get(to.input)?
            .name
            .clone();
        Some((source, output, target, input))
    }
}

impl SnarlViewer<NodeId> for Viewer<'_> {
    fn title(&mut self, node: &NodeId) -> String {
        self.project
            .job
            .graph
            .nodes
            .get(node)
            .map_or_else(|| "?".to_owned(), |node| node.name.clone())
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
        // A breakpoint is a red ring; a scan stopped before the node adds a yellow arrow.
        if self.breakpoints.contains(&id) {
            let (ring, _) = ui.allocate_exact_size(egui::Vec2::splat(10.0), egui::Sense::hover());
            ui.painter().circle_stroke(
                ring.center(),
                4.5,
                egui::Stroke::new(1.5, Color32::from_rgb(0xff, 0x5a, 0x5a)),
            );
        }
        if self.paused == Some(id) {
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
        // A dot in the color of the node's status in the last scan; the time is in the hover text and
        // the Timings pane, so the header does not grow.
        if let Some(timing) = self.timings.of(&id) {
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
        if let Some(timing) = self.timings.of(&id) {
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
        self.project
            .job
            .graph
            .nodes
            .get(node)
            .and_then(|node| self.project.descriptor_of(node))
            .map_or(0, |descriptor| descriptor.inputs.len())
    }

    fn outputs(&mut self, node: &NodeId) -> usize {
        self.project
            .job
            .graph
            .nodes
            .get(node)
            .and_then(|node| self.project.descriptor_of(node))
            .map_or(0, |descriptor| descriptor.outputs.len())
    }

    fn show_input(
        &mut self,
        pin: &InPin,
        ui: &mut Ui,
        snarl: &mut Snarl<NodeId>,
    ) -> impl egui_snarl::ui::SnarlPin + 'static {
        let port = self
            .job_node(snarl, pin.id.node)
            .and_then(|id| self.project.job.graph.nodes.get(&id))
            .and_then(|node| self.project.descriptor_of(node))
            .and_then(|descriptor| descriptor.inputs.get(pin.id.input).cloned());
        match port {
            Some(port) => {
                ui.label(&port.name);
                PinInfo::circle().with_fill(type_color(&port.port_type))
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
            .and_then(|id| self.project.job.graph.nodes.get(&id))
            .and_then(|node| self.project.descriptor_of(node))
            .and_then(|descriptor| descriptor.outputs.get(pin.id.output).cloned());
        match port {
            Some(port) => {
                ui.label(&port.name);
                PinInfo::circle().with_fill(type_color(&port.port_type))
            }
            None => PinInfo::circle(),
        }
    }

    fn connect(&mut self, from: &OutPin, to: &InPin, snarl: &mut Snarl<NodeId>) {
        let Some((source, output, target, input)) = self.pin_names(snarl, from.id, to.id) else {
            return;
        };
        match self.project.connect(source, &output, target, &input) {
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
        if let Some((_, _, target, input)) = self.pin_names(snarl, from.id, to.id) {
            self.project.disconnect(target, &input);
        }
        snarl.disconnect(from.id, to.id);
    }

    fn drop_inputs(&mut self, pin: &InPin, snarl: &mut Snarl<NodeId>) {
        for remote in &pin.remotes {
            if let Some((_, _, target, input)) = self.pin_names(snarl, *remote, pin.id) {
                self.project.disconnect(target, &input);
            }
        }
        snarl.drop_inputs(pin.id);
    }

    fn has_graph_menu(&mut self, _pos: Pos2, _snarl: &mut Snarl<NodeId>) -> bool {
        true
    }

    fn show_graph_menu(&mut self, pos: Pos2, ui: &mut Ui, snarl: &mut Snarl<NodeId>) {
        ui.label("Add a tool");
        let mut by_category: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        for descriptor in self.project.tools.descriptors() {
            by_category
                .entry(descriptor.category.clone())
                .or_default()
                .push((descriptor.name.clone(), descriptor.id.clone()));
        }
        for (category, mut tools) in by_category {
            tools.sort();
            ui.menu_button(category, |ui| {
                for (name, id) in tools {
                    if ui.button(name).clicked() {
                        if let Ok(node) = self.project.add_tool(&id) {
                            snarl.insert_node(pos, node);
                        }
                        ui.close();
                    }
                }
            });
        }
    }

    fn has_node_menu(&mut self, _node: &NodeId) -> bool {
        true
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

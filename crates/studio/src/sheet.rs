//! The spreadsheet editor: another view of the program, modeled on a vision spreadsheet. A
//! function cell is a node, a result cell shows one output of a node, and a cell is chosen to be
//! changed from the bar above the grid. Where the cells are lives in the project's sheet (a file
//! next to the job), never in the job.

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Ui, Vec2};
use tool_api::PortType;
use visioncore::{Binding, CellPos, NodeId, NodeKind, Readout};

use crate::project::{EditError, Project};
use crate::timings::{Timings, status_color};

/// The width of a cell in points.
const CELL_WIDTH: f32 = 130.0;
/// The height of a cell in points.
const CELL_HEIGHT: f32 = 24.0;

impl Project {
    /// The readouts a tool's descriptor asks for: output, label and place relative to the function
    /// cell.
    fn default_readouts(&self, node: &visioncore::Node) -> Vec<(String, String, i32, i32)> {
        if let NodeKind::Script(script) = &node.kind {
            return script
                .output_pins
                .iter()
                .filter(|pin| pin.port_type != PortType::Image)
                .enumerate()
                .map(|(row, pin)| {
                    (
                        pin.name.clone(),
                        pin.name.clone(),
                        1,
                        i32::try_from(row).unwrap_or(0),
                    )
                })
                .collect();
        }
        let NodeKind::Tool(_) = &node.kind else {
            return Vec::new();
        };
        self.descriptor_of(node)
            .map(|descriptor| {
                descriptor
                    .sheet
                    .iter()
                    .map(|cell| (cell.output.clone(), cell.label.clone(), cell.dx, cell.dy))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Whether the cell is on the sheet and nothing is in it.
    fn cell_is_free(&self, at: Option<CellPos>) -> bool {
        at.is_some_and(|at| !self.sheet.occupied(at))
    }

    /// Puts a node's function cell at `at` with the result cells its tool asks for. A result
    /// cell whose place is taken or off the sheet is left out.
    fn place_node(&mut self, id: NodeId, at: CellPos) {
        let Some(node) = self.job.graph.nodes.get(&id).cloned() else {
            return;
        };
        self.sheet.cells.insert(id, at);
        for (output, label, dx, dy) in self.default_readouts(&node) {
            let place = at.offset(dx, dy);
            if self.cell_is_free(place)
                && let Some(place) = place
            {
                self.sheet.readouts.push(Readout {
                    at: place,
                    node: id,
                    output,
                    label,
                });
            }
        }
    }

    /// Whether a node's function cell and its default result cells fit with `row` as its row.
    fn fits_at(&self, node: &visioncore::Node, at: CellPos) -> bool {
        if self.sheet.occupied(at) {
            return false;
        }
        self.default_readouts(node).iter().all(|(_, _, dx, dy)| {
            at.offset(*dx, *dy)
                .is_none_or(|place| !self.sheet.occupied(place))
        })
    }

    /// Gives every node of the top level that has no function cell one: in column A, from the top,
    /// in the order the wires need (a node after the nodes it reads), the first rows where it and
    /// its result cells fit. Does nothing when every node has a cell.
    pub fn sheet_place_missing(&mut self) {
        let missing: Vec<NodeId> = self
            .job
            .graph
            .nodes
            .keys()
            .filter(|id| !self.sheet.cells.contains_key(id))
            .copied()
            .collect();
        if missing.is_empty() {
            return;
        }
        // The depth of a node is the longest chain of wires leading to it.
        let depth = |start: NodeId| {
            let mut level = 0_usize;
            let mut frontier = vec![start];
            let mut seen = std::collections::BTreeSet::new();
            while !frontier.is_empty() && level < self.job.graph.nodes.len() {
                let mut next = Vec::new();
                for id in frontier {
                    if !seen.insert((level, id)) {
                        continue;
                    }
                    if let Some(node) = self.job.graph.nodes.get(&id) {
                        next.extend(node.wire_sources());
                    }
                }
                if next.is_empty() {
                    break;
                }
                level += 1;
                frontier = next;
            }
            level
        };
        let mut ordered: Vec<(usize, String, NodeId)> = missing
            .iter()
            .filter_map(|id| {
                self.job
                    .graph
                    .nodes
                    .get(id)
                    .map(|node| (depth(*id), node.name.clone(), *id))
            })
            .collect();
        ordered.sort();
        for (_, _, id) in ordered {
            let Some(node) = self.job.graph.nodes.get(&id).cloned() else {
                continue;
            };
            let mut row = 0;
            while !self.fits_at(&node, CellPos::new(0, row)) {
                row += 1;
            }
            self.place_node(id, CellPos::new(0, row));
        }
    }

    /// Adds a node for a tool with its function cell at `at`.
    ///
    /// # Errors
    ///
    /// The cell is taken, or there is no such tool.
    pub fn sheet_add_tool(&mut self, tool_id: &str, at: CellPos) -> Result<NodeId, EditError> {
        if self.sheet.occupied(at) {
            return Err(EditError::Invalid(format!(
                "the cell {} is taken",
                at.name()
            )));
        }
        self.sheet_place_missing();
        let id = self.add_top_tool(tool_id)?;
        self.place_node(id, at);
        Ok(id)
    }

    /// Adds a result cell showing an output of a node.
    ///
    /// # Errors
    ///
    /// The cell is taken, or the node has no such output.
    pub fn sheet_add_readout(
        &mut self,
        node: NodeId,
        output: &str,
        at: CellPos,
    ) -> Result<(), EditError> {
        if self.sheet.occupied(at) {
            return Err(EditError::Invalid(format!(
                "the cell {} is taken",
                at.name()
            )));
        }
        let found = self
            .job
            .graph
            .nodes
            .get(&node)
            .ok_or_else(|| EditError::Unknown("the node".to_owned()))?;
        let ports = self
            .ports_of(found)
            .ok_or_else(|| EditError::Unknown("the node's ports".to_owned()))?;
        if !ports.outputs.iter().any(|(name, _)| name == output) {
            return Err(EditError::Unknown(format!("the output '{output}'")));
        }
        self.sheet.readouts.push(Readout {
            at,
            node,
            output: output.to_owned(),
            label: output.to_owned(),
        });
        Ok(())
    }

    /// Takes a result cell away.
    pub fn sheet_remove_readout(&mut self, index: usize) {
        if index < self.sheet.readouts.len() {
            self.sheet.readouts.remove(index);
        }
    }

    /// Moves a function cell, with its result cells, so the function cell is at `to`.
    ///
    /// # Errors
    ///
    /// The target is taken, or a result cell would leave the sheet.
    pub fn sheet_move(&mut self, node: NodeId, to: CellPos) -> Result<(), EditError> {
        let from = *self
            .sheet
            .cells
            .get(&node)
            .ok_or_else(|| EditError::Unknown("the cell".to_owned()))?;
        let (dx, dy) = (
            i32::try_from(i64::from(to.col) - i64::from(from.col)).unwrap_or(0),
            i32::try_from(i64::from(to.row) - i64::from(from.row)).unwrap_or(0),
        );
        let mine: Vec<usize> = self
            .sheet
            .readouts
            .iter()
            .enumerate()
            .filter(|(_, readout)| readout.node == node)
            .map(|(index, _)| index)
            .collect();
        let mut targets = vec![(None, to)];
        for index in &mine {
            let place = self.sheet.readouts[*index]
                .at
                .offset(dx, dy)
                .ok_or_else(|| {
                    EditError::Invalid("a result cell would leave the sheet".to_owned())
                })?;
            targets.push((Some(*index), place));
        }
        // Each target must be free, or be one of the cells that are moving.
        let moving =
            |at: CellPos| at == from || mine.iter().any(|i| self.sheet.readouts[*i].at == at);
        for (_, place) in &targets {
            if self.sheet.occupied(*place) && !moving(*place) {
                return Err(EditError::Invalid(format!(
                    "the cell {} is taken",
                    place.name()
                )));
            }
        }
        for (index, place) in targets {
            match index {
                None => {
                    self.sheet.cells.insert(node, place);
                }
                Some(index) => self.sheet.readouts[index].at = place,
            }
        }
        Ok(())
    }

    /// The outputs a node's input could be wired from: every output of another top-level node
    /// with the input's type, as the node, its name and the output.
    #[must_use]
    pub fn sheet_sources(&self, node: NodeId, input: &str) -> Vec<(NodeId, String, String)> {
        let Some(wanted) = self
            .job
            .graph
            .nodes
            .get(&node)
            .and_then(|found| self.ports_of(found))
            .and_then(|ports| {
                ports
                    .inputs
                    .into_iter()
                    .find(|(name, _)| name == input)
                    .map(|(_, port_type)| port_type)
            })
        else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for (id, other) in &self.job.graph.nodes {
            if *id == node {
                continue;
            }
            if let Some(ports) = self.ports_of(other) {
                for (output, port_type) in ports.outputs {
                    if port_type == wanted {
                        found.push((*id, other.name.clone(), output));
                    }
                }
            }
        }
        found
    }
}

/// What the bar above the grid asks for.
enum Action {
    AddTool(String),
    AddCalculation,
    AddReadout(NodeId, String),
    Wire(NodeId, String, NodeId, String),
    Unwire(NodeId, String),
    RemoveNode(NodeId),
    RemoveReadout(usize),
    StartMove(NodeId),
}

/// The state kept between frames: the cell the user chose and the node being moved.
#[derive(Clone, Default)]
struct State {
    cursor: Option<CellPos>,
    moving: Option<NodeId>,
    /// Why the last change was refused.
    message: Option<String>,
}

fn cell_rect(origin: Pos2, at: CellPos) -> Rect {
    Rect::from_min_size(
        origin + Vec2::new(at.col as f32 * CELL_WIDTH, at.row as f32 * CELL_HEIGHT),
        Vec2::new(CELL_WIDTH, CELL_HEIGHT),
    )
}

/// Draws the sheet. `selected` is the node the properties pane shows: a click on a function cell
/// or a result cell selects its node.
pub fn show(
    ui: &mut Ui,
    project: &mut Project,
    timings: &Timings,
    selected: &mut Option<NodeId>,
    palette: &crate::Palette,
) {
    project.sheet_place_missing();
    let key = ui.make_persistent_id("sheet-state");
    let mut state: State = ui.data_mut(|data| data.get_temp(key)).unwrap_or_default();
    let mut action = None;
    bar(ui, project, &state, &mut action);
    if let Some(message) = &state.message {
        ui.colored_label(Color32::LIGHT_RED, message);
    }
    ui.separator();

    let extent = project.sheet.extent().unwrap_or(CellPos::new(0, 0));
    let (columns, rows) = (extent.col + 3, extent.row + 4);
    let header = CELL_HEIGHT;
    let row_header = 36.0;
    let size = Vec2::new(
        row_header + columns as f32 * CELL_WIDTH,
        header + rows as f32 * CELL_HEIGHT,
    );
    egui::ScrollArea::both().show(ui, |ui| {
        let (area, _) = ui.allocate_exact_size(size, Sense::hover());
        let painter = ui.painter_at(area);
        let origin = area.min + Vec2::new(row_header, header);
        for col in 0..columns {
            let rect = Rect::from_min_size(
                Pos2::new(origin.x + col as f32 * CELL_WIDTH, area.min.y),
                Vec2::new(CELL_WIDTH, header),
            );
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                visioncore::column_name(col),
                egui::FontId::proportional(12.0),
                palette.muted,
            );
        }
        for row in 0..rows {
            let rect = Rect::from_min_size(
                Pos2::new(area.min.x, origin.y + row as f32 * CELL_HEIGHT),
                Vec2::new(row_header, CELL_HEIGHT),
            );
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                (row + 1).to_string(),
                egui::FontId::proportional(12.0),
                palette.muted,
            );
        }
        for row in 0..rows {
            for col in 0..columns {
                let at = CellPos::new(col, row);
                let rect = cell_rect(origin, at);
                let (text, fill, node) = describe(project, timings, at, palette);
                let response = ui.interact(
                    rect,
                    ui.make_persistent_id(("cell", col, row)),
                    Sense::click(),
                );
                let chosen = state.cursor == Some(at);
                painter.rect_filled(rect.shrink(0.5), 2.0, fill);
                painter.rect_stroke(
                    rect.shrink(0.5),
                    2.0,
                    egui::Stroke::new(
                        if chosen { 2.0 } else { 0.5 },
                        if chosen {
                            palette.accent
                        } else {
                            palette.muted
                        },
                    ),
                    egui::StrokeKind::Inside,
                );
                if !text.is_empty() {
                    painter.text(
                        rect.left_center() + Vec2::new(6.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        &text,
                        egui::FontId::proportional(13.0),
                        palette.foreground,
                    );
                }
                let label = if text.is_empty() {
                    format!("{} empty", at.name())
                } else {
                    format!("{} {text}", at.name())
                };
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone())
                });
                if response.clicked() {
                    if let Some(moving) = state.moving.take() {
                        if project.sheet_move(moving, at).is_err() {
                            // The move was refused: the cell stays and the user may try again.
                            state.moving = Some(moving);
                        }
                    } else {
                        state.cursor = Some(at);
                        if let Some(node) = node {
                            *selected = Some(node);
                        }
                    }
                }
            }
        }
    });
    if let Some(action) = action {
        apply(project, &mut state, selected, action);
    }
    ui.data_mut(|data| data.insert_temp(key, state));
}

/// What a cell shows: its text, its fill, and the node it stands for.
fn describe(
    project: &Project,
    timings: &Timings,
    at: CellPos,
    palette: &crate::Palette,
) -> (String, Color32, Option<NodeId>) {
    if let Some(id) = project.sheet.function_at(at) {
        let name = project
            .job
            .graph
            .nodes
            .get(&id)
            .map_or_else(|| "?".to_owned(), |node| node.name.clone());
        let status = timings.at(&[], false, &id).map(|timing| &timing.status);
        let fill = status.map_or(palette.panel, |status| {
            status_color(status).gamma_multiply(0.35)
        });
        return (name, fill, Some(id));
    }
    if let Some(index) = project.sheet.readout_at(at) {
        let readout = &project.sheet.readouts[index];
        let value = timings
            .at(&[], false, &readout.node)
            .and_then(|timing| timing.shown.get(&readout.output))
            .cloned()
            .unwrap_or_else(|| "-".to_owned());
        return (
            format!("{}: {value}", readout.label),
            palette.background,
            Some(readout.node),
        );
    }
    (String::new(), palette.background, None)
}

/// The bar above the grid: what can be done with the chosen cell.
fn bar(ui: &mut Ui, project: &Project, state: &State, action: &mut Option<Action>) {
    ui.horizontal_wrapped(|ui| {
        if state.moving.is_some() {
            ui.label("Click the cell the function should move to.");
            return;
        }
        let Some(at) = state.cursor else {
            ui.weak("Click a cell. An empty cell can get a tool, a calculation or a result.");
            return;
        };
        ui.strong(format!("Cell {}", at.name()));
        if let Some(id) = project.sheet.function_at(at) {
            function_actions(ui, project, id, action);
        } else if let Some(index) = project.sheet.readout_at(at) {
            ui.label("a result cell");
            if ui.button("Remove the result cell").clicked() {
                *action = Some(Action::RemoveReadout(index));
            }
        } else {
            empty_actions(ui, project, action);
        }
    });
}

fn empty_actions(ui: &mut Ui, project: &Project, action: &mut Option<Action>) {
    ui.menu_button("Add a tool here", |ui| {
        let mut by_category: std::collections::BTreeMap<String, Vec<(String, String)>> =
            std::collections::BTreeMap::new();
        for descriptor in project.tools.descriptors() {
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
                        *action = Some(Action::AddTool(id));
                        ui.close();
                    }
                }
            });
        }
    });
    if ui.button("Add a calculation here").clicked() {
        *action = Some(Action::AddCalculation);
    }
    ui.menu_button("Show a result here", |ui| {
        for (id, node) in &project.job.graph.nodes {
            let Some(ports) = project.ports_of(node) else {
                continue;
            };
            let outputs: Vec<_> = ports
                .outputs
                .into_iter()
                .filter(|(_, port_type)| *port_type != PortType::Image)
                .collect();
            if outputs.is_empty() {
                continue;
            }
            ui.menu_button(&node.name, |ui| {
                for (output, _) in outputs {
                    if ui.button(&output).clicked() {
                        *action = Some(Action::AddReadout(*id, output.clone()));
                        ui.close();
                    }
                }
            });
        }
    });
}

fn function_actions(ui: &mut Ui, project: &Project, id: NodeId, action: &mut Option<Action>) {
    let Some(node) = project.job.graph.nodes.get(&id) else {
        return;
    };
    ui.label(format!("function {}", node.name));
    if let Some(ports) = project.ports_of(node) {
        for (input, _) in ports.inputs {
            ui.menu_button(format!("Input {input}"), |ui| {
                let wired = match &node.kind {
                    NodeKind::Tool(tool) => tool.inputs.get(&input),
                    NodeKind::Folder(folder) => folder.inputs.get(&input),
                    NodeKind::Block(block) => block.inputs.get(&input),
                    NodeKind::Script(script) => script.inputs.get(&input),
                };
                if let Some(Binding::Wire { node: from, output }) = wired {
                    let source = project
                        .job
                        .graph
                        .nodes
                        .get(from)
                        .map_or("?", |found| found.name.as_str());
                    ui.weak(format!("now {source} {output}"));
                    if ui.button("Disconnect").clicked() {
                        *action = Some(Action::Unwire(id, input.clone()));
                        ui.close();
                    }
                    ui.separator();
                }
                let sources = project.sheet_sources(id, &input);
                if sources.is_empty() {
                    ui.weak("No output of the right type.");
                }
                for (from, name, output) in sources {
                    if ui.button(format!("{name} {output}")).clicked() {
                        *action = Some(Action::Wire(from, output, id, input.clone()));
                        ui.close();
                    }
                }
            });
        }
    }
    if ui.button("Move").clicked() {
        *action = Some(Action::StartMove(id));
    }
    if ui.button("Delete the function").clicked() {
        *action = Some(Action::RemoveNode(id));
    }
}

fn apply(project: &mut Project, state: &mut State, selected: &mut Option<NodeId>, action: Action) {
    let Some(at) = state.cursor else {
        return;
    };
    match action {
        Action::AddTool(tool) => match project.sheet_add_tool(&tool, at) {
            Ok(id) => *selected = Some(id),
            Err(error) => state.message = Some(error.to_string()),
        },
        Action::AddCalculation => match project.sheet_add_tool("vision.math", at) {
            Ok(id) => *selected = Some(id),
            Err(error) => state.message = Some(error.to_string()),
        },
        Action::AddReadout(node, output) => {
            state.message = project
                .sheet_add_readout(node, &output, at)
                .err()
                .map(|error| error.to_string());
        }
        Action::Wire(from, output, to, input) => {
            state.message = project
                .connect(from, &output, to, &input)
                .err()
                .map(|error| error.to_string());
        }
        Action::Unwire(node, input) => project.disconnect(node, &input),
        Action::RemoveNode(node) => {
            project.remove_node(node);
            if *selected == Some(node) {
                *selected = None;
            }
        }
        Action::RemoveReadout(index) => project.sheet_remove_readout(index),
        Action::StartMove(node) => state.moving = Some(node),
    }
}

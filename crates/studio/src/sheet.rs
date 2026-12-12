//! The spreadsheet editor: another view of the program, modeled on a vision spreadsheet. A
//! function cell is a node, a result cell shows one output of a node, and a cell is chosen to be
//! changed from the bar above the grid, or dragged to another cell. A folder or function block is
//! one function cell that opens its own sheet. Where the cells are lives in the project's sheet (a
//! file next to the job), never in the job.

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Ui, Vec2};
use tool_api::PortType;
use visioncore::{Binding, CellPos, NodeId, NodeKind};

use crate::timings::{Timings, status_color};
use studio_core::project::Project;

/// The width of a cell in points.
const CELL_WIDTH: f32 = 130.0;
/// The height of a cell in points.
const CELL_HEIGHT: f32 = 24.0;

/// How long after a click a second click on the same cell is a double click, in seconds.
const DOUBLE_CLICK: f64 = 0.4;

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
    Copy(NodeId),
    Paste(NodeId),
}

/// Where a click on a cell takes the user.
enum Go {
    Folder(NodeId),
    Block(visioncore::BlockId),
}

/// The state kept between frames: the cell the user chose and the node being moved.
#[derive(Clone, Default)]
struct State {
    cursor: Option<CellPos>,
    moving: Option<NodeId>,
    /// The function cell that Copy took: Paste makes a tool like it.
    clip: Option<NodeId>,
    /// The cell a drag started in.
    dragging: Option<CellPos>,
    /// The cell last clicked and when, to tell a double click.
    last_click: Option<(CellPos, f64)>,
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
    graph: &mut crate::GraphEditor,
    timings: &Timings,
    selected: &mut Option<NodeId>,
    palette: &crate::Palette,
) {
    graph.show_path(ui, project);
    project.sheet_place_missing();
    let key = ui.make_persistent_id("sheet-state");
    let mut state: State = ui.data_mut(|data| data.get_temp(key)).unwrap_or_default();
    let mut action = None;
    let mut go = None;
    keys(ui, project, &mut state, &mut action);
    bar(ui, project, &state, &mut action);
    if let Some(message) = &state.message {
        ui.colored_label(Color32::LIGHT_RED, message);
    }
    ui.separator();

    let extent = project.sheet_extent().unwrap_or(CellPos::new(0, 0));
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
                let drop_here = state.dragging.is_some()
                    && ui
                        .input(|input| input.pointer.hover_pos())
                        .is_some_and(|pos| rect.contains(pos));
                let response = ui.interact(
                    rect,
                    ui.make_persistent_id(("cell", col, row)),
                    Sense::click_and_drag(),
                );
                let chosen = state.cursor == Some(at) || drop_here;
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
                if response.drag_started() && node.is_some() {
                    state.dragging = Some(at);
                }
                if response.drag_stopped()
                    && state.dragging == Some(at)
                    && let Some(target) = ui
                        .input(|input| input.pointer.hover_pos())
                        .and_then(|pos| cell_at(origin, pos, columns, rows))
                {
                    state.dragging = None;
                    state.cursor = Some(target);
                    state.message = drag_to(project, at, target);
                }
                if response.drag_stopped() {
                    state.dragging = None;
                }
                if response.clicked() {
                    // Two clicks on one cell within a short time: the click count of egui is not
                    // used, so a window that gets its events frame by frame works the same.
                    let now = ui.input(|input| input.time);
                    if state
                        .last_click
                        .is_some_and(|(cell, then)| cell == at && now - then < DOUBLE_CLICK)
                    {
                        go = open_inside(project, at);
                        state.last_click = None;
                    } else {
                        state.last_click = Some((at, now));
                    }
                }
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
    match go {
        Some(Go::Folder(folder)) => {
            graph.enter(project, folder);
            *selected = None;
            state = State::default();
        }
        Some(Go::Block(block)) => {
            graph.enter_block(project, block);
            *selected = None;
            state = State::default();
        }
        None => {}
    }
    ui.data_mut(|data| data.insert_temp(key, state));
}

/// The cell under a point of the grid, when there is one.
fn cell_at(origin: Pos2, pos: Pos2, columns: u32, rows: u32) -> Option<CellPos> {
    let offset = pos - origin;
    if offset.x < 0.0 || offset.y < 0.0 {
        return None;
    }
    let (col, row) = (
        (offset.x / CELL_WIDTH) as u32,
        (offset.y / CELL_HEIGHT) as u32,
    );
    (col < columns && row < rows).then(|| CellPos::new(col, row))
}

/// What dropping the cell `from` on the cell `to` does: a function cell moves with its result
/// cells, a result cell moves alone. Gives the reason when the move is refused.
fn drag_to(project: &mut Project, from: CellPos, to: CellPos) -> Option<String> {
    if from == to {
        return None;
    }
    let moved = match project.sheet_function_at(from) {
        Some(node) => project.sheet_move(node, to),
        None => project.sheet_move_readout(project.sheet_readout_at(from)?, to),
    };
    moved.err().map(|error| error.to_string())
}

/// The inside a double click on a cell opens: a folder or a function block instance.
fn open_inside(project: &Project, at: CellPos) -> Option<Go> {
    let id = project.sheet_function_at(at)?;
    match &project.graph().nodes.get(&id)?.kind {
        NodeKind::Folder(_) => Some(Go::Folder(id)),
        NodeKind::Block(instance) => Some(Go::Block(instance.block)),
        NodeKind::Tool(_) | NodeKind::Script(_) => None,
    }
}

/// Copy and paste with the keys, while the pointer is over the sheet and no text field has the
/// keyboard.
fn keys(ui: &Ui, project: &Project, state: &mut State, action: &mut Option<Action>) {
    if !ui.ui_contains_pointer() || ui.ctx().egui_wants_keyboard_input() {
        return;
    }
    let (copy, paste) = ui.input(|input| {
        (
            input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Copy)),
            input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Paste(_))),
        )
    });
    let Some(at) = state.cursor else {
        return;
    };
    if copy && let Some(node) = project.sheet_function_at(at) {
        state.clip = Some(node);
    }
    if paste
        && !project.sheet_occupied(at)
        && let Some(node) = state.clip
    {
        *action = Some(Action::Paste(node));
    }
}

/// What a cell shows: its text, its fill, and the node it stands for.
fn describe(
    project: &Project,
    timings: &Timings,
    at: CellPos,
    palette: &crate::Palette,
) -> (String, Color32, Option<NodeId>) {
    if let Some(id) = project.sheet_function_at(at) {
        let name = project
            .graph()
            .nodes
            .get(&id)
            .map_or_else(|| "?".to_owned(), |node| node.name.clone());
        let status = timings
            .at(project.scope(), project.open_block().is_some(), &id)
            .map(|timing| &timing.status);
        let fill = status.map_or(palette.panel, |status| {
            status_color(status).gamma_multiply(0.35)
        });
        return (name, fill, Some(id));
    }
    if let Some(index) = project.sheet_readout_at(at) {
        let readout = &project.sheet.readouts[index];
        let value = timings
            .at(
                project.scope(),
                project.open_block().is_some(),
                &readout.node,
            )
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
        if let Some(id) = project.sheet_function_at(at) {
            function_actions(ui, project, id, action);
        } else if let Some(index) = project.sheet_readout_at(at) {
            ui.label("a result cell");
            if ui.button("Remove the result cell").clicked() {
                *action = Some(Action::RemoveReadout(index));
            }
        } else {
            empty_actions(ui, project, state, action);
        }
    });
}

fn empty_actions(ui: &mut Ui, project: &Project, state: &State, action: &mut Option<Action>) {
    if let Some(node) = state.clip
        && project.graph().nodes.contains_key(&node)
        && ui
            .button("Paste a copy here")
            .on_hover_text("A tool with the same values and the same inputs")
            .clicked()
    {
        *action = Some(Action::Paste(node));
    }
    ui.menu_button("Add a tool here", |ui| {
        let tools = crate::menu::tool_items(&project.tools);
        if let Some(id) = crate::menu::show_items(ui, &tools) {
            *action = Some(Action::AddTool(id));
        }
    });
    if ui.button("Add a calculation here").clicked() {
        *action = Some(Action::AddCalculation);
    }
    ui.menu_button("Show a result here", |ui| {
        for (id, node) in &project.graph().nodes {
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
    let Some(node) = project.graph().nodes.get(&id) else {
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
                        .graph()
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
    if ui
        .button("Copy")
        .on_hover_text("Then choose an empty cell and paste")
        .clicked()
    {
        *action = Some(Action::Copy(id));
    }
    if matches!(node.kind, NodeKind::Folder(_) | NodeKind::Block(_)) {
        ui.weak("Double click the cell to open it.");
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
        Action::Copy(node) => state.clip = Some(node),
        Action::Paste(node) => match project.sheet_paste(node, at) {
            Ok(id) => *selected = Some(id),
            Err(error) => state.message = Some(error.to_string()),
        },
    }
}

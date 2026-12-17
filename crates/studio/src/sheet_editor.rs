//! The spreadsheet editor: a workspace beside the node editor, with the same parts. It looks and
//! works like a spreadsheet (a formula bar, a format toolbar, row and column headers, ranges,
//! bold, italic, number formats, rows and columns that come and go, formulas that name cells) and
//! keeps what is special here: a function cell is a node, a result cell shows one output of a
//! node, and both can be named by a formula. A folder or function block is one function cell that
//! opens its own sheet.
//!
//! Like [`crate::GraphEditor`] it is a struct kept between frames, drawn with `show`, asked for
//! things with `request` (what the shortcuts do, see `actions`), and says whether the pointer is
//! over it with `hovered`. What the cells hold and how they change is in `studio_core`.

mod actions;

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Ui, Vec2};
use tool_api::PortType;
use visioncore::{Align, Binding, CellPos, CellStyle, NodeId, NodeKind, NumberFormat};

pub use actions::SheetAction;

use crate::timings::{Timings, status_color};
use studio_core::project::Project;

/// The width of a column that was not resized, in points.
const CELL_WIDTH: f32 = 130.0;
/// The height of a row that was not resized, in points.
const CELL_HEIGHT: f32 = 24.0;
/// The width of the row numbers.
const ROW_HEADER: f32 = 40.0;
/// How many columns and rows an empty sheet shows.
const MIN_COLUMNS: u32 = 26;
const MIN_ROWS: u32 = 60;

/// How long after a click a second click on the same cell is a double click, in seconds.
const DOUBLE_CLICK: f64 = 0.4;

/// What the bar of function cell actions asks for.
enum ToolAction {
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

/// The sheet's view: which cells are chosen, what is being typed, what was copied.
pub struct SheetEditor {
    /// The corner of the chosen block that stays put.
    anchor: CellPos,
    /// The corner of the chosen block that moves, and the cell that is typed into.
    cursor: CellPos,
    /// What is being typed into the cursor cell, while something is.
    edit: Option<String>,
    /// Whether the text is typed in the cell itself (and not in the formula bar).
    edit_in_cell: bool,
    /// The cell editor or the formula bar gets the keyboard on the next frame.
    focus_edit: bool,
    /// The view should scroll to the cursor cell.
    reveal: bool,
    /// A press on a cell started choosing a block.
    selecting: bool,
    /// What was asked for since the last frame.
    requests: Vec<SheetAction>,
    /// The copied cells.
    clipboard: actions::Clipboard,
    /// The function cell that Copy took: Paste makes a tool like it.
    copied_node: Option<NodeId>,
    /// What copying put in the system clipboard, to tell a paste of one's own from another's.
    copied_text: String,
    /// Text that came in with the last paste event.
    pasted: Option<String>,
    /// The function cell being moved.
    moving: Option<NodeId>,
    /// The cell a drag of a function or result cell started in.
    dragging: Option<CellPos>,
    /// The cell last clicked and when, to tell a double click.
    last_click: Option<(CellPos, f64)>,
    /// Why the last change was refused.
    message: Option<String>,
    /// Whether the pointer is over the sheet.
    hovered: bool,
}

impl Default for SheetEditor {
    fn default() -> Self {
        Self::new()
    }
}

impl SheetEditor {
    /// A sheet with the first cell chosen.
    #[must_use]
    pub fn new() -> Self {
        let origin = CellPos::new(0, 0);
        Self {
            anchor: origin,
            cursor: origin,
            edit: None,
            edit_in_cell: false,
            focus_edit: false,
            reveal: false,
            selecting: false,
            requests: Vec::new(),
            clipboard: actions::Clipboard::default(),
            copied_node: None,
            copied_text: String::new(),
            pasted: None,
            moving: None,
            dragging: None,
            last_click: None,
            message: None,
            hovered: false,
        }
    }

    /// Whether the pointer was over the sheet in the last frame: the keys of the sheet count only
    /// then.
    #[must_use]
    pub const fn hovered(&self) -> bool {
        self.hovered
    }

    /// The chosen block: its top left and bottom right cells.
    fn block(&self) -> (CellPos, CellPos) {
        (
            CellPos::new(
                self.anchor.col.min(self.cursor.col),
                self.anchor.row.min(self.cursor.row),
            ),
            CellPos::new(
                self.anchor.col.max(self.cursor.col),
                self.anchor.row.max(self.cursor.row),
            ),
        )
    }

    fn in_block(&self, at: CellPos) -> bool {
        let (first, last) = self.block();
        (first.col..=last.col).contains(&at.col) && (first.row..=last.row).contains(&at.row)
    }

    /// Chooses one cell.
    fn choose(&mut self, at: CellPos) {
        self.anchor = at;
        self.cursor = at;
    }

    /// Starts typing into the chosen cell, with `first` as what is typed so far, or what the cell
    /// holds.
    fn begin_edit(&mut self, project: &Project, first: Option<String>) {
        if !project.sheet_is_top() {
            self.message = Some(studio_core::sheet_cells::TOP_ONLY.to_owned());
            return;
        }
        if project.sheet_function_at(self.cursor).is_some()
            || project.sheet_readout_at(self.cursor).is_some()
        {
            self.message = Some(format!(
                "{} is a function or result cell: use the bar below to change it",
                self.cursor.name()
            ));
            return;
        }
        self.edit = Some(first.unwrap_or_else(|| project.sheet_cell_text(self.cursor)));
        self.edit_in_cell = true;
        self.focus_edit = true;
    }

    /// Puts what was typed into the cell. A text that is not a formula stays being edited.
    fn commit(&mut self, project: &mut Project) -> bool {
        let Some(text) = self.edit.take() else {
            return true;
        };
        match project.sheet_set_text(self.cursor, &text) {
            Ok(()) => true,
            Err(error) => {
                self.message = Some(error.to_string());
                self.edit = Some(text);
                false
            }
        }
    }

    /// Moves the cursor by a step; `extend` keeps the anchor.
    fn step(&mut self, dcol: i64, drow: i64, extend: bool) {
        let col = (i64::from(self.cursor.col) + dcol).max(0);
        let row = (i64::from(self.cursor.row) + drow).max(0);
        self.cursor = CellPos::new(
            u32::try_from(col).unwrap_or(0),
            u32::try_from(row).unwrap_or(0),
        );
        if !extend {
            self.anchor = self.cursor;
        }
        self.reveal = true;
    }

    /// The keys that move around the sheet and start typing, while the pointer is over the sheet
    /// and no text field has the keyboard.
    fn navigate(&mut self, ui: &Ui, project: &mut Project) {
        if !self.hovered || ui.ctx().text_edit_focused() {
            return;
        }
        let moves = [
            (egui::Key::ArrowUp, 0, -1),
            (egui::Key::ArrowDown, 0, 1),
            (egui::Key::ArrowLeft, -1, 0),
            (egui::Key::ArrowRight, 1, 0),
            (egui::Key::Enter, 0, 1),
            (egui::Key::Tab, 1, 0),
        ];
        for (key, dcol, drow) in moves {
            let shift = ui.input(|input| input.modifiers.shift);
            let plain = ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, key));
            let extended = ui.input_mut(|input| input.consume_key(egui::Modifiers::SHIFT, key));
            if plain || extended {
                let extend = shift && !matches!(key, egui::Key::Enter | egui::Key::Tab);
                self.step(dcol, drow, extend);
            }
        }
        let typed = ui.input_mut(|input| {
            let text: String = input
                .events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::Text(text) => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            if !text.is_empty() {
                input
                    .events
                    .retain(|event| !matches!(event, egui::Event::Text(_)));
            }
            text
        });
        if !typed.is_empty() {
            self.begin_edit(project, Some(typed));
        }
    }

    /// The formula bar: the name of the cell and what is typed in it.
    fn formula_bar(&mut self, ui: &mut Ui, project: &mut Project) {
        ui.horizontal(|ui| {
            let (first, last) = self.block();
            let name = if first == last {
                first.name()
            } else {
                format!("{}:{}", first.name(), last.name())
            };
            ui.add_sized(
                [72.0, 20.0],
                egui::Label::new(egui::RichText::new(name).strong()),
            );
            let label = ui.label("Formula");
            let shown = self
                .edit
                .clone()
                .unwrap_or_else(|| project.sheet_cell_text(self.cursor));
            let mut text = shown.clone();
            let response = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .id_salt("sheet-formula-bar")
                    .desired_width(f32::INFINITY)
                    .hint_text("A value, or a formula such as =SUM(A1:A3)*2")
                    .interactive(
                        project.sheet_function_at(self.cursor).is_none()
                            && project.sheet_readout_at(self.cursor).is_none(),
                    ),
            );
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Formula"));
            let _ = label;
            if response.changed() {
                self.edit = Some(text);
                self.edit_in_cell = false;
            }
            if response.has_focus() && self.edit.is_none() {
                self.edit = Some(shown);
                self.edit_in_cell = false;
            }
            if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                if self.commit(project) {
                    self.step(0, 1, false);
                }
            } else if response.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Escape))
            {
                self.edit = None;
                response.surrender_focus();
            }
        });
    }

    /// The format toolbar and the buttons for rows and columns.
    fn toolbar(&mut self, ui: &mut Ui, project: &Project) {
        let style = project.sheet_style(self.cursor);
        ui.horizontal_wrapped(|ui| {
            let toggle = |ui: &mut Ui, text: egui::RichText, on: bool, hint: &str| {
                ui.add(egui::Button::new(text).selected(on))
                    .on_hover_text(hint)
                    .clicked()
            };
            if toggle(ui, egui::RichText::new("B").strong(), style.bold, "Bold") {
                self.request(SheetAction::Bold);
            }
            if toggle(
                ui,
                egui::RichText::new("I").italics(),
                style.italic,
                "Italic",
            ) {
                self.request(SheetAction::Italic);
            }
            if toggle(
                ui,
                egui::RichText::new("U").underline(),
                style.underline,
                "Underline",
            ) {
                self.request(SheetAction::Underline);
            }
            ui.separator();
            for (text, align) in [
                ("Left", Align::Left),
                ("Center", Align::Center),
                ("Right", Align::Right),
            ] {
                if toggle(
                    ui,
                    egui::RichText::new(text),
                    style.align == align,
                    "Alignment",
                ) {
                    self.request(SheetAction::Align(if style.align == align {
                        Align::General
                    } else {
                        align
                    }));
                }
            }
            ui.separator();
            egui::ComboBox::new("sheet-number-format", "Number format")
                .selected_text(format_name(style.format))
                .show_ui(ui, |ui| {
                    for format in FORMATS {
                        if ui
                            .selectable_label(style.format == format, format_name(format))
                            .clicked()
                        {
                            self.request(SheetAction::Format(format));
                        }
                    }
                });
            self.swatches(ui, "Text color", style.color, SheetAction::TextColor);
            self.swatches(ui, "Fill color", style.fill, SheetAction::FillColor);
            ui.separator();
            for (text, action) in [
                ("Insert row", SheetAction::InsertRows),
                ("Delete row", SheetAction::DeleteRows),
                ("Insert column", SheetAction::InsertCols),
                ("Delete column", SheetAction::DeleteCols),
                ("Fill down", SheetAction::FillDown),
                ("Fill right", SheetAction::FillRight),
                ("Clear", SheetAction::ClearAll),
            ] {
                if ui.button(text).clicked() {
                    self.request(action);
                }
            }
        });
    }

    /// A menu of colors to choose from.
    fn swatches(
        &mut self,
        ui: &mut Ui,
        name: &str,
        now: Option<[u8; 3]>,
        make: fn(Option<[u8; 3]>) -> SheetAction,
    ) {
        ui.menu_button(name, |ui| {
            if ui.selectable_label(now.is_none(), "None").clicked() {
                self.request(make(None));
                ui.close();
            }
            ui.horizontal_wrapped(|ui| {
                for color in SWATCHES {
                    let button = egui::Button::new("")
                        .fill(Color32::from_rgb(color[0], color[1], color[2]))
                        .min_size(Vec2::splat(18.0));
                    if ui.add(button).on_hover_text(color_name(color)).clicked() {
                        self.request(make(Some(color)));
                        ui.close();
                    }
                }
            });
        });
    }

    /// Draws the sheet. `selected` is the node the properties pane shows: a click on a function
    /// cell or a result cell selects its node.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        project: &mut Project,
        graph: &mut crate::GraphEditor,
        timings: &Timings,
        selected: &mut Option<NodeId>,
        palette: &crate::Palette,
    ) {
        graph.show_path(ui, project);
        project.sheet_place_missing();
        self.hovered = ui.rect_contains_pointer(ui.max_rect());
        self.pasted = ui.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::Paste(text) => Some(text.clone()),
                _ => None,
            })
        });
        self.do_requests(ui, project);
        self.navigate(ui, project);
        let mut action = None;
        self.formula_bar(ui, project);
        self.toolbar(ui, project);
        // The actions of the chosen cell sit below the grid: they change in height with the
        // cell, and the rows must not move under the pointer when a cell is chosen.
        egui::Panel::bottom("sheet-actions")
            .resizable(false)
            .show(ui, |ui| {
                bar(ui, project, self, &mut action);
                if let Some(message) = &self.message {
                    ui.colored_label(Color32::LIGHT_RED, message);
                }
            });
        let go = self.grid(ui, project, timings, selected, palette, &mut action);
        if let Some(action) = action {
            apply(project, self, selected, action);
        }
        match go {
            Some(Go::Folder(folder)) => {
                graph.enter(project, folder);
                *selected = None;
                *self = Self::new();
            }
            Some(Go::Block(block)) => {
                graph.enter_block(project, block);
                *selected = None;
                *self = Self::new();
            }
            None => {}
        }
    }
}

/// The number formats the toolbar offers.
const FORMATS: [NumberFormat; 6] = [
    NumberFormat::General,
    NumberFormat::Number {
        decimals: 2,
        thousands: false,
    },
    NumberFormat::Number {
        decimals: 2,
        thousands: true,
    },
    NumberFormat::Percent { decimals: 1 },
    NumberFormat::Scientific { decimals: 2 },
    NumberFormat::Number {
        decimals: 0,
        thousands: false,
    },
];

fn format_name(format: NumberFormat) -> &'static str {
    match format {
        NumberFormat::General => "General",
        NumberFormat::Number {
            decimals: 2,
            thousands: false,
        } => "Number 0.00",
        NumberFormat::Number {
            decimals: 2,
            thousands: true,
        } => "Number 1,000.00",
        NumberFormat::Number { decimals: 0, .. } => "Integer",
        NumberFormat::Number { .. } => "Number",
        NumberFormat::Percent { .. } => "Percent",
        NumberFormat::Scientific { .. } => "Scientific",
    }
}

/// The colors the toolbar offers for text and fill.
const SWATCHES: [[u8; 3]; 10] = [
    [0, 0, 0],
    [255, 255, 255],
    [220, 60, 60],
    [240, 150, 50],
    [240, 220, 80],
    [90, 180, 90],
    [70, 160, 200],
    [70, 100, 220],
    [150, 90, 200],
    [150, 150, 150],
];

fn color_name(color: [u8; 3]) -> &'static str {
    match color {
        [0, 0, 0] => "Black",
        [255, 255, 255] => "White",
        [220, 60, 60] => "Red",
        [240, 150, 50] => "Orange",
        [240, 220, 80] => "Yellow",
        [90, 180, 90] => "Green",
        [70, 160, 200] => "Light blue",
        [70, 100, 220] => "Blue",
        [150, 90, 200] => "Purple",
        _ => "Gray",
    }
}

/// The offsets of the lines of a row or column of cells: `sizes[i]` is the size of line `i`, and
/// offset `i` is where line `i` starts.
fn offsets(count: u32, size: impl Fn(u32) -> f32) -> Vec<f32> {
    let mut at = 0.0;
    let mut all = Vec::with_capacity(count as usize + 1);
    for line in 0..count {
        all.push(at);
        at += size(line);
    }
    all.push(at);
    all
}

/// The first and last line that show between `low` and `high`.
fn visible(offsets: &[f32], low: f32, high: f32) -> (u32, u32) {
    let lines = offsets.len().saturating_sub(2);
    let first = offsets
        .partition_point(|offset| *offset <= low)
        .saturating_sub(1);
    let last = offsets
        .partition_point(|offset| *offset < high)
        .saturating_sub(1);
    (first.min(lines) as u32, last.min(lines) as u32)
}

/// The line that has `at` in it.
fn line_at(offsets: &[f32], at: f32) -> Option<u32> {
    if at < 0.0 || offsets.len() < 2 || at >= offsets[offsets.len() - 1] {
        return None;
    }
    Some(
        offsets
            .partition_point(|offset| *offset <= at)
            .saturating_sub(1) as u32,
    )
}

/// What a result cell's text says as a value a formula can use.
fn value_of_shown(text: &str) -> tool_api::Value {
    if let Ok(number) = text.trim().parse::<f64>() {
        tool_api::Value::LReal(number)
    } else if text.trim().eq_ignore_ascii_case("true") {
        tool_api::Value::Bool(true)
    } else if text.trim().eq_ignore_ascii_case("false") {
        tool_api::Value::Bool(false)
    } else {
        tool_api::Value::Text(text.to_owned())
    }
}

fn rgb(color: [u8; 3]) -> Color32 {
    Color32::from_rgb(color[0], color[1], color[2])
}

/// Draws a cell's text the way its format says.
fn draw_text(
    painter: &egui::Painter,
    rect: Rect,
    text: &str,
    style: &CellStyle,
    is_number: bool,
    base: Color32,
) {
    let painter = painter.with_clip_rect(rect.shrink(1.0));
    let color = style.color.map_or(base, rgb);
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.to_owned(),
        egui::FontId::proportional(13.0),
        color,
    );
    job.wrap.max_width = rect.width() - 10.0;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    for section in &mut job.sections {
        section.format.italics = style.italic;
        if style.underline {
            section.format.underline = egui::Stroke::new(1.0, color);
        }
    }
    let galley = painter.layout_job(job);
    let size = galley.size();
    let align = match style.align {
        Align::General if is_number => Align::Right,
        Align::General => Align::Left,
        other => other,
    };
    let x = match align {
        Align::Center => rect.center().x - size.x / 2.0,
        Align::Right => rect.max.x - 6.0 - size.x,
        _ => rect.min.x + 6.0,
    };
    let pos = Pos2::new(x, rect.center().y - size.y / 2.0);
    painter.galley(pos, galley.clone(), color);
    if style.bold {
        painter.galley(pos + Vec2::new(0.7, 0.0), galley, color);
    }
}

impl SheetEditor {
    /// The grid: headers that stay in view, the cells that are in view, and what the mouse does
    /// to them. Gives where a double click on a folder or function block wants to go.
    fn grid(
        &mut self,
        ui: &mut Ui,
        project: &mut Project,
        timings: &Timings,
        selected: &mut Option<NodeId>,
        palette: &crate::Palette,
        action: &mut Option<ToolAction>,
    ) -> Option<Go> {
        let extent = project.sheet_extent().unwrap_or(CellPos::new(0, 0));
        let columns = (extent.col + 3).max(MIN_COLUMNS).max(self.cursor.col + 2);
        let rows = (extent.row + 4).max(MIN_ROWS).max(self.cursor.row + 2);
        let col_x = offsets(columns, |col| {
            project
                .sheet
                .col_widths
                .get(&col)
                .copied()
                .unwrap_or(CELL_WIDTH)
        });
        let row_y = offsets(rows, |row| {
            project
                .sheet
                .row_heights
                .get(&row)
                .copied()
                .unwrap_or(CELL_HEIGHT)
        });
        let scope = project.scope().to_vec();
        let in_block = project.open_block().is_some();
        let top = project.sheet_is_top();
        let values = project.sheet_values(&|node, port| {
            timings
                .at(&scope, in_block, &node)
                .and_then(|timing| timing.shown.get(port))
                .map(|text| value_of_shown(text))
        });
        let mut go = None;
        let size = Vec2::new(
            ROW_HEADER + col_x[columns as usize],
            CELL_HEIGHT + row_y[rows as usize],
        );
        let accent = palette.accent;
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, viewport| {
                let (area, _) = ui.allocate_exact_size(size, Sense::hover());
                let origin = area.min + Vec2::new(ROW_HEADER, CELL_HEIGHT);
                let screen = viewport.translate(area.min.to_vec2());
                let painter = ui.painter_at(screen);
                let (first_col, last_col) = visible(
                    &col_x,
                    viewport.min.x - ROW_HEADER,
                    viewport.max.x - ROW_HEADER,
                );
                let (first_row, last_row) = visible(
                    &row_y,
                    viewport.min.y - CELL_HEIGHT,
                    viewport.max.y - CELL_HEIGHT,
                );
                let cell_rect = |col: u32, row: u32| {
                    Rect::from_min_max(
                        origin + Vec2::new(col_x[col as usize], row_y[row as usize]),
                        origin + Vec2::new(col_x[col as usize + 1], row_y[row as usize + 1]),
                    )
                };
                if self.reveal {
                    let at = cell_rect(self.cursor.col, self.cursor.row);
                    ui.scroll_to_rect(
                        Rect::from_min_max(at.min - Vec2::new(ROW_HEADER, CELL_HEIGHT), at.max),
                        None,
                    );
                    self.reveal = false;
                }
                let pointer = ui.input(|input| input.pointer.hover_pos());
                let pressed = ui.input(|input| input.pointer.primary_pressed());
                let shift = ui.input(|input| input.modifiers.shift);
                let grid_line = egui::Stroke::new(0.5, palette.muted.gamma_multiply(0.35));
                for row in first_row..=last_row {
                    for col in first_col..=last_col {
                        let at = CellPos::new(col, row);
                        let rect = cell_rect(col, row);
                        let (described, fill, node) = describe(project, timings, at, palette);
                        // The typed cells and their formats are the top-level sheet's.
                        let style = if top {
                            project.sheet_style(at)
                        } else {
                            CellStyle::default()
                        };
                        let value = if top {
                            values.get(at)
                        } else {
                            sheet_formula::Value::Empty
                        };
                        let (text, is_number) = if node.is_some() {
                            (described, false)
                        } else {
                            (
                                studio_core::display(&value, style.format),
                                matches!(value, sheet_formula::Value::Number(_)),
                            )
                        };
                        let editing_here =
                            self.edit.is_some() && self.edit_in_cell && at == self.cursor;
                        let drop_here = self.dragging.is_some()
                            && pointer.is_some_and(|pos| rect.contains(pos));
                        painter.rect_filled(rect, 0.0, style.fill.map_or(fill, rgb));
                        if self.in_block(at) || drop_here {
                            painter.rect_filled(rect, 0.0, accent.gamma_multiply(0.18));
                        }
                        painter.rect_stroke(rect, 0.0, grid_line, egui::StrokeKind::Inside);
                        if !text.is_empty() && !editing_here {
                            draw_text(&painter, rect, &text, &style, is_number, palette.foreground);
                        }
                        let label = if text.is_empty() {
                            format!("{} empty", at.name())
                        } else {
                            format!("{} {text}", at.name())
                        };
                        let response = ui.interact(
                            rect,
                            ui.make_persistent_id(("cell", col, row)),
                            // Not focusable: the arrow keys are the sheet's, not the focus's.
                            Sense::CLICK | Sense::DRAG,
                        );
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone())
                        });
                        if pressed && response.hovered() && !editing_here {
                            if self.edit.is_some() && at != self.cursor && !self.commit(project) {
                                continue;
                            }
                            if shift {
                                self.cursor = at;
                            } else if self.moving.is_none() {
                                self.choose(at);
                            }
                            self.selecting = node.is_none() && self.moving.is_none();
                        }
                        if response.drag_started() && node.is_some() {
                            self.dragging = Some(at);
                        }
                        if response.drag_stopped()
                            && self.dragging == Some(at)
                            && let Some(target) = pointer.and_then(|pos| {
                                let local = pos - origin;
                                Some(CellPos::new(
                                    line_at(&col_x, local.x)?,
                                    line_at(&row_y, local.y)?,
                                ))
                            })
                        {
                            self.dragging = None;
                            self.choose(target);
                            self.message = drag_to(project, at, target);
                        }
                        if response.drag_stopped() {
                            self.dragging = None;
                        }
                        if response.clicked() {
                            // Two clicks on one cell within a short time: the click count of egui
                            // is not used, so a window that gets its events frame by frame works
                            // the same.
                            let now = ui.input(|input| input.time);
                            if self
                                .last_click
                                .is_some_and(|(cell, then)| cell == at && now - then < DOUBLE_CLICK)
                            {
                                go = open_inside(project, at);
                                if go.is_none() && node.is_none() {
                                    self.begin_edit(project, None);
                                }
                                self.last_click = None;
                            } else {
                                self.last_click = Some((at, now));
                            }
                            if let Some(moving) = self.moving.take() {
                                if project.sheet_move(moving, at).is_err() {
                                    // The move was refused: the cell stays and the user may try
                                    // again.
                                    self.moving = Some(moving);
                                }
                            } else if let Some(node) = node {
                                *selected = Some(node);
                            }
                        }
                    }
                }
                if self.edit.is_some() && self.edit_in_cell {
                    self.cell_editor(ui, project, cell_rect(self.cursor.col, self.cursor.row));
                }
                if self.selecting {
                    if ui.input(|input| input.pointer.primary_down()) {
                        if let Some(pos) = pointer {
                            let local = pos - origin;
                            if let (Some(col), Some(row)) =
                                (line_at(&col_x, local.x), line_at(&row_y, local.y))
                            {
                                self.cursor = CellPos::new(col, row);
                            }
                        }
                    } else {
                        self.selecting = false;
                    }
                }
                // The cursor cell has a frame of its own, over the cells.
                let at = cell_rect(self.cursor.col, self.cursor.row);
                painter.rect_stroke(
                    at,
                    0.0,
                    egui::Stroke::new(2.0, accent),
                    egui::StrokeKind::Inside,
                );
                self.headers(
                    ui,
                    project,
                    palette,
                    screen,
                    origin,
                    (&col_x, &row_y),
                    ((first_col, last_col), (first_row, last_row)),
                    (columns, rows),
                );
            });
        let _ = action;
        go
    }

    /// The text field in the cell being typed into.
    fn cell_editor(&mut self, ui: &mut Ui, project: &mut Project, rect: Rect) {
        let tab = ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Tab));
        let mut text = self.edit.clone().unwrap_or_default();
        let response = ui.put(
            rect,
            egui::TextEdit::singleline(&mut text)
                .id_salt("sheet-cell-editor")
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::symmetric(5, 4)),
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Cell"));
        if self.focus_edit {
            response.request_focus();
            self.focus_edit = false;
        }
        if response.changed() {
            self.edit = Some(text);
        }
        let (enter, escape) = ui.input(|input| {
            (
                input.key_pressed(egui::Key::Enter),
                input.key_pressed(egui::Key::Escape),
            )
        });
        if escape {
            self.edit = None;
            self.edit_in_cell = false;
        } else if (response.lost_focus() && !self.focus_edit) || tab {
            if self.commit(project) {
                self.edit_in_cell = false;
                if enter {
                    self.step(0, 1, false);
                } else if tab {
                    self.step(1, 0, false);
                }
            } else {
                response.request_focus();
            }
        }
    }

    /// The column letters and row numbers, which stay in view when the grid scrolls, with what a
    /// click, a drag of the edge and a right click on them do.
    #[allow(clippy::too_many_arguments)]
    fn headers(
        &mut self,
        ui: &mut Ui,
        project: &mut Project,
        palette: &crate::Palette,
        screen: Rect,
        origin: Pos2,
        (col_x, row_y): (&[f32], &[f32]),
        ((first_col, last_col), (first_row, last_row)): ((u32, u32), (u32, u32)),
        (columns, rows): (u32, u32),
    ) {
        let painter = ui.painter_at(screen);
        let (first, last) = self.block();
        let edge = egui::Stroke::new(0.5, palette.muted.gamma_multiply(0.6));
        let corner = Rect::from_min_size(screen.min, Vec2::new(ROW_HEADER, CELL_HEIGHT));
        painter.rect_filled(corner, 0.0, palette.panel);
        let all = ui.interact(
            corner,
            ui.make_persistent_id("sheet-corner"),
            Sense::click(),
        );
        all.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Select all"));
        if all.clicked() {
            self.request(SheetAction::SelectAll);
        }
        for col in first_col..=last_col {
            let rect = Rect::from_min_max(
                Pos2::new(origin.x + col_x[col as usize], screen.min.y),
                Pos2::new(
                    origin.x + col_x[col as usize + 1],
                    screen.min.y + CELL_HEIGHT,
                ),
            );
            let chosen = (first.col..=last.col).contains(&col);
            painter.rect_filled(
                rect,
                0.0,
                if chosen {
                    palette.accent.gamma_multiply(0.35)
                } else {
                    palette.panel
                },
            );
            painter.rect_stroke(rect, 0.0, edge, egui::StrokeKind::Inside);
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                visioncore::column_name(col),
                egui::FontId::proportional(12.0),
                palette.foreground,
            );
            let response = ui.interact(
                rect,
                ui.make_persistent_id(("column-header", col)),
                Sense::click(),
            );
            let name = format!("Column {}", visioncore::column_name(col));
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name.clone()));
            if response.clicked() || response.secondary_clicked() && !chosen {
                self.anchor = CellPos::new(col, 0);
                self.cursor = CellPos::new(col, rows - 1);
            }
            response.context_menu(|ui| {
                for (text, action) in [
                    ("Insert column", SheetAction::InsertCols),
                    ("Delete column", SheetAction::DeleteCols),
                ] {
                    if ui.button(text).clicked() {
                        self.request(action);
                        ui.close();
                    }
                }
                if ui.button("Standard width").clicked() {
                    project.sheet_set_col_width(col, None);
                    ui.close();
                }
            });
            let handle = Rect::from_center_size(
                Pos2::new(rect.max.x, rect.center().y),
                Vec2::new(6.0, CELL_HEIGHT),
            );
            let resize = ui.interact(
                handle,
                ui.make_persistent_id(("column-edge", col)),
                Sense::drag(),
            );
            if resize.hovered() || resize.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            if resize.dragged() {
                let width = project
                    .sheet
                    .col_widths
                    .get(&col)
                    .copied()
                    .unwrap_or(CELL_WIDTH);
                project.sheet_set_col_width(col, Some(width + resize.drag_delta().x));
            }
        }
        for row in first_row..=last_row {
            let rect = Rect::from_min_max(
                Pos2::new(screen.min.x, origin.y + row_y[row as usize]),
                Pos2::new(
                    screen.min.x + ROW_HEADER,
                    origin.y + row_y[row as usize + 1],
                ),
            );
            let chosen = (first.row..=last.row).contains(&row);
            painter.rect_filled(
                rect,
                0.0,
                if chosen {
                    palette.accent.gamma_multiply(0.35)
                } else {
                    palette.panel
                },
            );
            painter.rect_stroke(rect, 0.0, edge, egui::StrokeKind::Inside);
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                (row + 1).to_string(),
                egui::FontId::proportional(12.0),
                palette.foreground,
            );
            let response = ui.interact(
                rect,
                ui.make_persistent_id(("row-header", row)),
                Sense::click(),
            );
            let name = format!("Row {}", row + 1);
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name.clone()));
            if response.clicked() || response.secondary_clicked() && !chosen {
                self.anchor = CellPos::new(0, row);
                self.cursor = CellPos::new(columns - 1, row);
            }
            response.context_menu(|ui| {
                for (text, action) in [
                    ("Insert row", SheetAction::InsertRows),
                    ("Delete row", SheetAction::DeleteRows),
                ] {
                    if ui.button(text).clicked() {
                        self.request(action);
                        ui.close();
                    }
                }
                if ui.button("Standard height").clicked() {
                    project.sheet_set_row_height(row, None);
                    ui.close();
                }
            });
            let handle = Rect::from_center_size(
                Pos2::new(rect.center().x, rect.max.y),
                Vec2::new(ROW_HEADER, 6.0),
            );
            let resize = ui.interact(
                handle,
                ui.make_persistent_id(("row-edge", row)),
                Sense::drag(),
            );
            if resize.hovered() || resize.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
            if resize.dragged() {
                let height = project
                    .sheet
                    .row_heights
                    .get(&row)
                    .copied()
                    .unwrap_or(CELL_HEIGHT);
                project.sheet_set_row_height(row, Some(height + resize.drag_delta().y));
            }
        }
    }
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
fn bar(ui: &mut Ui, project: &Project, editor: &SheetEditor, action: &mut Option<ToolAction>) {
    ui.horizontal_wrapped(|ui| {
        if editor.moving.is_some() {
            ui.label("Click the cell the function should move to.");
            return;
        }
        let at = editor.cursor;
        ui.strong(format!("Cell {}", at.name()));
        if let Some(id) = project.sheet_function_at(at) {
            function_actions(ui, project, id, action);
        } else if let Some(index) = project.sheet_readout_at(at) {
            ui.label("a result cell");
            if ui.button("Remove the result cell").clicked() {
                *action = Some(ToolAction::RemoveReadout(index));
            }
        } else {
            empty_actions(ui, project, editor, action);
        }
    });
}

fn empty_actions(
    ui: &mut Ui,
    project: &Project,
    editor: &SheetEditor,
    action: &mut Option<ToolAction>,
) {
    if let Some(node) = editor.copied_node
        && project.graph().nodes.contains_key(&node)
        && ui
            .button("Paste a copy here")
            .on_hover_text("A tool with the same values and the same inputs")
            .clicked()
    {
        *action = Some(ToolAction::Paste(node));
    }
    ui.menu_button("Add a tool here", |ui| {
        let tools = crate::menu::tool_items(&project.tools);
        if let Some(id) = crate::menu::show_items(ui, &tools) {
            *action = Some(ToolAction::AddTool(id));
        }
    });
    if ui.button("Add a calculation here").clicked() {
        *action = Some(ToolAction::AddCalculation);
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
                        *action = Some(ToolAction::AddReadout(*id, output.clone()));
                        ui.close();
                    }
                }
            });
        }
    });
}

fn function_actions(ui: &mut Ui, project: &Project, id: NodeId, action: &mut Option<ToolAction>) {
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
                        *action = Some(ToolAction::Unwire(id, input.clone()));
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
                        *action = Some(ToolAction::Wire(from, output, id, input.clone()));
                        ui.close();
                    }
                }
            });
        }
    }
    if ui.button("Move").clicked() {
        *action = Some(ToolAction::StartMove(id));
    }
    if ui
        .button("Copy")
        .on_hover_text("Then choose an empty cell and paste")
        .clicked()
    {
        *action = Some(ToolAction::Copy(id));
    }
    if matches!(node.kind, NodeKind::Folder(_) | NodeKind::Block(_)) {
        ui.weak("Double click the cell to open it.");
    }
    if ui.button("Delete the function").clicked() {
        *action = Some(ToolAction::RemoveNode(id));
    }
}

fn apply(
    project: &mut Project,
    editor: &mut SheetEditor,
    selected: &mut Option<NodeId>,
    action: ToolAction,
) {
    let at = editor.cursor;
    match action {
        ToolAction::AddTool(tool) => match project.sheet_add_tool(&tool, at) {
            Ok(id) => *selected = Some(id),
            Err(error) => editor.message = Some(error.to_string()),
        },
        ToolAction::AddCalculation => match project.sheet_add_tool("vision.math", at) {
            Ok(id) => *selected = Some(id),
            Err(error) => editor.message = Some(error.to_string()),
        },
        ToolAction::AddReadout(node, output) => {
            editor.message = project
                .sheet_add_readout(node, &output, at)
                .err()
                .map(|error| error.to_string());
        }
        ToolAction::Wire(from, output, to, input) => {
            editor.message = project
                .connect(from, &output, to, &input)
                .err()
                .map(|error| error.to_string());
        }
        ToolAction::Unwire(node, input) => project.disconnect(node, &input),
        ToolAction::RemoveNode(node) => {
            project.remove_node(node);
            if *selected == Some(node) {
                *selected = None;
            }
        }
        ToolAction::RemoveReadout(index) => project.sheet_remove_readout(index),
        ToolAction::StartMove(node) => editor.moving = Some(node),
        ToolAction::Copy(node) => editor.copied_node = Some(node),
        ToolAction::Paste(node) => match project.sheet_paste(node, at) {
            Ok(id) => *selected = Some(id),
            Err(error) => editor.message = Some(error.to_string()),
        },
    }
}

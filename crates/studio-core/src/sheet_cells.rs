//! What is typed into the cells of the spreadsheet and how they look: contents, formats, rows and
//! columns that come and go, copying and filling, and the values the formulas give. Like the node
//! editor's operations these are methods of [`Project`], so the editor only asks.

use std::collections::BTreeMap;

use sheet_formula::{Cell, Edit, Expr, Grid, Value};
use visioncore::{CellPos, CellStyle, Content, NodeId};

use crate::project::{EditError, Project};

/// Why typed cells, formats and sizes are refused inside a folder or a function block.
pub const TOP_ONLY: &str =
    "typed cells, formats and sizes belong to the top-level sheet: go back to the top level";

/// A cell taken from the sheet for the clipboard: where it was relative to the first cell of the
/// copied block, what was in it and how it looked.
#[derive(Clone, Debug, PartialEq)]
pub struct CopiedCell {
    /// Columns right of the block's first cell.
    pub dx: u32,
    /// Rows below the block's first cell.
    pub dy: u32,
    /// What was typed in, if anything.
    pub content: Option<Content>,
    /// How it looked.
    pub style: CellStyle,
}

/// The calculated values of the cells of a sheet.
#[derive(Clone, Debug, Default)]
pub struct SheetValues {
    /// Every cell that has a value.
    pub cells: BTreeMap<CellPos, Value>,
}

impl SheetValues {
    /// The value of a cell: empty when it has none.
    #[must_use]
    pub fn get(&self, at: CellPos) -> Value {
        self.cells.get(&at).cloned().unwrap_or(Value::Empty)
    }
}

/// A value of the program as a value of the sheet. Pictures, shapes and the like have no place in
/// a cell, so they are `#N/A` there.
#[must_use]
pub fn sheet_value(value: &tool_api::Value) -> Value {
    visioncore::formula::to_sheet_value(value)
}

/// What a typed text means: `=1+2` is a formula, `3.5` a number, `TRUE` a truth value, nothing
/// is an empty cell and anything else is text.
///
/// # Errors
///
/// The text starts with `=` and is not a formula.
pub fn parse_typed(text: &str) -> Result<Option<Content>, EditError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if let Some(formula) = trimmed.strip_prefix('=') {
        let tree = sheet_formula::parse(formula)
            .map_err(|error| EditError::Invalid(format!("not a formula: {error}")))?;
        return Ok(Some(Content::Formula(sheet_formula::print(&tree))));
    }
    if let Ok(number) = trimmed.parse::<f64>()
        && number.is_finite()
    {
        return Ok(Some(Content::Number(number)));
    }
    if trimmed.eq_ignore_ascii_case("true") {
        return Ok(Some(Content::Bool(true)));
    }
    if trimmed.eq_ignore_ascii_case("false") {
        return Ok(Some(Content::Bool(false)));
    }
    Ok(Some(Content::Text(text.to_owned())))
}

/// What a cell's content reads as when it is edited: a formula with its `=`.
#[must_use]
pub fn content_text(content: &Content) -> String {
    match content {
        Content::Number(number) => sheet_formula::print(&Expr::Number(*number)),
        Content::Text(text) => text.clone(),
        Content::Bool(true) => "TRUE".to_owned(),
        Content::Bool(false) => "FALSE".to_owned(),
        Content::Formula(formula) => format!("={formula}"),
    }
}

fn in_block(at: CellPos, from: CellPos, to: CellPos) -> bool {
    (from.col.min(to.col)..=from.col.max(to.col)).contains(&at.col)
        && (from.row.min(to.row)..=from.row.max(to.row)).contains(&at.row)
}

impl Project {
    /// The names of a node's outputs.
    fn node_outputs(&self, node: NodeId) -> Vec<String> {
        self.graph()
            .nodes
            .get(&node)
            .and_then(|node| self.ports_of(node))
            .map(|ports| ports.outputs.into_iter().map(|(name, _)| name).collect())
            .unwrap_or_default()
    }

    /// The text a cell is edited as: its formula, number or text. Empty for an empty cell.
    #[must_use]
    pub fn sheet_cell_text(&self, at: CellPos) -> String {
        self.sheet
            .contents
            .get(&at)
            .map(content_text)
            .unwrap_or_default()
    }

    /// Types `text` into a cell.
    ///
    /// # Errors
    ///
    /// The text starts with `=` and is not a formula, or the cell is a function cell or a result
    /// cell.
    pub fn sheet_set_text(&mut self, at: CellPos, text: &str) -> Result<(), EditError> {
        if !self.sheet_is_top() {
            return Err(EditError::Invalid(TOP_ONLY.to_owned()));
        }
        let content = parse_typed(text)?;
        if self.sheet.function_at(at).is_some() || self.sheet.readout_at(at).is_some() {
            return Err(EditError::Invalid(format!(
                "{} is a function or result cell; move it or clear it first",
                at.name()
            )));
        }
        match content {
            Some(content) => {
                self.sheet.contents.insert(at, content);
            }
            None => {
                self.sheet.contents.remove(&at);
            }
        }
        self.sync_formulas();
        Ok(())
    }

    /// Empties the cells of a block: what was typed in, and the format too when `formats` is set.
    /// Function cells and result cells stay.
    pub fn sheet_clear(&mut self, from: CellPos, to: CellPos, formats: bool) {
        if !self.sheet_is_top() {
            return;
        }
        self.sheet.contents.retain(|at, _| !in_block(*at, from, to));
        if formats {
            self.sheet.styles.retain(|at, _| !in_block(*at, from, to));
        }
        self.sync_formulas();
    }

    /// How a cell looks.
    #[must_use]
    pub fn sheet_style(&self, at: CellPos) -> CellStyle {
        self.sheet.styles.get(&at).copied().unwrap_or_default()
    }

    /// Changes how every cell of a block looks. A style that is the default again is not kept.
    pub fn sheet_restyle(&mut self, from: CellPos, to: CellPos, change: &dyn Fn(&mut CellStyle)) {
        if !self.sheet_is_top() {
            return;
        }
        for row in from.row.min(to.row)..=from.row.max(to.row) {
            for col in from.col.min(to.col)..=from.col.max(to.col) {
                let at = CellPos::new(col, row);
                let mut style = self.sheet_style(at);
                change(&mut style);
                if style == CellStyle::default() {
                    self.sheet.styles.remove(&at);
                } else {
                    self.sheet.styles.insert(at, style);
                }
            }
        }
    }

    /// Sets the width of a column in points; `None` is the standard width.
    pub fn sheet_set_col_width(&mut self, col: u32, width: Option<f32>) {
        if !self.sheet_is_top() {
            return;
        }
        match width {
            Some(width) => self.sheet.col_widths.insert(col, width.clamp(16.0, 800.0)),
            None => self.sheet.col_widths.remove(&col),
        };
    }

    /// Sets the height of a row in points; `None` is the standard height.
    pub fn sheet_set_row_height(&mut self, row: u32, height: Option<f32>) {
        if !self.sheet_is_top() {
            return;
        }
        match height {
            Some(height) => self
                .sheet
                .row_heights
                .insert(row, height.clamp(12.0, 600.0)),
            None => self.sheet.row_heights.remove(&row),
        };
    }

    /// Puts rows or columns in, or takes them out, and moves everything on the sheet with them:
    /// contents, formats, function cells, result cells and sizes. Every formula follows the cells
    /// it names. Taking out cells that hold a function cell is refused: delete its node first.
    ///
    /// # Errors
    ///
    /// The cells to remove hold a function cell.
    pub fn sheet_edit(&mut self, edit: Edit) -> Result<(), EditError> {
        if !self.sheet_is_top() {
            return Err(EditError::Invalid(TOP_ONLY.to_owned()));
        }
        let moved = |at: CellPos| {
            edit.cell(at.col, at.row)
                .map(|(col, row)| CellPos::new(col, row))
        };
        if self.sheet.cells.values().any(|at| moved(*at).is_none()) {
            return Err(EditError::Invalid(
                "a function cell is in the way: delete its node first".to_owned(),
            ));
        }
        let sheet = &mut self.sheet;
        for at in sheet.cells.values_mut() {
            if let Some(new) = moved(*at) {
                *at = new;
            }
        }
        sheet.readouts.retain_mut(|readout| {
            moved(readout.at).is_some_and(|new| {
                readout.at = new;
                true
            })
        });
        let contents = std::mem::take(&mut sheet.contents);
        for (at, content) in contents {
            let Some(new) = moved(at) else { continue };
            let content = match content {
                Content::Formula(text) => Content::Formula(match sheet_formula::parse(&text) {
                    Ok(tree) => sheet_formula::print(&tree.adjusted(edit)),
                    Err(_) => text,
                }),
                other => other,
            };
            sheet.contents.insert(new, content);
        }
        let formula_nodes = std::mem::take(&mut sheet.formula_nodes);
        let mut gone = Vec::new();
        for (at, id) in formula_nodes {
            match moved(at) {
                Some(new) => {
                    sheet.formula_nodes.insert(new, id);
                }
                None => gone.push(id),
            }
        }
        let styles = std::mem::take(&mut sheet.styles);
        for (at, style) in styles {
            if let Some(new) = moved(at) {
                sheet.styles.insert(new, style);
            }
        }
        let line = |sizes: &mut BTreeMap<u32, f32>, index: &dyn Fn(u32) -> Option<u32>| {
            let old = std::mem::take(sizes);
            for (line, size) in old {
                if let Some(new) = index(line) {
                    sizes.insert(new, size);
                }
            }
        };
        match edit {
            Edit::InsertRows { .. } | Edit::DeleteRows { .. } => {
                line(&mut sheet.row_heights, &|row| {
                    edit.cell(0, row).map(|(_, row)| row)
                })
            }
            Edit::InsertCols { .. } | Edit::DeleteCols { .. } => {
                line(&mut sheet.col_widths, &|col| {
                    edit.cell(col, 0).map(|(col, _)| col)
                })
            }
        }
        for id in gone {
            self.remove_node(id);
        }
        self.sync_formulas();
        Ok(())
    }

    /// Takes the cells of a block for the clipboard.
    #[must_use]
    pub fn sheet_copy_cells(&self, from: CellPos, to: CellPos) -> Vec<CopiedCell> {
        let (first_col, first_row) = (from.col.min(to.col), from.row.min(to.row));
        let mut copied = Vec::new();
        for row in first_row..=from.row.max(to.row) {
            for col in first_col..=from.col.max(to.col) {
                let at = CellPos::new(col, row);
                let content = self.sheet.contents.get(&at).cloned();
                let style = self.sheet_style(at);
                if content.is_some() || style != CellStyle::default() {
                    copied.push(CopiedCell {
                        dx: col - first_col,
                        dy: row - first_row,
                        content,
                        style,
                    });
                }
            }
        }
        copied
    }

    /// Puts copied cells down with the first cell of their block at `at`. A formula moves the
    /// addresses that are not fixed with `$`, as it would by hand. A cell that is a function cell
    /// or a result cell is left as it is.
    pub fn sheet_paste_cells(&mut self, at: CellPos, cells: &[CopiedCell], from: CellPos) {
        if !self.sheet_is_top() {
            return;
        }
        let dcol = i64::from(at.col) - i64::from(from.col);
        let drow = i64::from(at.row) - i64::from(from.row);
        for cell in cells {
            let target = CellPos::new(at.col + cell.dx, at.row + cell.dy);
            if self.sheet.function_at(target).is_some() || self.sheet.readout_at(target).is_some() {
                continue;
            }
            match &cell.content {
                Some(Content::Formula(text)) => {
                    let moved = sheet_formula::parse(text)
                        .map(|tree| sheet_formula::print(&tree.shifted(dcol, drow)))
                        .unwrap_or_else(|_| text.clone());
                    self.sheet.contents.insert(target, Content::Formula(moved));
                }
                Some(other) => {
                    self.sheet.contents.insert(target, other.clone());
                }
                None => {
                    self.sheet.contents.remove(&target);
                }
            }
            if cell.style == CellStyle::default() {
                self.sheet.styles.remove(&target);
            } else {
                self.sheet.styles.insert(target, cell.style);
            }
        }
        self.sync_formulas();
    }

    /// Fills a block downwards (or to the right) from its first row (or column): each cell
    /// copies the one before it, formulas shifted.
    pub fn sheet_fill(&mut self, from: CellPos, to: CellPos, down: bool) {
        if !self.sheet_is_top() {
            return;
        }
        let (first_col, first_row) = (from.col.min(to.col), from.row.min(to.row));
        let (last_col, last_row) = (from.col.max(to.col), from.row.max(to.row));
        let origin = CellPos::new(first_col, first_row);
        if down {
            let source = self.sheet_copy_cells(origin, CellPos::new(last_col, first_row));
            for row in first_row + 1..=last_row {
                self.sheet_paste_cells(CellPos::new(first_col, row), &source, origin);
            }
        } else {
            let source = self.sheet_copy_cells(origin, CellPos::new(first_col, last_row));
            for col in first_col + 1..=last_col {
                self.sheet_paste_cells(CellPos::new(col, first_row), &source, origin);
            }
        }
    }

    /// The names a formula can use: a node's name and the name of one of its outputs, `Blob.count`.
    fn sheet_name_value(
        &self,
        name: &str,
        output: &dyn Fn(NodeId, &str) -> Option<tool_api::Value>,
    ) -> Option<Value> {
        let (node_name, output_name) = name.split_once('.')?;
        let node = self
            .graph()
            .nodes
            .values()
            .find(|node| node.name.eq_ignore_ascii_case(node_name))?;
        let value = self
            .node_outputs(node.id)
            .into_iter()
            .find(|port| port.eq_ignore_ascii_case(output_name))
            .and_then(|port| output(node.id, &port))?;
        Some(sheet_value(&value))
    }

    /// Calculates the sheet. `output` gives what a node's output holds after the last run, so
    /// result cells, function cells and names such as `Blob.count` have values. A result cell
    /// whose node did not run is `#N/A`.
    #[must_use]
    pub fn sheet_values(
        &self,
        output: &dyn Fn(NodeId, &str) -> Option<tool_api::Value>,
    ) -> SheetValues {
        let mut grid = Grid::new();
        for (at, content) in &self.sheet.contents {
            let cell = match content {
                Content::Number(number) => Cell::Value(Value::Number(*number)),
                Content::Text(text) => Cell::Value(Value::Text(text.clone())),
                Content::Bool(flag) => Cell::Value(Value::Bool(*flag)),
                Content::Formula(text) => match sheet_formula::parse(text) {
                    Ok(tree) => Cell::Formula(tree),
                    Err(_) => Cell::Value(Value::Error(sheet_formula::CellError::Value)),
                },
            };
            grid.insert((at.col, at.row), cell);
        }
        for readout in &self.sheet.readouts {
            let value = output(readout.node, &readout.output)
                .map_or(Value::Error(sheet_formula::CellError::Na), |value| {
                    sheet_value(&value)
                });
            grid.insert((readout.at.col, readout.at.row), Cell::Value(value));
        }
        for (node, at) in &self.sheet.cells {
            // A function cell stands for its only output.
            let outputs = self.node_outputs(*node);
            if let [only] = outputs.as_slice() {
                let value = output(*node, only)
                    .map_or(Value::Error(sheet_formula::CellError::Na), |value| {
                        sheet_value(&value)
                    });
                grid.insert((at.col, at.row), Cell::Value(value));
            }
        }
        let done = sheet_formula::calculate(&grid, &|name| self.sheet_name_value(name, output));
        let mut cells = BTreeMap::new();
        for ((col, row), cell) in &grid {
            let at = CellPos::new(*col, *row);
            let value = match cell {
                Cell::Value(value) => value.clone(),
                Cell::Formula(_) => done.get(&(*col, *row)).cloned().unwrap_or_default(),
            };
            cells.insert(at, value);
        }
        SheetValues { cells }
    }
}

/// How a value shows in a cell with a number format.
#[must_use]
pub fn display(value: &Value, format: visioncore::NumberFormat) -> String {
    use visioncore::NumberFormat;
    let Value::Number(number) = value else {
        return value.as_text();
    };
    match format {
        NumberFormat::General => value.as_text(),
        NumberFormat::Number {
            decimals,
            thousands,
        } => {
            let text = format!("{:.*}", usize::from(decimals), number.abs());
            let text = if thousands {
                group_thousands(&text)
            } else {
                text
            };
            format!("{}{text}", if *number < 0.0 { "-" } else { "" })
        }
        NumberFormat::Percent { decimals } => {
            format!("{:.*}%", usize::from(decimals), number * 100.0)
        }
        NumberFormat::Scientific { decimals } => {
            let text = format!("{:.*e}", usize::from(decimals), number);
            match text.split_once('e') {
                Some((mantissa, exponent)) => {
                    let exponent: i32 = exponent.parse().unwrap_or(0);
                    format!(
                        "{mantissa}E{}{:02}",
                        if exponent < 0 { '-' } else { '+' },
                        exponent.abs()
                    )
                }
                None => text,
            }
        }
    }
}

/// `1234567.50` as `1,234,567.50`.
fn group_thousands(text: &str) -> String {
    let (whole, rest) = text
        .split_once('.')
        .map_or((text, ""), |(whole, rest)| (whole, rest));
    let mut grouped = String::new();
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    if rest.is_empty() && !text.contains('.') {
        grouped
    } else {
        format!("{grouped}.{rest}")
    }
}

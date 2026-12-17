//! What the shortcuts and the format toolbar of the sheet do: copy, paste, clear, fill, format
//! and put rows and columns in or out. Like the node editor's actions they are asked for with
//! [`SheetEditor::request`] and done once a frame, inside `show`.

use super::{CellPos, SheetEditor};
use studio_core::{CopiedCell, Project};
use visioncore::{Align, CellStyle, NumberFormat};

/// What a shortcut or a button of the sheet asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SheetAction {
    /// Remember the selected cells.
    Copy,
    /// Remember the selected cells and empty them.
    Cut,
    /// Put the remembered cells down at the chosen cell.
    Paste,
    /// Empty the selected cells (their format stays).
    Clear,
    /// Empty the selected cells and their format.
    ClearAll,
    /// Select every cell.
    SelectAll,
    /// Switch bold on or off.
    Bold,
    /// Switch italic on or off.
    Italic,
    /// Switch underline on or off.
    Underline,
    /// Where the text sits.
    Align(Align),
    /// How numbers show.
    Format(NumberFormat),
    /// The text color; `None` is the sheet's own.
    TextColor(Option<[u8; 3]>),
    /// The color behind the text; `None` is none.
    FillColor(Option<[u8; 3]>),
    /// Copy the top row of the selection down over the rest.
    FillDown,
    /// Copy the left column of the selection right over the rest.
    FillRight,
    /// Start typing into the chosen cell.
    Edit,
    /// Put rows in above the selection, as many as it has.
    InsertRows,
    /// Take out the rows of the selection.
    DeleteRows,
    /// Put columns in left of the selection, as many as it has.
    InsertCols,
    /// Take out the columns of the selection.
    DeleteCols,
}

impl SheetAction {
    /// The action a control asks for, when it asks for one.
    #[must_use]
    pub const fn of_control(control: crate::Control) -> Option<Self> {
        use crate::Control;
        match control {
            Control::SheetCopy => Some(Self::Copy),
            Control::SheetCut => Some(Self::Cut),
            Control::SheetPaste => Some(Self::Paste),
            Control::SheetClear => Some(Self::Clear),
            Control::SheetSelectAll => Some(Self::SelectAll),
            Control::SheetBold => Some(Self::Bold),
            Control::SheetItalic => Some(Self::Italic),
            Control::SheetUnderline => Some(Self::Underline),
            Control::SheetFillDown => Some(Self::FillDown),
            Control::SheetFillRight => Some(Self::FillRight),
            Control::SheetEdit => Some(Self::Edit),
            Control::SheetInsertRows => Some(Self::InsertRows),
            Control::SheetDeleteRows => Some(Self::DeleteRows),
            Control::SheetInsertCols => Some(Self::InsertCols),
            Control::SheetDeleteCols => Some(Self::DeleteCols),
            _ => None,
        }
    }
}

/// The cells on the clipboard, and the first cell of the block they came from.
#[derive(Default)]
pub(super) struct Clipboard {
    pub(super) cells: Vec<CopiedCell>,
    pub(super) from: Option<CellPos>,
}

/// The cells of a block as tab and line separated text, what other programs paste.
fn as_text(project: &Project, from: CellPos, to: CellPos) -> String {
    let (first, last) = (
        CellPos::new(from.col.min(to.col), from.row.min(to.row)),
        CellPos::new(from.col.max(to.col), from.row.max(to.row)),
    );
    (first.row..=last.row)
        .map(|row| {
            (first.col..=last.col)
                .map(|col| project.sheet_cell_text(CellPos::new(col, row)))
                .collect::<Vec<_>>()
                .join("\t")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

impl SheetEditor {
    /// Asks for something to be done at the end of the frame, as a shortcut does.
    pub fn request(&mut self, action: SheetAction) {
        self.requests.push(action);
    }

    /// Does what was asked since the last frame.
    pub(super) fn do_requests(&mut self, ui: &eframe::egui::Ui, project: &mut Project) {
        for action in std::mem::take(&mut self.requests) {
            self.message = None;
            self.do_action(ui, project, action);
        }
    }

    fn do_action(&mut self, ui: &eframe::egui::Ui, project: &mut Project, action: SheetAction) {
        if !project.sheet_is_top() && action != SheetAction::SelectAll {
            self.message = Some(studio_core::sheet_cells::TOP_ONLY.to_owned());
            return;
        }
        let (first, last) = self.block();
        let rows = last.row - first.row + 1;
        let cols = last.col - first.col + 1;
        match action {
            SheetAction::Copy | SheetAction::Cut => {
                self.clipboard.cells = project.sheet_copy_cells(first, last);
                self.clipboard.from = Some(first);
                self.copied_node = project.sheet_function_at(first).filter(|_| first == last);
                self.copied_text = as_text(project, first, last);
                ui.ctx().copy_text(self.copied_text.clone());
                if action == SheetAction::Cut {
                    project.sheet_clear(first, last, false);
                }
            }
            SheetAction::Paste => match self.pasted.take() {
                // Text another program copied.
                Some(text) if !text.is_empty() && text != self.copied_text => {
                    self.paste_text(project, first, &text);
                }
                _ => self.paste(project, first),
            },
            SheetAction::Clear => project.sheet_clear(first, last, false),
            SheetAction::ClearAll => project.sheet_clear(first, last, true),
            SheetAction::SelectAll => {
                let extent = project.sheet_extent().unwrap_or(CellPos::new(0, 0));
                self.anchor = CellPos::new(0, 0);
                self.cursor = CellPos::new(extent.col.max(25), extent.row.max(49));
            }
            SheetAction::Bold => {
                let on = !project.sheet_style(self.cursor).bold;
                project.sheet_restyle(first, last, &|style| style.bold = on);
            }
            SheetAction::Italic => {
                let on = !project.sheet_style(self.cursor).italic;
                project.sheet_restyle(first, last, &|style| style.italic = on);
            }
            SheetAction::Underline => {
                let on = !project.sheet_style(self.cursor).underline;
                project.sheet_restyle(first, last, &|style| style.underline = on);
            }
            SheetAction::Align(align) => {
                project.sheet_restyle(first, last, &|style| style.align = align);
            }
            SheetAction::Format(format) => {
                project.sheet_restyle(first, last, &|style| style.format = format);
            }
            SheetAction::TextColor(color) => {
                project.sheet_restyle(first, last, &|style: &mut CellStyle| style.color = color);
            }
            SheetAction::FillColor(color) => {
                project.sheet_restyle(first, last, &|style: &mut CellStyle| style.fill = color);
            }
            SheetAction::FillDown => project.sheet_fill(first, last, true),
            SheetAction::FillRight => project.sheet_fill(first, last, false),
            SheetAction::Edit => self.begin_edit(project, None),
            SheetAction::InsertRows => self.edit_lines(
                project,
                sheet_formula::Edit::InsertRows {
                    at: first.row,
                    count: rows,
                },
            ),
            SheetAction::DeleteRows => self.edit_lines(
                project,
                sheet_formula::Edit::DeleteRows {
                    at: first.row,
                    count: rows,
                },
            ),
            SheetAction::InsertCols => self.edit_lines(
                project,
                sheet_formula::Edit::InsertCols {
                    at: first.col,
                    count: cols,
                },
            ),
            SheetAction::DeleteCols => self.edit_lines(
                project,
                sheet_formula::Edit::DeleteCols {
                    at: first.col,
                    count: cols,
                },
            ),
        }
    }

    fn edit_lines(&mut self, project: &mut Project, edit: sheet_formula::Edit) {
        self.message = project
            .sheet_edit(edit)
            .err()
            .map(|error| error.to_string());
    }

    /// Puts what was copied at `at`: a function cell is copied as a tool, other cells as they
    /// are. Text from another program is put in cell by cell.
    fn paste(&mut self, project: &mut Project, at: CellPos) {
        if let Some(node) = self.copied_node
            && project.graph().nodes.contains_key(&node)
            && !project.sheet_occupied(at)
        {
            self.message = project
                .sheet_paste(node, at)
                .err()
                .map(|error| error.to_string());
            return;
        }
        if let Some(from) = self.clipboard.from {
            let cells = std::mem::take(&mut self.clipboard.cells);
            project.sheet_paste_cells(at, &cells, from);
            self.clipboard.cells = cells;
        }
    }

    /// Puts text from outside, tab and line separated, down with its first cell at `at`.
    pub(super) fn paste_text(&mut self, project: &mut Project, at: CellPos, text: &str) {
        for (dy, line) in text.lines().enumerate() {
            for (dx, cell) in line.split('\t').enumerate() {
                let target = CellPos::new(at.col + dx as u32, at.row + dy as u32);
                if let Err(error) = project.sheet_set_text(target, cell) {
                    self.message = Some(error.to_string());
                }
            }
        }
    }
}

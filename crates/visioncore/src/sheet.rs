//! The spreadsheet editor's view of a job: which cell each function sits in and which cells only
//! show a result.
//!
//! Like the node editor's layout, it is saved next to the job in its own file, never inside it:
//! the job is the same whichever editor is used. A function cell is a node, so it is a position
//! of that node; a readout cell is a note in the sheet that shows one output of a node and is not
//! a node of the job.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::graph::{Graph, Job, NodeKind};
use crate::id::NodeId;
use crate::job::JobError;

/// The version of the spreadsheet sidecar format.
pub const SHEET_SCHEMA_VERSION: u32 = 1;

/// A cell of the sheet: a column and a row, both counted from 0 (so column 0 row 0 is A1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CellPos {
    /// Column, from the left.
    pub col: u32,
    /// Row, from the top.
    pub row: u32,
}

impl CellPos {
    /// A cell.
    #[must_use]
    pub const fn new(col: u32, row: u32) -> Self {
        Self { col, row }
    }

    /// The cell `dx` columns to the right and `dy` rows down, or `None` when that is outside
    /// the sheet (left of column A or above row 1).
    #[must_use]
    pub fn offset(self, dx: i32, dy: i32) -> Option<Self> {
        let col = i64::from(self.col) + i64::from(dx);
        let row = i64::from(self.row) + i64::from(dy);
        Some(Self::new(
            u32::try_from(col).ok()?,
            u32::try_from(row).ok()?,
        ))
    }

    /// The cell a name such as `B3` stands for: letters for the column, then the row from 1.
    /// Capitals and small letters mean the same. `None` when it is not a cell name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        let name = name.trim();
        let split = name.find(|letter: char| !letter.is_ascii_alphabetic())?;
        let (letters, digits) = name.split_at(split);
        if letters.is_empty() || !digits.bytes().all(|digit| digit.is_ascii_digit()) {
            return None;
        }
        let mut column = 0_u32;
        for letter in letters.bytes() {
            let value = u32::from(letter.to_ascii_uppercase() - b'A') + 1;
            column = column.checked_mul(26)?.checked_add(value)?;
        }
        let row: u32 = digits.parse().ok()?;
        Some(Self::new(column - 1, row.checked_sub(1)?))
    }

    /// The name of the cell as a user reads it: the column as letters, the row from 1, for
    /// example `B3`.
    #[must_use]
    pub fn name(self) -> String {
        format!("{}{}", column_name(self.col), self.row + 1)
    }
}

/// The letters of a column: A to Z, then AA, AB, and so on.
#[must_use]
pub fn column_name(col: u32) -> String {
    let mut letters = Vec::new();
    let mut rest = col + 1;
    while rest > 0 {
        let digit = u8::try_from((rest - 1) % 26).unwrap_or(0);
        letters.push(char::from(b'A' + digit));
        rest = (rest - 1) / 26;
    }
    letters.iter().rev().collect()
}

/// A cell that shows one output of a node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Readout {
    /// Where it is.
    pub at: CellPos,
    /// The node whose output it shows.
    pub node: NodeId,
    /// The output port.
    pub output: String,
    /// The text next to the value.
    pub label: String,
}

/// The spreadsheet view of a job.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    /// Version of the file format.
    pub schema_version: u32,
    /// Where the function cells (the nodes) are.
    pub cells: BTreeMap<NodeId, CellPos>,
    /// The result cells.
    pub readouts: Vec<Readout>,
}

impl Default for Sheet {
    fn default() -> Self {
        Self {
            schema_version: SHEET_SCHEMA_VERSION,
            cells: BTreeMap::new(),
            readouts: Vec::new(),
        }
    }
}

fn collect_ids(graph: &Graph, ids: &mut Vec<NodeId>) {
    for (id, node) in &graph.nodes {
        ids.push(*id);
        if let NodeKind::Folder(folder) = &node.kind {
            collect_ids(&folder.body.graph, ids);
        }
    }
}

impl Sheet {
    /// What is in the cell: a function cell (a node) or a readout.
    #[must_use]
    pub fn occupied(&self, at: CellPos) -> bool {
        self.cells.values().any(|cell| *cell == at)
            || self.readouts.iter().any(|readout| readout.at == at)
    }

    /// The node whose function cell is `at`.
    #[must_use]
    pub fn function_at(&self, at: CellPos) -> Option<NodeId> {
        self.cells
            .iter()
            .find(|(_, cell)| **cell == at)
            .map(|(id, _)| *id)
    }

    /// The readout in the cell `at`, as its index.
    #[must_use]
    pub fn readout_at(&self, at: CellPos) -> Option<usize> {
        self.readouts.iter().position(|readout| readout.at == at)
    }

    /// The last column and row that hold something, or `None` for an empty sheet.
    #[must_use]
    pub fn extent(&self) -> Option<CellPos> {
        let positions = self
            .cells
            .values()
            .copied()
            .chain(self.readouts.iter().map(|readout| readout.at));
        positions.fold(None, |found: Option<CellPos>, at| {
            Some(found.map_or(at, |known| {
                CellPos::new(known.col.max(at.col), known.row.max(at.row))
            }))
        })
    }

    /// Drops what refers to nodes that are no longer in the job: their cells and the readouts of
    /// their outputs.
    pub fn prune(&mut self, job: &Job) {
        let mut ids = Vec::new();
        collect_ids(&job.graph, &mut ids);
        for block in job.blocks.values() {
            collect_ids(&block.body.graph, &mut ids);
        }
        self.cells.retain(|id, _| ids.contains(id));
        self.readouts.retain(|readout| ids.contains(&readout.node));
    }

    /// Writes the sheet as deterministic JSON.
    ///
    /// # Errors
    ///
    /// The sheet cannot be turned into JSON.
    pub fn to_json(&self) -> Result<String, JobError> {
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        Ok(text)
    }

    /// Reads a sheet from JSON.
    ///
    /// # Errors
    ///
    /// The text is not a sheet.
    pub fn from_json(text: &str) -> Result<Self, JobError> {
        Ok(serde_json::from_str(text)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{Node, ToolNode};

    #[test]
    fn columns_are_named_like_a_spreadsheet() {
        let names: Vec<String> = [0, 1, 25, 26, 27, 51, 52, 701, 702]
            .into_iter()
            .map(column_name)
            .collect();
        assert_eq!(names, ["A", "B", "Z", "AA", "AB", "AZ", "BA", "ZZ", "AAA"]);
        assert_eq!(CellPos::new(1, 2).name(), "B3");
    }

    #[test]
    fn a_cell_name_is_read_back() {
        for (name, cell) in [
            ("A1", CellPos::new(0, 0)),
            ("b3", CellPos::new(1, 2)),
            (" AA10 ", CellPos::new(26, 9)),
        ] {
            assert_eq!(CellPos::parse(name), Some(cell), "{name}");
        }
        for name in ["", "A", "7", "A0", "B3x", "3B", "A-1", "$A$1"] {
            assert_eq!(CellPos::parse(name), None, "{name}");
        }
        for col in [0, 25, 26, 701, 702] {
            let cell = CellPos::new(col, 4);
            assert_eq!(CellPos::parse(&cell.name()), Some(cell));
        }
    }

    #[test]
    fn a_cell_offset_stays_inside_the_sheet() {
        let at = CellPos::new(2, 1);
        assert_eq!(at.offset(1, 2), Some(CellPos::new(3, 3)));
        assert_eq!(at.offset(-2, -1), Some(CellPos::new(0, 0)));
        assert_eq!(at.offset(-3, 0), None);
        assert_eq!(at.offset(0, -2), None);
    }

    #[test]
    fn a_sheet_round_trips_and_drops_what_the_job_no_longer_has() -> Result<(), JobError> {
        let mut job = Job::new("sheet");
        let kept = job
            .graph
            .add(Node::new("kept", NodeKind::Tool(ToolNode::default())));
        let gone = NodeId::new();
        let mut sheet = Sheet::default();
        sheet.cells.insert(kept, CellPos::new(0, 0));
        sheet.cells.insert(gone, CellPos::new(0, 4));
        for node in [kept, gone] {
            sheet.readouts.push(Readout {
                at: CellPos::new(1, 0),
                node,
                output: "count".to_owned(),
                label: "Count".to_owned(),
            });
        }
        assert_eq!(sheet.extent(), Some(CellPos::new(1, 4)));
        sheet.prune(&job);
        assert_eq!(sheet.cells.len(), 1);
        assert_eq!(sheet.readouts.len(), 1);
        assert!(sheet.occupied(CellPos::new(0, 0)));
        assert!(!sheet.occupied(CellPos::new(5, 5)));
        assert_eq!(sheet.function_at(CellPos::new(0, 0)), Some(kept));
        assert_eq!(sheet.readout_at(CellPos::new(1, 0)), Some(0));
        let text = sheet.to_json()?;
        assert_eq!(Sheet::from_json(&text)?, sheet);
        assert!(
            !job.to_json()?.contains("Count"),
            "the sheet is not in the job"
        );
        Ok(())
    }
}

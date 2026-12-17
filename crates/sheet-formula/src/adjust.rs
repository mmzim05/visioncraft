//! Shifting references: when a formula is copied, and when rows or columns come or go.

use crate::ast::{Addr, Expr};
use crate::value::CellError;

/// A change of the sheet's shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    /// `count` rows are put in before row `at`.
    InsertRows {
        /// The first row that moves down.
        at: u32,
        /// How many rows.
        count: u32,
    },
    /// `count` rows starting at `at` are removed.
    DeleteRows {
        /// The first row that goes.
        at: u32,
        /// How many rows.
        count: u32,
    },
    /// `count` columns are put in before column `at`.
    InsertCols {
        /// The first column that moves right.
        at: u32,
        /// How many columns.
        count: u32,
    },
    /// `count` columns starting at `at` are removed.
    DeleteCols {
        /// The first column that goes.
        at: u32,
        /// How many columns.
        count: u32,
    },
}

impl Edit {
    /// Where a cell is after the edit, or `None` when the edit removed it.
    #[must_use]
    pub const fn cell(self, col: u32, row: u32) -> Option<(u32, u32)> {
        match self {
            Self::InsertRows { at, count } => {
                Some((col, if row >= at { row + count } else { row }))
            }
            Self::InsertCols { at, count } => {
                Some((if col >= at { col + count } else { col }, row))
            }
            Self::DeleteRows { at, count } => {
                if row < at {
                    Some((col, row))
                } else if row < at + count {
                    None
                } else {
                    Some((col, row - count))
                }
            }
            Self::DeleteCols { at, count } => {
                if col < at {
                    Some((col, row))
                } else if col < at + count {
                    None
                } else {
                    Some((col - count, row))
                }
            }
        }
    }

    /// Where the end of a block is after the edit. The ends of a block that loses some of its
    /// cells close up: a block loses only the cells that went.
    fn range(self, from: Addr, to: Addr) -> Option<(Addr, Addr)> {
        let line =
            |first: u32, last: u32, at: u32, count: u32, insert: bool| -> Option<(u32, u32)> {
                if insert {
                    let move_end = |x: u32| if x >= at { x + count } else { x };
                    // Cells put in inside the block make it longer.
                    Some((move_end(first), move_end(last)))
                } else {
                    let end = at + count;
                    // Everything of the block went.
                    if first >= at && last < end {
                        return None;
                    }
                    let new_first = if first >= end {
                        first - count
                    } else if first >= at {
                        at
                    } else {
                        first
                    };
                    let new_last = if last >= end {
                        last - count
                    } else if last >= at {
                        // The block started above the cells that went, so `at` is at least 1.
                        at - 1
                    } else {
                        last
                    };
                    Some((new_first, new_last))
                }
            };
        match self {
            Self::InsertRows { at, count } | Self::DeleteRows { at, count } => {
                let (first, last) = line(
                    from.row,
                    to.row,
                    at,
                    count,
                    matches!(self, Self::InsertRows { .. }),
                )?;
                Some((Addr { row: first, ..from }, Addr { row: last, ..to }))
            }
            Self::InsertCols { at, count } | Self::DeleteCols { at, count } => {
                let (first, last) = line(
                    from.col,
                    to.col,
                    at,
                    count,
                    matches!(self, Self::InsertCols { .. }),
                )?;
                Some((Addr { col: first, ..from }, Addr { col: last, ..to }))
            }
        }
    }
}

impl Expr {
    /// The formula as it reads after it is copied `dcol` columns right and `drow` rows down:
    /// every address that is not fixed with `$` moves. An address that would leave the sheet
    /// becomes `#REF!`.
    #[must_use]
    pub fn shifted(&self, dcol: i64, drow: i64) -> Self {
        self.map_addrs(&|at| {
            let col = if at.col_abs {
                i64::from(at.col)
            } else {
                i64::from(at.col) + dcol
            };
            let row = if at.row_abs {
                i64::from(at.row)
            } else {
                i64::from(at.row) + drow
            };
            Some(Addr {
                col: u32::try_from(col).ok()?,
                row: u32::try_from(row).ok()?,
                ..at
            })
        })
    }

    /// The formula as it reads after rows or columns were put in or removed. References to
    /// cells that went become `#REF!`. `$` does not matter here: a cell that moves is followed.
    #[must_use]
    pub fn adjusted(&self, edit: Edit) -> Self {
        self.map_blocks(&|from, to| edit.range(from, to))
    }

    fn map_addrs(&self, change: &dyn Fn(Addr) -> Option<Addr>) -> Self {
        self.map_blocks(&|from, to| Some((change(from)?, change(to)?)))
    }

    fn map_blocks(&self, change: &dyn Fn(Addr, Addr) -> Option<(Addr, Addr)>) -> Self {
        match self {
            Self::Ref(at) => {
                change(*at, *at).map_or(Self::Error(CellError::Ref), |(new, _)| Self::Ref(new))
            }
            Self::Range(from, to) => {
                change(*from, *to).map_or(Self::Error(CellError::Ref), |(first, last)| {
                    if first == last {
                        Self::Ref(first)
                    } else {
                        Self::Range(first, last)
                    }
                })
            }
            Self::Unary(op, inner) => Self::Unary(*op, Box::new(inner.map_blocks(change))),
            Self::Percent(inner) => Self::Percent(Box::new(inner.map_blocks(change))),
            Self::Binary(op, left, right) => Self::Binary(
                *op,
                Box::new(left.map_blocks(change)),
                Box::new(right.map_blocks(change)),
            ),
            Self::Call(name, arguments) => Self::Call(
                name.clone(),
                arguments
                    .iter()
                    .map(|each| each.map_blocks(change))
                    .collect(),
            ),
            other => other.clone(),
        }
    }
}

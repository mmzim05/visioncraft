//! The formula language of the spreadsheet editor: `=SUM(A1:A3) * 2`. It knows nothing of
//! egui, of nodes or of the job. A cell is a column and a row (both counted from 0), a value is a
//! number, text, truth value, error or nothing, and a formula is parsed once into an [`Expr`] that
//! can be printed again, shifted when it is copied, adjusted when rows or columns come or go, and
//! evaluated against any grid of values.
//!
//! The layers follow the usual spreadsheet engine: text to [`Expr`] (`parse`), [`Expr`] to text
//! (`print`), [`Expr`] to [`Expr`] (`adjust`), [`Expr`] to [`Value`] (`eval`, `functions`), and a
//! whole grid at once with cycle detection (`calc`).

mod adjust;
mod ast;
mod calc;
mod eval;
mod functions;
mod parse;
mod print;
mod value;

pub use adjust::Edit;
pub use ast::{Addr, BinOp, Expr, GETTERS, UnOp, getter_name};
pub use calc::{Cell, Grid, calculate};
pub use eval::{Cells, eval};
pub use parse::{ParseError, parse};
pub use print::{column_name, print};
pub use value::{CellError, Value};

#[cfg(test)]
mod tests;

//! A whole grid at once: every formula calculated once, in the order its cells need.

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::Expr;
use crate::eval::{Cells, eval};
use crate::value::{CellError, Value};

/// What is in a cell.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    /// A value that was typed in.
    Value(Value),
    /// A formula.
    Formula(Expr),
}

/// The cells of a sheet by column and row.
pub type Grid = BTreeMap<(u32, u32), Cell>;

struct Book<'a> {
    grid: &'a Grid,
    outside: &'a dyn Fn(&str) -> Option<Value>,
    /// The cells calculated so far.
    done: BTreeMap<(u32, u32), Value>,
    /// The cells being calculated: meeting one again is a loop.
    busy: BTreeSet<(u32, u32)>,
}

impl Cells for Book<'_> {
    fn value(&mut self, col: u32, row: u32) -> Value {
        let at = (col, row);
        match self.grid.get(&at) {
            None => Value::Empty,
            Some(Cell::Value(value)) => value.clone(),
            Some(Cell::Formula(expr)) => {
                if let Some(value) = self.done.get(&at) {
                    return value.clone();
                }
                if !self.busy.insert(at) {
                    return Value::Error(CellError::Circular);
                }
                let value = eval(expr, self);
                self.busy.remove(&at);
                self.done.insert(at, value.clone());
                value
            }
        }
    }

    fn name(&mut self, name: &str) -> Option<Value> {
        (self.outside)(name)
    }
}

/// Calculates every formula of the grid. `outside` gives the value of a name that is not a
/// function (a node's output the sheet reads). A formula that depends on itself, directly or
/// through others, is `#CIRCULAR!`, and so is every formula that reads it.
#[must_use]
pub fn calculate(
    grid: &Grid,
    outside: &dyn Fn(&str) -> Option<Value>,
) -> BTreeMap<(u32, u32), Value> {
    let mut book = Book {
        grid,
        outside,
        done: BTreeMap::new(),
        busy: BTreeSet::new(),
    };
    for (&(col, row), cell) in grid {
        if matches!(cell, Cell::Formula(_)) {
            book.value(col, row);
        }
    }
    book.done
}

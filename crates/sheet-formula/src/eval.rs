//! Syntax tree to value.

use std::cmp::Ordering;

use crate::ast::{Addr, BinOp, Expr, UnOp};
use crate::value::{CellError, Value};

/// Where the values of the cells come from.
pub trait Cells {
    /// The value of a cell. A formula cell is calculated first; a cell nobody wrote to is empty.
    fn value(&mut self, col: u32, row: u32) -> Value;

    /// The value of a name that is not a function: a part of the program the sheet can read.
    /// `None` makes the formula `#NAME?`.
    fn name(&mut self, _name: &str) -> Option<Value> {
        None
    }
}

/// What a function argument is: one value or a block of cells.
pub(crate) enum Arg {
    /// One value.
    One(Value),
    /// A block, row by row.
    Block { values: Vec<Value> },
}

impl Arg {
    /// Every value in the argument.
    pub(crate) fn values(&self) -> &[Value] {
        match self {
            Self::One(value) => std::slice::from_ref(value),
            Self::Block { values, .. } => values,
        }
    }

    pub(crate) const fn is_block(&self) -> bool {
        matches!(self, Self::Block { .. })
    }

    /// The value, when the argument is one.
    pub(crate) fn scalar(&self) -> Value {
        match self {
            Self::One(value) => value.clone(),
            Self::Block { values, .. } if values.len() == 1 => values[0].clone(),
            Self::Block { .. } => Value::Error(CellError::Value),
        }
    }
}

/// Calculates a formula.
pub fn eval(expr: &Expr, cells: &mut dyn Cells) -> Value {
    match arg(expr, cells) {
        Arg::One(value) => value,
        block @ Arg::Block { .. } => block.scalar(),
    }
}

fn block(from: Addr, to: Addr, cells: &mut dyn Cells) -> Arg {
    let (first_col, last_col) = (from.col.min(to.col), from.col.max(to.col));
    let (first_row, last_row) = (from.row.min(to.row), from.row.max(to.row));
    // A block is capped: a formula over a million cells is a mistake, not a program.
    let cells_count = u64::from(last_col - first_col + 1) * u64::from(last_row - first_row + 1);
    if cells_count > 1_000_000 {
        return Arg::One(Value::Error(CellError::Value));
    }
    let mut values = Vec::new();
    for row in first_row..=last_row {
        for col in first_col..=last_col {
            values.push(cells.value(col, row));
        }
    }
    Arg::Block { values }
}

pub(crate) fn arg(expr: &Expr, cells: &mut dyn Cells) -> Arg {
    match expr {
        Expr::Range(from, to) => block(*from, *to, cells),
        // A cell named in a call is a block of one: text in it is left out of a sum.
        Expr::Ref(at) => Arg::Block {
            values: vec![cells.value(at.col, at.row)],
        },
        Expr::Call(name, arguments) => Arg::One(call(name, arguments, cells)),
        other => Arg::One(scalar(other, cells)),
    }
}

fn scalar(expr: &Expr, cells: &mut dyn Cells) -> Value {
    match expr {
        Expr::Number(number) => Value::Number(*number),
        Expr::Text(text) => Value::Text(text.clone()),
        Expr::Bool(truth) => Value::Bool(*truth),
        Expr::Error(error) => Value::Error(*error),
        Expr::Ref(at) => cells.value(at.col, at.row),
        Expr::Range(..) | Expr::Call(..) => eval(expr, cells),
        Expr::Name(name) => cells.name(name).unwrap_or(Value::Error(CellError::Name)),
        Expr::Unary(op, inner) => match eval(inner, cells).number() {
            Ok(number) => Value::Number(if *op == UnOp::Neg { -number } else { number }),
            Err(error) => Value::Error(error),
        },
        Expr::Percent(inner) => match eval(inner, cells).number() {
            Ok(number) => Value::Number(number / 100.0),
            Err(error) => Value::Error(error),
        },
        Expr::Binary(op, left, right) => {
            let left = eval(left, cells);
            let right = eval(right, cells);
            binary(*op, &left, &right)
        }
    }
}

fn call(name: &str, arguments: &[Expr], cells: &mut dyn Cells) -> Value {
    if let Some(read) = crate::ast::getter_name(name, arguments) {
        return cells.name(&read).unwrap_or(Value::Error(CellError::Name));
    }
    // These take their arguments as they need them: the branch not chosen is not calculated.
    match name {
        "IF" => {
            let Some(test) = arguments.first() else {
                return Value::Error(CellError::Value);
            };
            return match eval(test, cells).truth() {
                Ok(true) => arguments
                    .get(1)
                    .map_or(Value::Bool(true), |branch| eval(branch, cells)),
                Ok(false) => arguments
                    .get(2)
                    .map_or(Value::Bool(false), |branch| eval(branch, cells)),
                Err(error) => Value::Error(error),
            };
        }
        "IFERROR" | "IFNA" => {
            let (Some(first), Some(other)) = (arguments.first(), arguments.get(1)) else {
                return Value::Error(CellError::Value);
            };
            let value = eval(first, cells);
            let caught = matches!(
                (&value, name),
                (Value::Error(CellError::Na), "IFNA") | (Value::Error(_), "IFERROR")
            );
            return if caught { eval(other, cells) } else { value };
        }
        _ => {}
    }
    let args: Vec<Arg> = arguments.iter().map(|each| arg(each, cells)).collect();
    crate::functions::call(name, &args)
}

fn binary(op: BinOp, left: &Value, right: &Value) -> Value {
    match op {
        BinOp::Concat => {
            if let Value::Error(error) = left {
                return Value::Error(*error);
            }
            if let Value::Error(error) = right {
                return Value::Error(*error);
            }
            Value::Text(format!("{}{}", left.as_text(), right.as_text()))
        }
        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
            if let Value::Error(error) = left {
                return Value::Error(*error);
            }
            if let Value::Error(error) = right {
                return Value::Error(*error);
            }
            let order = compare(left, right);
            Value::Bool(match op {
                BinOp::Eq => order == Ordering::Equal,
                BinOp::Ne => order != Ordering::Equal,
                BinOp::Lt => order == Ordering::Less,
                BinOp::Le => order != Ordering::Greater,
                BinOp::Gt => order == Ordering::Greater,
                _ => order != Ordering::Less,
            })
        }
        _ => {
            let (a, b) = match (left.number(), right.number()) {
                (Ok(a), Ok(b)) => (a, b),
                (Err(error), _) | (_, Err(error)) => return Value::Error(error),
            };
            let result = match op {
                BinOp::Add => a + b,
                BinOp::Sub => a - b,
                BinOp::Mul => a * b,
                BinOp::Div if b == 0.0 => return Value::Error(CellError::Div0),
                BinOp::Div => a / b,
                _ => {
                    let power = a.powf(b);
                    if power.is_nan() {
                        return Value::Error(CellError::Num);
                    }
                    power
                }
            };
            if result.is_finite() {
                Value::Number(result)
            } else {
                Value::Error(CellError::Num)
            }
        }
    }
}

/// How two values order: numbers before text before truth values; text without regard to case;
/// nothing counts as 0 against a number and as empty text against text.
pub(crate) fn compare(left: &Value, right: &Value) -> Ordering {
    fn kind(value: &Value) -> u8 {
        match value {
            Value::Empty | Value::Number(_) => 0,
            Value::Text(_) => 1,
            Value::Bool(_) => 2,
            Value::Error(_) => 3,
        }
    }
    match (left, right) {
        (Value::Empty, Value::Text(text)) => String::new().cmp(&text.to_lowercase()),
        (Value::Text(text), Value::Empty) => text.to_lowercase().cmp(&String::new()),
        (Value::Text(a), Value::Text(b)) => a.to_lowercase().cmp(&b.to_lowercase()),
        (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
        (a, b) if kind(a) == 0 && kind(b) == 0 => {
            let a = a.number().unwrap_or(0.0);
            let b = b.number().unwrap_or(0.0);
            a.partial_cmp(&b).unwrap_or(Ordering::Equal)
        }
        (a, b) => kind(a).cmp(&kind(b)),
    }
}

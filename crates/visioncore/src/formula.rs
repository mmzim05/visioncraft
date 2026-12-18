//! Formula nodes: a spreadsheet formula run as a node. The sheet of the studio turns each formula
//! typed into a cell into one of these, so the program computes what the sheet shows.
//!
//! The formula is the `code` of a [`ScriptNode`](crate::ScriptNode) whose language is
//! [`ScriptLanguage::Formula`](crate::ScriptLanguage::Formula). Each input pin is a cell the
//! formula reads, named as the cell (`C6`), or a part of the program, named like the name with
//! the dot made an underscore (`Blob.count` is the pin `Blob_count`). The output pin is `result`.

use std::collections::BTreeMap;

use sheet_formula::{CellError, Cells, Value as Sheet, column_name};
use tool_api::{IntKind, Integer, PortType, Value};

use crate::graph::Pin;
use crate::script::{ScriptEngine, ScriptRequest};

/// The name of the output pin of a formula node.
pub const RESULT: &str = "result";

/// The name of the second output pin: the result rounded to a whole number, for the parameters
/// that take whole numbers (most of the tools'). A result beyond what 32 bits hold is cut to it.
pub const WHOLE: &str = "whole";

/// The output pins of a formula node.
#[must_use]
pub fn output_pins() -> Vec<Pin> {
    vec![
        Pin {
            name: RESULT.to_owned(),
            port_type: PortType::LReal,
        },
        Pin {
            name: WHOLE.to_owned(),
            port_type: PortType::Integer(IntKind::DInt),
        },
    ]
}

/// What a formula node gives for a number.
fn both(number: f64) -> Result<BTreeMap<String, Value>, String> {
    let rounded = number
        .round()
        .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i128;
    let whole = Integer::new(IntKind::DInt, rounded).map_err(|error| error.to_string())?;
    Ok(BTreeMap::from([
        (RESULT.to_owned(), Value::LReal(number)),
        (WHOLE.to_owned(), Value::Integer(whole)),
    ]))
}

/// The pin that carries the value of a name such as `Blob.count`.
#[must_use]
pub fn name_pin(name: &str) -> String {
    name.replace('.', "_")
}

/// The pin that carries the value of a cell.
#[must_use]
pub fn cell_pin(col: u32, row: u32) -> String {
    format!("{}{}", column_name(col), row + 1)
}

/// A value of the program as a value of a sheet. Pictures, shapes and the like have no place in a
/// cell, so they are `#N/A` there.
#[must_use]
pub fn to_sheet_value(value: &Value) -> Sheet {
    match value {
        Value::Integer(integer) => Sheet::Number(integer.value() as f64),
        Value::Real(real) => Sheet::Number(f64::from(*real)),
        Value::LReal(real) => Sheet::Number(*real),
        Value::Bool(flag) => Sheet::Bool(*flag),
        Value::Text(text) => Sheet::Text(text.clone()),
        _ => Sheet::Error(CellError::Na),
    }
}

/// A name that reads a number inside a shape, `Tool.output.part`, as the name of the output and
/// the part. `None` when the name has no part.
#[must_use]
pub fn split_part(name: &str) -> Option<(&str, &str)> {
    let (shape, part) = name.rsplit_once('.')?;
    shape.contains('.').then_some((shape, part))
}

/// A number inside a shape: `x` and `y` of a point, the ends `ax`, `ay`, `bx`, `by` and the
/// `length` and `angle` (degrees, from the first end to the second) of a line, `x`, `y`, `radius`
/// and `diameter` of a circle, `x`, `y`, `radius_x`, `radius_y` and `angle` of an ellipse. Names
/// are in small letters.
#[must_use]
pub fn part(value: &Value, part: &str) -> Option<f64> {
    let part = part.to_ascii_lowercase();
    match (value, part.as_str()) {
        (Value::Point(point), "x") => Some(point.x),
        (Value::Point(point), "y") => Some(point.y),
        (Value::Line(line), "ax") => Some(line.a.x),
        (Value::Line(line), "ay") => Some(line.a.y),
        (Value::Line(line), "bx") => Some(line.b.x),
        (Value::Line(line), "by") => Some(line.b.y),
        (Value::Line(line), "length") => Some((line.b.x - line.a.x).hypot(line.b.y - line.a.y)),
        (Value::Line(line), "angle") => Some(
            (line.b.y - line.a.y)
                .atan2(line.b.x - line.a.x)
                .to_degrees(),
        ),
        (Value::Circle(circle), "x") => Some(circle.center.x),
        (Value::Circle(circle), "y") => Some(circle.center.y),
        (Value::Circle(circle), "radius") => Some(circle.radius),
        (Value::Circle(circle), "diameter") => Some(circle.radius * 2.0),
        (Value::Ellipse(ellipse), "x") => Some(ellipse.center.x),
        (Value::Ellipse(ellipse), "y") => Some(ellipse.center.y),
        (Value::Ellipse(ellipse), "radius_x") => Some(ellipse.radius_x),
        (Value::Ellipse(ellipse), "radius_y") => Some(ellipse.radius_y),
        (Value::Ellipse(ellipse), "angle") => Some(ellipse.angle_deg),
        _ => None,
    }
}

/// The values the pins of a formula node have this scan.
struct Pins<'a>(&'a BTreeMap<String, Value>);

impl Cells for Pins<'_> {
    fn value(&mut self, col: u32, row: u32) -> Sheet {
        self.0
            .get(&cell_pin(col, row))
            .map_or(Sheet::Empty, to_sheet_value)
    }

    fn name(&mut self, name: &str) -> Option<Sheet> {
        if let Some(value) = self.0.get(&name_pin(name)) {
            return Some(to_sheet_value(value));
        }
        // `Find circle.circle.radius`: a number inside a shape.
        let (shape, part_name) = split_part(name)?;
        let value = self.0.get(&name_pin(shape))?;
        Some(part(value, part_name).map_or(Sheet::Error(CellError::Na), Sheet::Number))
    }
}

/// Runs formulas. It has no state, so one value serves every node.
pub struct FormulaEngine;

impl ScriptEngine for FormulaEngine {
    fn run(&self, request: &ScriptRequest<'_>) -> Result<BTreeMap<String, Value>, String> {
        let tree = sheet_formula::parse(request.code.trim().trim_start_matches('='))
            .map_err(|error| format!("not a formula: {error}"))?;
        match sheet_formula::eval(&tree, &mut Pins(request.inputs)) {
            Sheet::Number(number) if number.is_finite() => both(number),
            Sheet::Bool(flag) => both(if flag { 1.0 } else { 0.0 }),
            Sheet::Empty => both(0.0),
            Sheet::Error(error) => Err(format!("the formula gives {}", error.text())),
            Sheet::Text(_) | Sheet::Number(_) => {
                Err("the formula does not give a number".to_owned())
            }
        }
    }

    fn check(&self, code: &str, _inputs: &[String]) -> Result<(), String> {
        sheet_formula::parse(code.trim().trim_start_matches('='))
            .map(|_| ())
            .map_err(|error| format!("not a formula: {error}"))
    }
}

//! The worksheet functions.

use std::cmp::Ordering;

use crate::eval::{Arg, compare};
use crate::value::{CellError, Value};

type Result<T> = std::result::Result<T, CellError>;

/// Calls a function whose arguments are calculated.
pub(crate) fn call(name: &str, args: &[Arg]) -> Value {
    match run(name, args) {
        Ok(value) => value,
        Err(error) => Value::Error(error),
    }
}

fn num(value: f64) -> Result<Value> {
    if value.is_finite() {
        Ok(Value::Number(value))
    } else {
        Err(CellError::Num)
    }
}

fn arg_at(args: &[Arg], index: usize) -> Result<&Arg> {
    args.get(index).ok_or(CellError::Value)
}

fn number_at(args: &[Arg], index: usize) -> Result<f64> {
    arg_at(args, index)?.scalar().number()
}

fn text_at(args: &[Arg], index: usize) -> Result<String> {
    match arg_at(args, index)?.scalar() {
        Value::Error(error) => Err(error),
        other => Ok(other.as_text()),
    }
}

/// The numbers in the arguments. In a block only numbers count; a value written straight in the
/// call counts when it reads as a number.
fn numbers(args: &[Arg]) -> Result<Vec<f64>> {
    let mut found = Vec::new();
    for each in args {
        if each.is_block() {
            for value in each.values() {
                match value {
                    Value::Number(number) => found.push(*number),
                    Value::Error(error) => return Err(*error),
                    _ => {}
                }
            }
        } else {
            match each.scalar() {
                Value::Empty => {}
                other => found.push(other.number()?),
            }
        }
    }
    Ok(found)
}

fn all_values(args: &[Arg]) -> impl Iterator<Item = &Value> {
    args.iter().flat_map(|each| each.values().iter())
}

fn truths(args: &[Arg]) -> Result<Vec<bool>> {
    let mut found = Vec::new();
    for each in args {
        for value in each.values() {
            match value {
                Value::Empty => {}
                Value::Text(_) if each.is_block() => {}
                other => found.push(other.truth()?),
            }
        }
    }
    if found.is_empty() {
        Err(CellError::Value)
    } else {
        Ok(found)
    }
}

fn round_to(value: f64, digits: f64, mode: fn(f64) -> f64) -> f64 {
    let scale = 10_f64.powf(digits.trunc());
    mode(value * scale) / scale
}

/// Whether a value meets a condition of COUNTIF and SUMIF: `5`, `">5"`, `"<>x"`, `"=abc"`.
fn matches_criterion(value: &Value, criterion: &Value) -> bool {
    let text = match criterion {
        Value::Text(text) => text.clone(),
        other => return compare(value, other) == Ordering::Equal,
    };
    let (op, rest) = ["<>", "<=", ">=", "<", ">", "="]
        .into_iter()
        .find_map(|op| text.strip_prefix(op).map(|rest| (op, rest)))
        .unwrap_or(("=", text.as_str()));
    let wanted = rest
        .trim()
        .parse::<f64>()
        .map_or_else(|_| Value::Text(rest.to_owned()), Value::Number);
    // A number never meets a text condition, and the other way round.
    let same_kind = matches!(
        (value, &wanted),
        (Value::Number(_), Value::Number(_)) | (Value::Text(_), Value::Text(_))
    );
    if !same_kind {
        return op == "<>";
    }
    let order = compare(value, &wanted);
    match op {
        "<>" => order != Ordering::Equal,
        "<=" => order != Ordering::Greater,
        ">=" => order != Ordering::Less,
        "<" => order == Ordering::Less,
        ">" => order == Ordering::Greater,
        _ => order == Ordering::Equal,
    }
}

#[allow(clippy::too_many_lines)]
fn run(name: &str, args: &[Arg]) -> Result<Value> {
    match name {
        // Sums and statistics.
        "SUM" => num(numbers(args)?.iter().sum()),
        "PRODUCT" => num(numbers(args)?.iter().product()),
        "AVERAGE" => {
            let list = numbers(args)?;
            if list.is_empty() {
                return Err(CellError::Div0);
            }
            num(list.iter().sum::<f64>() / list.len() as f64)
        }
        "MIN" | "MAX" => {
            let list = numbers(args)?;
            let pick = if name == "MIN" { f64::min } else { f64::max };
            // Nothing to pick from is 0, as in Excel.
            num(list.into_iter().reduce(pick).unwrap_or(0.0))
        }
        "MEDIAN" => {
            let mut list = numbers(args)?;
            if list.is_empty() {
                return Err(CellError::Num);
            }
            list.sort_by(f64::total_cmp);
            let middle = list.len() / 2;
            num(if list.len() % 2 == 1 {
                list[middle]
            } else {
                f64::midpoint(list[middle - 1], list[middle])
            })
        }
        "VAR" | "STDEV" => {
            let list = numbers(args)?;
            if list.len() < 2 {
                return Err(CellError::Div0);
            }
            let mean = list.iter().sum::<f64>() / list.len() as f64;
            let variance =
                list.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (list.len() - 1) as f64;
            num(if name == "VAR" {
                variance
            } else {
                variance.sqrt()
            })
        }
        "COUNT" => Ok(Value::Number(
            all_values(args)
                .filter(|value| matches!(value, Value::Number(_)))
                .count() as f64,
        )),
        "COUNTA" => Ok(Value::Number(
            all_values(args)
                .filter(|value| !matches!(value, Value::Empty))
                .count() as f64,
        )),
        "COUNTBLANK" => Ok(Value::Number(
            all_values(args)
                .filter(|value| matches!(value, Value::Empty))
                .count() as f64,
        )),
        "COUNTIF" | "SUMIF" => {
            let range = arg_at(args, 0)?;
            let criterion = arg_at(args, 1)?.scalar();
            let sum_range = if name == "SUMIF" {
                args.get(2).unwrap_or(range)
            } else {
                range
            };
            let (tested, summed) = (range.values(), sum_range.values());
            let mut total = 0.0;
            for (index, value) in tested.iter().enumerate() {
                if matches_criterion(value, &criterion) {
                    total += if name == "COUNTIF" {
                        1.0
                    } else if let Some(Value::Number(number)) = summed.get(index) {
                        *number
                    } else {
                        0.0
                    };
                }
            }
            Ok(Value::Number(total))
        }
        // Numbers.
        "ABS" => num(number_at(args, 0)?.abs()),
        "SIGN" => {
            let x = number_at(args, 0)?;
            Ok(Value::Number(if x == 0.0 { 0.0 } else { x.signum() }))
        }
        "INT" => num(number_at(args, 0)?.floor()),
        "TRUNC" => num(round_to(
            number_at(args, 0)?,
            number_at(args, 1).unwrap_or(0.0),
            f64::trunc,
        )),
        "ROUND" => num(round_to(
            number_at(args, 0)?,
            number_at(args, 1)?,
            f64::round,
        )),
        "ROUNDUP" => num(round_to(number_at(args, 0)?, number_at(args, 1)?, |x| {
            x.signum() * x.abs().ceil()
        })),
        "ROUNDDOWN" => num(round_to(
            number_at(args, 0)?,
            number_at(args, 1)?,
            f64::trunc,
        )),
        "MOD" => {
            let (a, b) = (number_at(args, 0)?, number_at(args, 1)?);
            if b == 0.0 {
                return Err(CellError::Div0);
            }
            num(a - b * (a / b).floor())
        }
        "POWER" => num(number_at(args, 0)?.powf(number_at(args, 1)?)),
        "SQRT" => {
            let x = number_at(args, 0)?;
            if x < 0.0 {
                Err(CellError::Num)
            } else {
                num(x.sqrt())
            }
        }
        "EXP" => num(number_at(args, 0)?.exp()),
        "LN" | "LOG10" | "LOG" => {
            let x = number_at(args, 0)?;
            if x <= 0.0 {
                return Err(CellError::Num);
            }
            num(match name {
                "LN" => x.ln(),
                "LOG10" => x.log10(),
                _ => x.log(number_at(args, 1).unwrap_or(10.0)),
            })
        }
        "PI" => Ok(Value::Number(std::f64::consts::PI)),
        "SIN" => num(number_at(args, 0)?.sin()),
        "COS" => num(number_at(args, 0)?.cos()),
        "TAN" => num(number_at(args, 0)?.tan()),
        "ASIN" => num(number_at(args, 0)?.asin()),
        "ACOS" => num(number_at(args, 0)?.acos()),
        "ATAN" => num(number_at(args, 0)?.atan()),
        "ATAN2" => num(number_at(args, 1)?.atan2(number_at(args, 0)?)),
        "DEGREES" => num(number_at(args, 0)?.to_degrees()),
        "RADIANS" => num(number_at(args, 0)?.to_radians()),
        "HYPOT" => num(number_at(args, 0)?.hypot(number_at(args, 1)?)),
        // Truth.
        "AND" => Ok(Value::Bool(truths(args)?.into_iter().all(|t| t))),
        "OR" => Ok(Value::Bool(truths(args)?.into_iter().any(|t| t))),
        "XOR" => Ok(Value::Bool(
            truths(args)?.into_iter().filter(|t| *t).count() % 2 == 1,
        )),
        "NOT" => Ok(Value::Bool(!arg_at(args, 0)?.scalar().truth()?)),
        "TRUE" => Ok(Value::Bool(true)),
        "FALSE" => Ok(Value::Bool(false)),
        // Text.
        "LEN" => Ok(Value::Number(text_at(args, 0)?.chars().count() as f64)),
        "UPPER" => Ok(Value::Text(text_at(args, 0)?.to_uppercase())),
        "LOWER" => Ok(Value::Text(text_at(args, 0)?.to_lowercase())),
        "TRIM" => Ok(Value::Text(
            text_at(args, 0)?
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
        )),
        "CONCAT" | "CONCATENATE" => {
            let mut joined = String::new();
            for value in all_values(args) {
                if let Value::Error(error) = value {
                    return Err(*error);
                }
                joined.push_str(&value.as_text());
            }
            Ok(Value::Text(joined))
        }
        "LEFT" | "RIGHT" => {
            let text: Vec<char> = text_at(args, 0)?.chars().collect();
            let count = if args.len() > 1 {
                number_at(args, 1)?
            } else {
                1.0
            };
            if count < 0.0 {
                return Err(CellError::Value);
            }
            let count = (count as usize).min(text.len());
            let part = if name == "LEFT" {
                &text[..count]
            } else {
                &text[text.len() - count..]
            };
            Ok(Value::Text(part.iter().collect()))
        }
        "MID" => {
            let text: Vec<char> = text_at(args, 0)?.chars().collect();
            let (start, count) = (number_at(args, 1)?, number_at(args, 2)?);
            if start < 1.0 || count < 0.0 {
                return Err(CellError::Value);
            }
            let start = (start as usize - 1).min(text.len());
            let end = (start + count as usize).min(text.len());
            Ok(Value::Text(text[start..end].iter().collect()))
        }
        "VALUE" => Ok(Value::Number(arg_at(args, 0)?.scalar().number()?)),
        "TEXT" => Ok(Value::Text(arg_at(args, 0)?.scalar().as_text())),
        // Questions about a value.
        "ISNUMBER" => Ok(Value::Bool(matches!(
            arg_at(args, 0)?.scalar(),
            Value::Number(_)
        ))),
        "ISTEXT" => Ok(Value::Bool(matches!(
            arg_at(args, 0)?.scalar(),
            Value::Text(_)
        ))),
        "ISBLANK" => Ok(Value::Bool(matches!(
            arg_at(args, 0)?.scalar(),
            Value::Empty
        ))),
        "ISERROR" => Ok(Value::Bool(arg_at(args, 0)?.scalar().is_error())),
        "ISNA" => Ok(Value::Bool(matches!(
            arg_at(args, 0)?.scalar(),
            Value::Error(CellError::Na)
        ))),
        "NA" => Err(CellError::Na),
        _ => Err(CellError::Name),
    }
}

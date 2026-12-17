//! The state a script keeps between scans, as plain data.
//!
//! State is JSON-shaped: `None`, flags, integers, floats, text, lists (and tuples, which become
//! lists) and dictionaries with text keys. Anything else (a set, a class, bytes) is refused, so
//! what a script keeps can be stored, copied and shown without the interpreter.

use monty_types::{MontyObject, ObjectRef};
use serde_json::{Map, Number, Value};

/// How deep state may nest. A deeper value is refused rather than followed.
const MAX_DEPTH: usize = 32;

/// State as a Python value.
#[must_use]
pub fn to_python(state: &Value) -> MontyObject {
    match state {
        Value::Null => MontyObject::none(),
        Value::Bool(flag) => MontyObject::bool(*flag),
        Value::Number(number) => match number.as_i64() {
            Some(integer) => MontyObject::int(integer),
            None => MontyObject::float(number.as_f64().unwrap_or(f64::NAN)),
        },
        Value::String(text) => MontyObject::string(text.as_str()),
        Value::Array(items) => MontyObject::list(items.iter().map(to_python).collect::<Vec<_>>()),
        Value::Object(members) => MontyObject::dict(
            members
                .iter()
                .map(|(name, member)| (MontyObject::string(name.as_str()), to_python(member))),
        ),
    }
}

/// A Python value as state.
///
/// # Errors
///
/// The value (or something inside it) is not plain data, a number is not finite, a dictionary
/// has a key that is not text, or it nests deeper than 32 levels.
pub fn from_python(found: ObjectRef<'_>) -> Result<Value, String> {
    read(found, 0, "state")
}

fn read(found: ObjectRef<'_>, depth: usize, what: &str) -> Result<Value, String> {
    if depth > MAX_DEPTH {
        return Err(format!("{what} nests more than {MAX_DEPTH} levels deep"));
    }
    match found.type_name() {
        "NoneType" => Ok(Value::Null),
        "bool" => found
            .as_bool()
            .map(Value::Bool)
            .ok_or_else(|| format!("{what} is not a flag")),
        "int" => found
            .as_int()
            .map(|integer| Value::Number(integer.into()))
            .ok_or_else(|| format!("{what} is an integer too large to keep")),
        "float" => found
            .as_float()
            .and_then(Number::from_f64)
            .map(Value::Number)
            .ok_or_else(|| format!("{what} is not a finite number")),
        "str" => found
            .as_str()
            .map(|text| Value::String(text.to_owned()))
            .ok_or_else(|| format!("{what} is not text")),
        "list" | "tuple" => found
            .items()
            .ok_or_else(|| format!("{what} is not a list"))?
            .into_iter()
            .enumerate()
            .map(|(index, item)| read(item, depth + 1, &format!("{what}[{index}]")))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        "dict" => {
            let mut members = Map::new();
            for (key, member) in found
                .pairs()
                .ok_or_else(|| format!("{what} is not a dict"))?
            {
                let name = key
                    .as_str()
                    .ok_or_else(|| format!("{what} has a key that is not text"))?;
                members.insert(
                    name.to_owned(),
                    read(member, depth + 1, &format!("{what}['{name}']"))?,
                );
            }
            Ok(Value::Object(members))
        }
        other => Err(format!(
            "{what} is a {other}: state can only hold None, bool, int, float, str, list and dict"
        )),
    }
}

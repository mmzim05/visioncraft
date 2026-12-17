//! Values between the vision types and Python values.
//!
//! A script sees: flags as `bool`, integers as `int`, REAL and LREAL as `float`, text as `str`,
//! a list as `list`, a record as `dict`, and the vision shapes as `dict`s with named members:
//!
//! - point: `{"x", "y"}`
//! - line: `{"a", "b"}`, two points
//! - circle: `{"center", "radius"}`
//! - ellipse: `{"center", "radius_x", "radius_y", "angle_deg"}`
//! - blob: `{"area", "center", "perimeter", "bounding_box"}`, the box being
//!   `{"center", "width", "height", "angle_deg"}`
//! - edge: `{"position", "strength", "rising"}`
//!
//! A script gives back the same, and a point may also be a list of two numbers. Blobs, edges and
//! ellipses are for reading only.

use monty_types::{MontyObject, ObjectRef};
use tool_api::{Blob, Circle, Edge, Ellipse, Line, Point, PortType, Rect, Value};

fn text_key(name: &str) -> MontyObject {
    MontyObject::string(name)
}

fn dict(members: Vec<(&str, MontyObject)>) -> MontyObject {
    MontyObject::dict(
        members
            .into_iter()
            .map(|(name, value)| (text_key(name), value)),
    )
}

fn point(point: Point) -> MontyObject {
    dict(vec![
        ("x", MontyObject::float(point.x)),
        ("y", MontyObject::float(point.y)),
    ])
}

fn rect(rect: &Rect) -> MontyObject {
    dict(vec![
        ("center", point(rect.center)),
        ("width", MontyObject::float(rect.width)),
        ("height", MontyObject::float(rect.height)),
        ("angle_deg", MontyObject::float(rect.angle_deg)),
    ])
}

/// A value as a Python value.
///
/// # Errors
///
/// The value has no form in a script (an image, a region, a transform), or an integer is too
/// large for Python's side of the boundary.
pub fn to_python(value: &Value) -> Result<MontyObject, String> {
    Ok(match value {
        Value::Bool(flag) => MontyObject::bool(*flag),
        Value::Integer(integer) => {
            MontyObject::int(i64::try_from(integer.value()).map_err(|_| {
                format!("the integer {} is too large for a script", integer.value())
            })?)
        }
        Value::Real(number) => MontyObject::float(f64::from(*number)),
        Value::LReal(number) => MontyObject::float(*number),
        Value::Text(text) => MontyObject::string(text.as_str()),
        Value::Point(found) => point(*found),
        Value::Line(Line { a, b }) => dict(vec![("a", point(*a)), ("b", point(*b))]),
        Value::Circle(Circle { center, radius }) => dict(vec![
            ("center", point(*center)),
            ("radius", MontyObject::float(*radius)),
        ]),
        Value::Ellipse(Ellipse {
            center,
            radius_x,
            radius_y,
            angle_deg,
        }) => dict(vec![
            ("center", point(*center)),
            ("radius_x", MontyObject::float(*radius_x)),
            ("radius_y", MontyObject::float(*radius_y)),
            ("angle_deg", MontyObject::float(*angle_deg)),
        ]),
        Value::Blob(Blob {
            area,
            center,
            bounding_box,
            perimeter,
        }) => dict(vec![
            ("area", MontyObject::float(*area)),
            ("center", point(*center)),
            ("perimeter", MontyObject::float(*perimeter)),
            ("bounding_box", rect(bounding_box)),
        ]),
        Value::Edge(Edge {
            position,
            strength,
            rising,
        }) => dict(vec![
            ("position", point(*position)),
            ("strength", MontyObject::float(*strength)),
            ("rising", MontyObject::bool(*rising)),
        ]),
        Value::List { items, .. } => {
            MontyObject::list(items.iter().map(to_python).collect::<Result<Vec<_>, _>>()?)
        }
        Value::Record(members) => MontyObject::dict(
            members
                .iter()
                .map(|(name, member)| Ok((text_key(name), to_python(member)?)))
                .collect::<Result<Vec<_>, String>>()?,
        ),
        Value::Image(_)
        | Value::Device(_)
        | Value::Region(_)
        | Value::Transform(_)
        | Value::Overlay(_) => {
            return Err(format!(
                "a value of type {} has no form in a script",
                value.port_type()
            ));
        }
    })
}

fn number(found: ObjectRef<'_>, what: &str) -> Result<f64, String> {
    if found.type_name() == "bool" {
        return Err(format!("{what} is a flag, not a number"));
    }
    #[allow(clippy::cast_precision_loss)]
    found
        .as_float()
        .or_else(|| found.as_int().map(|integer| integer as f64))
        .ok_or_else(|| format!("{what} is a {}, not a number", found.type_name()))
}

fn member<'a>(
    pairs: &[(ObjectRef<'a>, ObjectRef<'a>)],
    name: &str,
    what: &str,
) -> Result<ObjectRef<'a>, String> {
    pairs
        .iter()
        .find(|(key, _)| key.as_str() == Some(name))
        .map(|(_, value)| *value)
        .ok_or_else(|| format!("{what} has no '{name}'"))
}

fn read_point(found: ObjectRef<'_>, what: &str) -> Result<Point, String> {
    if let Some(items) = found.items()
        && found.type_name() != "dict"
    {
        let [x, y] = items.as_slice() else {
            return Err(format!("{what} must have two numbers, x and y"));
        };
        return Ok(Point::new(number(*x, what)?, number(*y, what)?));
    }
    let pairs = found
        .pairs()
        .ok_or_else(|| format!("{what} is a {}, not a point", found.type_name()))?;
    Ok(Point::new(
        number(member(&pairs, "x", what)?, what)?,
        number(member(&pairs, "y", what)?, what)?,
    ))
}

/// A Python value as a value of the given type.
///
/// # Errors
///
/// The Python value is not of that type or does not fit it (an integer out of range, a point
/// without `y`), or the type is one a script cannot give.
pub fn from_python(found: ObjectRef<'_>, wanted: &PortType, what: &str) -> Result<Value, String> {
    match wanted {
        PortType::Bool => found
            .as_bool()
            .map(Value::Bool)
            .filter(|_| found.type_name() == "bool")
            .ok_or_else(|| format!("{what} is a {}, not a bool", found.type_name())),
        PortType::Integer(kind) => {
            if found.type_name() == "bool" {
                return Err(format!("{what} is a flag, not an integer"));
            }
            let integer = found
                .as_int()
                .ok_or_else(|| format!("{what} is a {}, not an int", found.type_name()))?;
            Value::integer(*kind, i128::from(integer)).map_err(|error| format!("{what}: {error}"))
        }
        #[allow(clippy::cast_possible_truncation)]
        PortType::Real => Ok(Value::Real(number(found, what)? as f32)),
        PortType::LReal => Ok(Value::LReal(number(found, what)?)),
        PortType::Text => found
            .as_str()
            .map(|text| Value::Text(text.to_owned()))
            .ok_or_else(|| format!("{what} is a {}, not a str", found.type_name())),
        PortType::Point => Ok(Value::Point(read_point(found, what)?)),
        PortType::Line => {
            let pairs = found
                .pairs()
                .ok_or_else(|| format!("{what} is a {}, not a line", found.type_name()))?;
            Ok(Value::Line(Line {
                a: read_point(member(&pairs, "a", what)?, what)?,
                b: read_point(member(&pairs, "b", what)?, what)?,
            }))
        }
        PortType::Circle => {
            let pairs = found
                .pairs()
                .ok_or_else(|| format!("{what} is a {}, not a circle", found.type_name()))?;
            Ok(Value::Circle(Circle {
                center: read_point(member(&pairs, "center", what)?, what)?,
                radius: number(member(&pairs, "radius", what)?, what)?,
            }))
        }
        PortType::List(item) => {
            let items = found
                .items()
                .filter(|_| found.type_name() != "dict")
                .ok_or_else(|| format!("{what} is a {}, not a list", found.type_name()))?;
            let converted = items
                .into_iter()
                .enumerate()
                .map(|(index, one)| from_python(one, item, &format!("{what}[{index}]")))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Value::list((**item).clone(), converted))
        }
        PortType::Record(fields) => {
            let pairs = found
                .pairs()
                .ok_or_else(|| format!("{what} is a {}, not a dict", found.type_name()))?;
            let mut members = std::collections::BTreeMap::new();
            for (name, field) in fields {
                let one = member(&pairs, name, what)?;
                members.insert(
                    name.clone(),
                    from_python(one, field, &format!("{what}.{name}"))?,
                );
            }
            Ok(Value::Record(members))
        }
        other => Err(format!("a script cannot give a value of type {other}")),
    }
}

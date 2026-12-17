use std::collections::BTreeMap;

use crate::device::DeviceValue;
use crate::error::ToolError;
use crate::image::Image;
use crate::overlay::DrawnItem;
use crate::value::{Line, Point, PortType, Region, Transform, Value};

/// A set of named values: the inputs a tool receives or the outputs it returns.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Values(BTreeMap<String, Value>);

impl Values {
    /// An empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a value and returns the set, for chaining.
    pub fn with(mut self, name: &str, value: Value) -> Self {
        self.insert(name, value);
        self
    }

    /// Adds or replaces a value.
    pub fn insert(&mut self, name: &str, value: Value) {
        self.0.insert(name.to_string(), value);
    }

    /// The value stored under `name`.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.0.get(name)
    }

    /// Iterates over names and values in name order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.0.iter().map(|(name, value)| (name.as_str(), value))
    }

    fn required(&self, name: &str) -> Result<&Value, ToolError> {
        self.get(name)
            .ok_or_else(|| ToolError::MissingInput(name.to_string()))
    }

    fn wrong_type(name: &str, expected: impl std::fmt::Display, value: &Value) -> ToolError {
        ToolError::WrongType {
            name: name.to_string(),
            expected: expected.to_string(),
            got: value.port_type().to_string(),
        }
    }

    /// The accelerator images among the values, as (id, bytes) pairs.
    pub fn device_images(&self) -> Vec<(usize, u64)> {
        let mut found = Vec::new();
        for (_, value) in self.iter() {
            value.device_images(&mut found);
        }
        found
    }

    /// The image stored under `name`.
    pub fn image(&self, name: &str) -> Result<&Image, ToolError> {
        match self.required(name)? {
            Value::Image(image) => Ok(image),
            Value::Device(device) => device.host(),
            other => Err(Self::wrong_type(name, PortType::Image, other)),
        }
    }

    /// Width and height of the image stored under `name`, without reading it back from an
    /// accelerator.
    pub fn image_size(&self, name: &str) -> Result<(u32, u32), ToolError> {
        match self.required(name)? {
            Value::Image(image) => Ok((image.width(), image.height())),
            Value::Device(device) => Ok((device.handle().width(), device.handle().height())),
            other => Err(Self::wrong_type(name, PortType::Image, other)),
        }
    }

    /// The image stored under `name` when it lives on an accelerator.
    ///
    /// `None` for an image in host memory. A tool that runs on the accelerator asks this first,
    /// and uploads the host image from [`Values::image`] when it gets `None`.
    pub fn device_image(&self, name: &str) -> Result<Option<&DeviceValue>, ToolError> {
        match self.required(name)? {
            Value::Device(device) => Ok(Some(device)),
            Value::Image(_) => Ok(None),
            other => Err(Self::wrong_type(name, PortType::Image, other)),
        }
    }

    /// The number stored under `name`, as a float. Accepts integers, REAL and LREAL.
    pub fn number(&self, name: &str) -> Result<f64, ToolError> {
        match self.required(name)? {
            Value::LReal(number) => Ok(*number),
            Value::Real(number) => Ok(f64::from(*number)),
            Value::Integer(integer) => Ok(integer.value() as f64),
            other => Err(Self::wrong_type(name, "a number", other)),
        }
    }

    /// The integer stored under `name`, whatever its IEC type.
    pub fn integer(&self, name: &str) -> Result<i128, ToolError> {
        match self.required(name)? {
            Value::Integer(integer) => Ok(integer.value()),
            other => Err(Self::wrong_type(name, "an integer", other)),
        }
    }

    /// The flag stored under `name`.
    pub fn flag(&self, name: &str) -> Result<bool, ToolError> {
        match self.required(name)? {
            Value::Bool(flag) => Ok(*flag),
            other => Err(Self::wrong_type(name, PortType::Bool, other)),
        }
    }

    /// The text stored under `name`.
    pub fn text(&self, name: &str) -> Result<&str, ToolError> {
        match self.required(name)? {
            Value::Text(text) => Ok(text),
            other => Err(Self::wrong_type(name, PortType::Text, other)),
        }
    }

    /// The point stored under `name`.
    pub fn point(&self, name: &str) -> Result<Point, ToolError> {
        match self.required(name)? {
            Value::Point(point) => Ok(*point),
            other => Err(Self::wrong_type(name, PortType::Point, other)),
        }
    }

    /// The line stored under `name`.
    pub fn line(&self, name: &str) -> Result<Line, ToolError> {
        match self.required(name)? {
            Value::Line(line) => Ok(*line),
            other => Err(Self::wrong_type(name, PortType::Line, other)),
        }
    }

    /// The region stored under `name`.
    pub fn region(&self, name: &str) -> Result<&Region, ToolError> {
        match self.required(name)? {
            Value::Region(region) => Ok(region),
            other => Err(Self::wrong_type(name, PortType::Region, other)),
        }
    }

    /// The overlay stored under `name`.
    ///
    /// # Errors
    ///
    /// The input is missing or is not an overlay.
    pub fn overlay(&self, name: &str) -> Result<&[DrawnItem], ToolError> {
        match self.required(name)? {
            Value::Overlay(items) => Ok(items),
            other => Err(Self::wrong_type(name, PortType::Overlay, other)),
        }
    }

    /// The value of an input as an optional overlay.
    ///
    /// # Errors
    ///
    /// The input exists and is not an overlay.
    pub fn opt_overlay(&self, name: &str) -> Result<Option<&[DrawnItem]>, ToolError> {
        self.get(name).map(|_| self.overlay(name)).transpose()
    }

    /// The transform stored under `name`.
    pub fn transform(&self, name: &str) -> Result<Transform, ToolError> {
        match self.required(name)? {
            Value::Transform(transform) => Ok(*transform),
            other => Err(Self::wrong_type(name, PortType::Transform, other)),
        }
    }

    /// The members of the record stored under `name`.
    pub fn record(&self, name: &str) -> Result<&BTreeMap<String, Value>, ToolError> {
        match self.required(name)? {
            Value::Record(members) => Ok(members),
            other => Err(Self::wrong_type(name, "a record", other)),
        }
    }

    /// The items of the list stored under `name`.
    pub fn list(&self, name: &str) -> Result<&[Value], ToolError> {
        match self.required(name)? {
            Value::List { items, .. } => Ok(items),
            other => Err(Self::wrong_type(name, "a list", other)),
        }
    }

    /// The list of points stored under `name`.
    pub fn points(&self, name: &str) -> Result<Vec<Point>, ToolError> {
        self.list(name)?
            .iter()
            .map(|item| match item {
                Value::Point(point) => Ok(*point),
                other => Err(Self::wrong_type(name, PortType::Point, other)),
            })
            .collect()
    }

    /// Like [`Values::image`], but `None` when the value is absent.
    pub fn opt_image(&self, name: &str) -> Result<Option<&Image>, ToolError> {
        self.optional(name, Self::image)
    }

    /// Like [`Values::number`], but `None` when the value is absent.
    pub fn opt_number(&self, name: &str) -> Result<Option<f64>, ToolError> {
        self.optional(name, Self::number)
    }

    /// Like [`Values::point`], but `None` when the value is absent.
    pub fn opt_point(&self, name: &str) -> Result<Option<Point>, ToolError> {
        self.optional(name, Self::point)
    }

    /// Like [`Values::line`], but `None` when the value is absent.
    pub fn opt_line(&self, name: &str) -> Result<Option<Line>, ToolError> {
        self.optional(name, Self::line)
    }

    /// Like [`Values::region`], but `None` when the value is absent.
    pub fn opt_region(&self, name: &str) -> Result<Option<&Region>, ToolError> {
        self.optional(name, Self::region)
    }

    /// Like [`Values::transform`], but `None` when the value is absent.
    pub fn opt_transform(&self, name: &str) -> Result<Option<Transform>, ToolError> {
        self.optional(name, Self::transform)
    }

    fn optional<'a, T>(
        &'a self,
        name: &str,
        getter: fn(&'a Self, &str) -> Result<T, ToolError>,
    ) -> Result<Option<T>, ToolError> {
        if self.0.contains_key(name) {
            getter(self, name).map(Some)
        } else {
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::IntKind;

    #[test]
    fn typed_getters_check_the_type() {
        let values = Values::new().with("level", Value::LReal(3.0));
        assert_eq!(values.number("level"), Ok(3.0));
        assert!(matches!(
            values.image("level"),
            Err(ToolError::WrongType { .. })
        ));
        assert_eq!(
            values.number("missing"),
            Err(ToolError::MissingInput("missing".to_string()))
        );
    }

    #[test]
    fn optional_getters_return_none_when_absent() {
        let values = Values::new().with("roi", Value::LReal(1.0));
        assert_eq!(values.opt_number("gain"), Ok(None));
        assert!(values.opt_region("roi").is_err());
    }

    #[test]
    fn points_collects_a_point_list() -> Result<(), ToolError> {
        let list = Value::points(&[Point::new(1.0, 2.0), Point::new(3.0, 4.0)]);
        let values = Values::new().with("p", list);
        assert_eq!(values.points("p")?.len(), 2);
        Ok(())
    }

    #[test]
    fn number_reads_every_numeric_type() -> Result<(), ToolError> {
        let values = Values::new()
            .with("a", Value::Real(1.5))
            .with("b", Value::LReal(2.5))
            .with("c", Value::integer(IntKind::Int, -3)?);
        assert_eq!(values.number("a")?, 1.5);
        assert_eq!(values.number("b")?, 2.5);
        assert_eq!(values.number("c")?, -3.0);
        assert_eq!(values.integer("c")?, -3);
        assert!(values.integer("a").is_err());
        Ok(())
    }
}

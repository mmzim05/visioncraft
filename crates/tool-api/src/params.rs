use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::ToolError;
use crate::value::{Circle, Line, Point, Region};

/// A parameter value saved in a job.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ParamValue {
    /// A floating-point number.
    Number(f64),
    /// A whole number.
    Integer(i64),
    /// A flag.
    Bool(bool),
    /// Free text.
    Text(String),
    /// One of the options a [`ParamKind::Choice`] offers.
    Choice(String),
    /// A point, edited on the image.
    Point(Point),
    /// A line, edited on the image.
    Line(Line),
    /// A circle, edited on the image.
    Circle(Circle),
    /// A region, edited on the image.
    Region(Region),
    /// A bag of named values whose schema comes from somewhere else, such as the settings
    /// of the selected camera.
    Map(BTreeMap<String, ParamValue>),
}

/// What a parameter accepts. The studio builds its parameter panel from this.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ParamKind {
    /// A number within an inclusive range.
    Number {
        /// Smallest accepted value.
        min: f64,
        /// Largest accepted value.
        max: f64,
    },
    /// A whole number within an inclusive range.
    Integer {
        /// Smallest accepted value.
        min: i64,
        /// Largest accepted value.
        max: i64,
    },
    /// A flag.
    Bool,
    /// Free text.
    Text,
    /// One option out of a fixed list.
    Choice {
        /// The accepted options.
        options: Vec<String>,
    },
    /// A point. The studio shows a handle on the image.
    Point,
    /// A line. The studio shows two handles on the image.
    Line,
    /// A circle. The studio shows a circle with handles on the image.
    Circle,
    /// A region. The studio shows a region picker and handles on the image.
    Region,
    /// Named settings that the tool does not know in advance, such as the settings of the
    /// selected camera. The studio builds the panel from the device's own schema, and the
    /// device checks the values.
    Settings,
}

/// Describes one parameter of a tool.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParamSpec {
    /// Name the tool reads the parameter by.
    pub name: String,
    /// Label the studio shows.
    pub label: String,
    /// What the parameter accepts.
    pub kind: ParamKind,
    /// Value used when a job does not set the parameter.
    pub default: ParamValue,
}

impl ParamSpec {
    fn new(name: &str, label: &str, kind: ParamKind, default: ParamValue) -> Self {
        Self {
            name: name.to_owned(),
            label: label.to_owned(),
            kind,
            default,
        }
    }

    /// A number within `min..=max`.
    pub fn number(name: &str, label: &str, min: f64, max: f64, default: f64) -> Self {
        Self::new(
            name,
            label,
            ParamKind::Number { min, max },
            ParamValue::Number(default),
        )
    }

    /// A whole number within `min..=max`.
    pub fn integer(name: &str, label: &str, min: i64, max: i64, default: i64) -> Self {
        Self::new(
            name,
            label,
            ParamKind::Integer { min, max },
            ParamValue::Integer(default),
        )
    }

    /// One of `options`. `default` should be one of them.
    pub fn choice(name: &str, label: &str, options: &[&str], default: &str) -> Self {
        Self::new(
            name,
            label,
            ParamKind::Choice {
                options: options.iter().map(|option| (*option).to_owned()).collect(),
            },
            ParamValue::Choice(default.to_owned()),
        )
    }

    /// A flag.
    pub fn flag(name: &str, label: &str, default: bool) -> Self {
        Self::new(name, label, ParamKind::Bool, ParamValue::Bool(default))
    }

    /// Free text.
    pub fn text(name: &str, label: &str, default: &str) -> Self {
        Self::new(
            name,
            label,
            ParamKind::Text,
            ParamValue::Text(default.to_owned()),
        )
    }

    /// Named settings whose schema the device supplies, such as camera settings.
    pub fn settings(name: &str, label: &str) -> Self {
        Self::new(
            name,
            label,
            ParamKind::Settings,
            ParamValue::Map(BTreeMap::new()),
        )
    }

    /// A point, edited on the image.
    pub fn point(name: &str, label: &str, default: Point) -> Self {
        Self::new(name, label, ParamKind::Point, ParamValue::Point(default))
    }

    /// A region, edited on the image.
    pub fn region(name: &str, label: &str, default: Region) -> Self {
        Self::new(name, label, ParamKind::Region, ParamValue::Region(default))
    }

    /// Checks that a value fits this parameter's kind and range.
    pub fn check(&self, value: &ParamValue) -> Result<(), ToolError> {
        let problem = match (&self.kind, value) {
            (ParamKind::Number { min, max }, ParamValue::Number(number)) => (!(*min..=*max)
                .contains(number))
            .then(|| format!("{number} is not in {min}..={max}")),
            (ParamKind::Integer { min, max }, ParamValue::Integer(number)) => (!(*min..=*max)
                .contains(number))
            .then(|| format!("{number} is not in {min}..={max}")),
            (ParamKind::Bool, ParamValue::Bool(_)) | (ParamKind::Text, ParamValue::Text(_)) => None,
            (ParamKind::Choice { options }, ParamValue::Choice(choice)) => {
                (!options.contains(choice)).then(|| format!("'{choice}' is not an option"))
            }
            (ParamKind::Point, ParamValue::Point(point)) => (!(point.x.is_finite()
                && point.y.is_finite()))
            .then(|| "the point is not finite".to_owned()),
            (ParamKind::Line, ParamValue::Line(line)) => {
                let finite = [line.a.x, line.a.y, line.b.x, line.b.y]
                    .iter()
                    .all(|v| v.is_finite());
                (!finite).then(|| "the line is not finite".to_owned())
            }
            (ParamKind::Circle, ParamValue::Circle(circle)) => {
                let finite = [circle.center.x, circle.center.y, circle.radius]
                    .iter()
                    .all(|v| v.is_finite());
                (!(finite && circle.radius > 0.0))
                    .then(|| "a circle needs a positive radius".to_owned())
            }
            (ParamKind::Region, ParamValue::Region(region)) => region.validate().err(),
            (ParamKind::Settings, ParamValue::Map(_)) => None,
            _ => Some(format!("{value:?} is the wrong kind of value")),
        };
        match problem {
            Some(reason) => Err(ToolError::InvalidParam {
                name: self.name.clone(),
                reason,
            }),
            None => Ok(()),
        }
    }
}

/// The parameter values of one tool instance.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Params(BTreeMap<String, ParamValue>);

impl Params {
    /// An empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a value and returns the set, for chaining.
    pub fn with(mut self, name: &str, value: ParamValue) -> Self {
        self.insert(name, value);
        self
    }

    /// Adds or replaces a value.
    pub fn insert(&mut self, name: &str, value: ParamValue) {
        self.0.insert(name.to_owned(), value);
    }

    /// The value stored under `name`.
    pub fn get(&self, name: &str) -> Option<&ParamValue> {
        self.0.get(name)
    }

    /// Iterates over names and values in name order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &ParamValue)> {
        self.0.iter().map(|(name, value)| (name.as_str(), value))
    }

    /// Fills in defaults and checks every value against `specs`.
    ///
    /// Fails on a name the specs do not list, so a typo in a job is not ignored.
    pub fn resolve(&self, specs: &[ParamSpec]) -> Result<Self, ToolError> {
        if let Some(unknown) = self
            .0
            .keys()
            .find(|name| !specs.iter().any(|s| &s.name == *name))
        {
            return Err(ToolError::InvalidParam {
                name: unknown.clone(),
                reason: "the tool has no such parameter".to_owned(),
            });
        }
        let mut resolved = Self::new();
        for spec in specs {
            let value = self.0.get(&spec.name).unwrap_or(&spec.default);
            spec.check(value)?;
            resolved.insert(&spec.name, value.clone());
        }
        Ok(resolved)
    }

    fn missing_or_wrong(name: &str, kind: &str) -> ToolError {
        ToolError::InvalidParam {
            name: name.to_owned(),
            reason: format!("expected a {kind} value"),
        }
    }

    /// The number stored under `name`.
    pub fn number(&self, name: &str) -> Result<f64, ToolError> {
        match self.0.get(name) {
            Some(ParamValue::Number(number)) => Ok(*number),
            _ => Err(Self::missing_or_wrong(name, "number")),
        }
    }

    /// The whole number stored under `name`.
    pub fn integer(&self, name: &str) -> Result<i64, ToolError> {
        match self.0.get(name) {
            Some(ParamValue::Integer(number)) => Ok(*number),
            _ => Err(Self::missing_or_wrong(name, "integer")),
        }
    }

    /// The flag stored under `name`.
    pub fn flag(&self, name: &str) -> Result<bool, ToolError> {
        match self.0.get(name) {
            Some(ParamValue::Bool(flag)) => Ok(*flag),
            _ => Err(Self::missing_or_wrong(name, "bool")),
        }
    }

    /// The point stored under `name`.
    pub fn point(&self, name: &str) -> Result<Point, ToolError> {
        match self.0.get(name) {
            Some(ParamValue::Point(point)) => Ok(*point),
            _ => Err(Self::missing_or_wrong(name, "point")),
        }
    }

    /// The line stored under `name`.
    pub fn line(&self, name: &str) -> Result<Line, ToolError> {
        match self.0.get(name) {
            Some(ParamValue::Line(line)) => Ok(*line),
            _ => Err(Self::missing_or_wrong(name, "line")),
        }
    }

    /// The circle stored under `name`.
    pub fn circle(&self, name: &str) -> Result<Circle, ToolError> {
        match self.0.get(name) {
            Some(ParamValue::Circle(circle)) => Ok(*circle),
            _ => Err(Self::missing_or_wrong(name, "circle")),
        }
    }

    /// The region stored under `name`.
    pub fn region(&self, name: &str) -> Result<&Region, ToolError> {
        match self.0.get(name) {
            Some(ParamValue::Region(region)) => Ok(region),
            _ => Err(Self::missing_or_wrong(name, "region")),
        }
    }

    /// The settings stored under `name`, as a set of parameters.
    pub fn settings(&self, name: &str) -> Result<Self, ToolError> {
        match self.0.get(name) {
            Some(ParamValue::Map(map)) => Ok(Self(map.clone())),
            _ => Err(Self::missing_or_wrong(name, "settings")),
        }
    }

    /// The text or choice stored under `name`.
    pub fn text(&self, name: &str) -> Result<&str, ToolError> {
        match self.0.get(name) {
            Some(ParamValue::Text(text) | ParamValue::Choice(text)) => Ok(text),
            _ => Err(Self::missing_or_wrong(name, "text")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::Rect;

    fn threshold_spec() -> ParamSpec {
        ParamSpec::integer("threshold", "Threshold", 0, 255, 128)
    }

    #[test]
    fn resolve_fills_defaults() -> Result<(), ToolError> {
        let resolved = Params::new().resolve(&[threshold_spec()])?;
        assert_eq!(resolved.integer("threshold")?, 128);
        Ok(())
    }

    #[test]
    fn resolve_rejects_out_of_range_values() {
        let params = Params::new().with("threshold", ParamValue::Integer(300));
        assert!(matches!(
            params.resolve(&[threshold_spec()]),
            Err(ToolError::InvalidParam { .. })
        ));
    }

    #[test]
    fn resolve_rejects_unknown_names() {
        let params = Params::new().with("treshold", ParamValue::Integer(10));
        assert!(matches!(
            params.resolve(&[threshold_spec()]),
            Err(ToolError::InvalidParam { .. })
        ));
    }

    #[test]
    fn choice_must_be_an_option() {
        let spec = ParamSpec::choice("mode", "Mode", &["fast", "exact"], "fast");
        assert!(spec.check(&ParamValue::Choice("exact".to_owned())).is_ok());
        assert!(spec.check(&ParamValue::Choice("slow".to_owned())).is_err());
    }

    #[test]
    fn nan_is_not_in_range() {
        let spec = ParamSpec::number("gain", "Gain", 0.0, 1.0, 0.5);
        assert!(spec.check(&ParamValue::Number(f64::NAN)).is_err());
    }

    #[test]
    fn geometry_params_are_checked() -> Result<(), ToolError> {
        let spec = ParamSpec::region(
            "roi",
            "Region",
            Region::Rect(Rect::axis_aligned(0.0, 0.0, 10.0, 10.0)),
        );
        let resolved = Params::new().resolve(std::slice::from_ref(&spec))?;
        assert!(resolved.region("roi").is_ok());
        let flat = ParamValue::Region(Region::Rect(Rect::axis_aligned(0.0, 0.0, 0.0, 10.0)));
        assert!(spec.check(&flat).is_err());
        let ring = ParamValue::Region(Region::Ring {
            center: Point::new(0.0, 0.0),
            inner_radius: 5.0,
            outer_radius: 2.0,
        });
        assert!(spec.check(&ring).is_err());
        assert!(
            spec.check(&ParamValue::Point(Point::new(1.0, 1.0)))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn settings_hold_named_values_the_tool_does_not_know() -> Result<(), ToolError> {
        let spec = ParamSpec::settings("settings", "Camera settings");
        let given = ParamValue::Map(BTreeMap::from([(
            "exposure".to_owned(),
            ParamValue::Number(5000.0),
        )]));
        assert!(spec.check(&given).is_ok());
        assert!(spec.check(&ParamValue::Bool(true)).is_err());
        let params = Params::new().with("settings", given).resolve(&[spec])?;
        assert_eq!(params.settings("settings")?.number("exposure")?, 5000.0);
        Ok(())
    }
}

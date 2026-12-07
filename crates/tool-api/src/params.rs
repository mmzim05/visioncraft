use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::ToolError;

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

    fn threshold_spec() -> ParamSpec {
        ParamSpec {
            name: "threshold".to_owned(),
            label: "Threshold".to_owned(),
            kind: ParamKind::Integer { min: 0, max: 255 },
            default: ParamValue::Integer(128),
        }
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
        let spec = ParamSpec {
            name: "mode".to_owned(),
            label: "Mode".to_owned(),
            kind: ParamKind::Choice {
                options: vec!["fast".to_owned(), "exact".to_owned()],
            },
            default: ParamValue::Choice("fast".to_owned()),
        };
        assert!(spec.check(&ParamValue::Choice("exact".to_owned())).is_ok());
        assert!(spec.check(&ParamValue::Choice("slow".to_owned())).is_err());
    }

    #[test]
    fn nan_is_not_in_range() {
        let spec = ParamSpec {
            name: "gain".to_owned(),
            label: "Gain".to_owned(),
            kind: ParamKind::Number { min: 0.0, max: 1.0 },
            default: ParamValue::Number(0.5),
        };
        assert!(spec.check(&ParamValue::Number(f64::NAN)).is_err());
    }
}

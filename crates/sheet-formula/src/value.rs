//! What a cell holds once it is calculated.

use std::fmt;

/// Why a cell has no value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellError {
    /// Division by zero: `#DIV/0!`.
    Div0,
    /// A value of the wrong kind, such as text in a sum: `#VALUE!`.
    Value,
    /// A reference to a cell that is gone: `#REF!`.
    Ref,
    /// An unknown function or name: `#NAME?`.
    Name,
    /// A number that cannot be: `#NUM!`.
    Num,
    /// A value that is not available, such as a node that did not run: `#N/A`.
    Na,
    /// A cell that depends on itself: `#CIRCULAR!`.
    Circular,
}

impl CellError {
    /// How the error reads in a cell.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::Div0 => "#DIV/0!",
            Self::Value => "#VALUE!",
            Self::Ref => "#REF!",
            Self::Name => "#NAME?",
            Self::Num => "#NUM!",
            Self::Na => "#N/A",
            Self::Circular => "#CIRCULAR!",
        }
    }

    /// The error a text stands for, such as `#N/A`.
    #[must_use]
    pub fn from_text(text: &str) -> Option<Self> {
        [
            Self::Div0,
            Self::Value,
            Self::Ref,
            Self::Name,
            Self::Num,
            Self::Na,
            Self::Circular,
        ]
        .into_iter()
        .find(|error| error.text().eq_ignore_ascii_case(text))
    }
}

/// The value of a cell.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Value {
    /// Nothing: a cell nobody wrote to.
    #[default]
    Empty,
    /// A number.
    Number(f64),
    /// Text.
    Text(String),
    /// True or false.
    Bool(bool),
    /// An error.
    Error(CellError),
}

impl Value {
    /// The value as a number: text that reads as one, true as 1 and nothing as 0.
    ///
    /// # Errors
    ///
    /// The value is an error, or text that is not a number.
    pub fn number(&self) -> Result<f64, CellError> {
        match self {
            Self::Empty => Ok(0.0),
            Self::Number(number) => Ok(*number),
            Self::Bool(truth) => Ok(f64::from(u8::from(*truth))),
            Self::Text(text) => text.trim().parse().map_err(|_| CellError::Value),
            Self::Error(error) => Err(*error),
        }
    }

    /// The value as a truth value: a number is true unless it is 0, and the text `TRUE` and
    /// `FALSE` are read.
    ///
    /// # Errors
    ///
    /// The value is an error, or text that is not a truth value.
    pub fn truth(&self) -> Result<bool, CellError> {
        match self {
            Self::Empty => Ok(false),
            Self::Number(number) => Ok(*number != 0.0),
            Self::Bool(truth) => Ok(*truth),
            Self::Text(text) if text.eq_ignore_ascii_case("true") => Ok(true),
            Self::Text(text) if text.eq_ignore_ascii_case("false") => Ok(false),
            Self::Text(_) => Err(CellError::Value),
            Self::Error(error) => Err(*error),
        }
    }

    /// The value as text, the way a concatenation reads it.
    #[must_use]
    pub fn as_text(&self) -> String {
        match self {
            Self::Empty => String::new(),
            Self::Number(number) => number_text(*number),
            Self::Text(text) => text.clone(),
            Self::Bool(true) => "TRUE".to_owned(),
            Self::Bool(false) => "FALSE".to_owned(),
            Self::Error(error) => error.text().to_owned(),
        }
    }

    /// Whether the value is an error.
    #[must_use]
    pub const fn is_error(&self) -> bool {
        matches!(self, Self::Error(_))
    }
}

impl fmt::Display for Value {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.as_text())
    }
}

/// A number as short as it can be written back: `3`, `0.1`, `1.5E-7`.
#[must_use]
pub fn number_text(number: f64) -> String {
    if number == number.trunc() && number.abs() < 1e15 {
        format!("{number:.0}")
    } else {
        // 15 significant digits, the most a double keeps, then without trailing zeros.
        let text = format!("{number:.15e}");
        let value: f64 = text.parse().unwrap_or(number);
        format!("{value}").to_uppercase()
    }
}

//! Script nodes: a few lines of Python between wires.
//!
//! The job holds the script and its pins. Running it is the job of a [`ScriptEngine`] that the
//! program hosting the executor provides (the runtime and the studio use the one in the
//! `scripting` crate), so this crate has no interpreter in it.

use std::collections::BTreeMap;

use tool_api::{PortType, Value};

use crate::graph::Pin;

/// What a script run is given.
pub struct ScriptRequest<'a> {
    /// The script.
    pub code: &'a str,
    /// The input pins, with the value each one has this scan.
    pub inputs: &'a BTreeMap<String, Value>,
    /// The output pins the script must fill.
    pub outputs: &'a [Pin],
    /// How long the run may take. `None` uses the engine's own limit.
    pub time_limit: Option<std::time::Duration>,
}

/// The longest time limit a script node may ask for, in milliseconds.
pub const SCRIPT_TIME_LIMIT_MAX_MS: u32 = 1000;

/// Runs scripts. An implementation keeps what it needs between runs (compiled scripts, say) and
/// must stop a script that runs too long, so one script cannot hold a scan.
pub trait ScriptEngine: Send + Sync {
    /// Runs the script with each input pin as a variable of the same name. The script ends with
    /// a dictionary that has a value for each output pin.
    ///
    /// # Errors
    ///
    /// The script does not compile or fails, runs too long, or does not give what the output pins
    /// ask for. The text says what went wrong, in words, for the node.
    fn run(&self, request: &ScriptRequest<'_>) -> Result<BTreeMap<String, Value>, String>;

    /// Checks that a script compiles with these input names, without running it.
    ///
    /// # Errors
    ///
    /// The script does not compile; the text says why.
    fn check(&self, code: &str, inputs: &[String]) -> Result<(), String>;

    /// Runs a script that keeps state. As [`run`](Self::run), but the script also sees `state`
    /// (the value last given, or an empty dictionary) and must end its dictionary with the
    /// `state` for the next run, which is given back with the outputs. State is plain data: it
    /// holds nothing but `None`, flags, numbers, text, lists and dictionaries with text keys.
    ///
    /// # Errors
    ///
    /// As [`run`](Self::run), and the new state is missing, not plain data, or larger than
    /// [`SCRIPT_STATE_MAX_BYTES`] as JSON. An engine without state fails every run.
    fn run_with_state(
        &self,
        request: &ScriptRequest<'_>,
        state: &serde_json::Value,
    ) -> Result<(BTreeMap<String, Value>, serde_json::Value), String> {
        let _ = (request, state);
        Err("this script engine cannot keep state".to_owned())
    }
}

/// The most state a script may keep, in bytes of its JSON text.
pub const SCRIPT_STATE_MAX_BYTES: usize = 65_536;

/// The name a script that keeps state sees its state under, so no pin may have it.
pub const SCRIPT_STATE_NAME: &str = "state";

/// Whether a pin of a script node can have this type. A script sees numbers, text, flags, points,
/// lines, circles, lists and records of these. Images and the other vision types have no form
/// in a script, so a pin of that type is refused.
#[must_use]
pub fn script_pin_type_ok(port_type: &PortType) -> bool {
    match port_type {
        PortType::Bool
        | PortType::Text
        | PortType::Real
        | PortType::LReal
        | PortType::Integer(_)
        | PortType::Point
        | PortType::Line
        | PortType::Circle
        | PortType::Blob
        | PortType::Edge
        | PortType::Ellipse => true,
        PortType::List(item) => script_pin_type_ok(item),
        PortType::Record(fields) => fields.values().all(script_pin_type_ok),
        PortType::Image | PortType::Region | PortType::Transform | PortType::Overlay => false,
    }
}

/// What is wrong with the pins of a script node, in words. Empty when they are fine.
#[must_use]
pub fn script_pin_problems(inputs: &[Pin], outputs: &[Pin]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (side, pins) in [("input", inputs), ("output", outputs)] {
        for pin in pins {
            if !seen.insert(pin.name.as_str()) {
                problems.push(format!("the pin name '{}' is used twice", pin.name));
            }
            let valid = !pin.name.is_empty()
                && pin
                    .name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !pin.name.starts_with(|c: char| c.is_ascii_digit());
            if !valid {
                problems.push(format!(
                    "the {side} pin '{}' is not a name a script can use: letters, digits and _, \
                     not starting with a digit",
                    pin.name
                ));
            }
            // Outputs also may not be an input-only type: the script has to build a value of it.
            let output_only_ok = !matches!(
                pin.port_type,
                PortType::Blob | PortType::Edge | PortType::Ellipse
            );
            if !script_pin_type_ok(&pin.port_type) || (side == "output" && !output_only_ok) {
                problems.push(format!(
                    "the {side} pin '{}' has the type {}, which a script cannot {}",
                    pin.name,
                    pin.port_type,
                    if side == "input" { "read" } else { "give" }
                ));
            }
        }
    }
    problems
}

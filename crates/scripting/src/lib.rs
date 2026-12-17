//! The script engine of VisionCraft: runs the Python of script nodes in the Monty sandbox.
//!
//! A script is compiled once per text and run with its input pins as variables. It has no access
//! to files, the network or the system, and every run has a time limit. It ends with a dictionary
//! that has a value for each output pin, for example `{'sum': a + b}`. See [`convert`] for how
//! values look to a script.

pub mod convert;
mod state;

use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::time::Duration;

use monty::MontyRun;
use monty_types::{CompileOptions, PrintWriter, ResourceLimits, ResourceTracker};
use tool_api::Value;
use visioncore::{SCRIPT_STATE_MAX_BYTES, SCRIPT_STATE_NAME, ScriptEngine, ScriptRequest};

/// How long one run of a script may take unless told otherwise.
pub const DEFAULT_TIME_LIMIT: Duration = Duration::from_millis(50);

/// How many compiled scripts the engine keeps.
const KEPT: usize = 64;

/// The engine: compiled scripts by text and input names.
pub struct MontyEngine {
    limit: Duration,
    compiled: Mutex<BTreeMap<(String, Vec<String>), MontyRun>>,
}

impl MontyEngine {
    /// An engine that stops a script after [`DEFAULT_TIME_LIMIT`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_time_limit(DEFAULT_TIME_LIMIT)
    }

    /// An engine that stops a script after `limit`.
    #[must_use]
    pub fn with_time_limit(limit: Duration) -> Self {
        Self {
            limit,
            compiled: Mutex::new(BTreeMap::new()),
        }
    }
}

impl Default for MontyEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// The last line of an error: Monty's messages are tracebacks, and the last line says what went
/// wrong.
fn last_line(error: &impl std::fmt::Display) -> String {
    let text = error.to_string();
    text.lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("unknown error")
        .trim()
        .to_owned()
}

fn compile(code: &str, inputs: &[String]) -> Result<MontyRun, String> {
    MontyRun::new(
        code.to_owned(),
        "script.py",
        inputs.to_vec(),
        CompileOptions::default(),
    )
    .map_err(|error| format!("the script does not compile: {}", last_line(&error)))
}

impl MontyEngine {
    /// One run. With `state` the script also gets a variable `state`, and the new state is read
    /// from the `state` entry of its result dictionary.
    fn execute(
        &self,
        request: &ScriptRequest<'_>,
        state: Option<&serde_json::Value>,
    ) -> Result<(BTreeMap<String, Value>, Option<serde_json::Value>), String> {
        let mut names: Vec<String> = request.inputs.keys().cloned().collect();
        let mut arguments = Vec::with_capacity(names.len() + 1);
        for name in &names {
            let value = request
                .inputs
                .get(name)
                .ok_or_else(|| format!("no value for the input '{name}'"))?;
            arguments.push(
                convert::to_python(value).map_err(|error| format!("input '{name}': {error}"))?,
            );
        }
        if let Some(state) = state {
            names.push(SCRIPT_STATE_NAME.to_owned());
            arguments.push(state::to_python(state));
        }
        let limit = request.time_limit.unwrap_or(self.limit);
        let key = (request.code.to_owned(), names);
        let outcome = {
            let mut compiled = self.compiled.lock();
            if !compiled.contains_key(&key) {
                if compiled.len() >= KEPT {
                    compiled.clear();
                }
                let runner = compile(request.code, &key.1)?;
                compiled.insert(key.clone(), runner);
            }
            let Some(runner) = compiled.get_mut(&key) else {
                return Err("the script was not kept".to_owned());
            };
            let limits = ResourceLimits {
                max_feed_duration: Some(limit),
                ..ResourceLimits::default()
            };
            runner.run(
                arguments,
                ResourceTracker::new(limits),
                PrintWriter::Disabled,
            )
        };
        let result = outcome.map_err(|error| {
            let line = last_line(&error);
            if line.contains("TimeoutError") {
                format!(
                    "the script ran longer than {} ms and was stopped",
                    limit.as_millis()
                )
            } else {
                format!("the script failed: {line}")
            }
        })?;
        let pairs = result.as_ref().pairs().ok_or_else(|| {
            format!(
                "the script must end with a dictionary of its outputs, for example \
                 {{'name': value}}, and it ended with a {}",
                result.type_name()
            )
        })?;
        let mut outputs = BTreeMap::new();
        for pin in request.outputs {
            let found = pairs
                .iter()
                .find(|(key, _)| key.as_str() == Some(pin.name.as_str()))
                .map(|(_, value)| *value)
                .ok_or_else(|| {
                    format!("the script gave no value for the output pin '{}'", pin.name)
                })?;
            let value =
                convert::from_python(found, &pin.port_type, &format!("output '{}'", pin.name))?;
            outputs.insert(pin.name.clone(), value);
        }
        let kept = match state {
            None => None,
            Some(_) => {
                let found = pairs
                    .iter()
                    .find(|(key, _)| key.as_str() == Some(SCRIPT_STATE_NAME))
                    .map(|(_, value)| *value)
                    .ok_or_else(|| {
                        "the script keeps state, so its dictionary must have a 'state' entry \
                         (the state for the next scan)"
                            .to_owned()
                    })?;
                let kept = state::from_python(found)?;
                let size = kept.to_string().len();
                if size > SCRIPT_STATE_MAX_BYTES {
                    return Err(format!(
                        "the state is {size} bytes, more than the {SCRIPT_STATE_MAX_BYTES} a script may keep"
                    ));
                }
                Some(kept)
            }
        };
        Ok((outputs, kept))
    }
}

impl ScriptEngine for MontyEngine {
    fn run(&self, request: &ScriptRequest<'_>) -> Result<BTreeMap<String, Value>, String> {
        self.execute(request, None).map(|(outputs, _)| outputs)
    }

    fn run_with_state(
        &self,
        request: &ScriptRequest<'_>,
        state: &serde_json::Value,
    ) -> Result<(BTreeMap<String, Value>, serde_json::Value), String> {
        let (outputs, kept) = self.execute(request, Some(state))?;
        let kept = kept.ok_or_else(|| "the script gave no state".to_owned())?;
        Ok((outputs, kept))
    }

    fn check(&self, code: &str, inputs: &[String]) -> Result<(), String> {
        compile(code, inputs).map(|_| ())
    }
}

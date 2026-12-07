use serde::{Deserialize, Serialize};

use crate::error::ToolError;
use crate::overlay::OverlayItem;
use crate::params::{ParamSpec, Params};
use crate::value::PortType;
use crate::values::Values;

/// Describes one input or output port of a tool.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PortSpec {
    /// Name the tool reads or writes the port by.
    pub name: String,
    /// Type of the data the port carries.
    pub port_type: PortType,
    /// Whether the port may have no value.
    pub optional: bool,
}

impl PortSpec {
    /// A port that must always have a value.
    pub fn required(name: &str, port_type: PortType) -> Self {
        Self {
            name: name.to_owned(),
            port_type,
            optional: false,
        }
    }

    /// A port that may have no value.
    pub fn optional(name: &str, port_type: PortType) -> Self {
        Self {
            name: name.to_owned(),
            port_type,
            optional: true,
        }
    }
}

/// Everything the studio and the executor need to know about a tool version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Descriptor {
    /// Stable id, the same for every version of the tool.
    pub id: String,
    /// Version of this tool. A job pins the exact version it uses.
    pub version: u32,
    /// Name the studio shows.
    pub name: String,
    /// Group in the tool palette.
    pub category: String,
    /// Extra search words and familiar names from other vendors.
    pub keywords: Vec<String>,
    /// Input ports.
    pub inputs: Vec<PortSpec>,
    /// Output ports.
    pub outputs: Vec<PortSpec>,
    /// Parameters.
    pub params: Vec<ParamSpec>,
    /// What changed in this version, for the Tools menu.
    pub changelog: String,
}

/// What a tool returns: its output values and the overlay for the viewer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolOutput {
    /// Values for the output ports.
    pub values: Values,
    /// Items to draw on top of the image.
    pub overlay: Vec<OverlayItem>,
}

/// A vision tool: a pure function from inputs and parameters to outputs.
pub trait Tool: Send + Sync {
    /// The tool's descriptor.
    fn descriptor(&self) -> &Descriptor;

    /// Runs the tool. `execute` has already checked the inputs and resolved the
    /// parameters, so a tool can rely on both.
    fn run(&self, inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError>;

    /// Converts parameters saved by an older version of this tool.
    ///
    /// The default accepts only the tool's own version and rejects the rest, so a
    /// tool that changes its parameters must override it.
    fn migrate(&self, from_version: u32, params: Params) -> Result<Params, ToolError> {
        let descriptor = self.descriptor();
        if from_version == descriptor.version {
            Ok(params)
        } else {
            Err(ToolError::UnknownVersion {
                tool: descriptor.id.clone(),
                version: from_version,
            })
        }
    }
}

fn check_inputs(ports: &[PortSpec], inputs: &Values) -> Result<(), ToolError> {
    if let Some((name, _)) = inputs
        .iter()
        .find(|(name, _)| !ports.iter().any(|p| p.name == *name))
    {
        return Err(ToolError::UnknownInput(name.to_owned()));
    }
    for port in ports {
        match inputs.get(&port.name) {
            None if port.optional => {}
            None => return Err(ToolError::MissingInput(port.name.clone())),
            Some(value) if value.port_type() == port.port_type => {}
            Some(value) => {
                return Err(ToolError::WrongType {
                    name: port.name.clone(),
                    expected: port.port_type.to_string(),
                    got: value.port_type().to_string(),
                });
            }
        }
    }
    Ok(())
}

fn check_outputs(ports: &[PortSpec], outputs: &Values) -> Result<(), ToolError> {
    if let Some((name, _)) = outputs
        .iter()
        .find(|(name, _)| !ports.iter().any(|p| p.name == *name))
    {
        return Err(ToolError::Contract(format!(
            "returned undeclared output '{name}'"
        )));
    }
    for port in ports {
        match outputs.get(&port.name) {
            None if port.optional => {}
            None => {
                return Err(ToolError::Contract(format!(
                    "did not return '{}'",
                    port.name
                )));
            }
            Some(value) if value.port_type() == port.port_type => {}
            Some(value) => {
                return Err(ToolError::Contract(format!(
                    "'{}' should be {} but is {}",
                    port.name,
                    port.port_type,
                    value.port_type()
                )));
            }
        }
    }
    Ok(())
}

/// Runs a tool after checking its inputs and parameters, and checks its outputs
/// against the descriptor afterwards.
pub fn execute(tool: &dyn Tool, inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let descriptor = tool.descriptor();
    check_inputs(&descriptor.inputs, inputs)?;
    let params = params.resolve(&descriptor.params)?;
    let output = tool.run(inputs, &params)?;
    check_outputs(&descriptor.outputs, &output.values)?;
    Ok(output)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::overlay::{OverlayRole, OverlayShape};
    use crate::params::{ParamKind, ParamValue};
    use crate::value::{Point, Value};

    /// Multiplies a number by a factor. Returns text instead when `broken` is set.
    pub(crate) struct Scale {
        descriptor: Descriptor,
        broken: bool,
    }

    impl Scale {
        pub(crate) fn new(version: u32, broken: bool) -> Self {
            let descriptor = Descriptor {
                id: "test.scale".to_owned(),
                version,
                name: "Scale".to_owned(),
                category: "Math".to_owned(),
                keywords: vec!["multiply".to_owned()],
                inputs: vec![PortSpec::required("value", PortType::Number)],
                outputs: vec![PortSpec::required("result", PortType::Number)],
                params: vec![ParamSpec {
                    name: "factor".to_owned(),
                    label: "Factor".to_owned(),
                    kind: ParamKind::Number {
                        min: 0.0,
                        max: 100.0,
                    },
                    default: ParamValue::Number(2.0),
                }],
                changelog: "Test tool.".to_owned(),
            };
            Self { descriptor, broken }
        }
    }

    impl Tool for Scale {
        fn descriptor(&self) -> &Descriptor {
            &self.descriptor
        }

        fn run(&self, inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
            let result = inputs.number("value")? * params.number("factor")?;
            let value = if self.broken {
                Value::Text("oops".to_owned())
            } else {
                Value::Number(result)
            };
            Ok(ToolOutput {
                values: Values::new().with("result", value),
                overlay: vec![OverlayItem::new(
                    OverlayRole::Found,
                    OverlayShape::Point(Point::new(result, 0.0)),
                )],
            })
        }
    }

    #[test]
    fn execute_runs_with_default_params() -> Result<(), ToolError> {
        let tool = Scale::new(1, false);
        let inputs = Values::new().with("value", Value::Number(21.0));
        let output = execute(&tool, &inputs, &Params::new())?;
        assert_eq!(output.values.number("result")?, 42.0);
        assert_eq!(output.overlay.len(), 1);
        Ok(())
    }

    #[test]
    fn execute_rejects_missing_wrong_and_unknown_inputs() {
        let tool = Scale::new(1, false);
        let none = Values::new();
        assert!(matches!(
            execute(&tool, &none, &Params::new()),
            Err(ToolError::MissingInput(_))
        ));
        let wrong = Values::new().with("value", Value::Bool(true));
        assert!(matches!(
            execute(&tool, &wrong, &Params::new()),
            Err(ToolError::WrongType { .. })
        ));
        let extra = Values::new()
            .with("value", Value::Number(1.0))
            .with("other", Value::Number(1.0));
        assert!(matches!(
            execute(&tool, &extra, &Params::new()),
            Err(ToolError::UnknownInput(_))
        ));
    }

    #[test]
    fn execute_rejects_bad_params() {
        let tool = Scale::new(1, false);
        let inputs = Values::new().with("value", Value::Number(1.0));
        let params = Params::new().with("factor", ParamValue::Number(500.0));
        assert!(matches!(
            execute(&tool, &inputs, &params),
            Err(ToolError::InvalidParam { .. })
        ));
    }

    #[test]
    fn execute_catches_a_tool_that_breaks_its_descriptor() {
        let tool = Scale::new(1, true);
        let inputs = Values::new().with("value", Value::Number(1.0));
        assert!(matches!(
            execute(&tool, &inputs, &Params::new()),
            Err(ToolError::Contract(_))
        ));
    }

    #[test]
    fn default_migrate_accepts_only_its_own_version() -> Result<(), ToolError> {
        let tool = Scale::new(2, false);
        tool.migrate(2, Params::new())?;
        assert!(matches!(
            tool.migrate(1, Params::new()),
            Err(ToolError::UnknownVersion { version: 1, .. })
        ));
        Ok(())
    }
}

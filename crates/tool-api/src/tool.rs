use serde::{Deserialize, Serialize};

use crate::environment::{Environment, NoEnvironment};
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

/// A result cell the spreadsheet editor adds when the user adds the tool.
///
/// The position is relative to the tool's own function cell.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SheetCell {
    /// The output port the cell shows.
    pub output: String,
    /// The label next to the value.
    pub label: String,
    /// Columns to the right of the function cell (negative: to the left).
    pub dx: i32,
    /// Rows below the function cell (negative: above).
    pub dy: i32,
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
    /// Result cells the spreadsheet editor adds with the tool.
    pub sheet: Vec<SheetCell>,
    /// What changed in this version, for the Tools menu.
    pub changelog: String,
}

impl Descriptor {
    /// Checks that the descriptor is consistent: names are unique, every parameter's
    /// default fits its kind, and every sheet cell shows an existing output.
    pub fn validate(&self) -> Result<(), ToolError> {
        let broken = |message: String| Err(ToolError::Contract(format!("{}: {message}", self.id)));
        if self.id.is_empty() {
            return broken("the id is empty".to_owned());
        }
        for (kind, names) in [
            (
                "input",
                self.inputs
                    .iter()
                    .map(|port| &port.name)
                    .collect::<Vec<_>>(),
            ),
            (
                "output",
                self.outputs.iter().map(|port| &port.name).collect(),
            ),
            (
                "parameter",
                self.params.iter().map(|spec| &spec.name).collect(),
            ),
        ] {
            let mut seen = std::collections::BTreeSet::new();
            if let Some(duplicate) = names.into_iter().find(|name| !seen.insert(*name)) {
                return broken(format!("{kind} '{duplicate}' is declared twice"));
            }
        }
        for spec in &self.params {
            if let Err(error) = spec.check(&spec.default) {
                return broken(format!("default of '{}': {error}", spec.name));
            }
        }
        if let Some(cell) = self
            .sheet
            .iter()
            .find(|cell| !self.outputs.iter().any(|port| port.name == cell.output))
        {
            return broken(format!("sheet cell shows unknown output '{}'", cell.output));
        }
        Ok(())
    }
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
    /// parameters, so a tool can rely on both. The environment gives access to devices.
    fn run(
        &self,
        inputs: &Values,
        params: &Params,
        environment: &dyn Environment,
    ) -> Result<ToolOutput, ToolError>;

    /// Whether the executor may reuse the last result when the inputs and parameters did
    /// not change. A tool that reads from a device returns a new result every time, so it
    /// must say `false`. The default is `true`.
    fn cacheable(&self) -> bool {
        true
    }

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

type PureFn = fn(&Values, &Params) -> Result<ToolOutput, ToolError>;
type DeviceFn = fn(&Values, &Params, &dyn Environment) -> Result<ToolOutput, ToolError>;

/// The function a [`FnTool`] runs.
enum Body {
    Pure(PureFn),
    WithDevices(DeviceFn),
    WithAccelerator(DeviceFn),
}

/// A tool made from a descriptor and a plain function, for tools that need no state.
pub struct FnTool {
    descriptor: Descriptor,
    body: Body,
}

impl FnTool {
    /// Builds a tool from its descriptor and its run function.
    pub const fn new(descriptor: Descriptor, run: PureFn) -> Self {
        Self {
            descriptor,
            body: Body::Pure(run),
        }
    }

    /// Builds a tool whose run function also gets the environment to find the accelerator
    /// (see [`Environment::accelerator`]). Unlike [`FnTool::with_devices`] the tool is still
    /// a pure function of its inputs, so the executor may cache it.
    pub const fn with_accelerator(descriptor: Descriptor, run: DeviceFn) -> Self {
        Self {
            descriptor,
            body: Body::WithAccelerator(run),
        }
    }

    /// Builds a tool whose run function also gets the environment, for tools that grab
    /// images from devices.
    pub const fn with_devices(descriptor: Descriptor, run: DeviceFn) -> Self {
        Self {
            descriptor,
            body: Body::WithDevices(run),
        }
    }
}

impl Tool for FnTool {
    fn descriptor(&self) -> &Descriptor {
        &self.descriptor
    }

    fn cacheable(&self) -> bool {
        !matches!(self.body, Body::WithDevices(_))
    }

    fn run(
        &self,
        inputs: &Values,
        params: &Params,
        environment: &dyn Environment,
    ) -> Result<ToolOutput, ToolError> {
        match self.body {
            Body::Pure(run) => run(inputs, params),
            Body::WithDevices(run) | Body::WithAccelerator(run) => run(inputs, params, environment),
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
/// against the descriptor afterwards. The tool sees no devices: see [`execute_in`].
pub fn execute(tool: &dyn Tool, inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    execute_in(tool, inputs, params, &NoEnvironment)
}

/// Like [`execute`], with an environment that gives the tool access to devices.
pub fn execute_in(
    tool: &dyn Tool,
    inputs: &Values,
    params: &Params,
    environment: &dyn Environment,
) -> Result<ToolOutput, ToolError> {
    let descriptor = tool.descriptor();
    check_inputs(&descriptor.inputs, inputs)?;
    let params = params.resolve(&descriptor.params)?;
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        tool.run(inputs, &params, environment)
    }));
    let output = run.map_err(|_| ToolError::Panicked(descriptor.id.clone()))??;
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
            Self {
                descriptor: scale_descriptor(version),
                broken,
            }
        }
    }

    pub(crate) fn scale_descriptor(version: u32) -> Descriptor {
        Descriptor {
            id: "test.scale".to_owned(),
            version,
            name: "Scale".to_owned(),
            category: "Math".to_owned(),
            keywords: vec!["multiply".to_owned()],
            inputs: vec![PortSpec::required("value", PortType::LReal)],
            outputs: vec![PortSpec::required("result", PortType::LReal)],
            params: vec![ParamSpec {
                name: "factor".to_owned(),
                label: "Factor".to_owned(),
                kind: ParamKind::Number {
                    min: 0.0,
                    max: 100.0,
                },
                default: ParamValue::Number(2.0),
            }],
            sheet: vec![SheetCell {
                output: "result".to_owned(),
                label: "Result".to_owned(),
                dx: 0,
                dy: 1,
            }],
            changelog: "Test tool.".to_owned(),
        }
    }

    impl Scale {
        pub(crate) fn descriptor_mut(&mut self) -> &mut Descriptor {
            &mut self.descriptor
        }
    }

    impl Tool for Scale {
        fn descriptor(&self) -> &Descriptor {
            &self.descriptor
        }

        fn run(
            &self,
            inputs: &Values,
            params: &Params,
            _: &dyn Environment,
        ) -> Result<ToolOutput, ToolError> {
            let result = inputs.number("value")? * params.number("factor")?;
            let value = if self.broken {
                Value::Text("oops".to_owned())
            } else {
                Value::LReal(result)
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
        let inputs = Values::new().with("value", Value::LReal(21.0));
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
            .with("value", Value::LReal(1.0))
            .with("other", Value::LReal(1.0));
        assert!(matches!(
            execute(&tool, &extra, &Params::new()),
            Err(ToolError::UnknownInput(_))
        ));
    }

    #[test]
    fn execute_rejects_bad_params() {
        let tool = Scale::new(1, false);
        let inputs = Values::new().with("value", Value::LReal(1.0));
        let params = Params::new().with("factor", ParamValue::Number(500.0));
        assert!(matches!(
            execute(&tool, &inputs, &params),
            Err(ToolError::InvalidParam { .. })
        ));
    }

    #[test]
    fn execute_catches_a_tool_that_breaks_its_descriptor() {
        let tool = Scale::new(1, true);
        let inputs = Values::new().with("value", Value::LReal(1.0));
        assert!(matches!(
            execute(&tool, &inputs, &Params::new()),
            Err(ToolError::Contract(_))
        ));
    }

    #[test]
    fn execute_turns_a_panic_into_an_error() {
        struct Boom(Descriptor);
        impl Tool for Boom {
            fn descriptor(&self) -> &Descriptor {
                &self.0
            }

            fn run(
                &self,
                _: &Values,
                _: &Params,
                _: &dyn Environment,
            ) -> Result<ToolOutput, ToolError> {
                panic!("boom");
            }
        }
        let mut descriptor = scale_descriptor(1);
        descriptor.inputs.clear();
        descriptor.sheet.clear();
        let result = execute(&Boom(descriptor), &Values::new(), &Params::new());
        assert!(matches!(result, Err(ToolError::Panicked(_))));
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

    #[test]
    fn validate_accepts_a_good_descriptor_and_rejects_bad_ones() {
        assert!(scale_descriptor(1).validate().is_ok());
        let mut twice = scale_descriptor(1);
        twice
            .inputs
            .push(PortSpec::required("value", PortType::Bool));
        assert!(twice.validate().is_err());
        let mut bad_default = scale_descriptor(1);
        bad_default.params[0].default = ParamValue::Number(1000.0);
        assert!(bad_default.validate().is_err());
        let mut bad_cell = scale_descriptor(1);
        bad_cell.sheet[0].output = "nothing".to_owned();
        assert!(bad_cell.validate().is_err());
    }
}

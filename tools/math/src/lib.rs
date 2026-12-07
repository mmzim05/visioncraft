//! Math: arithmetic on two numbers.

use std::sync::Arc;

use tool_api::{
    Descriptor, FnTool, ParamKind, ParamSpec, ParamValue, Params, PortSpec, PortType, SheetCell,
    Tool, ToolError, ToolOutput, Value, Values,
};

/// The tool id.
pub const ID: &str = "vision.math";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Math".to_owned(),
        category: "Math and logic".to_owned(),
        keywords: [
            "add",
            "subtract",
            "multiply",
            "divide",
            "calculate",
            "formula",
            "power",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![
            PortSpec::required("a", PortType::LReal),
            PortSpec::required("b", PortType::LReal),
        ],
        outputs: vec![PortSpec::required("result", PortType::LReal)],
        params: vec![ParamSpec {
            name: "operation".to_owned(),
            label: "Operation".to_owned(),
            kind: ParamKind::Choice {
                options: [
                    "add", "subtract", "multiply", "divide", "modulo", "power", "min", "max",
                ]
                .map(str::to_owned)
                .to_vec(),
            },
            default: ParamValue::Choice("add".to_owned()),
        }],
        sheet: vec![SheetCell {
            output: "result".to_owned(),
            label: "Result".to_owned(),
            dx: 1,
            dy: 0,
        }],
        changelog: "First version. 64-bit floats. Dividing by zero fails the node.".to_owned(),
    }
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let (a, b) = (inputs.number("a")?, inputs.number("b")?);
    let result = match params.text("operation")? {
        "subtract" => a - b,
        "multiply" => a * b,
        "divide" | "modulo" if b == 0.0 => {
            return Err(ToolError::Failed("division by zero".to_owned()));
        }
        "divide" => a / b,
        "modulo" => a % b,
        "power" => a.powf(b),
        "min" => a.min(b),
        "max" => a.max(b),
        _ => a + b,
    };
    if !result.is_finite() {
        return Err(ToolError::Failed(format!(
            "the result is not a finite number: {result}"
        )));
    }
    Ok(ToolOutput {
        values: Values::new().with("result", Value::LReal(result)),
        overlay: Vec::new(),
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::new(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::execute;

    use super::*;

    fn calculate(operation: &str, a: f64, b: f64) -> Result<f64, ToolError> {
        let inputs = Values::new()
            .with("a", Value::LReal(a))
            .with("b", Value::LReal(b));
        let params = Params::new().with("operation", ParamValue::Choice(operation.to_owned()));
        execute(tool().as_ref(), &inputs, &params)?
            .values
            .number("result")
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn every_operation_gives_the_right_result() -> Result<(), ToolError> {
        assert_eq!(calculate("add", 7.0, 2.0)?, 9.0);
        assert_eq!(calculate("subtract", 7.0, 2.0)?, 5.0);
        assert_eq!(calculate("multiply", 7.0, 2.0)?, 14.0);
        assert_eq!(calculate("divide", 7.0, 2.0)?, 3.5);
        assert_eq!(calculate("modulo", 7.0, 2.0)?, 1.0);
        assert_eq!(calculate("power", 7.0, 2.0)?, 49.0);
        assert_eq!(calculate("min", 7.0, 2.0)?, 2.0);
        assert_eq!(calculate("max", 7.0, 2.0)?, 7.0);
        Ok(())
    }

    #[test]
    fn division_by_zero_and_overflow_fail() {
        assert!(calculate("divide", 1.0, 0.0).is_err());
        assert!(calculate("modulo", 1.0, 0.0).is_err());
        assert!(calculate("power", 10.0, 1000.0).is_err());
    }
}

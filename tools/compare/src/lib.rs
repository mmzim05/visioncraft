//! Compare: tests two numbers against each other, with an optional tolerance.

use std::sync::Arc;

use tool_api::{
    Descriptor, FnTool, ParamKind, ParamSpec, ParamValue, Params, PortSpec, PortType, SheetCell,
    Tool, ToolError, ToolOutput, Value, Values,
};

/// The tool id.
pub const ID: &str = "vision.compare";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Compare".to_owned(),
        category: "Math and logic".to_owned(),
        keywords: [
            "equal",
            "greater",
            "less",
            "pass",
            "fail",
            "limit",
            "range",
            "tolerance",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![
            PortSpec::required("a", PortType::LReal),
            PortSpec::required("b", PortType::LReal),
        ],
        outputs: vec![PortSpec::required("result", PortType::Bool)],
        params: vec![
            ParamSpec {
                name: "operation".to_owned(),
                label: "A is".to_owned(),
                kind: ParamKind::Choice {
                    options: [
                        "equal to",
                        "not equal to",
                        "less than",
                        "at most",
                        "greater than",
                        "at least",
                    ]
                    .map(str::to_owned)
                    .to_vec(),
                },
                default: ParamValue::Choice("equal to".to_owned()),
            },
            ParamSpec {
                name: "tolerance".to_owned(),
                label: "Tolerance".to_owned(),
                kind: ParamKind::Number {
                    min: 0.0,
                    max: 1.0e12,
                },
                default: ParamValue::Number(0.0),
            },
        ],
        sheet: vec![SheetCell {
            output: "result".to_owned(),
            label: "Result".to_owned(),
            dx: 1,
            dy: 0,
        }],
        changelog: "First version. The tolerance widens 'equal to' and 'at most' and 'at least' \
                    and narrows 'less than' and 'greater than' (difference compared with it)."
            .to_owned(),
    }
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let (a, b) = (inputs.number("a")?, inputs.number("b")?);
    let tolerance = params.number("tolerance")?;
    let difference = a - b;
    let result = match params.text("operation")? {
        "not equal to" => difference.abs() > tolerance,
        "less than" => difference < -tolerance,
        "at most" => difference <= tolerance,
        "greater than" => difference > tolerance,
        "at least" => difference >= -tolerance,
        _ => difference.abs() <= tolerance,
    };
    Ok(ToolOutput {
        values: Values::new().with("result", Value::Bool(result)),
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

    fn compare(operation: &str, a: f64, b: f64, tolerance: f64) -> Result<bool, ToolError> {
        let inputs = Values::new()
            .with("a", Value::LReal(a))
            .with("b", Value::LReal(b));
        let params = Params::new()
            .with("operation", ParamValue::Choice(operation.to_owned()))
            .with("tolerance", ParamValue::Number(tolerance));
        execute(tool().as_ref(), &inputs, &params)?
            .values
            .flag("result")
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn plain_comparisons() -> Result<(), ToolError> {
        assert!(compare("equal to", 2.0, 2.0, 0.0)?);
        assert!(!compare("equal to", 2.0, 2.1, 0.0)?);
        assert!(compare("not equal to", 2.0, 3.0, 0.0)?);
        assert!(compare("less than", 1.0, 2.0, 0.0)?);
        assert!(!compare("less than", 2.0, 2.0, 0.0)?);
        assert!(compare("at most", 2.0, 2.0, 0.0)?);
        assert!(compare("greater than", 3.0, 2.0, 0.0)?);
        assert!(compare("at least", 2.0, 2.0, 0.0)?);
        Ok(())
    }

    #[test]
    fn the_tolerance_decides_the_edge_cases() -> Result<(), ToolError> {
        assert!(compare("equal to", 10.0, 10.05, 0.1)?);
        assert!(!compare("equal to", 10.0, 10.2, 0.1)?);
        assert!(!compare("less than", 10.0, 10.05, 0.1)?);
        assert!(compare("less than", 10.0, 10.5, 0.1)?);
        Ok(())
    }
}

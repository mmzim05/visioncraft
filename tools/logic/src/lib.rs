//! Logic: and, or, xor and not on flags.

use std::sync::Arc;

use tool_api::{
    Descriptor, FnTool, ParamKind, ParamSpec, ParamValue, Params, PortSpec, PortType, SheetCell,
    Tool, ToolError, ToolOutput, Value, Values,
};

/// The tool id.
pub const ID: &str = "vision.logic";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Logic".to_owned(),
        category: "Math and logic".to_owned(),
        keywords: ["and", "or", "xor", "not", "boolean", "all pass"]
            .map(str::to_owned)
            .to_vec(),
        inputs: vec![
            PortSpec::required("a", PortType::Bool),
            PortSpec::optional("b", PortType::Bool),
        ],
        outputs: vec![PortSpec::required("result", PortType::Bool)],
        params: vec![ParamSpec {
            name: "operation".to_owned(),
            label: "Operation".to_owned(),
            kind: ParamKind::Choice {
                options: ["and", "or", "xor", "not", "nand", "nor"]
                    .map(str::to_owned)
                    .to_vec(),
            },
            default: ParamValue::Choice("and".to_owned()),
        }],
        sheet: vec![SheetCell {
            output: "result".to_owned(),
            label: "Result".to_owned(),
            dx: 1,
            dy: 0,
        }],
        changelog: "First version. 'not' uses only input a. The other operations need b."
            .to_owned(),
    }
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let a = inputs.flag("a")?;
    let operation = params.text("operation")?;
    let result = if operation == "not" {
        !a
    } else {
        let b = inputs.flag("b")?;
        match operation {
            "or" => a || b,
            "xor" => a ^ b,
            "nand" => !(a && b),
            "nor" => !(a || b),
            _ => a && b,
        }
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

    fn logic(operation: &str, a: bool, b: Option<bool>) -> Result<bool, ToolError> {
        let mut inputs = Values::new().with("a", Value::Bool(a));
        if let Some(b) = b {
            inputs.insert("b", Value::Bool(b));
        }
        let params = Params::new().with("operation", ParamValue::Choice(operation.to_owned()));
        execute(tool().as_ref(), &inputs, &params)?
            .values
            .flag("result")
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn truth_tables() -> Result<(), ToolError> {
        for (a, b) in [(false, false), (false, true), (true, false), (true, true)] {
            assert_eq!(logic("and", a, Some(b))?, a && b);
            assert_eq!(logic("or", a, Some(b))?, a || b);
            assert_eq!(logic("xor", a, Some(b))?, a ^ b);
            assert_eq!(logic("nand", a, Some(b))?, !(a && b));
            assert_eq!(logic("nor", a, Some(b))?, !(a || b));
        }
        assert!(logic("not", false, None)?);
        Ok(())
    }

    #[test]
    fn two_input_operations_need_b() {
        assert!(logic("and", true, None).is_err());
    }
}

//! Classify: says which of the learned classes a picture belongs to.
//!
//! This is the Edge mode: a fixed feature extractor and one prototype per class, fitted in the
//! studio from a few pictures of each class (see the `edge-classify` crate). The model is kept
//! as text in the parameter `model`, so it travels in the package with the program. The Deep mode
//! (a trained network) is not built yet.

use std::sync::Arc;

use tool_api::{
    Descriptor, FnTool, IntKind, ParamSpec, Params, PortSpec, PortType, SheetCell, Tool, ToolError,
    ToolOutput, Value, Values,
};
use vision_toolkit::to_gray8;

/// The tool id.
pub const ID: &str = "vision.classify";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Classify".to_owned(),
        category: "Inspect".to_owned(),
        keywords: [
            "ai", "learn", "train", "good", "bad", "sort", "class", "edge", "few shot",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![
            PortSpec::required("class", PortType::Text),
            PortSpec::required("index", PortType::Integer(IntKind::DInt)),
            PortSpec::required("score", PortType::LReal),
            PortSpec::required("found", PortType::Bool),
            PortSpec::required("match", PortType::Bool),
        ],
        params: vec![
            ParamSpec::choice("mode", "Mode", &["edge"], "edge"),
            ParamSpec::text("model", "Model (made by Train in the properties pane)", ""),
            ParamSpec::text("expected", "Expected class (verify when not empty)", ""),
            ParamSpec::number(
                "min_score",
                "Lowest score to count as found (0 to 1)",
                0.0,
                1.0,
                0.2,
            ),
        ],
        sheet: vec![
            SheetCell {
                output: "class".to_owned(),
                label: "Class".to_owned(),
                dx: 1,
                dy: 0,
            },
            SheetCell {
                output: "score".to_owned(),
                label: "Class score".to_owned(),
                dx: 1,
                dy: 1,
            },
            SheetCell {
                output: "match".to_owned(),
                label: "Class matches".to_owned(),
                dx: 1,
                dy: 2,
            },
        ],
        changelog: "First version, Edge mode. A fixed feature extractor (a small normalised \
                    picture, a grey histogram and a histogram of the texture) and one prototype \
                    per class, fitted from a few pictures per class. class is the nearest \
                    class, index its number in the model, score how clearly it is that class \
                    (0 to 1). found is true when the score reaches the lowest score. With an \
                    expected class, match is true when that is the class and found is true."
            .to_owned(),
    }
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let text = params.text("model")?;
    if text.trim().is_empty() {
        return Err(ToolError::Failed(
            "this node has no model yet: train it in the properties pane".to_owned(),
        ));
    }
    let model = edge_classify::Model::from_text(text)
        .map_err(|error| ToolError::Failed(error.to_string()))?;
    let gray = to_gray8(inputs.image("image")?)?;
    let verdict = model.classify(&gray);
    let index = model
        .classes
        .iter()
        .position(|class| class.name == verdict.class)
        .unwrap_or(0);
    let found = verdict.confidence >= params.number("min_score")?;
    let expected = params.text("expected")?;
    let matches = found && (expected.is_empty() || verdict.class == expected);
    Ok(ToolOutput {
        values: Values::new()
            .with("class", Value::Text(verdict.class))
            .with("index", Value::integer(IntKind::DInt, index as i128)?)
            .with("score", Value::LReal(verdict.confidence))
            .with("found", Value::Bool(found))
            .with("match", Value::Bool(matches)),
        overlay: Vec::new(),
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::new(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use edge_classify::{Examples, train};
    use image::{GrayImage, Luma};
    use tool_api::{Image, Layout, ParamValue, execute};

    use super::*;

    fn stripe(x: u32, seed: u32) -> GrayImage {
        GrayImage::from_fn(64, 48, |px, py| {
            let noise = ((px * 7 + py * 13 + seed * 31) % 9) as u8;
            Luma([if (x..x + 6).contains(&px) { 220 } else { 30 } + noise])
        })
    }

    fn model_text() -> Result<String, edge_classify::ClassifyError> {
        let pictures = |x: u32| (0..3).map(|i| (stripe(x, i), None)).collect();
        Ok(train(&[
            Examples {
                name: "left",
                pictures: pictures(8),
            },
            Examples {
                name: "right",
                pictures: pictures(48),
            },
        ])?
        .to_text())
    }

    fn input(picture: &GrayImage) -> Result<Values, ToolError> {
        Ok(Values::new().with(
            "image",
            Value::Image(Image::from_u8(
                picture.width(),
                picture.height(),
                Layout::Mono,
                picture.as_raw().clone(),
            )?),
        ))
    }

    #[test]
    fn the_nearest_class_comes_out_with_its_number_and_a_verification()
    -> Result<(), Box<dyn std::error::Error>> {
        let model = Params::new().with("model", ParamValue::Text(model_text()?));
        let out = execute(tool().as_ref(), &input(&stripe(46, 9))?, &model)?;
        assert_eq!(out.values.text("class")?, "right");
        assert_eq!(out.values.integer("index")?, 1);
        assert!(out.values.number("score")? > 0.3);
        assert_eq!(out.values.get("found"), Some(&Value::Bool(true)));
        // Verification: the expected class must be the class.
        let wrong = model
            .clone()
            .with("expected", ParamValue::Text("left".to_owned()));
        let out = execute(tool().as_ref(), &input(&stripe(46, 9))?, &wrong)?;
        assert_eq!(out.values.get("match"), Some(&Value::Bool(false)));
        let right = model.with("expected", ParamValue::Text("right".to_owned()));
        let out = execute(tool().as_ref(), &input(&stripe(46, 9))?, &right)?;
        assert_eq!(out.values.get("match"), Some(&Value::Bool(true)));
        Ok(())
    }

    #[test]
    fn a_node_without_a_model_or_with_a_broken_one_fails_with_a_reason()
    -> Result<(), Box<dyn std::error::Error>> {
        let picture = input(&stripe(8, 1))?;
        let none = execute(tool().as_ref(), &picture, &Params::new());
        assert!(none.is_err_and(|error| error.to_string().contains("train it")));
        let broken = Params::new().with("model", ParamValue::Text("garbage".to_owned()));
        let result = execute(tool().as_ref(), &picture, &broken);
        assert!(result.is_err_and(|error| error.to_string().contains("cannot be read")));
        Ok(())
    }
}

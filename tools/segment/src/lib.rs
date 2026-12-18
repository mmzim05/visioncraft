//! Segment: marks the pixels that are the learned thing.
//!
//! This is the Edge mode: per-pixel features and two Gaussians fitted from a few pictures with
//! masks (see the `edge-segment` crate). The model is text in the parameter `model`, so it
//! travels in the package with the program. The Deep mode is not built yet.

use std::sync::Arc;

use tool_api::{
    Descriptor, FnTool, Image, Layout, ParamSpec, Params, PortSpec, PortType, SheetCell, Tool,
    ToolError, ToolOutput, Value, Values,
};
use vision_toolkit::to_gray8;

/// The tool id.
pub const ID: &str = "vision.segment";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Segment".to_owned(),
        category: "Inspect".to_owned(),
        keywords: ["ai", "learn", "mask", "defect", "texture", "region", "edge"]
            .map(str::to_owned)
            .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![
            PortSpec::required("mask", PortType::Image),
            PortSpec::required("area", PortType::LReal),
            PortSpec::required("found", PortType::Bool),
        ],
        params: vec![
            ParamSpec::choice("mode", "Mode", &["edge"], "edge"),
            ParamSpec::text("model", "Model (made by Train in the properties pane)", ""),
            ParamSpec::number(
                "min_area",
                "Smallest area that counts as found (pixels)",
                0.0,
                1.0e9,
                1.0,
            ),
        ],
        sheet: vec![
            SheetCell {
                output: "area".to_owned(),
                label: "Segment area".to_owned(),
                dx: 1,
                dy: 0,
            },
            SheetCell {
                output: "found".to_owned(),
                label: "Segment found".to_owned(),
                dx: 1,
                dy: 1,
            },
        ],
        changelog: "First version, Edge mode. Four fixed features per pixel (grey level, mean and \
                    spread of its 7 by 7 window, step to its neighbours) and two Gaussians, one \
                    for the thing and one for the rest, fitted from a few pictures with masks. \
                    mask is 255 where the pixel is the thing; area is how many pixels that is; \
                    found is true when the area reaches the smallest area."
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
    let model = edge_segment::Model::from_text(text)
        .map_err(|error| ToolError::Failed(error.to_string()))?;
    let gray = to_gray8(inputs.image("image")?)?;
    let mask = model.segment(&gray);
    let area = mask.pixels().filter(|pixel| pixel.0[0] > 127).count() as f64;
    let picture = Image::from_u8(mask.width(), mask.height(), Layout::Mono, mask.into_raw())?;
    Ok(ToolOutput {
        values: Values::new()
            .with("mask", Value::Image(picture))
            .with("area", Value::LReal(area))
            .with("found", Value::Bool(area >= params.number("min_area")?)),
        overlay: Vec::new(),
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::new(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use image::{GrayImage, Luma};
    use tool_api::{ParamValue, execute};

    use super::*;

    fn picture(left: u32) -> (GrayImage, GrayImage) {
        let image = GrayImage::from_fn(60, 40, |x, y| {
            if (left..left + 20).contains(&x) {
                Luma([if (x + y) % 2 == 0 { 40 } else { 210 }])
            } else {
                Luma([125])
            }
        });
        let mask = GrayImage::from_fn(60, 40, |x, _| {
            Luma([if (left..left + 20).contains(&x) {
                255
            } else {
                0
            }])
        });
        (image, mask)
    }

    fn input(image: &GrayImage) -> Result<Values, ToolError> {
        Ok(Values::new().with(
            "image",
            Value::Image(Image::from_u8(
                image.width(),
                image.height(),
                Layout::Mono,
                image.as_raw().clone(),
            )?),
        ))
    }

    #[test]
    fn the_mask_covers_the_textured_block_and_its_area_is_counted()
    -> Result<(), Box<dyn std::error::Error>> {
        let model = edge_segment::train(&[picture(5), picture(30)])?.to_text();
        let params = Params::new().with("model", ParamValue::Text(model));
        let (test, _) = picture(15);
        let out = execute(tool().as_ref(), &input(&test)?, &params)?;
        // The block is 20 columns of 40 pixels; the edges of the window blur a few columns.
        let area = out.values.number("area")?;
        assert!((area - 800.0).abs() < 160.0, "{area}");
        assert_eq!(out.values.get("found"), Some(&Value::Bool(true)));
        let mask = out
            .values
            .image("image")
            .or_else(|_| out.values.image("mask"))?;
        assert_eq!((mask.width(), mask.height()), (60, 40));
        Ok(())
    }

    #[test]
    fn a_node_without_a_model_says_to_train_it() -> Result<(), Box<dyn std::error::Error>> {
        let (test, _) = picture(15);
        let failed = execute(tool().as_ref(), &input(&test)?, &Params::new());
        assert!(failed.is_err_and(|error| error.to_string().contains("train it")));
        Ok(())
    }
}

//! Morphology: erode, dilate, open and close a binary image.

use std::sync::Arc;

use imageproc::distance_transform::Norm;
use imageproc::morphology::{close, dilate, erode, open};
use tool_api::{
    Descriptor, FnTool, ParamKind, ParamSpec, ParamValue, Params, PortSpec, PortType, Tool,
    ToolError, ToolOutput, Value, Values,
};
use vision_ops::{from_gray8, to_gray8};

/// The tool id.
pub const ID: &str = "vision.morphology";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Morphology".to_owned(),
        category: "Image preparation".to_owned(),
        keywords: ["erode", "dilate", "open", "close", "shrink", "grow"]
            .map(str::to_owned)
            .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![PortSpec::required("image", PortType::Image)],
        params: vec![
            ParamSpec {
                name: "operation".to_owned(),
                label: "Operation".to_owned(),
                kind: ParamKind::Choice {
                    options: ["erode", "dilate", "open", "close"]
                        .map(str::to_owned)
                        .to_vec(),
                },
                default: ParamValue::Choice("erode".to_owned()),
            },
            ParamSpec {
                name: "radius".to_owned(),
                label: "Radius (pixels)".to_owned(),
                kind: ParamKind::Integer { min: 1, max: 100 },
                default: ParamValue::Integer(1),
            },
            ParamSpec {
                name: "shape".to_owned(),
                label: "Shape".to_owned(),
                kind: ParamKind::Choice {
                    options: ["square", "diamond"].map(str::to_owned).to_vec(),
                },
                default: ParamValue::Choice("square".to_owned()),
            },
        ],
        sheet: Vec::new(),
        changelog: "First version. Expects a black and white image: 255 is the foreground."
            .to_owned(),
    }
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let gray = to_gray8(inputs.image("image")?)?;
    let radius = u8::try_from(params.integer("radius")?)
        .map_err(|_| ToolError::Failed("radius out of range".to_owned()))?;
    let norm = if params.text("shape")? == "diamond" {
        Norm::L1
    } else {
        Norm::LInf
    };
    let result = match params.text("operation")? {
        "dilate" => dilate(&gray, norm, radius),
        "open" => open(&gray, norm, radius),
        "close" => close(&gray, norm, radius),
        _ => erode(&gray, norm, radius),
    };
    Ok(ToolOutput {
        values: Values::new().with("image", Value::Image(from_gray8(result)?)),
        overlay: Vec::new(),
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::new(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::{Image, Layout, execute};

    use super::*;

    /// A 7x7 image with a 3x3 white square in the middle.
    fn square() -> Result<Image, ToolError> {
        let mut pixels = vec![0u8; 49];
        for y in 2..5 {
            for x in 2..5 {
                pixels[y * 7 + x] = 255;
            }
        }
        Image::from_u8(7, 7, Layout::Mono, pixels)
    }

    fn white_pixels(operation: &str) -> Result<usize, ToolError> {
        let inputs = Values::new().with("image", Value::Image(square()?));
        let params = Params::new().with("operation", ParamValue::Choice(operation.to_owned()));
        let output = execute(tool().as_ref(), &inputs, &params)?;
        let data = output
            .values
            .image("image")?
            .data_u8()
            .map(<[u8]>::to_vec)
            .unwrap_or_default();
        Ok(data.iter().filter(|value| **value == 255).count())
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn erode_shrinks_and_dilate_grows() -> Result<(), ToolError> {
        assert_eq!(white_pixels("erode")?, 1);
        assert_eq!(white_pixels("dilate")?, 25);
        Ok(())
    }

    #[test]
    fn open_and_close_keep_a_clean_square() -> Result<(), ToolError> {
        assert_eq!(white_pixels("open")?, 9);
        assert_eq!(white_pixels("close")?, 9);
        Ok(())
    }

    #[test]
    fn golden_morphology_open_on_the_binary_scene() -> Result<(), ToolError> {
        let params = Params::new()
            .with("operation", ParamValue::Choice("dilate".to_owned()))
            .with("radius", ParamValue::Integer(2));
        let inputs = Values::new().with("image", Value::Image(testkit::binary_scene()));
        let output = execute(tool().as_ref(), &inputs, &params)?;
        testkit::assert_golden!(
            output.values.image("image")?,
            "morphology_open_on_the_binary_scene"
        );
        Ok(())
    }
}

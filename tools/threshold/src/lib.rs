//! Threshold: turns an image into black and white at a gray level.

use std::sync::Arc;

use imageproc::contrast::{ThresholdType, otsu_level, threshold};
use tool_api::{
    Descriptor, FnTool, IntKind, ParamKind, ParamSpec, ParamValue, Params, PortSpec, PortType,
    SheetCell, Tool, ToolError, ToolOutput, Value, Values,
};
use vision_ops::{from_gray8, to_gray8};

/// The tool id.
pub const ID: &str = "vision.threshold";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Threshold".to_owned(),
        category: "Image preparation".to_owned(),
        keywords: ["binarize", "binary", "otsu", "black and white"]
            .map(str::to_owned)
            .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![
            PortSpec::required("image", PortType::Image),
            PortSpec::required("level", PortType::Integer(IntKind::USInt)),
        ],
        params: vec![
            ParamSpec {
                name: "mode".to_owned(),
                label: "Mode".to_owned(),
                kind: ParamKind::Choice {
                    options: vec!["fixed".to_owned(), "otsu".to_owned()],
                },
                default: ParamValue::Choice("fixed".to_owned()),
            },
            ParamSpec {
                name: "level".to_owned(),
                label: "Level (fixed mode)".to_owned(),
                kind: ParamKind::Integer { min: 0, max: 255 },
                default: ParamValue::Integer(128),
            },
            ParamSpec {
                name: "invert".to_owned(),
                label: "Invert".to_owned(),
                kind: ParamKind::Bool,
                default: ParamValue::Bool(false),
            },
        ],
        sheet: vec![SheetCell {
            output: "level".to_owned(),
            label: "Level".to_owned(),
            dx: 1,
            dy: 0,
        }],
        changelog: "First version. Fixed level or Otsu's method, optional inversion. \
                    Pixels above the level become 255."
            .to_owned(),
    }
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let gray = to_gray8(inputs.image("image")?)?;
    let level = if params.text("mode")? == "otsu" {
        otsu_level(&gray)
    } else {
        u8::try_from(params.integer("level")?)
            .map_err(|_| ToolError::Failed("level out of range".to_owned()))?
    };
    let kind = if params.flag("invert")? {
        ThresholdType::BinaryInverted
    } else {
        ThresholdType::Binary
    };
    let binary = threshold(&gray, level, kind);
    Ok(ToolOutput {
        values: Values::new()
            .with("image", Value::Image(from_gray8(binary)?))
            .with("level", Value::integer(IntKind::USInt, i128::from(level))?),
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

    fn run_with(pixels: Vec<u8>, params: &Params) -> Result<ToolOutput, ToolError> {
        let width =
            u32::try_from(pixels.len()).map_err(|_| ToolError::Failed("too wide".to_owned()))?;
        let image = Image::from_u8(width, 1, Layout::Mono, pixels)?;
        let inputs = Values::new().with("image", Value::Image(image));
        execute(tool().as_ref(), &inputs, params)
    }

    fn pixels(output: &ToolOutput) -> Result<Vec<u8>, ToolError> {
        Ok(output
            .values
            .image("image")?
            .data_u8()
            .map(<[u8]>::to_vec)
            .unwrap_or_default())
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn fixed_level_splits_at_the_level() -> Result<(), ToolError> {
        let params = Params::new().with("level", ParamValue::Integer(100));
        let output = run_with(vec![10, 100, 101, 200], &params)?;
        assert_eq!(pixels(&output)?, vec![0, 0, 255, 255]);
        assert_eq!(output.values.integer("level")?, 100);
        Ok(())
    }

    #[test]
    fn invert_flips_the_result() -> Result<(), ToolError> {
        let params = Params::new()
            .with("level", ParamValue::Integer(100))
            .with("invert", ParamValue::Bool(true));
        let output = run_with(vec![10, 200], &params)?;
        assert_eq!(pixels(&output)?, vec![255, 0]);
        Ok(())
    }

    #[test]
    fn otsu_finds_a_level_between_two_groups() -> Result<(), ToolError> {
        let params = Params::new().with("mode", ParamValue::Choice("otsu".to_owned()));
        let output = run_with(vec![20, 20, 25, 30, 220, 225, 230, 230], &params)?;
        let level = output.values.integer("level")?;
        assert!((30..220).contains(&level), "level {level}");
        assert_eq!(pixels(&output)?, vec![0, 0, 0, 0, 255, 255, 255, 255]);
        Ok(())
    }

    #[test]
    fn golden_threshold_otsu_on_the_scene() -> Result<(), ToolError> {
        let params = Params::new().with("mode", ParamValue::Choice("otsu".to_owned()));
        let inputs = Values::new().with("image", Value::Image(testkit::scene()));
        let output = execute(tool().as_ref(), &inputs, &params)?;
        testkit::assert_golden!(output.values.image("image")?, "threshold_otsu_on_the_scene");
        Ok(())
    }
}

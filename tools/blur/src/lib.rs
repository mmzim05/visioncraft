//! Blur and sharpen: Gaussian smoothing and unsharp masking.

use std::sync::Arc;

use imageproc::filter::{gaussian_blur_f32, sharpen_gaussian};
use tool_api::{
    Descriptor, FnTool, ParamKind, ParamSpec, ParamValue, Params, PortSpec, PortType, Tool,
    ToolError, ToolOutput, Value, Values,
};
use vision_ops::{from_gray8, to_gray8};

/// The tool id.
pub const ID: &str = "vision.blur";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Blur and sharpen".to_owned(),
        category: "Image preparation".to_owned(),
        keywords: ["gaussian", "smooth", "unsharp", "denoise"]
            .map(str::to_owned)
            .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![PortSpec::required("image", PortType::Image)],
        params: vec![
            ParamSpec {
                name: "mode".to_owned(),
                label: "Mode".to_owned(),
                kind: ParamKind::Choice {
                    options: vec!["blur".to_owned(), "sharpen".to_owned()],
                },
                default: ParamValue::Choice("blur".to_owned()),
            },
            ParamSpec {
                name: "sigma".to_owned(),
                label: "Sigma (pixels)".to_owned(),
                kind: ParamKind::Number {
                    min: 0.1,
                    max: 50.0,
                },
                default: ParamValue::Number(1.5),
            },
            ParamSpec {
                name: "amount".to_owned(),
                label: "Amount (sharpen)".to_owned(),
                kind: ParamKind::Number {
                    min: 0.0,
                    max: 10.0,
                },
                default: ParamValue::Number(1.0),
            },
        ],
        sheet: Vec::new(),
        changelog: "First version. Works on 8-bit mono; other formats are converted first."
            .to_owned(),
    }
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let gray = to_gray8(inputs.image("image")?)?;
    let sigma = params.number("sigma")? as f32;
    let result = if params.text("mode")? == "sharpen" {
        sharpen_gaussian(&gray, sigma, params.number("amount")? as f32)
    } else {
        gaussian_blur_f32(&gray, sigma)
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

    fn spike() -> Result<Image, ToolError> {
        let mut pixels = vec![0u8; 9 * 9];
        pixels[4 * 9 + 4] = 255;
        Image::from_u8(9, 9, Layout::Mono, pixels)
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn blur_spreads_a_spike_and_keeps_the_size() -> Result<(), ToolError> {
        let inputs = Values::new().with("image", Value::Image(spike()?));
        let output = execute(tool().as_ref(), &inputs, &Params::new())?;
        let image = output.values.image("image")?;
        assert_eq!((image.width(), image.height()), (9, 9));
        let center = image.pixel_u8(4, 4).map(|p| p[0]).unwrap_or(0);
        let beside = image.pixel_u8(5, 4).map(|p| p[0]).unwrap_or(0);
        assert!(center < 255 && beside > 0, "{center} {beside}");
        Ok(())
    }

    #[test]
    fn sharpen_increases_contrast_at_an_edge() -> Result<(), ToolError> {
        let mut pixels = vec![100u8; 8 * 4];
        for row in 0..4 {
            for column in 4..8 {
                pixels[row * 8 + column] = 150;
            }
        }
        let image = Image::from_u8(8, 4, Layout::Mono, pixels)?;
        let inputs = Values::new().with("image", Value::Image(image));
        let params = Params::new()
            .with("mode", ParamValue::Choice("sharpen".to_owned()))
            .with("sigma", ParamValue::Number(1.0))
            .with("amount", ParamValue::Number(2.0));
        let output = execute(tool().as_ref(), &inputs, &params)?;
        let result = output.values.image("image")?;
        let bright_side = result.pixel_u8(4, 2).map(|p| p[0]).unwrap_or(0);
        let dark_side = result.pixel_u8(3, 2).map(|p| p[0]).unwrap_or(255);
        assert!(
            bright_side > 150 && dark_side < 100,
            "{bright_side} {dark_side}"
        );
        Ok(())
    }

    #[test]
    fn golden_blur_sigma_two_on_the_scene() -> Result<(), ToolError> {
        let params = Params::new().with("sigma", ParamValue::Number(2.0));
        let inputs = Values::new().with("image", Value::Image(testkit::scene()));
        let output = execute(tool().as_ref(), &inputs, &params)?;
        testkit::assert_golden!(output.values.image("image")?, "blur_sigma_two_on_the_scene");
        Ok(())
    }
}

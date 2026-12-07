//! Sobel: the strength of edges, as a 16-bit image.

use std::sync::Arc;

use imageproc::gradients::sobel_gradients;
use tool_api::{
    Descriptor, FnTool, Params, PortSpec, PortType, Tool, ToolError, ToolOutput, Value, Values,
};
use tool_api::{Image, Layout};
use vision_ops::to_gray8;

/// The tool id.
pub const ID: &str = "vision.sobel";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Sobel".to_owned(),
        category: "Image preparation".to_owned(),
        keywords: ["edge", "gradient", "derivative"]
            .map(str::to_owned)
            .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![PortSpec::required("image", PortType::Image)],
        params: Vec::new(),
        sheet: Vec::new(),
        changelog: "First version. The output is the gradient magnitude as 16-bit mono, \
                    clipped at 65535."
            .to_owned(),
    }
}

fn run(inputs: &Values, _: &Params) -> Result<ToolOutput, ToolError> {
    let gray = to_gray8(inputs.image("image")?)?;
    let gradients = sobel_gradients(&gray);
    let (width, height) = gradients.dimensions();
    let image = Image::from_u16(width, height, Layout::Mono, 16, gradients.into_raw())?;
    Ok(ToolOutput {
        values: Values::new().with("image", Value::Image(image)),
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

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn a_vertical_edge_gives_a_strong_response_only_at_the_edge() -> Result<(), ToolError> {
        let mut pixels = vec![0u8; 8 * 8];
        for y in 0..8 {
            for x in 4..8 {
                pixels[y * 8 + x] = 200;
            }
        }
        let image = Image::from_u8(8, 8, Layout::Mono, pixels)?;
        let inputs = Values::new().with("image", Value::Image(image));
        let output = execute(tool().as_ref(), &inputs, &Params::new())?;
        let result = output.values.image("image")?;
        assert_eq!(result.format().bit_depth(), 16);
        let at_edge = result.pixel_u16(4, 4).map(|p| p[0]).unwrap_or(0);
        let flat = result.pixel_u16(1, 4).map(|p| p[0]).unwrap_or(1);
        assert!(at_edge > 100, "{at_edge}");
        assert_eq!(flat, 0);
        Ok(())
    }

    #[test]
    fn golden_sobel_on_the_scene() -> Result<(), ToolError> {
        let inputs = Values::new().with("image", Value::Image(testkit::scene()));
        let output = execute(tool().as_ref(), &inputs, &Params::new())?;
        testkit::assert_golden!(output.values.image("image")?, "sobel_on_the_scene");
        Ok(())
    }
}

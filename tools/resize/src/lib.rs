//! Resize: scales an image to a new size.

use std::sync::Arc;

use image::imageops::{FilterType, resize};
use tool_api::{
    Descriptor, Environment, FnTool, Layout, ParamKind, ParamSpec, ParamValue, Params, PortSpec,
    PortType, Tool, ToolError, ToolOutput, Value, Values,
};
use vision_gpu::{Gpu, ResizeFilter};
use vision_ops::{from_gray8, from_rgb8, to_gray8, to_rgb8};

/// The tool id.
pub const ID: &str = "vision.resize";

fn descriptor() -> Descriptor {
    let size = |name: &str, label: &str| ParamSpec {
        name: name.to_owned(),
        label: label.to_owned(),
        kind: ParamKind::Integer { min: 1, max: 16384 },
        default: ParamValue::Integer(256),
    };
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Resize".to_owned(),
        category: "Image preparation".to_owned(),
        keywords: ["scale", "shrink", "enlarge", "downsample"]
            .map(str::to_owned)
            .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![PortSpec::required("image", PortType::Image)],
        params: vec![
            size("width", "Width (pixels)"),
            size("height", "Height (pixels)"),
            ParamSpec {
                name: "filter".to_owned(),
                label: "Filter".to_owned(),
                kind: ParamKind::Choice {
                    options: ["nearest", "bilinear", "bicubic", "lanczos"]
                        .map(str::to_owned)
                        .to_vec(),
                },
                default: ParamValue::Choice("bilinear".to_owned()),
            },
        ],
        sheet: Vec::new(),
        changelog: "First version. Works on 8-bit mono and RGB; other formats are converted first."
            .to_owned(),
    }
}

fn run(
    inputs: &Values,
    params: &Params,
    environment: &dyn Environment,
) -> Result<ToolOutput, ToolError> {
    // The GPU first; anything it cannot do (another pixel format, a lost device) runs on the CPU.
    if let Some(gpu) = Gpu::from_environment(environment) {
        if let Ok(output) = run_on_gpu(gpu, inputs, params) {
            return Ok(output);
        }
    }
    run_on_cpu(inputs, params)
}

fn run_on_gpu(gpu: &Gpu, inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let width = u32::try_from(params.integer("width")?)
        .map_err(|_| ToolError::Failed("bad width".to_owned()))?;
    let height = u32::try_from(params.integer("height")?)
        .map_err(|_| ToolError::Failed("bad height".to_owned()))?;
    let filter = match params.text("filter")? {
        "nearest" => ResizeFilter::Nearest,
        "bicubic" => ResizeFilter::Bicubic,
        "lanczos" => ResizeFilter::Lanczos,
        _ => ResizeFilter::Bilinear,
    };
    let result = gpu.resize(&gpu.input(inputs, "image")?, width, height, filter)?;
    Ok(ToolOutput {
        values: Values::new().with("image", Gpu::value(result)),
        overlay: Vec::new(),
    })
}

fn run_on_cpu(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let source = inputs.image("image")?;
    let width = u32::try_from(params.integer("width")?)
        .map_err(|_| ToolError::Failed("bad width".to_owned()))?;
    let height = u32::try_from(params.integer("height")?)
        .map_err(|_| ToolError::Failed("bad height".to_owned()))?;
    let filter = match params.text("filter")? {
        "nearest" => FilterType::Nearest,
        "bicubic" => FilterType::CatmullRom,
        "lanczos" => FilterType::Lanczos3,
        _ => FilterType::Triangle,
    };
    let result = match source.format().layout() {
        Layout::Rgb | Layout::Rgba => from_rgb8(resize(&to_rgb8(source)?, width, height, filter))?,
        Layout::Mono | Layout::Bayer(_) => {
            from_gray8(resize(&to_gray8(source)?, width, height, filter))?
        }
    };
    Ok(ToolOutput {
        values: Values::new().with("image", Value::Image(result)),
        overlay: Vec::new(),
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::with_accelerator(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::{Image, execute};

    use super::*;

    fn resized(image: Image, width: i64, height: i64, filter: &str) -> Result<Image, ToolError> {
        let params = Params::new()
            .with("width", ParamValue::Integer(width))
            .with("height", ParamValue::Integer(height))
            .with("filter", ParamValue::Choice(filter.to_owned()));
        let inputs = Values::new().with("image", Value::Image(image));
        Ok(execute(tool().as_ref(), &inputs, &params)?
            .values
            .image("image")?
            .clone())
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn nearest_neighbour_doubles_each_pixel() -> Result<(), ToolError> {
        let image = Image::from_u8(2, 1, Layout::Mono, vec![10, 200])?;
        let result = resized(image, 4, 2, "nearest")?;
        assert_eq!((result.width(), result.height()), (4, 2));
        assert_eq!(
            result.data_u8(),
            Some(&[10u8, 10, 200, 200, 10, 10, 200, 200][..])
        );
        Ok(())
    }

    #[test]
    fn color_images_stay_color() -> Result<(), ToolError> {
        let image = Image::from_u8(1, 1, Layout::Rgb, vec![1, 2, 3])?;
        let result = resized(image, 2, 2, "bilinear")?;
        assert_eq!(result.channels(), 3);
        assert_eq!(result.data_u8().map(<[u8]>::len), Some(12));
        Ok(())
    }

    #[test]
    fn golden_resize_the_scene_to_half() -> Result<(), ToolError> {
        let params = Params::new()
            .with("width", ParamValue::Integer(32))
            .with("height", ParamValue::Integer(24));
        let inputs = Values::new().with("image", Value::Image(testkit::scene()));
        let output = execute(tool().as_ref(), &inputs, &params)?;
        testkit::assert_golden!(output.values.image("image")?, "resize_the_scene_to_half");
        Ok(())
    }

    #[test]
    fn the_gpu_gives_the_cpu_result() -> Result<(), Box<dyn std::error::Error>> {
        let env = vision_gpu::GpuOnly::software()?;
        for filter in ["nearest", "bilinear", "bicubic", "lanczos"] {
            for (width, height) in [(37, 29), (64, 48), (150, 100), (20, 70)] {
                let params = Params::new()
                    .with("filter", ParamValue::Choice(filter.to_owned()))
                    .with("width", ParamValue::Integer(width))
                    .with("height", ParamValue::Integer(height));
                for inputs in vision_gpu::testing::pictures(env.gpu(), "image", &testkit::scene())?
                {
                    let cpu = tool_api::execute(tool().as_ref(), &inputs, &params)?;
                    let gpu = tool_api::execute_in(tool().as_ref(), &inputs, &params, &env)?;
                    let worst = vision_gpu::testing::largest_difference(
                        cpu.values.image("image")?,
                        gpu.values.image("image")?,
                    )?;
                    assert!(worst <= 1, "{filter} {width}x{height}: {worst}");
                }
            }
        }
        vision_gpu::testing::assert_gpu_was_clean(env.gpu())?;
        Ok(())
    }
}

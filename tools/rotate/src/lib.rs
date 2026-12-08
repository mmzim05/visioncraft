//! Rotate and flip: turns an image by a multiple of 90 degrees and mirrors it.

use std::sync::Arc;

use image::imageops::{flip_horizontal, flip_vertical, rotate90, rotate180, rotate270};
use tool_api::{
    Descriptor, Environment, FnTool, Layout, ParamKind, ParamSpec, ParamValue, Params, PortSpec,
    PortType, Tool, ToolError, ToolOutput, Value, Values,
};
use vision_gpu::Gpu;
use vision_ops::{from_gray8, from_rgb8, to_gray8, to_rgb8};

/// The tool id.
pub const ID: &str = "vision.rotate";

fn choice(name: &str, label: &str, options: &[&str]) -> ParamSpec {
    ParamSpec {
        name: name.to_owned(),
        label: label.to_owned(),
        kind: ParamKind::Choice {
            options: options.iter().map(|option| (*option).to_owned()).collect(),
        },
        default: ParamValue::Choice(options[0].to_owned()),
    }
}

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Rotate and flip".to_owned(),
        category: "Image preparation".to_owned(),
        keywords: ["turn", "mirror", "transpose", "orientation"]
            .map(str::to_owned)
            .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![PortSpec::required("image", PortType::Image)],
        params: vec![
            choice(
                "rotate",
                "Rotate clockwise (degrees)",
                &["0", "90", "180", "270"],
            ),
            choice("flip", "Flip", &["none", "horizontal", "vertical"]),
        ],
        sheet: Vec::new(),
        changelog: "First version. Exact turns by multiples of 90 degrees, then an optional flip. \
                    8-bit mono and RGB; other formats are converted first."
            .to_owned(),
    }
}

macro_rules! orient {
    ($image:expr, $degrees:expr, $flip:expr) => {{
        let turned = match $degrees {
            "90" => rotate90(&$image),
            "180" => rotate180(&$image),
            "270" => rotate270(&$image),
            _ => $image,
        };
        match $flip {
            "horizontal" => flip_horizontal(&turned),
            "vertical" => flip_vertical(&turned),
            _ => turned,
        }
    }};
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
    let degrees = match params.text("rotate")? {
        "90" => 90,
        "180" => 180,
        "270" => 270,
        _ => 0,
    };
    let flip = match params.text("flip")? {
        "horizontal" => 1,
        "vertical" => 2,
        _ => 0,
    };
    let result = gpu.orient(&gpu.input(inputs, "image")?, degrees, flip)?;
    Ok(ToolOutput {
        values: Values::new().with("image", Gpu::value(result)),
        overlay: Vec::new(),
    })
}

fn run_on_cpu(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let source = inputs.image("image")?;
    let (degrees, flip) = (params.text("rotate")?, params.text("flip")?);
    let result = match source.format().layout() {
        Layout::Rgb | Layout::Rgba => from_rgb8(orient!(to_rgb8(source)?, degrees, flip))?,
        Layout::Mono | Layout::Bayer(_) => from_gray8(orient!(to_gray8(source)?, degrees, flip))?,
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

    /// 3 wide, 2 high:  1 2 3 / 4 5 6.
    fn grid() -> Result<Image, ToolError> {
        Image::from_u8(3, 2, Layout::Mono, vec![1, 2, 3, 4, 5, 6])
    }

    fn orient(rotate: &str, flip: &str) -> Result<Image, ToolError> {
        let params = Params::new()
            .with("rotate", ParamValue::Choice(rotate.to_owned()))
            .with("flip", ParamValue::Choice(flip.to_owned()));
        let inputs = Values::new().with("image", Value::Image(grid()?));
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
    fn rotating_clockwise_by_90_swaps_the_sides() -> Result<(), ToolError> {
        let result = orient("90", "none")?;
        assert_eq!((result.width(), result.height()), (2, 3));
        assert_eq!(result.data_u8(), Some(&[4u8, 1, 5, 2, 6, 3][..]));
        assert_eq!(
            orient("180", "none")?.data_u8(),
            Some(&[6u8, 5, 4, 3, 2, 1][..])
        );
        assert_eq!(
            orient("270", "none")?.data_u8(),
            Some(&[3u8, 6, 2, 5, 1, 4][..])
        );
        Ok(())
    }

    #[test]
    fn flips_mirror_the_image() -> Result<(), ToolError> {
        assert_eq!(
            orient("0", "horizontal")?.data_u8(),
            Some(&[3u8, 2, 1, 6, 5, 4][..])
        );
        assert_eq!(
            orient("0", "vertical")?.data_u8(),
            Some(&[4u8, 5, 6, 1, 2, 3][..])
        );
        Ok(())
    }

    #[test]
    fn golden_rotate_and_flip_the_scene() -> Result<(), ToolError> {
        let params = Params::new()
            .with("rotate", ParamValue::Choice("90".to_owned()))
            .with("flip", ParamValue::Choice("horizontal".to_owned()));
        let inputs = Values::new().with("image", Value::Image(testkit::scene()));
        let output = execute(tool().as_ref(), &inputs, &params)?;
        testkit::assert_golden!(output.values.image("image")?, "rotate_and_flip_the_scene");
        Ok(())
    }

    #[test]
    fn the_gpu_gives_the_cpu_result() -> Result<(), Box<dyn std::error::Error>> {
        let env = vision_gpu::GpuOnly::software()?;
        let params_list: Vec<Params> = vec![
            Params::new(),
            Params::new().with("rotate", ParamValue::Choice("90".to_owned())),
            Params::new().with("rotate", ParamValue::Choice("180".to_owned())),
            Params::new()
                .with("rotate", ParamValue::Choice("270".to_owned()))
                .with("flip", ParamValue::Choice("horizontal".to_owned())),
            Params::new()
                .with("rotate", ParamValue::Choice("90".to_owned()))
                .with("flip", ParamValue::Choice("vertical".to_owned())),
            Params::new().with("flip", ParamValue::Choice("horizontal".to_owned())),
        ];
        for params in params_list {
            for inputs in vision_gpu::testing::pictures(env.gpu(), "image", &testkit::scene())? {
                let cpu = tool_api::execute(tool().as_ref(), &inputs, &params)?;
                let gpu = tool_api::execute_in(tool().as_ref(), &inputs, &params, &env)?;
                let worst = vision_gpu::testing::largest_difference(
                    cpu.values.image("image")?,
                    gpu.values.image("image")?,
                )?;
                assert!(worst == 0, "{params:?}: {worst}");
            }
        }
        vision_gpu::testing::assert_gpu_was_clean(env.gpu())?;
        Ok(())
    }
}

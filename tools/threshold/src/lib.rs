//! Threshold: turns an image into black and white at a gray level.

use std::sync::Arc;

use imageproc::contrast::{ThresholdType, otsu_level, threshold};
use tool_api::{
    Descriptor, Environment, FnTool, IntKind, ParamKind, ParamSpec, ParamValue, Params, PortSpec,
    PortType, SheetCell, Tool, ToolError, ToolOutput, Value, Values,
};
use vision_gpu::Gpu;
use vision_ops::{from_gray8, otsu_from_histogram, to_gray8};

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

fn run(
    inputs: &Values,
    params: &Params,
    environment: &dyn Environment,
) -> Result<ToolOutput, ToolError> {
    // The GPU first; anything it cannot do (another sample type, a lost device) runs on the CPU.
    if let Some(gpu) = Gpu::from_environment(environment) {
        if let Ok(output) = run_on_gpu(gpu, inputs, params) {
            return Ok(output);
        }
    }
    run_on_cpu(inputs, params)
}

fn run_on_gpu(gpu: &Gpu, inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let gray = gpu.to_gray(&gpu.input(inputs, "image")?)?;
    let level = if params.text("mode")? == "otsu" {
        otsu_from_histogram(&gpu.histogram(&gray)?)
    } else {
        u8::try_from(params.integer("level")?)
            .map_err(|_| ToolError::Failed("level out of range".to_owned()))?
    };
    let binary = gpu.threshold(&gray, level, params.flag("invert")?)?;
    Ok(ToolOutput {
        values: Values::new()
            .with("image", Gpu::value(binary))
            .with("level", Value::integer(IntKind::USInt, i128::from(level))?),
        overlay: Vec::new(),
    })
}

fn run_on_cpu(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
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
    Arc::new(FnTool::with_accelerator(descriptor(), run))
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

    /// Largest difference between two images, sample by sample.
    fn largest_difference(a: &Image, b: &Image) -> Result<u32, ToolError> {
        let (x, y) = (to_u32(a)?, to_u32(b)?);
        assert_eq!((a.width(), a.height()), (b.width(), b.height()));
        Ok(x.iter()
            .zip(&y)
            .map(|(p, q)| p.abs_diff(*q))
            .max()
            .unwrap_or(0))
    }

    fn to_u32(image: &Image) -> Result<Vec<u32>, ToolError> {
        Ok(match image.samples() {
            tool_api::Samples::U8(data) => data.iter().map(|v| u32::from(*v)).collect(),
            tool_api::Samples::U16(data) => data.iter().map(|v| u32::from(*v)).collect(),
            tool_api::Samples::F32(_) => return Err(ToolError::Failed("float".to_owned())),
        })
    }

    /// The same picture three ways: mono, RGB, and already on the GPU.
    fn pictures(gpu: &vision_gpu::Gpu) -> Result<Vec<Values>, Box<dyn std::error::Error>> {
        let mono = testkit::scene();
        let rgb: Vec<u8> = mono
            .data_u8()
            .ok_or("scene is 8-bit")?
            .iter()
            .flat_map(|v| [*v, v.saturating_add(20), v.saturating_sub(15)])
            .collect();
        let color = Image::from_u8(mono.width(), mono.height(), Layout::Rgb, rgb)?;
        Ok(vec![
            Values::new().with("image", Value::Image(mono.clone())),
            Values::new().with("image", Value::Image(color)),
            Values::new().with("image", vision_gpu::Gpu::value(gpu.upload(&mono)?)),
        ])
    }

    #[test]
    fn the_gpu_gives_the_cpu_result() -> Result<(), Box<dyn std::error::Error>> {
        let env = vision_gpu::GpuOnly::software()?;
        for params in [
            Params::new().with("level", ParamValue::Integer(110)),
            Params::new()
                .with("level", ParamValue::Integer(90))
                .with("invert", ParamValue::Bool(true)),
            Params::new().with("mode", ParamValue::Choice("otsu".to_owned())),
        ] {
            for inputs in pictures(env.gpu())? {
                let cpu = tool_api::execute(tool().as_ref(), &inputs, &params)?;
                let gpu = tool_api::execute_in(tool().as_ref(), &inputs, &params, &env)?;
                assert_eq!(
                    cpu.values.integer("level")?,
                    gpu.values.integer("level")?,
                    "{params:?}"
                );
                assert_eq!(
                    largest_difference(cpu.values.image("image")?, gpu.values.image("image")?)?,
                    0,
                    "{params:?}"
                );
            }
        }
        vision_gpu::testing::assert_gpu_was_clean(env.gpu())?;
        Ok(())
    }
}

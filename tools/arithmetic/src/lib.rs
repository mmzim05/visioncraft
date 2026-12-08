//! Image arithmetic: combines two images pixel by pixel.

use std::sync::Arc;

use tool_api::{
    Descriptor, Environment, FnTool, ParamKind, ParamSpec, ParamValue, Params, PortSpec, PortType,
    Tool, ToolError, ToolOutput, Value, Values,
};
use vision_gpu::Gpu;
use vision_ops::{from_gray8, to_gray8};

/// The tool id.
pub const ID: &str = "vision.arithmetic";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Image arithmetic".to_owned(),
        category: "Image preparation".to_owned(),
        keywords: [
            "add",
            "subtract",
            "difference",
            "absdiff",
            "min",
            "max",
            "background",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![
            PortSpec::required("a", PortType::Image),
            PortSpec::required("b", PortType::Image),
        ],
        outputs: vec![PortSpec::required("image", PortType::Image)],
        params: vec![ParamSpec {
            name: "operation".to_owned(),
            label: "Operation".to_owned(),
            kind: ParamKind::Choice {
                options: ["add", "subtract", "difference", "min", "max"]
                    .map(str::to_owned)
                    .to_vec(),
            },
            default: ParamValue::Choice("add".to_owned()),
        }],
        sheet: Vec::new(),
        changelog: "First version. 8-bit mono, results cut to 0..255. Both images must have the \
                    same size. Subtract is a minus b; difference is the absolute difference."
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
    let a = gpu.to_gray(&gpu.input(inputs, "a")?)?;
    let b = gpu.to_gray(&gpu.input(inputs, "b")?)?;
    let result = gpu.arithmetic(&a, &b, params.text("operation")?)?;
    Ok(ToolOutput {
        values: Values::new().with("image", Gpu::value(result)),
        overlay: Vec::new(),
    })
}

fn run_on_cpu(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let a = to_gray8(inputs.image("a")?)?;
    let b = to_gray8(inputs.image("b")?)?;
    if a.dimensions() != b.dimensions() {
        return Err(ToolError::Failed(format!(
            "the images differ in size: {:?} and {:?}",
            a.dimensions(),
            b.dimensions()
        )));
    }
    let combine: fn(u8, u8) -> u8 = match params.text("operation")? {
        "subtract" => u8::saturating_sub,
        "difference" => u8::abs_diff,
        "min" => u8::min,
        "max" => u8::max,
        _ => u8::saturating_add,
    };
    let data = a
        .as_raw()
        .iter()
        .zip(b.as_raw())
        .map(|(x, y)| combine(*x, *y))
        .collect();
    let (width, height) = a.dimensions();
    let gray = image::GrayImage::from_raw(width, height, data)
        .ok_or_else(|| ToolError::Failed("the result has the wrong size".to_owned()))?;
    let result = from_gray8(gray)?;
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
    use tool_api::{Image, Layout, execute};

    use super::*;

    fn combine(operation: &str, a: &[u8], b: &[u8]) -> Result<Vec<u8>, ToolError> {
        let width = u32::try_from(a.len()).map_err(|_| ToolError::Failed("too wide".to_owned()))?;
        let image = |data: &[u8]| Image::from_u8(width, 1, Layout::Mono, data.to_vec());
        let inputs = Values::new()
            .with("a", Value::Image(image(a)?))
            .with("b", Value::Image(image(b)?));
        let params = Params::new().with("operation", ParamValue::Choice(operation.to_owned()));
        let output = execute(tool().as_ref(), &inputs, &params)?;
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
    fn operations_saturate_at_the_ends() -> Result<(), ToolError> {
        assert_eq!(combine("add", &[200, 10], &[100, 20])?, vec![255, 30]);
        assert_eq!(combine("subtract", &[10, 50], &[20, 20])?, vec![0, 30]);
        assert_eq!(combine("difference", &[10, 50], &[20, 20])?, vec![10, 30]);
        assert_eq!(combine("min", &[10, 50], &[20, 20])?, vec![10, 20]);
        assert_eq!(combine("max", &[10, 50], &[20, 20])?, vec![20, 50]);
        Ok(())
    }

    #[test]
    fn different_sizes_fail() -> Result<(), ToolError> {
        let small = Image::from_u8(1, 1, Layout::Mono, vec![0])?;
        let big = Image::from_u8(2, 1, Layout::Mono, vec![0, 0])?;
        let inputs = Values::new()
            .with("a", Value::Image(small))
            .with("b", Value::Image(big));
        assert!(execute(tool().as_ref(), &inputs, &Params::new()).is_err());
        Ok(())
    }

    #[test]
    fn golden_arithmetic_difference_of_scene_and_shapes() -> Result<(), ToolError> {
        let params = Params::new().with("operation", ParamValue::Choice("difference".to_owned()));
        let inputs = Values::new()
            .with("a", Value::Image(testkit::scene()))
            .with("b", Value::Image(testkit::binary_scene()));
        let output = execute(tool().as_ref(), &inputs, &params)?;
        testkit::assert_golden!(
            output.values.image("image")?,
            "arithmetic_difference_of_scene_and_shapes"
        );
        Ok(())
    }

    #[test]
    fn the_gpu_gives_the_cpu_result() -> Result<(), Box<dyn std::error::Error>> {
        let env = vision_gpu::GpuOnly::software()?;
        let first = testkit::scene();
        let second = testkit::binary_scene();
        for operation in ["add", "subtract", "difference", "min", "max"] {
            let params = Params::new().with("operation", ParamValue::Choice(operation.to_owned()));
            for (a, b) in [
                (Value::Image(first.clone()), Value::Image(second.clone())),
                (Value::Image(second.clone()), Value::Image(first.clone())),
                (
                    vision_gpu::Gpu::value(env.gpu().upload(&first)?),
                    Value::Image(second.clone()),
                ),
            ] {
                let inputs = Values::new().with("a", a).with("b", b);
                let cpu = tool_api::execute(tool().as_ref(), &inputs, &params)?;
                let gpu = tool_api::execute_in(tool().as_ref(), &inputs, &params, &env)?;
                let worst = vision_gpu::testing::largest_difference(
                    cpu.values.image("image")?,
                    gpu.values.image("image")?,
                )?;
                assert_eq!(worst, 0, "{operation}");
            }
        }
        vision_gpu::testing::assert_gpu_was_clean(env.gpu())?;
        Ok(())
    }
}

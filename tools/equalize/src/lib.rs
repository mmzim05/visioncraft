//! Equalize: spreads the gray levels so the image uses the whole range.

use std::sync::Arc;

use imageproc::contrast::equalize_histogram;
use tool_api::{
    Descriptor, Environment, FnTool, Params, PortSpec, PortType, Tool, ToolError, ToolOutput,
    Value, Values,
};
use vision_gpu::Gpu;
use vision_ops::{equalize_lut, from_gray8, to_gray8};

/// The tool id.
pub const ID: &str = "vision.equalize";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Equalize".to_owned(),
        category: "Image preparation".to_owned(),
        keywords: ["histogram", "contrast", "normalize"]
            .map(str::to_owned)
            .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![PortSpec::required("image", PortType::Image)],
        params: Vec::new(),
        sheet: Vec::new(),
        changelog: "First version. Histogram equalization of an 8-bit mono image.".to_owned(),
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

fn run_on_gpu(gpu: &Gpu, inputs: &Values, _: &Params) -> Result<ToolOutput, ToolError> {
    let gray = gpu.to_gray(&gpu.input(inputs, "image")?)?;
    let table = equalize_lut(&gpu.histogram(&gray)?);
    Ok(ToolOutput {
        values: Values::new().with("image", Gpu::value(gpu.apply_table(&gray, &table)?)),
        overlay: Vec::new(),
    })
}

fn run_on_cpu(inputs: &Values, _: &Params) -> Result<ToolOutput, ToolError> {
    let gray = to_gray8(inputs.image("image")?)?;
    Ok(ToolOutput {
        values: Values::new().with(
            "image",
            Value::Image(from_gray8(equalize_histogram(&gray))?),
        ),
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

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn a_low_contrast_image_is_stretched() -> Result<(), ToolError> {
        let pixels: Vec<u8> = (0..64).map(|i| 100 + (i % 8) as u8).collect();
        let image = Image::from_u8(8, 8, Layout::Mono, pixels)?;
        let inputs = Values::new().with("image", Value::Image(image));
        let output = execute(tool().as_ref(), &inputs, &Params::new())?;
        let data = output
            .values
            .image("image")?
            .data_u8()
            .map(<[u8]>::to_vec)
            .unwrap_or_default();
        let (min, max) = (
            data.iter().min().copied().unwrap_or(0),
            data.iter().max().copied().unwrap_or(0),
        );
        assert!(max - min > 150, "{min}..{max}");
        Ok(())
    }

    #[test]
    fn golden_equalize_on_the_scene() -> Result<(), ToolError> {
        let inputs = Values::new().with("image", Value::Image(testkit::scene()));
        let output = execute(tool().as_ref(), &inputs, &Params::new())?;
        testkit::assert_golden!(output.values.image("image")?, "equalize_on_the_scene");
        Ok(())
    }

    #[test]
    fn the_gpu_gives_the_cpu_result() -> Result<(), Box<dyn std::error::Error>> {
        let env = vision_gpu::GpuOnly::software()?;
        let params_list: Vec<Params> = vec![Params::new()];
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

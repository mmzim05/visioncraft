//! Sobel: the strength of edges, as a 16-bit image.

use std::sync::Arc;

use imageproc::gradients::sobel_gradients;
use tool_api::{
    Descriptor, Environment, FnTool, Params, PortSpec, PortType, Tool, ToolError, ToolOutput,
    Value, Values,
};
use tool_api::{Image, Layout};
use vision_gpu::Gpu;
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

fn run(
    inputs: &Values,
    params: &Params,
    environment: &dyn Environment,
) -> Result<ToolOutput, ToolError> {
    // The GPU first; anything it cannot do (another sample type, a lost device) runs on the CPU.
    if let Some(gpu) = Gpu::from_environment(environment) {
        if let Ok(output) = run_on_gpu(gpu, inputs) {
            return Ok(output);
        }
    }
    run_on_cpu(inputs, params)
}

fn run_on_gpu(gpu: &Gpu, inputs: &Values) -> Result<ToolOutput, ToolError> {
    let gray = gpu.to_gray(&gpu.input(inputs, "image")?)?;
    Ok(ToolOutput {
        values: Values::new().with("image", Gpu::value(gpu.sobel_magnitude(&gray)?)),
        overlay: Vec::new(),
    })
}

fn run_on_cpu(inputs: &Values, _: &Params) -> Result<ToolOutput, ToolError> {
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
    Arc::new(FnTool::with_accelerator(descriptor(), run))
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
        for inputs in pictures(env.gpu())? {
            let cpu = tool_api::execute(tool().as_ref(), &inputs, &Params::new())?;
            let gpu = tool_api::execute_in(tool().as_ref(), &inputs, &Params::new(), &env)?;
            let worst = largest_difference(cpu.values.image("image")?, gpu.values.image("image")?)?;
            assert!(worst <= 1, "{worst}");
        }
        vision_gpu::testing::assert_gpu_was_clean(env.gpu())?;
        Ok(())
    }
}

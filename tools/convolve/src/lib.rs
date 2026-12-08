//! Convolve: filters an image with a kernel of your own.

use std::sync::Arc;

use image::GrayImage;
use tool_api::{
    Descriptor, Environment, FnTool, ParamKind, ParamSpec, ParamValue, Params, PortSpec, PortType,
    Tool, ToolError, ToolOutput, Value, Values,
};
use vision_gpu::Gpu;
use vision_ops::{from_gray8, to_gray8};

/// The tool id.
pub const ID: &str = "vision.convolve";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Convolve".to_owned(),
        category: "Image preparation".to_owned(),
        keywords: [
            "kernel",
            "filter",
            "matrix",
            "emboss",
            "laplacian",
            "custom filter",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![PortSpec::required("image", PortType::Image)],
        params: vec![
            ParamSpec {
                name: "kernel".to_owned(),
                label: "Kernel (rows separated by ;)".to_owned(),
                kind: ParamKind::Text,
                default: ParamValue::Text("1 1 1; 1 1 1; 1 1 1".to_owned()),
            },
            ParamSpec {
                name: "divisor".to_owned(),
                label: "Divisor (0 = sum of the kernel)".to_owned(),
                kind: ParamKind::Number {
                    min: -1.0e6,
                    max: 1.0e6,
                },
                default: ParamValue::Number(0.0),
            },
            ParamSpec {
                name: "offset".to_owned(),
                label: "Offset".to_owned(),
                kind: ParamKind::Number {
                    min: -255.0,
                    max: 255.0,
                },
                default: ParamValue::Number(0.0),
            },
            ParamSpec {
                name: "absolute".to_owned(),
                label: "Take the absolute value".to_owned(),
                kind: ParamKind::Bool,
                default: ParamValue::Bool(false),
            },
        ],
        sheet: Vec::new(),
        changelog:
            "First version. Odd-sized kernels up to 15 x 15, edge pixels repeat at the border. \
                    The result is the weighted sum divided by the divisor, plus the offset, cut to \
                    0..255. A kernel that sums to zero needs the divisor set to 1."
                .to_owned(),
    }
}

/// Reads `1 2 1; 2 4 2; 1 2 1` (commas or spaces between numbers) into rows.
fn parse_kernel(text: &str) -> Result<Vec<Vec<f32>>, ToolError> {
    let fail = |message: &str| ToolError::Failed(format!("kernel: {message}"));
    let rows: Vec<Vec<f32>> = text
        .split([';', '\n'])
        .map(|row| {
            row.split([' ', ',', '\t'])
                .filter(|cell| !cell.is_empty())
                .map(|cell| {
                    cell.parse::<f32>()
                        .map_err(|_| fail(&format!("'{cell}' is not a number")))
                })
                .collect::<Result<Vec<f32>, ToolError>>()
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|row| !row.is_empty())
        .collect();
    let height = rows.len();
    let width = rows.first().map_or(0, Vec::len);
    if height == 0 || width == 0 || height.is_multiple_of(2) || width.is_multiple_of(2) {
        return Err(fail("the size must be odd in both directions"));
    }
    if height > 15 || width > 15 || rows.iter().any(|row| row.len() != width) {
        return Err(fail("rows must have the same length, at most 15 numbers"));
    }
    Ok(rows)
}

fn convolve(
    gray: &GrayImage,
    kernel: &[Vec<f32>],
    divisor: f32,
    offset: f32,
    absolute: bool,
) -> GrayImage {
    let (width, height) = gray.dimensions();
    let (half_h, half_w) = ((kernel.len() / 2) as i64, (kernel[0].len() / 2) as i64);
    GrayImage::from_fn(width, height, |x, y| {
        let mut total = 0.0_f32;
        for (ky, row) in kernel.iter().enumerate() {
            for (kx, weight) in row.iter().enumerate() {
                let sx = (i64::from(x) + kx as i64 - half_w).clamp(0, i64::from(width) - 1) as u32;
                let sy = (i64::from(y) + ky as i64 - half_h).clamp(0, i64::from(height) - 1) as u32;
                total += weight * f32::from(gray.get_pixel(sx, sy).0[0]);
            }
        }
        let mut value = total / divisor + offset;
        if absolute {
            value = value.abs();
        }
        image::Luma([value.round().clamp(0.0, 255.0) as u8])
    })
}

/// The divisor the user asked for, or the sum of the kernel when it is zero.
fn divisor_of(kernel: &[Vec<f32>], params: &Params) -> Result<f32, ToolError> {
    let sum: f32 = kernel.iter().flatten().sum();
    Ok(match params.number("divisor")? as f32 {
        0.0 if sum.abs() > f32::EPSILON => sum,
        0.0 => 1.0,
        other => other,
    })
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
    let gray = gpu.to_gray(&gpu.input(inputs, "image")?)?;
    let kernel = parse_kernel(params.text("kernel")?)?;
    let result = gpu.convolve(
        &gray,
        &kernel,
        divisor_of(&kernel, params)?,
        params.number("offset")? as f32,
        params.flag("absolute")?,
    )?;
    Ok(ToolOutput {
        values: Values::new().with("image", Gpu::value(result)),
        overlay: Vec::new(),
    })
}

fn run_on_cpu(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let gray = to_gray8(inputs.image("image")?)?;
    let kernel = parse_kernel(params.text("kernel")?)?;
    let divisor = divisor_of(&kernel, params)?;
    let result = convolve(
        &gray,
        &kernel,
        divisor,
        params.number("offset")? as f32,
        params.flag("absolute")?,
    );
    Ok(ToolOutput {
        values: Values::new().with("image", Value::Image(from_gray8(result)?)),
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

    fn apply(
        pixels: Vec<u8>,
        width: u32,
        kernel: &str,
        extra: Params,
    ) -> Result<Vec<u8>, ToolError> {
        let height = u32::try_from(pixels.len()).unwrap_or(0) / width;
        let image = Image::from_u8(width, height, Layout::Mono, pixels)?;
        let params = extra.with("kernel", ParamValue::Text(kernel.to_owned()));
        let output = execute(
            tool().as_ref(),
            &Values::new().with("image", Value::Image(image)),
            &params,
        )?;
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
    fn the_identity_kernel_changes_nothing() -> Result<(), ToolError> {
        let pixels = vec![1, 2, 3, 4, 5, 6, 7, 8, 9];
        assert_eq!(
            apply(pixels.clone(), 3, "0 0 0; 0 1 0; 0 0 0", Params::new())?,
            pixels
        );
        Ok(())
    }

    #[test]
    fn a_box_kernel_averages_and_the_default_divisor_is_its_sum() -> Result<(), ToolError> {
        let pixels = vec![0, 0, 0, 0, 90, 0, 0, 0, 0];
        let result = apply(pixels, 3, "1 1 1; 1 1 1; 1 1 1", Params::new())?;
        assert_eq!(result, vec![10; 9]);
        Ok(())
    }

    #[test]
    fn a_derivative_kernel_needs_an_explicit_divisor_and_can_use_the_absolute_value()
    -> Result<(), ToolError> {
        let pixels = vec![10, 10, 50, 50, 10, 10, 50, 50];
        let params = Params::new()
            .with("divisor", ParamValue::Number(1.0))
            .with("absolute", ParamValue::Bool(true));
        let result = apply(pixels, 4, "-1 0 1", params)?;
        assert_eq!(result, vec![0, 40, 40, 0, 0, 40, 40, 0]);
        Ok(())
    }

    #[test]
    fn bad_kernels_fail() {
        for kernel in [
            "1 1; 1 1",
            "1 2 3; 4 5",
            "a b c",
            "",
            "1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1",
        ] {
            assert!(
                apply(vec![0; 9], 3, kernel, Params::new()).is_err(),
                "{kernel}"
            );
        }
    }

    #[test]
    fn golden_convolve_laplacian_on_the_scene() -> Result<(), ToolError> {
        let params = Params::new()
            .with(
                "kernel",
                ParamValue::Text("0 -1 0; -1 4 -1; 0 -1 0".to_owned()),
            )
            .with("divisor", ParamValue::Number(1.0))
            .with("offset", ParamValue::Number(128.0));
        let inputs = Values::new().with("image", Value::Image(testkit::scene()));
        let output = execute(tool().as_ref(), &inputs, &params)?;
        testkit::assert_golden!(
            output.values.image("image")?,
            "convolve_laplacian_on_the_scene"
        );
        Ok(())
    }

    #[test]
    fn the_gpu_gives_the_cpu_result() -> Result<(), Box<dyn std::error::Error>> {
        let env = vision_gpu::GpuOnly::software()?;
        let params_list: Vec<Params> = vec![
            Params::new(),
            Params::new()
                .with(
                    "kernel",
                    ParamValue::Text("0 -1 0 ; -1 5 -1 ; 0 -1 0".to_owned()),
                )
                .with("divisor", ParamValue::Number(1.0)),
            Params::new()
                .with(
                    "kernel",
                    ParamValue::Text("-1 -1 -1 ; -1 8 -1 ; -1 -1 -1".to_owned()),
                )
                .with("divisor", ParamValue::Number(1.0))
                .with("absolute", ParamValue::Bool(true)),
            Params::new()
                .with(
                    "kernel",
                    ParamValue::Text(
                        "1 2 3 2 1 ; 2 4 6 4 2 ; 3 6 9 6 3 ; 2 4 6 4 2 ; 1 2 3 2 1".to_owned(),
                    ),
                )
                .with("offset", ParamValue::Number(10.0)),
        ];
        for params in params_list {
            for inputs in vision_gpu::testing::pictures(env.gpu(), "image", &testkit::scene())? {
                let cpu = tool_api::execute(tool().as_ref(), &inputs, &params)?;
                let gpu = tool_api::execute_in(tool().as_ref(), &inputs, &params, &env)?;
                let worst = vision_gpu::testing::largest_difference(
                    cpu.values.image("image")?,
                    gpu.values.image("image")?,
                )?;
                assert!(worst <= 1, "{params:?}: {worst}");
            }
        }
        vision_gpu::testing::assert_gpu_was_clean(env.gpu())?;
        Ok(())
    }
}

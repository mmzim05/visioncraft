//! Pixel map: changes every pixel's gray value with a curve.

use std::sync::Arc;

use tool_api::{
    Descriptor, Environment, FnTool, ParamKind, ParamSpec, ParamValue, Params, PortSpec, PortType,
    Tool, ToolError, ToolOutput, Value, Values,
};
use vision_gpu::Gpu;
use vision_ops::{from_gray8, to_gray8};

/// The tool id.
pub const ID: &str = "vision.pixel-map";

fn number(name: &str, label: &str, min: f64, max: f64, default: f64) -> ParamSpec {
    ParamSpec {
        name: name.to_owned(),
        label: label.to_owned(),
        kind: ParamKind::Number { min, max },
        default: ParamValue::Number(default),
    }
}

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Pixel map".to_owned(),
        category: "Image preparation".to_owned(),
        keywords: [
            "brightness",
            "contrast",
            "gamma",
            "invert",
            "levels",
            "stretch",
            "lookup table",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![PortSpec::required("image", PortType::Image)],
        params: vec![
            ParamSpec {
                name: "mode".to_owned(),
                label: "Mode".to_owned(),
                kind: ParamKind::Choice {
                    options: ["linear", "gamma", "levels", "invert"]
                        .map(str::to_owned)
                        .to_vec(),
                },
                default: ParamValue::Choice("linear".to_owned()),
            },
            number("gain", "Gain (linear)", 0.0, 100.0, 1.0),
            number("offset", "Offset (linear)", -255.0, 255.0, 0.0),
            number("gamma", "Gamma (gamma)", 0.05, 20.0, 1.0),
            number("black", "Black point (levels)", 0.0, 254.0, 0.0),
            number("white", "White point (levels)", 1.0, 255.0, 255.0),
        ],
        sheet: Vec::new(),
        changelog:
            "First version. 8-bit mono. linear: value * gain + offset. gamma: 255 * (value / \
                    255) ^ (1 / gamma), so gamma above 1 brightens. levels: black becomes 0 and \
                    white becomes 255, with a straight line between. invert: 255 minus value."
                .to_owned(),
    }
}

fn curve(params: &Params) -> Result<[u8; 256], ToolError> {
    let mode = params.text("mode")?.to_owned();
    let (gain, offset) = (params.number("gain")?, params.number("offset")?);
    let gamma = params.number("gamma")?;
    let (black, white) = (params.number("black")?, params.number("white")?);
    if mode == "levels" && white <= black {
        return Err(ToolError::Failed(
            "the white point must be above the black point".to_owned(),
        ));
    }
    let mut table = [0u8; 256];
    for (index, slot) in table.iter_mut().enumerate() {
        let value = index as f64;
        let mapped = match mode.as_str() {
            "gamma" => 255.0 * (value / 255.0).powf(1.0 / gamma),
            "levels" => (value - black) / (white - black) * 255.0,
            "invert" => 255.0 - value,
            _ => value * gain + offset,
        };
        *slot = mapped.round().clamp(0.0, 255.0) as u8;
    }
    Ok(table)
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
    let table = curve(params)?;
    Ok(ToolOutput {
        values: Values::new().with("image", Gpu::value(gpu.apply_table(&gray, &table)?)),
        overlay: Vec::new(),
    })
}

fn run_on_cpu(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let mut gray = to_gray8(inputs.image("image")?)?;
    let table = curve(params)?;
    for pixel in gray.pixels_mut() {
        pixel.0[0] = table[usize::from(pixel.0[0])];
    }
    Ok(ToolOutput {
        values: Values::new().with("image", Value::Image(from_gray8(gray)?)),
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

    fn map(pixels: Vec<u8>, params: Params) -> Result<Vec<u8>, ToolError> {
        let width = u32::try_from(pixels.len()).unwrap_or(1);
        let image = Image::from_u8(width, 1, Layout::Mono, pixels)?;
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

    fn mode(name: &str) -> Params {
        Params::new().with("mode", ParamValue::Choice(name.to_owned()))
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn linear_and_invert() -> Result<(), ToolError> {
        let linear = mode("linear")
            .with("gain", ParamValue::Number(2.0))
            .with("offset", ParamValue::Number(-10.0));
        assert_eq!(map(vec![0, 50, 200], linear)?, vec![0, 90, 255]);
        assert_eq!(map(vec![0, 100, 255], mode("invert"))?, vec![255, 155, 0]);
        Ok(())
    }

    #[test]
    fn gamma_brightens_the_middle_and_keeps_the_ends() -> Result<(), ToolError> {
        let params = mode("gamma").with("gamma", ParamValue::Number(2.0));
        let result = map(vec![0, 64, 255], params)?;
        assert_eq!((result[0], result[2]), (0, 255));
        assert!(result[1] > 100, "{result:?}");
        Ok(())
    }

    #[test]
    fn levels_stretch_the_range_and_reject_a_bad_range() -> Result<(), ToolError> {
        let params = mode("levels")
            .with("black", ParamValue::Number(50.0))
            .with("white", ParamValue::Number(150.0));
        assert_eq!(
            map(vec![0, 50, 100, 150, 255], params)?,
            vec![0, 0, 128, 255, 255]
        );
        let bad = mode("levels")
            .with("black", ParamValue::Number(150.0))
            .with("white", ParamValue::Number(100.0));
        assert!(map(vec![1], bad).is_err());
        Ok(())
    }

    #[test]
    fn golden_pixel_map_gamma_on_the_scene() -> Result<(), ToolError> {
        let params = Params::new()
            .with("mode", ParamValue::Choice("gamma".to_owned()))
            .with("gamma", ParamValue::Number(2.0));
        let inputs = Values::new().with("image", Value::Image(testkit::scene()));
        let output = execute(tool().as_ref(), &inputs, &params)?;
        testkit::assert_golden!(
            output.values.image("image")?,
            "pixel_map_gamma_on_the_scene"
        );
        Ok(())
    }

    #[test]
    fn the_gpu_gives_the_cpu_result() -> Result<(), Box<dyn std::error::Error>> {
        let env = vision_gpu::GpuOnly::software()?;
        let params_list: Vec<Params> = vec![
            Params::new()
                .with("mode", ParamValue::Choice("gamma".to_owned()))
                .with("gamma", ParamValue::Number(2.2)),
            Params::new().with("mode", ParamValue::Choice("invert".to_owned())),
            Params::new()
                .with("gain", ParamValue::Number(1.4))
                .with("offset", ParamValue::Number(-20.0)),
            Params::new()
                .with("mode", ParamValue::Choice("levels".to_owned()))
                .with("black", ParamValue::Number(40.0))
                .with("white", ParamValue::Number(200.0)),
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

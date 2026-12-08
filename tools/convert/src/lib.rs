//! Convert: changes the sample type, the channel layout and the bit depth of an image.

use std::sync::Arc;

use tool_api::{
    Descriptor, Environment, FnTool, Image, Layout, ParamKind, ParamSpec, ParamValue, Params,
    PortSpec, PortType, SampleType, Tool, ToolError, ToolOutput, Value, Values,
};
use vision_gpu::Gpu;
use vision_ops::to_unit;

/// The tool id.
pub const ID: &str = "vision.convert";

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
        name: "Convert".to_owned(),
        category: "Image preparation".to_owned(),
        keywords: [
            "format",
            "layout",
            "gray",
            "grayscale",
            "color",
            "bit depth",
            "float",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![PortSpec::required("image", PortType::Image)],
        params: vec![
            choice("layout", "Layout", &["mono", "rgb", "rgba"]),
            choice("sample", "Sample type", &["u8", "u16", "f32"]),
            ParamSpec {
                name: "bit_depth".to_owned(),
                label: "Bit depth (16-bit samples)".to_owned(),
                kind: ParamKind::Integer { min: 9, max: 16 },
                default: ParamValue::Integer(16),
            },
        ],
        sheet: Vec::new(),
        changelog: "First version. Values keep their brightness: 8-bit and 16-bit samples are \
                    scaled to their range, float is 0.0 to 1.0. Raw Bayer data is not demosaiced \
                    and is treated as mono."
            .to_owned(),
    }
}

/// Red, green, blue and alpha of every pixel, from 0.0 to 1.0.
fn pixels(image: &Image) -> Vec<[f32; 4]> {
    let unit = to_unit(image);
    match image.format().layout() {
        Layout::Mono | Layout::Bayer(_) => unit.iter().map(|v| [*v, *v, *v, 1.0]).collect(),
        Layout::Rgb => unit
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| [p[0], p[1], p[2], 1.0])
            .collect(),
        Layout::Rgba => unit
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| [p[0], p[1], p[2], p[3]])
            .collect(),
    }
}

fn run(
    inputs: &Values,
    params: &Params,
    environment: &dyn Environment,
) -> Result<ToolOutput, ToolError> {
    // The GPU first; anything it cannot do (another pixel format, a lost device) runs on the CPU.
    if let Some(gpu) = Gpu::from_environment(environment)
        && let Ok(output) = run_on_gpu(gpu, inputs, params)
    {
        return Ok(output);
    }
    run_on_cpu(inputs, params)
}

fn run_on_gpu(gpu: &Gpu, inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let layout = match params.text("layout")? {
        "rgb" => Layout::Rgb,
        "rgba" => Layout::Rgba,
        _ => Layout::Mono,
    };
    let sample = match params.text("sample")? {
        "u16" => SampleType::U16,
        "f32" => SampleType::F32,
        _ => SampleType::U8,
    };
    let bit_depth = u8::try_from(params.integer("bit_depth")?)
        .map_err(|_| ToolError::Failed("bit depth out of range".to_owned()))?;
    let result = gpu.convert(&gpu.input(inputs, "image")?, layout, sample, bit_depth)?;
    Ok(ToolOutput {
        values: Values::new().with("image", Gpu::value(result)),
        overlay: Vec::new(),
    })
}

fn run_on_cpu(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let source = inputs.image("image")?;
    let layout = match params.text("layout")? {
        "rgb" => Layout::Rgb,
        "rgba" => Layout::Rgba,
        _ => Layout::Mono,
    };
    let sample = match params.text("sample")? {
        "u16" => SampleType::U16,
        "f32" => SampleType::F32,
        _ => SampleType::U8,
    };
    let bit_depth = u8::try_from(params.integer("bit_depth")?)
        .map_err(|_| ToolError::Failed("bit depth out of range".to_owned()))?;
    let mut values = Vec::new();
    for [red, green, blue, alpha] in pixels(source) {
        match layout {
            Layout::Mono | Layout::Bayer(_) => {
                values.push(0.299 * red + 0.587 * green + 0.114 * blue)
            }
            Layout::Rgb => values.extend([red, green, blue]),
            Layout::Rgba => values.extend([red, green, blue, alpha]),
        }
    }
    let (width, height) = (source.width(), source.height());
    let image = match sample {
        SampleType::U8 => {
            let data = values
                .iter()
                .map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
                .collect();
            Image::from_u8(width, height, layout, data)?
        }
        SampleType::U16 => {
            let max = ((1u32 << bit_depth) - 1) as f32;
            let data = values
                .iter()
                .map(|v| (v.clamp(0.0, 1.0) * max).round() as u16)
                .collect();
            Image::from_u16(width, height, layout, bit_depth, data)?
        }
        SampleType::F32 => Image::from_f32(width, height, layout, values)?,
    };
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

    fn convert(image: Image, layout: &str, sample: &str, bits: i64) -> Result<Image, ToolError> {
        let params = Params::new()
            .with("layout", ParamValue::Choice(layout.to_owned()))
            .with("sample", ParamValue::Choice(sample.to_owned()))
            .with("bit_depth", ParamValue::Integer(bits));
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
    fn color_to_mono_uses_luma_weights() -> Result<(), ToolError> {
        let image = Image::from_u8(2, 1, Layout::Rgb, vec![255, 0, 0, 0, 255, 0])?;
        let result = convert(image, "mono", "u8", 16)?;
        assert_eq!(result.data_u8(), Some(&[76u8, 150][..]));
        Ok(())
    }

    #[test]
    fn eight_bit_to_twelve_bit_scales_the_range() -> Result<(), ToolError> {
        let image = Image::from_u8(2, 1, Layout::Mono, vec![0, 255])?;
        let result = convert(image, "mono", "u16", 12)?;
        assert_eq!(result.data_u16(), Some(&[0u16, 4095][..]));
        assert_eq!(result.format().bit_depth(), 12);
        Ok(())
    }

    #[test]
    fn float_to_eight_bit_and_mono_to_rgba() -> Result<(), ToolError> {
        let image = Image::from_f32(2, 1, Layout::Mono, vec![0.0, 0.5])?;
        let result = convert(image.clone(), "mono", "u8", 16)?;
        assert_eq!(result.data_u8(), Some(&[0u8, 128][..]));
        let rgba = convert(image, "rgba", "u8", 16)?;
        assert_eq!(
            rgba.data_u8(),
            Some(&[0u8, 0, 0, 255, 128, 128, 128, 255][..])
        );
        Ok(())
    }

    #[test]
    fn golden_convert_the_scene_to_color() -> Result<(), ToolError> {
        let params = Params::new().with("layout", ParamValue::Choice("rgb".to_owned()));
        let inputs = Values::new().with("image", Value::Image(testkit::scene()));
        let output = execute(tool().as_ref(), &inputs, &params)?;
        testkit::assert_golden!(output.values.image("image")?, "convert_the_scene_to_color");
        Ok(())
    }

    #[test]
    fn the_gpu_gives_the_cpu_result() -> Result<(), Box<dyn std::error::Error>> {
        let env = vision_gpu::GpuOnly::software()?;
        let mono = testkit::scene();
        let wide = Image::from_u16(
            8,
            6,
            Layout::Mono,
            12,
            (0..48).map(|v| (v * 85) as u16).collect(),
        )?;
        let float = Image::from_f32(
            4,
            3,
            Layout::Rgb,
            (0..36).map(|v| v as f32 / 30.0 - 0.1).collect(),
        )?;
        let targets = [
            ("mono", "u8", 12),
            ("rgb", "u8", 12),
            ("rgba", "u8", 12),
            ("mono", "u16", 12),
            ("rgb", "u16", 16),
            ("mono", "f32", 12),
            ("rgb", "f32", 12),
        ];
        let mut sources = vision_gpu::testing::pictures(env.gpu(), "image", &mono)?;
        sources.push(Values::new().with("image", Value::Image(wide.clone())));
        sources.push(Values::new().with("image", vision_gpu::Gpu::value(env.gpu().upload(&wide)?)));
        sources
            .push(Values::new().with("image", vision_gpu::Gpu::value(env.gpu().upload(&float)?)));
        for (layout, sample, depth) in targets {
            let params = Params::new()
                .with("layout", ParamValue::Choice(layout.to_owned()))
                .with("sample", ParamValue::Choice(sample.to_owned()))
                .with("bit_depth", ParamValue::Integer(depth));
            for inputs in &sources {
                let cpu = tool_api::execute(tool().as_ref(), inputs, &params)?;
                let gpu = tool_api::execute_in(tool().as_ref(), inputs, &params, &env)?;
                let (a, b) = (cpu.values.image("image")?, gpu.values.image("image")?);
                assert_eq!(a.format(), b.format(), "{layout} {sample}");
                if sample == "f32" {
                    let (x, y) = (a.data_f32().ok_or("float")?, b.data_f32().ok_or("float")?);
                    let worst = x
                        .iter()
                        .zip(y)
                        .map(|(p, q)| (p - q).abs())
                        .fold(0.0, f32::max);
                    assert!(worst < 1e-5, "{layout} {sample}: {worst}");
                } else {
                    let worst = vision_gpu::testing::largest_difference(a, b)?;
                    assert!(worst <= 1, "{layout} {sample}: {worst}");
                }
            }
        }
        vision_gpu::testing::assert_gpu_was_clean(env.gpu())?;
        Ok(())
    }
}

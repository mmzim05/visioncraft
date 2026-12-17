//! Color threshold: turns a color image into black and white by hue, saturation and value.

use std::sync::Arc;

use tool_api::{
    Descriptor, FnTool, Layout, ParamSpec, Params, PortSpec, PortType, Tool, ToolError, ToolOutput,
    Values,
};
use vision_gpu::{ColorRanges, Gpu};
#[cfg(test)]
use vision_toolkit::{rgb_to_hsv, to_rgb8};

/// The tool id.
pub const ID: &str = "vision.color-threshold";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Color threshold".to_owned(),
        category: "Image preparation".to_owned(),
        keywords: ["hue", "saturation", "value", "hsv", "color", "segment"]
            .map(str::to_owned)
            .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![PortSpec::required("image", PortType::Image)],
        params: vec![
            ParamSpec::number("hue_min", "Hue from (degrees)", 0.0, 360.0, 90.0),
            ParamSpec::number("hue_max", "Hue to (degrees)", 0.0, 360.0, 150.0),
            ParamSpec::number("saturation_min", "Saturation from", 0.0, 255.0, 80.0),
            ParamSpec::number("saturation_max", "Saturation to", 0.0, 255.0, 255.0),
            ParamSpec::number("value_min", "Value from", 0.0, 255.0, 50.0),
            ParamSpec::number("value_max", "Value to", 0.0, 255.0, 255.0),
            ParamSpec::flag("invert", "Invert", false),
        ],
        sheet: Vec::new(),
        changelog: "First version. Pixels whose hue, saturation and value are inside the ranges \
                    become 255, the others 0. Hue is in degrees (red 0, green 120, blue 240); \
                    when `Hue from` is above `Hue to` the range wraps through 0, which is how \
                    red is selected. Saturation and value run from 0 to 255; the value is the \
                    largest of red, green and blue. A gray pixel has hue 0 and saturation 0. \
                    The image must be color (RGB or RGBA)."
            .to_owned(),
    }
}

/// The ranges the parameters describe.
fn ranges(params: &Params) -> Result<ColorRanges, ToolError> {
    let pair = |low: &str, high: &str| -> Result<(f32, f32), ToolError> {
        Ok((params.number(low)? as f32, params.number(high)? as f32))
    };
    let ranges = ColorRanges {
        hue: pair("hue_min", "hue_max")?,
        saturation: pair("saturation_min", "saturation_max")?,
        value: pair("value_min", "value_max")?,
    };
    if ranges.saturation.0 > ranges.saturation.1 || ranges.value.0 > ranges.value.1 {
        return Err(ToolError::Failed(
            "a saturation or value range ends below where it starts (only hue can wrap)".to_owned(),
        ));
    }
    Ok(ranges)
}

fn require_color(layout: Layout) -> Result<(), ToolError> {
    match layout {
        Layout::Rgb | Layout::Rgba => Ok(()),
        _ => Err(ToolError::Failed(
            "the color threshold needs a color image (RGB or RGBA)".to_owned(),
        )),
    }
}

vision_gpu::gpu_run!(run_on_gpu, run_on_cpu);

fn run_on_gpu(gpu: &Gpu, inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let ranges = ranges(params)?;
    let image = gpu.input(inputs, "image")?;
    require_color(image.format().layout())?;
    let rgb = gpu.to_8bit(&image)?;
    let binary = gpu.color_threshold(&rgb, ranges, params.flag("invert")?)?;
    Ok(ToolOutput {
        values: Values::new().with("image", Gpu::value(binary)),
        overlay: Vec::new(),
    })
}

#[cfg(test)]
fn run_on_cpu(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let ranges = ranges(params)?;
    let image = inputs.image("image")?;
    require_color(image.format().layout())?;
    let invert = params.flag("invert")?;
    let wraps = ranges.hue.0 > ranges.hue.1;
    let within = |value: f32, (low, high): (f32, f32)| value >= low && value <= high;
    let rgb = to_rgb8(image)?;
    let pixels: Vec<u8> = rgb
        .pixels()
        .map(|pixel| {
            let (hue, saturation, value) = rgb_to_hsv(pixel[0], pixel[1], pixel[2]);
            let in_hue = if wraps {
                hue >= ranges.hue.0 || hue <= ranges.hue.1
            } else {
                within(hue, ranges.hue)
            };
            let inside =
                in_hue && within(saturation, ranges.saturation) && within(value, ranges.value);
            if inside != invert { 255 } else { 0 }
        })
        .collect();
    let binary = tool_api::Image::from_u8(image.width(), image.height(), Layout::Mono, pixels)?;
    Ok(ToolOutput {
        values: Values::new().with("image", tool_api::Value::Image(binary)),
        overlay: Vec::new(),
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::with_accelerator(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::{Image, ParamValue, Value, execute};

    use super::*;

    /// Red, green, blue, yellow, gray and black pixels in a row.
    fn row() -> Result<Image, ToolError> {
        Image::from_u8(
            6,
            1,
            Layout::Rgb,
            vec![
                255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0, 128, 128, 128, 0, 0, 0,
            ],
        )
    }

    fn select(params: &Params) -> Result<Vec<u8>, ToolError> {
        let inputs = Values::new().with("image", Value::Image(row()?));
        let output = execute(tool().as_ref(), &inputs, params)?;
        Ok(output
            .values
            .image("image")?
            .data_u8()
            .map(<[u8]>::to_vec)
            .unwrap_or_default())
    }

    fn range(name: &str, low: f64, high: f64) -> Params {
        Params::new()
            .with(&format!("{name}_min"), ParamValue::Number(low))
            .with(&format!("{name}_max"), ParamValue::Number(high))
    }

    fn all_but_hue() -> Params {
        Params::new()
            .with("saturation_min", ParamValue::Number(0.0))
            .with("value_min", ParamValue::Number(0.0))
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn green_hues_select_green_only() -> Result<(), ToolError> {
        let mut params = all_but_hue().with("saturation_min", ParamValue::Number(50.0));
        params = params
            .with("hue_min", ParamValue::Number(100.0))
            .with("hue_max", ParamValue::Number(140.0));
        assert_eq!(select(&params)?, vec![0, 255, 0, 0, 0, 0]);
        Ok(())
    }

    #[test]
    fn a_hue_range_from_high_to_low_wraps_through_red() -> Result<(), ToolError> {
        let params = all_but_hue()
            .with("saturation_min", ParamValue::Number(50.0))
            .with("hue_min", ParamValue::Number(330.0))
            .with("hue_max", ParamValue::Number(30.0));
        assert_eq!(select(&params)?, vec![255, 0, 0, 0, 0, 0]);
        Ok(())
    }

    #[test]
    fn saturation_and_value_ranges_tell_gray_and_black_apart() -> Result<(), ToolError> {
        // Hue 0 to 360 and saturation 0 to 10: only the grays, black needs value above 0.
        let params = all_but_hue()
            .with("hue_min", ParamValue::Number(0.0))
            .with("hue_max", ParamValue::Number(360.0))
            .with("saturation_max", ParamValue::Number(10.0))
            .with("value_min", ParamValue::Number(1.0));
        assert_eq!(select(&params)?, vec![0, 0, 0, 0, 255, 0]);
        Ok(())
    }

    #[test]
    fn invert_flips_the_selection() -> Result<(), ToolError> {
        let params = all_but_hue()
            .with("saturation_min", ParamValue::Number(50.0))
            .with("hue_min", ParamValue::Number(100.0))
            .with("hue_max", ParamValue::Number(140.0))
            .with("invert", ParamValue::Bool(true));
        assert_eq!(select(&params)?, vec![255, 0, 255, 255, 255, 255]);
        Ok(())
    }

    #[test]
    fn a_gray_image_and_a_backwards_range_are_refused() -> Result<(), ToolError> {
        let gray = Image::from_u8(1, 1, Layout::Mono, vec![5])?;
        let inputs = Values::new().with("image", Value::Image(gray));
        assert!(execute(tool().as_ref(), &inputs, &Params::new()).is_err());
        let backwards = range("value", 200.0, 100.0);
        let inputs = Values::new().with("image", Value::Image(row()?));
        assert!(execute(tool().as_ref(), &inputs, &backwards).is_err());
        Ok(())
    }

    #[test]
    fn the_gpu_gives_the_cpu_result() -> Result<(), Box<dyn std::error::Error>> {
        let env = vision_gpu::GpuOnly::software()?;
        // Every color of a 16 x 16 x 16 cube, 4096 pixels.
        let pixels: Vec<u8> = (0..4096_u32)
            .flat_map(|at| {
                [
                    (at / 256 * 17) as u8,
                    (at / 16 % 16 * 17) as u8,
                    (at % 16 * 17) as u8,
                ]
            })
            .collect();
        let cube = Image::from_u8(64, 64, Layout::Rgb, pixels)?;
        let inputs = Values::new().with("image", Value::Image(cube));
        for params in [
            Params::new(),
            all_but_hue()
                .with("hue_min", ParamValue::Number(330.0))
                .with("hue_max", ParamValue::Number(30.0)),
            Params::new().with("invert", ParamValue::Bool(true)),
            range("value", 40.0, 180.0).with("saturation_min", ParamValue::Number(30.0)),
        ] {
            let cpu = execute(tool().as_ref(), &inputs, &params)?;
            let gpu = tool_api::execute_in(tool().as_ref(), &inputs, &params, &env)?;
            assert_eq!(
                vision_gpu::testing::largest_difference(
                    cpu.values.image("image")?,
                    gpu.values.image("image")?
                )?,
                0,
                "{params:?}"
            );
        }
        vision_gpu::testing::assert_gpu_was_clean(env.gpu())?;
        Ok(())
    }
}

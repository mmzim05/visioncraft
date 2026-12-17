//! Color match: compares the average color of a region with a reference color.

use std::sync::Arc;

use tool_api::{
    Descriptor, FnTool, Image, IntKind, ParamSpec, Params, PortSpec, PortType, SheetCell, Tool,
    ToolError, ToolOutput, Value, Values,
};
use vision_toolkit::{Mask, delta_e, to_rgb8};

/// The tool id.
pub const ID: &str = "vision.color-match";

fn descriptor() -> Descriptor {
    let cell = |output: &str, label: &str, dy: i32| SheetCell {
        output: output.to_owned(),
        label: label.to_owned(),
        dx: 1,
        dy,
    };
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Color match".to_owned(),
        category: "Measurement".to_owned(),
        keywords: [
            "color",
            "colour",
            "delta e",
            "difference",
            "reference",
            "lab",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![
            PortSpec::required("image", PortType::Image),
            PortSpec::optional("region", PortType::Region),
            PortSpec::optional("reference", PortType::Image),
        ],
        outputs: vec![
            PortSpec::required("match", PortType::Bool),
            PortSpec::required("distance", PortType::LReal),
            PortSpec::required("red", PortType::LReal),
            PortSpec::required("green", PortType::LReal),
            PortSpec::required("blue", PortType::LReal),
            PortSpec::required("count", PortType::Integer(IntKind::ULInt)),
        ],
        params: vec![
            ParamSpec::integer("reference_red", "Reference red", 0, 255, 128),
            ParamSpec::integer("reference_green", "Reference green", 0, 255, 128),
            ParamSpec::integer("reference_blue", "Reference blue", 0, 255, 128),
            ParamSpec::number(
                "tolerance",
                "Largest distance that matches (delta E)",
                0.0,
                500.0,
                10.0,
            ),
        ],
        sheet: vec![
            cell("match", "Match", 0),
            cell("distance", "Distance (delta E)", 1),
        ],
        changelog: "First version. The average color of the pixels whose center is inside the \
                    region (the whole image without a region) is compared with a reference color: \
                    the reference image's average color when that input is connected, else the \
                    three reference parameters. The distance is the CIE76 delta E of the two \
                    colors (sRGB, D65): 1 is the least an eye sees, 2 to 10 a small difference. \
                    match is true when the distance is at most the tolerance. A gray image is a \
                    gray color."
            .to_owned(),
    }
}

/// The average color of the pixels of `image` that the mask holds, and how many there are.
fn average(image: &Image, region: Option<&tool_api::Region>) -> Result<([f64; 3], u64), ToolError> {
    let rgb = to_rgb8(image)?;
    let mask = match region {
        Some(region) => Mask::from_region(region, rgb.width(), rgb.height()),
        None => Mask::all(rgb.width(), rgb.height()),
    };
    let (mut sum, mut count) = ([0_u64; 3], 0_u64);
    for (x, y, pixel) in rgb.enumerate_pixels() {
        if mask.contains(x, y) {
            for (total, channel) in sum.iter_mut().zip(pixel.0) {
                *total += u64::from(channel);
            }
            count += 1;
        }
    }
    if count == 0 {
        return Err(ToolError::Failed("the region holds no pixels".to_owned()));
    }
    Ok((sum.map(|total| total as f64 / count as f64), count))
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let (mean, count) = average(inputs.image("image")?, inputs.opt_region("region")?)?;
    let reference = match inputs.opt_image("reference")? {
        Some(image) => average(image, None)?.0,
        None => [
            params.integer("reference_red")? as f64,
            params.integer("reference_green")? as f64,
            params.integer("reference_blue")? as f64,
        ],
    };
    let distance = delta_e(mean, reference);
    Ok(ToolOutput {
        values: Values::new()
            .with(
                "match",
                Value::Bool(distance <= params.number("tolerance")?),
            )
            .with("distance", Value::LReal(distance))
            .with("red", Value::LReal(mean[0]))
            .with("green", Value::LReal(mean[1]))
            .with("blue", Value::LReal(mean[2]))
            .with("count", Value::integer(IntKind::ULInt, i128::from(count))?),
        overlay: Vec::new(),
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::new(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::{Layout, ParamValue, Rect, Region, execute};

    use super::*;

    /// Two pixels: red and white.
    fn red_and_white() -> Result<Image, ToolError> {
        Image::from_u8(2, 1, Layout::Rgb, vec![255, 0, 0, 255, 255, 255])
    }

    fn reference(red: i64, green: i64, blue: i64) -> Params {
        Params::new()
            .with("reference_red", ParamValue::Integer(red))
            .with("reference_green", ParamValue::Integer(green))
            .with("reference_blue", ParamValue::Integer(blue))
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn the_average_color_matches_itself() -> Result<(), ToolError> {
        let inputs = Values::new().with("image", Value::Image(red_and_white()?));
        let output = execute(tool().as_ref(), &inputs, &reference(255, 128, 128))?;
        assert_eq!(output.values.number("red")?, 255.0);
        assert_eq!(output.values.number("green")?, 127.5);
        assert_eq!(output.values.integer("count")?, 2);
        // 0.5 gray levels off in two channels: well under a delta E of 1.
        assert!(output.values.number("distance")? < 1.0);
        assert_eq!(output.values.flag("match"), Ok(true));
        Ok(())
    }

    #[test]
    fn a_region_picks_one_color_and_a_wrong_reference_does_not_match() -> Result<(), ToolError> {
        let region = Region::Rect(Rect::axis_aligned(0.0, 0.0, 1.0, 1.0));
        let inputs = Values::new()
            .with("image", Value::Image(red_and_white()?))
            .with("region", Value::Region(region));
        let output = execute(tool().as_ref(), &inputs, &reference(255, 255, 255))?;
        assert_eq!(output.values.number("green")?, 0.0);
        assert_eq!(output.values.integer("count")?, 1);
        // Red against white: delta E 114.5 (Lab values published for sRGB).
        assert!((output.values.number("distance")? - 114.53).abs() < 0.1);
        assert_eq!(output.values.flag("match"), Ok(false));
        let loose = reference(255, 255, 255).with("tolerance", ParamValue::Number(120.0));
        let output = execute(tool().as_ref(), &inputs, &loose)?;
        assert_eq!(output.values.flag("match"), Ok(true));
        Ok(())
    }

    #[test]
    fn a_reference_image_replaces_the_reference_parameters() -> Result<(), ToolError> {
        let patch = Image::from_u8(2, 2, Layout::Rgb, [255, 0, 0].repeat(4))?;
        let inputs = Values::new()
            .with("image", Value::Image(red_and_white()?))
            .with(
                "region",
                Value::Region(Region::Rect(Rect::axis_aligned(0.0, 0.0, 1.0, 1.0))),
            )
            .with("reference", Value::Image(patch));
        // The parameters say white, the reference image says red: the image wins.
        let output = execute(tool().as_ref(), &inputs, &reference(255, 255, 255))?;
        assert_eq!(output.values.number("distance")?, 0.0);
        assert_eq!(output.values.flag("match"), Ok(true));
        Ok(())
    }

    #[test]
    fn a_gray_image_is_a_gray_color_and_an_empty_region_fails() -> Result<(), ToolError> {
        let gray = Image::from_u8(2, 1, Layout::Mono, vec![100, 100])?;
        let inputs = Values::new().with("image", Value::Image(gray.clone()));
        let output = execute(tool().as_ref(), &inputs, &reference(100, 100, 100))?;
        assert_eq!(output.values.number("distance")?, 0.0);
        let away = Region::Rect(Rect::axis_aligned(50.0, 50.0, 2.0, 2.0));
        let inputs = Values::new()
            .with("image", Value::Image(gray))
            .with("region", Value::Region(away));
        assert!(execute(tool().as_ref(), &inputs, &Params::new()).is_err());
        Ok(())
    }
}

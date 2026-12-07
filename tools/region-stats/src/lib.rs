//! Region statistics: mean, spread and range of the gray values inside a region.

use std::sync::Arc;

use tool_api::{
    Descriptor, FnTool, IntKind, Params, PortSpec, PortType, SheetCell, Tool, ToolError,
    ToolOutput, Value, Values,
};
use vision_ops::{Mask, to_gray8};

/// The tool id.
pub const ID: &str = "vision.region-stats";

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
        name: "Region statistics".to_owned(),
        category: "Measurement".to_owned(),
        keywords: [
            "mean",
            "average",
            "brightness",
            "standard deviation",
            "histogram",
            "intensity",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![
            PortSpec::required("image", PortType::Image),
            PortSpec::optional("region", PortType::Region),
        ],
        outputs: vec![
            PortSpec::required("mean", PortType::LReal),
            PortSpec::required("stddev", PortType::LReal),
            PortSpec::required("min", PortType::LReal),
            PortSpec::required("max", PortType::LReal),
            PortSpec::required("count", PortType::Integer(IntKind::ULInt)),
        ],
        params: Vec::new(),
        sheet: vec![
            cell("mean", "Mean", 0),
            cell("stddev", "Std dev", 1),
            cell("count", "Pixels", 2),
        ],
        changelog: "First version. Gray values 0 to 255 of the pixels whose center is inside the \
                    region. Without a region the whole image is used."
            .to_owned(),
    }
}

fn run(inputs: &Values, _: &Params) -> Result<ToolOutput, ToolError> {
    let image = inputs.image("image")?;
    let gray = to_gray8(image)?;
    let mask = match inputs.opt_region("region")? {
        Some(region) => Mask::from_region(region, gray.width(), gray.height()),
        None => Mask::all(gray.width(), gray.height()),
    };
    let mut values = Vec::new();
    for (x, y, pixel) in gray.enumerate_pixels() {
        if mask.contains(x, y) {
            values.push(f64::from(pixel.0[0]));
        }
    }
    if values.is_empty() {
        return Err(ToolError::Failed("the region holds no pixels".to_owned()));
    }
    let count = values.len() as f64;
    let mean = values.iter().sum::<f64>() / count;
    let variance = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / count;
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    Ok(ToolOutput {
        values: Values::new()
            .with("mean", Value::LReal(mean))
            .with("stddev", Value::LReal(variance.sqrt()))
            .with("min", Value::LReal(min))
            .with("max", Value::LReal(max))
            .with(
                "count",
                Value::integer(IntKind::ULInt, values.len() as i128)?,
            ),
        overlay: Vec::new(),
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::new(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::{Image, Layout, Rect, Region, execute};

    use super::*;

    /// 4x1: 0 10 20 30.
    fn ramp() -> Result<Image, ToolError> {
        Image::from_u8(4, 1, Layout::Mono, vec![0, 10, 20, 30])
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn whole_image_statistics() -> Result<(), ToolError> {
        let inputs = Values::new().with("image", Value::Image(ramp()?));
        let output = execute(tool().as_ref(), &inputs, &Params::new())?;
        assert_eq!(output.values.number("mean")?, 15.0);
        assert!((output.values.number("stddev")? - 11.180_339_887).abs() < 1e-6);
        assert_eq!(output.values.number("min")?, 0.0);
        assert_eq!(output.values.number("max")?, 30.0);
        assert_eq!(output.values.integer("count")?, 4);
        Ok(())
    }

    #[test]
    fn a_region_limits_the_pixels() -> Result<(), ToolError> {
        let region = Region::Rect(Rect::axis_aligned(2.0, 0.0, 2.0, 1.0));
        let inputs = Values::new()
            .with("image", Value::Image(ramp()?))
            .with("region", Value::Region(region));
        let output = execute(tool().as_ref(), &inputs, &Params::new())?;
        assert_eq!(output.values.number("mean")?, 25.0);
        assert_eq!(output.values.integer("count")?, 2);
        Ok(())
    }

    #[test]
    fn an_empty_region_fails() -> Result<(), ToolError> {
        let region = Region::Rect(Rect::axis_aligned(50.0, 50.0, 2.0, 2.0));
        let inputs = Values::new()
            .with("image", Value::Image(ramp()?))
            .with("region", Value::Region(region));
        assert!(execute(tool().as_ref(), &inputs, &Params::new()).is_err());
        Ok(())
    }
}

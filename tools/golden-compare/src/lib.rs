//! Golden-template compare: shows where an image differs from a good reference image.

use std::sync::Arc;

use tool_api::{
    Descriptor, FnTool, IntKind, ParamKind, ParamSpec, ParamValue, Params, PortSpec, PortType,
    SheetCell, Tool, ToolError, ToolOutput, Value, Values,
};
use vision_ops::{from_gray8, to_gray8};

/// The tool id.
pub const ID: &str = "vision.golden-compare";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Golden-template compare".to_owned(),
        category: "Inspect".to_owned(),
        keywords: [
            "reference",
            "difference",
            "defect",
            "good part",
            "inspect",
            "anomaly",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![
            PortSpec::required("image", PortType::Image),
            PortSpec::required("golden", PortType::Image),
        ],
        outputs: vec![
            PortSpec::required("difference", PortType::Image),
            PortSpec::required("defects", PortType::Image),
            PortSpec::required("defect_pixels", PortType::Integer(IntKind::ULInt)),
            PortSpec::required("defect_percent", PortType::LReal),
            PortSpec::required("max_difference", PortType::LReal),
        ],
        params: vec![
            ParamSpec {
                name: "threshold".to_owned(),
                label: "Smallest difference (0 to 255)".to_owned(),
                kind: ParamKind::Integer { min: 0, max: 255 },
                default: ParamValue::Integer(30),
            },
            ParamSpec {
                name: "tolerance".to_owned(),
                label: "Edge tolerance (pixels)".to_owned(),
                kind: ParamKind::Integer { min: 0, max: 10 },
                default: ParamValue::Integer(1),
            },
        ],
        sheet: vec![
            SheetCell {
                output: "defect_pixels".to_owned(),
                label: "Defect pixels".to_owned(),
                dx: 1,
                dy: 0,
            },
            SheetCell {
                output: "defect_percent".to_owned(),
                label: "Defect %".to_owned(),
                dx: 1,
                dy: 1,
            },
        ],
        changelog:
            "First version. Both images must be the same size and aligned (use a fixture or \
                    pattern match first). A pixel is a defect when it is brighter than the golden \
                    image's brightest pixel within the tolerance, or darker than its darkest, by \
                    more than the threshold. That keeps one-pixel edge shifts from showing up."
                .to_owned(),
    }
}

/// The smallest and largest value within `radius` pixels of every pixel (a square window).
fn envelope(data: &[u8], width: usize, height: usize, radius: usize) -> (Vec<u8>, Vec<u8>) {
    let mut low = vec![0u8; data.len()];
    let mut high = vec![0u8; data.len()];
    for y in 0..height {
        for x in 0..width {
            let (mut min, mut max) = (u8::MAX, u8::MIN);
            for ny in y.saturating_sub(radius)..=(y + radius).min(height - 1) {
                for nx in x.saturating_sub(radius)..=(x + radius).min(width - 1) {
                    let value = data[ny * width + nx];
                    min = min.min(value);
                    max = max.max(value);
                }
            }
            low[y * width + x] = min;
            high[y * width + x] = max;
        }
    }
    (low, high)
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let image = to_gray8(inputs.image("image")?)?;
    let golden = to_gray8(inputs.image("golden")?)?;
    if image.dimensions() != golden.dimensions() {
        return Err(ToolError::Failed(format!(
            "the images differ in size: {:?} and {:?}",
            image.dimensions(),
            golden.dimensions()
        )));
    }
    let (width, height) = image.dimensions();
    let radius = usize::try_from(params.integer("tolerance")?).unwrap_or(0);
    let threshold = u8::try_from(params.integer("threshold")?).unwrap_or(u8::MAX);
    let (low, high) = envelope(golden.as_raw(), width as usize, height as usize, radius);
    let mut difference = Vec::with_capacity(image.as_raw().len());
    let mut defects = Vec::with_capacity(image.as_raw().len());
    for ((value, low), high) in image.as_raw().iter().zip(&low).zip(&high) {
        let gap = if value > high {
            value - high
        } else {
            low.saturating_sub(*value)
        };
        difference.push(gap);
        defects.push(if gap > threshold { 255 } else { 0 });
    }
    let count = defects.iter().filter(|value| **value == 255).count();
    let maximum = difference.iter().copied().max().unwrap_or(0);
    let make = |data: Vec<u8>| {
        image::GrayImage::from_raw(width, height, data)
            .ok_or_else(|| ToolError::Failed("the result has the wrong size".to_owned()))
            .and_then(from_gray8)
    };
    Ok(ToolOutput {
        values: Values::new()
            .with("difference", Value::Image(make(difference)?))
            .with("defects", Value::Image(make(defects)?))
            .with(
                "defect_pixels",
                Value::integer(IntKind::ULInt, count as i128)?,
            )
            .with(
                "defect_percent",
                Value::LReal(count as f64 * 100.0 / f64::from(width * height)),
            )
            .with("max_difference", Value::LReal(f64::from(maximum))),
        overlay: Vec::new(),
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::new(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::{Image, Layout, execute};

    use super::*;

    /// 10 x 4: a dark column at x = 4 on a gray background.
    fn golden() -> Result<Image, ToolError> {
        Image::from_u8(
            10,
            4,
            Layout::Mono,
            (0..40)
                .map(|i| if i % 10 == 4 { 20 } else { 120 })
                .collect(),
        )
    }

    fn compare(image: Image, params: Params) -> Result<ToolOutput, ToolError> {
        let inputs = Values::new()
            .with("image", Value::Image(image))
            .with("golden", Value::Image(golden()?));
        execute(tool().as_ref(), &inputs, &params)
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn an_identical_image_has_no_defects() -> Result<(), ToolError> {
        let output = compare(golden()?, Params::new())?;
        assert_eq!(output.values.integer("defect_pixels")?, 0);
        assert_eq!(output.values.number("max_difference")?, 0.0);
        Ok(())
    }

    #[test]
    fn a_scratch_is_a_defect_but_a_one_pixel_shift_of_the_edge_is_not() -> Result<(), ToolError> {
        let mut scratched: Vec<u8> = golden()?.data_u8().map(<[u8]>::to_vec).unwrap_or_default();
        scratched[2 * 10 + 8] = 250;
        let output = compare(
            Image::from_u8(10, 4, Layout::Mono, scratched)?,
            Params::new(),
        )?;
        assert_eq!(output.values.integer("defect_pixels")?, 1);
        assert!((output.values.number("defect_percent")? - 2.5).abs() < 1e-9);

        // The dark column moved one pixel to the right.
        let shifted = Image::from_u8(
            10,
            4,
            Layout::Mono,
            (0..40)
                .map(|i| if i % 10 == 5 { 20 } else { 120 })
                .collect(),
        )?;
        assert_eq!(
            compare(shifted.clone(), Params::new())?
                .values
                .integer("defect_pixels")?,
            0
        );
        let strict = Params::new().with("tolerance", ParamValue::Integer(0));
        assert_eq!(
            compare(shifted, strict)?.values.integer("defect_pixels")?,
            8
        );
        Ok(())
    }

    #[test]
    fn different_sizes_fail() -> Result<(), ToolError> {
        let small = Image::from_u8(5, 4, Layout::Mono, vec![0; 20])?;
        assert!(compare(small, Params::new()).is_err());
        Ok(())
    }
}

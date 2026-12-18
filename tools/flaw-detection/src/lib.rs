//! Flaw detection: finds scratches, dents and stains on a surface by comparing every pixel with
//! the surface around it.
//!
//! The model of a good surface is the local average: the mean of a window around each pixel (a
//! box, found with an integral image, so the time does not depend on the window). A pixel is a
//! flaw when it is darker or brighter than that model by at least the threshold. Connected flaw
//! pixels make one flaw, and a flaw smaller than the smallest area is noise. The window must be
//! larger than the widest flaw, or the flaw is part of its own model. This model needs no
//! reference picture: for a part compared with a picture of a good part use Golden compare.

use std::sync::Arc;

use image::{GrayImage, Luma};
use imageproc::region_labelling::{Connectivity, connected_components};
use tool_api::{
    Blob, Descriptor, FnTool, IntKind, OverlayItem, OverlayRole, OverlayShape, ParamSpec, Params,
    Point, PortSpec, PortType, Rect, Region, SheetCell, Tool, ToolError, ToolOutput, Value, Values,
};
use vision_toolkit::to_gray8;

/// The tool id.
pub const ID: &str = "vision.flaw-detection";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Flaw detection".to_owned(),
        category: "Inspection".to_owned(),
        keywords: [
            "scratch",
            "dent",
            "stain",
            "defect",
            "surface inspection",
            "anomaly",
            "blemish",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![
            PortSpec::required("flaws", PortType::List(Box::new(PortType::Blob))),
            PortSpec::required("count", PortType::Integer(IntKind::DInt)),
            PortSpec::required("found", PortType::Bool),
            PortSpec::required("area", PortType::LReal),
        ],
        params: vec![
            ParamSpec::choice("polarity", "Flaws are", &["both", "dark", "bright"], "both"),
            ParamSpec::integer("window", "Surface window (pixels, odd)", 3, 999, 31),
            ParamSpec::integer("threshold", "Smallest difference (0 to 255)", 1, 255, 25),
            ParamSpec::integer("min_area", "Smallest flaw (pixels)", 1, 100_000_000, 20),
        ],
        sheet: vec![
            SheetCell {
                output: "found".to_owned(),
                label: "Flaw found".to_owned(),
                dx: 1,
                dy: 0,
            },
            SheetCell {
                output: "count".to_owned(),
                label: "Flaws".to_owned(),
                dx: 1,
                dy: 1,
            },
            SheetCell {
                output: "area".to_owned(),
                label: "Flaw area".to_owned(),
                dx: 1,
                dy: 2,
            },
        ],
        changelog: "First version. The model of a good surface is the local mean in a window; a \
                    pixel that is darker or brighter than it by the threshold is a flaw, and \
                    connected flaw pixels make one flaw. Flaws come largest first."
            .to_owned(),
    }
}

/// The mean of the window around every pixel, as the window shrinks at the border of the picture.
fn local_mean(gray: &GrayImage, window: u32) -> Vec<f64> {
    let (width, height) = gray.dimensions();
    let (w, h) = (width as usize, height as usize);
    // Row `y` and column `x` of the integral hold the sum of all pixels above and left of them.
    let mut integral = vec![0u64; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut row = 0u64;
        for x in 0..w {
            row += u64::from(gray.get_pixel(x as u32, y as u32).0[0]);
            integral[(y + 1) * (w + 1) + x + 1] = integral[y * (w + 1) + x + 1] + row;
        }
    }
    let half = (window / 2) as usize;
    let mut mean = vec![0.0; w * h];
    for y in 0..h {
        let (top, bottom) = (y.saturating_sub(half), (y + half + 1).min(h));
        for x in 0..w {
            let (left, right) = (x.saturating_sub(half), (x + half + 1).min(w));
            let at = |yy: usize, xx: usize| integral[yy * (w + 1) + xx];
            let sum = at(bottom, right) + at(top, left) - at(top, right) - at(bottom, left);
            mean[y * w + x] = sum as f64 / ((bottom - top) * (right - left)) as f64;
        }
    }
    mean
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let gray = to_gray8(inputs.image("image")?)?;
    let (width, height) = gray.dimensions();
    let window = u32::try_from(params.integer("window")?)
        .map_err(|_| ToolError::Failed("window out of range".to_owned()))?
        | 1;
    let threshold = f64::from(
        u8::try_from(params.integer("threshold")?)
            .map_err(|_| ToolError::Failed("threshold out of range".to_owned()))?,
    );
    let polarity = params.text("polarity")?;
    let min_area = u64::try_from(params.integer("min_area")?).unwrap_or(1);
    let mean = local_mean(&gray, window);
    let mut mask = GrayImage::new(width, height);
    for (x, y, pixel) in gray.enumerate_pixels() {
        let difference = f64::from(pixel.0[0]) - mean[y as usize * width as usize + x as usize];
        let flaw = match polarity {
            "dark" => difference <= -threshold,
            "bright" => difference >= threshold,
            _ => difference.abs() >= threshold,
        };
        if flaw {
            mask.put_pixel(x, y, Luma([255]));
        }
    }
    let labels = connected_components(&mask, Connectivity::Eight, Luma([0u8]));
    #[derive(Clone, Copy)]
    struct Sum {
        area: u64,
        x: f64,
        y: f64,
        min: (u32, u32),
        max: (u32, u32),
    }
    let mut sums: std::collections::BTreeMap<u32, Sum> = std::collections::BTreeMap::new();
    for (x, y, pixel) in labels.enumerate_pixels() {
        let label = pixel.0[0];
        if label == 0 {
            continue;
        }
        let sum = sums.entry(label).or_insert(Sum {
            area: 0,
            x: 0.0,
            y: 0.0,
            min: (u32::MAX, u32::MAX),
            max: (0, 0),
        });
        sum.area += 1;
        sum.x += f64::from(x) + 0.5;
        sum.y += f64::from(y) + 0.5;
        sum.min = (sum.min.0.min(x), sum.min.1.min(y));
        sum.max = (sum.max.0.max(x), sum.max.1.max(y));
    }
    let mut flaws: Vec<Blob> = sums
        .values()
        .filter(|sum| sum.area >= min_area)
        .map(|sum| Blob {
            area: sum.area as f64,
            center: Point::new(sum.x / sum.area as f64, sum.y / sum.area as f64),
            bounding_box: Rect::axis_aligned(
                f64::from(sum.min.0),
                f64::from(sum.min.1),
                f64::from(sum.max.0 - sum.min.0 + 1),
                f64::from(sum.max.1 - sum.min.1 + 1),
            ),
            perimeter: 0.0,
        })
        .collect();
    flaws.sort_by(|a, b| b.area.total_cmp(&a.area));
    let total: f64 = flaws.iter().map(|flaw| flaw.area).sum();
    let overlay = flaws
        .iter()
        .map(|flaw| {
            OverlayItem::new(
                OverlayRole::Fail,
                OverlayShape::Region(Region::Rect(flaw.bounding_box)),
            )
        })
        .collect();
    let count = i128::try_from(flaws.len()).unwrap_or(i128::MAX);
    let found = !flaws.is_empty();
    Ok(ToolOutput {
        values: Values::new()
            .with(
                "flaws",
                Value::list(PortType::Blob, flaws.into_iter().map(Value::Blob).collect()),
            )
            .with("count", Value::integer(IntKind::DInt, count)?)
            .with("found", Value::Bool(found))
            .with("area", Value::LReal(total)),
        overlay,
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::new(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::{Image, Layout, ParamValue, execute};

    use super::*;

    /// 40 x 30, a surface of 100 with a dark 3x3 dent, a bright scratch of 8x1 and one stray bright pixel.
    fn surface() -> Result<Image, ToolError> {
        let mut pixels = vec![100u8; 40 * 30];
        for y in 5..8 {
            for x in 5..8 {
                pixels[y * 40 + x] = 40;
            }
        }
        for x in 20..28 {
            pixels[20 * 40 + x] = 180;
        }
        pixels[12 * 40 + 33] = 200;
        Image::from_u8(40, 30, Layout::Mono, pixels)
    }

    fn find(params: &Params) -> Result<ToolOutput, ToolError> {
        let inputs = Values::new().with("image", Value::Image(surface()?));
        execute(tool().as_ref(), &inputs, params)
    }

    fn small() -> Params {
        Params::new()
            .with("window", ParamValue::Integer(15))
            .with("min_area", ParamValue::Integer(3))
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn a_dent_and_a_scratch_are_found_and_a_stray_pixel_is_noise() -> Result<(), ToolError> {
        let output = find(&small())?;
        assert_eq!(output.values.integer("count")?, 2);
        assert_eq!(output.values.flag("found"), Ok(true));
        let flaws = output.values.list("flaws")?;
        let Some(Value::Blob(first)) = flaws.first() else {
            return Err(ToolError::Failed("no flaw".to_owned()));
        };
        // The scratch is larger (8 pixels) than the dent (9 pixels)? The dent: 9, so it is first.
        assert_eq!(first.area, 9.0);
        assert_eq!(first.bounding_box, Rect::axis_aligned(5.0, 5.0, 3.0, 3.0));
        assert_eq!(output.values.number("area")?, 17.0);
        assert_eq!(output.overlay.len(), 2);
        Ok(())
    }

    #[test]
    fn the_polarity_chooses_dark_or_bright_flaws() -> Result<(), ToolError> {
        let dark = small().with("polarity", ParamValue::Choice("dark".to_owned()));
        assert_eq!(find(&dark)?.values.integer("count")?, 1);
        let bright = small().with("polarity", ParamValue::Choice("bright".to_owned()));
        assert_eq!(find(&bright)?.values.integer("count")?, 1);
        Ok(())
    }

    #[test]
    fn a_flat_surface_and_a_too_high_threshold_have_no_flaw() -> Result<(), ToolError> {
        let flat = Image::from_u8(20, 20, Layout::Mono, vec![90; 400])?;
        let inputs = Values::new().with("image", Value::Image(flat));
        let output = execute(tool().as_ref(), &inputs, &Params::new())?;
        assert_eq!(output.values.integer("count")?, 0);
        assert_eq!(output.values.flag("found"), Ok(false));
        let blunt = small().with("threshold", ParamValue::Integer(255));
        assert_eq!(find(&blunt)?.values.flag("found"), Ok(false));
        Ok(())
    }

    #[test]
    fn a_window_smaller_than_the_flaw_hides_it_in_its_own_model() -> Result<(), ToolError> {
        // A 3x3 dent in a 3-pixel window is its own surface: its centre looks normal.
        let tiny = small().with("window", ParamValue::Integer(3));
        let count = find(&tiny)?.values.integer("count")?;
        let normal = find(&small())?.values.integer("count")?;
        assert!(count <= normal);
        Ok(())
    }

    #[test]
    fn an_even_window_is_used_as_the_next_odd_number() -> Result<(), ToolError> {
        let even = small().with("window", ParamValue::Integer(14));
        let odd = small().with("window", ParamValue::Integer(15));
        assert_eq!(
            find(&even)?.values.get("flaws"),
            find(&odd)?.values.get("flaws")
        );
        Ok(())
    }
}

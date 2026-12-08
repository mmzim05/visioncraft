//! Blob: finds connected groups of pixels and measures them.

use std::sync::Arc;

use image::Luma;
use imageproc::region_labelling::{Connectivity, connected_components};
use tool_api::{
    Blob, Descriptor, Environment, FnTool, IntKind, OverlayItem, OverlayRole, OverlayShape,
    ParamKind, ParamSpec, ParamValue, Params, Point, PortSpec, PortType, Rect, Region, SheetCell,
    Tool, ToolError, ToolOutput, Value, Values,
};
use vision_gpu::Gpu;
use vision_ops::to_gray8;

/// The tool id.
pub const ID: &str = "vision.blob";

fn descriptor() -> Descriptor {
    let choice = |name: &str, label: &str, options: &[&str]| ParamSpec {
        name: name.to_owned(),
        label: label.to_owned(),
        kind: ParamKind::Choice {
            options: options.iter().map(|o| (*o).to_owned()).collect(),
        },
        default: ParamValue::Choice(options[0].to_owned()),
    };
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Blob".to_owned(),
        category: "Measurement".to_owned(),
        keywords: [
            "connected components",
            "particle",
            "area",
            "centroid",
            "count objects",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![
            PortSpec::required("blobs", PortType::List(Box::new(PortType::Blob))),
            PortSpec::required("count", PortType::Integer(IntKind::DInt)),
        ],
        params: vec![
            choice("polarity", "Blobs are", &["bright", "dark"]),
            choice("connectivity", "Neighbours", &["8", "4"]),
            ParamSpec {
                name: "threshold".to_owned(),
                label: "Threshold (0 to 255)".to_owned(),
                kind: ParamKind::Integer { min: 0, max: 255 },
                default: ParamValue::Integer(128),
            },
            ParamSpec {
                name: "min_area".to_owned(),
                label: "Smallest area (pixels)".to_owned(),
                kind: ParamKind::Integer {
                    min: 1,
                    max: 100_000_000,
                },
                default: ParamValue::Integer(1),
            },
        ],
        sheet: vec![SheetCell {
            output: "count".to_owned(),
            label: "Blobs".to_owned(),
            dx: 1,
            dy: 0,
        }],
        changelog: "First version. Pixels above the threshold (bright) or at or below it (dark) \
                    form blobs. Blobs come largest first. The perimeter counts the pixels on a \
                    blob's border."
            .to_owned(),
    }
}

#[derive(Default, Clone)]
struct Accumulator {
    area: u64,
    sum_x: f64,
    sum_y: f64,
    min_x: u32,
    min_y: u32,
    max_x: u32,
    max_y: u32,
    border: u64,
}

/// The measurements of every connected set of foreground pixels, in the order of their first
/// pixel, found on the CPU.
fn sets_on_cpu(inputs: &Values, params: &Params) -> Result<Vec<Accumulator>, ToolError> {
    let gray = to_gray8(inputs.image("image")?)?;
    let level = u8::try_from(params.integer("threshold")?)
        .map_err(|_| ToolError::Failed("threshold out of range".to_owned()))?;
    let dark = params.text("polarity")? == "dark";
    let foreground = |value: u8| if dark { value <= level } else { value > level };
    let (width, height) = gray.dimensions();
    let mut binary = image::GrayImage::new(width, height);
    for (x, y, pixel) in gray.enumerate_pixels() {
        binary.put_pixel(x, y, Luma([if foreground(pixel.0[0]) { 255 } else { 0 }]));
    }
    let connectivity = if params.text("connectivity")? == "4" {
        Connectivity::Four
    } else {
        Connectivity::Eight
    };
    let labels = connected_components(&binary, connectivity, Luma([0u8]));
    let mut found: std::collections::BTreeMap<u32, Accumulator> = std::collections::BTreeMap::new();
    let label_at = |x: i64, y: i64| -> u32 {
        if x < 0 || y < 0 || x >= i64::from(width) || y >= i64::from(height) {
            0
        } else {
            labels.get_pixel(x as u32, y as u32).0[0]
        }
    };
    for (x, y, pixel) in labels.enumerate_pixels() {
        let label = pixel.0[0];
        if label == 0 {
            continue;
        }
        let entry = found.entry(label).or_insert_with(|| Accumulator {
            min_x: u32::MAX,
            min_y: u32::MAX,
            ..Accumulator::default()
        });
        entry.area += 1;
        entry.sum_x += f64::from(x) + 0.5;
        entry.sum_y += f64::from(y) + 0.5;
        entry.min_x = entry.min_x.min(x);
        entry.min_y = entry.min_y.min(y);
        entry.max_x = entry.max_x.max(x);
        entry.max_y = entry.max_y.max(y);
        let (cx, cy) = (i64::from(x), i64::from(y));
        let on_border = [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .iter()
            .any(|(dx, dy)| label_at(cx + dx, cy + dy) != label);
        if on_border {
            entry.border += 1;
        }
    }
    Ok(found.into_values().collect())
}

/// The same measurements, found on the GPU.
fn sets_on_gpu(gpu: &Gpu, inputs: &Values, params: &Params) -> Result<Vec<Accumulator>, ToolError> {
    let level = u8::try_from(params.integer("threshold")?)
        .map_err(|_| ToolError::Failed("threshold out of range".to_owned()))?;
    let gray = gpu.to_gray(&gpu.input(inputs, "image")?)?;
    let found = gpu.blobs(
        &gray,
        level,
        params.text("polarity")? == "dark",
        params.text("connectivity")? != "4",
    )?;
    Ok(found
        .into_iter()
        .map(|blob| Accumulator {
            area: blob.area,
            sum_x: blob.sum_x,
            sum_y: blob.sum_y,
            min_x: blob.min_x,
            min_y: blob.min_y,
            max_x: blob.max_x,
            max_y: blob.max_y,
            border: blob.border,
        })
        .collect())
}

fn run(
    inputs: &Values,
    params: &Params,
    environment: &dyn Environment,
) -> Result<ToolOutput, ToolError> {
    // The GPU first; anything it cannot do (another pixel format, a lost device) runs on the CPU.
    let found = match Gpu::from_environment(environment) {
        Some(gpu) => sets_on_gpu(gpu, inputs, params).or_else(|_| sets_on_cpu(inputs, params))?,
        None => sets_on_cpu(inputs, params)?,
    };
    let min_area = u64::try_from(params.integer("min_area")?).unwrap_or(1);
    let mut blobs: Vec<Blob> = found
        .iter()
        .filter(|blob| blob.area >= min_area)
        .map(|blob| {
            let (w, h) = (
                f64::from(blob.max_x - blob.min_x + 1),
                f64::from(blob.max_y - blob.min_y + 1),
            );
            Blob {
                area: blob.area as f64,
                center: Point::new(blob.sum_x / blob.area as f64, blob.sum_y / blob.area as f64),
                bounding_box: Rect::axis_aligned(
                    f64::from(blob.min_x),
                    f64::from(blob.min_y),
                    w,
                    h,
                ),
                perimeter: blob.border as f64,
            }
        })
        .collect();
    blobs.sort_by(|a, b| b.area.total_cmp(&a.area));
    let overlay = blobs
        .iter()
        .map(|blob| {
            OverlayItem::new(
                OverlayRole::Found,
                OverlayShape::Region(Region::Rect(blob.bounding_box)),
            )
        })
        .collect();
    let count = i128::try_from(blobs.len()).unwrap_or(i128::MAX);
    let items = blobs.into_iter().map(Value::Blob).collect();
    Ok(ToolOutput {
        values: Values::new()
            .with("blobs", Value::list(PortType::Blob, items))
            .with("count", Value::integer(IntKind::DInt, count)?),
        overlay,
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

    /// 8 x 4, two bright blobs: a 2x2 square at x 1..3 and a 3x1 bar at x 5..8.
    fn scene() -> Result<Image, ToolError> {
        let mut pixels = vec![0u8; 32];
        for (x, y) in [(1, 0), (2, 0), (1, 1), (2, 1), (5, 3), (6, 3), (7, 3)] {
            pixels[y * 8 + x] = 255;
        }
        Image::from_u8(8, 4, Layout::Mono, pixels)
    }

    fn find(params: &Params) -> Result<ToolOutput, ToolError> {
        let inputs = Values::new().with("image", Value::Image(scene()?));
        execute(tool().as_ref(), &inputs, params)
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn blobs_are_measured_and_sorted_by_area() -> Result<(), ToolError> {
        let output = find(&Params::new())?;
        assert_eq!(output.values.integer("count")?, 2);
        let blobs = output.values.list("blobs")?;
        let Some(Value::Blob(first)) = blobs.first() else {
            return Err(ToolError::Failed("no blob".to_owned()));
        };
        assert_eq!(first.area, 4.0);
        assert_eq!(first.center, Point::new(2.0, 1.0));
        assert_eq!(first.bounding_box, Rect::axis_aligned(1.0, 0.0, 2.0, 2.0));
        assert_eq!(first.perimeter, 4.0);
        let Some(Value::Blob(second)) = blobs.get(1) else {
            return Err(ToolError::Failed("no blob".to_owned()));
        };
        assert_eq!(second.area, 3.0);
        assert_eq!(output.overlay.len(), 2);
        Ok(())
    }

    #[test]
    fn small_blobs_are_dropped_and_dark_blobs_are_found() -> Result<(), ToolError> {
        let params = Params::new().with("min_area", ParamValue::Integer(4));
        assert_eq!(find(&params)?.values.integer("count")?, 1);
        let dark = Params::new().with("polarity", ParamValue::Choice("dark".to_owned()));
        // The background is one connected dark blob (8-connected).
        assert_eq!(find(&dark)?.values.integer("count")?, 1);
        Ok(())
    }

    #[test]
    fn four_connectivity_splits_diagonal_pixels() -> Result<(), ToolError> {
        let mut pixels = vec![0u8; 9];
        pixels[0] = 255;
        pixels[4] = 255;
        let image = Image::from_u8(3, 3, Layout::Mono, pixels)?;
        let inputs = Values::new().with("image", Value::Image(image));
        let eight = execute(tool().as_ref(), &inputs, &Params::new())?;
        assert_eq!(eight.values.integer("count")?, 1);
        let four = Params::new().with("connectivity", ParamValue::Choice("4".to_owned()));
        assert_eq!(
            execute(tool().as_ref(), &inputs, &four)?
                .values
                .integer("count")?,
            2
        );
        Ok(())
    }

    #[test]
    fn the_gpu_gives_the_cpu_result() -> Result<(), Box<dyn std::error::Error>> {
        let env = vision_gpu::GpuOnly::software()?;
        // The synthetic scene and a real photograph, at several thresholds.
        let (width, height, pixels) = testkit::real_gray("coins.jpg", 640);
        let photo = Image::from_u8(width, height, Layout::Mono, pixels)?;
        let pictures = [testkit::scene(), testkit::binary_scene(), photo];
        for picture in &pictures {
            for (polarity, connectivity, threshold, min_area) in [
                ("bright", "8", 128, 1),
                ("dark", "8", 100, 5),
                ("bright", "4", 90, 1),
                ("dark", "4", 140, 20),
            ] {
                let params = Params::new()
                    .with("polarity", ParamValue::Choice(polarity.to_owned()))
                    .with("connectivity", ParamValue::Choice(connectivity.to_owned()))
                    .with("threshold", ParamValue::Integer(threshold))
                    .with("min_area", ParamValue::Integer(min_area));
                for inputs in vision_gpu::testing::pictures(env.gpu(), "image", picture)? {
                    let cpu = tool_api::execute(tool().as_ref(), &inputs, &params)?;
                    let gpu = tool_api::execute_in(tool().as_ref(), &inputs, &params, &env)?;
                    assert_eq!(
                        cpu.values.integer("count")?,
                        gpu.values.integer("count")?,
                        "{polarity} {connectivity} {threshold}"
                    );
                    assert_eq!(
                        cpu.values.get("blobs"),
                        gpu.values.get("blobs"),
                        "{polarity} {connectivity} {threshold}"
                    );
                }
            }
        }
        vision_gpu::testing::assert_gpu_was_clean(env.gpu())?;
        Ok(())
    }
}

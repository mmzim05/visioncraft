//! Find line: scans for edges and fits a line through them, ignoring outliers.

use std::sync::Arc;

use tool_api::{
    Descriptor, Environment, FnTool, IntKind, OverlayItem, OverlayRole, OverlayShape, ParamKind,
    ParamSpec, ParamValue, Params, PortSpec, PortType, Rect, Region, SheetCell, Tool, ToolError,
    ToolOutput, Value, Values,
};
use vision_gpu::Gpu;
use vision_ops::{
    EdgeSearch, Pick, Polarity, Profiler, edge_points_in_rect, rect_of, robust_line, to_gray8,
};

/// The tool id.
pub const ID: &str = "vision.find-line";

fn choice(name: &str, label: &str, options: &[&str], default: &str) -> ParamSpec {
    ParamSpec {
        name: name.to_owned(),
        label: label.to_owned(),
        kind: ParamKind::Choice {
            options: options.iter().map(|option| (*option).to_owned()).collect(),
        },
        default: ParamValue::Choice(default.to_owned()),
    }
}

fn number(name: &str, label: &str, min: f64, max: f64, default: f64) -> ParamSpec {
    ParamSpec {
        name: name.to_owned(),
        label: label.to_owned(),
        kind: ParamKind::Number { min, max },
        default: ParamValue::Number(default),
    }
}

fn integer(name: &str, label: &str, min: i64, max: i64, default: i64) -> ParamSpec {
    ParamSpec {
        name: name.to_owned(),
        label: label.to_owned(),
        kind: ParamKind::Integer { min, max },
        default: ParamValue::Integer(default),
    }
}

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Find line".to_owned(),
        category: "Measurement".to_owned(),
        keywords: ["straight edge", "ransac", "line fit", "edge line", "align"]
            .map(str::to_owned)
            .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![
            PortSpec::required("found", PortType::Bool),
            PortSpec::optional("line", PortType::Line),
            PortSpec::optional("rms", PortType::LReal),
            PortSpec::required("points", PortType::List(Box::new(PortType::Point))),
            PortSpec::required("used", PortType::Integer(IntKind::DInt)),
        ],
        params: vec![
            ParamSpec {
                name: "region".to_owned(),
                label: "Region (the scans run along its x axis)".to_owned(),
                kind: ParamKind::Region,
                default: ParamValue::Region(Region::Rect(Rect::axis_aligned(
                    10.0, 10.0, 80.0, 60.0,
                ))),
            },
            integer("lines", "Scan lines", 2, 500, 25),
            choice("polarity", "Edges", &["any", "rising", "falling"], "any"),
            choice("pick", "Keep", &["first", "last", "strongest"], "strongest"),
            number("contrast", "Smallest step (0 to 255)", 0.0, 255.0, 20.0),
            integer("smoothing", "Smoothing (samples)", 1, 20, 2),
            number("tolerance", "Outlier distance (pixels)", 0.1, 50.0, 1.5),
            integer("min_points", "Fewest points for a line", 2, 500, 5),
        ],
        sheet: vec![
            SheetCell {
                output: "found".to_owned(),
                label: "Found".to_owned(),
                dx: 1,
                dy: 0,
            },
            SheetCell {
                output: "rms".to_owned(),
                label: "Fit error".to_owned(),
                dx: 1,
                dy: 1,
            },
        ],
        changelog:
            "First version. Edge points from parallel scan lines, then a line fitted to the \
                    points that agree (RANSAC). Finding no line is a result (found is false), not \
                    a failure. points are the points the line was fitted to."
                .to_owned(),
    }
}

fn run(
    inputs: &Values,
    params: &Params,
    environment: &dyn Environment,
) -> Result<ToolOutput, ToolError> {
    // The GPU when the image is already there: copying a picture in to sample a few thousand
    // points would cost more than the CPU takes. Otherwise, or if the GPU fails, the CPU.
    if let Some(gpu) = Gpu::from_environment(environment) {
        if inputs.device_image("image")?.is_some() {
            let profiler = gpu
                .input(inputs, "image")
                .and_then(|image| Ok(gpu.profiler(&image)?));
            if let Ok(output) = profiler.and_then(|source| measure(params, &source)) {
                return Ok(output);
            }
        }
    }
    measure(params, &to_gray8(inputs.image("image")?)?)
}

fn measure(params: &Params, source: &dyn Profiler) -> Result<ToolOutput, ToolError> {
    let rect = rect_of(params.region("region")?)?;
    let search = EdgeSearch {
        polarity: Polarity::from_name(params.text("polarity")?),
        pick: Pick::from_name(params.text("pick")?),
        smoothing: usize::try_from(params.integer("smoothing")?).unwrap_or(1),
        contrast: params.number("contrast")?,
    };
    let lines = usize::try_from(params.integer("lines")?).unwrap_or(2);
    let scanned = edge_points_in_rect(source, &rect, lines, &search)?;
    let minimum = usize::try_from(params.integer("min_points")?).unwrap_or(2);
    let fitted = robust_line(&scanned, params.number("tolerance")?)
        .filter(|(_, _, used)| used.len() >= minimum);
    let mut overlay = vec![OverlayItem::new(
        OverlayRole::Search,
        OverlayShape::Region(Region::Rect(rect)),
    )];
    let mut values = Values::new();
    match fitted {
        Some((line, rms, used)) => {
            overlay.extend(
                used.iter()
                    .map(|p| OverlayItem::new(OverlayRole::Info, OverlayShape::Point(*p))),
            );
            overlay.push(OverlayItem::new(
                OverlayRole::Found,
                OverlayShape::Line(line),
            ));
            values.insert("found", Value::Bool(true));
            values.insert("line", Value::Line(line));
            values.insert("rms", Value::LReal(rms));
            values.insert(
                "used",
                Value::integer(IntKind::DInt, i128::try_from(used.len()).unwrap_or(0))?,
            );
            values.insert("points", Value::points(&used));
        }
        None => {
            values.insert("found", Value::Bool(false));
            values.insert("used", Value::integer(IntKind::DInt, 0)?);
            values.insert("points", Value::points(&[]));
        }
    }
    Ok(ToolOutput { values, overlay })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::with_accelerator(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::{Image, Layout, execute};

    use super::*;

    /// 40 x 40: the edge of a bright area, tilted 10 degrees from vertical.
    fn tilted() -> Result<Image, ToolError> {
        let slope = 10.0_f64.to_radians().tan();
        let pixels = (0..1600)
            .map(|i| {
                let (x, y) = (f64::from(i % 40) + 0.5, f64::from(i / 40) + 0.5);
                let edge_x = 12.0 + slope * (y - 20.0);
                if x >= edge_x { 220 } else { 20 }
            })
            .collect();
        Image::from_u8(40, 40, Layout::Mono, pixels)
    }

    fn find(image: Image, extra: Params) -> Result<ToolOutput, ToolError> {
        let region = Region::Rect(Rect::axis_aligned(0.0, 0.0, 40.0, 40.0));
        let params = extra.with("region", ParamValue::Region(region));
        execute(
            tool().as_ref(),
            &Values::new().with("image", Value::Image(image)),
            &params,
        )
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn a_tilted_edge_gives_its_angle() -> Result<(), ToolError> {
        let output = find(tilted()?, Params::new())?;
        assert_eq!(output.values.flag("found"), Ok(true));
        let line = output.values.line("line")?;
        // Direction of the line, folded to 0..180: 10 degrees off vertical is 80 or 100.
        let angle = line.angle_deg().rem_euclid(180.0);
        assert!(
            (angle - 80.0).abs() < 1.0 || (angle - 100.0).abs() < 1.0,
            "{angle}"
        );
        assert!(output.values.number("rms")? < 0.3);
        Ok(())
    }

    #[test]
    fn a_flat_image_finds_no_line_without_failing() -> Result<(), ToolError> {
        let flat = Image::from_u8(40, 40, Layout::Mono, vec![90; 1600])?;
        let output = find(flat, Params::new())?;
        assert_eq!(output.values.flag("found"), Ok(false));
        assert!(output.values.get("line").is_none());
        assert_eq!(output.values.integer("used")?, 0);
        Ok(())
    }

    /// The coin photograph as an image on the host and the same one on the GPU.
    fn coin_photo(gpu: &vision_gpu::Gpu) -> Result<(Values, Values), Box<dyn std::error::Error>> {
        let (width, height, pixels) = testkit::real_gray("coins.jpg", 640);
        let image = tool_api::Image::from_u8(width, height, tool_api::Layout::Mono, pixels)?;
        Ok((
            Values::new().with("image", Value::Image(image.clone())),
            Values::new().with("image", vision_gpu::Gpu::value(gpu.upload(&image)?)),
        ))
    }

    #[test]
    fn the_gpu_gives_the_cpu_result_on_a_real_photo() -> Result<(), Box<dyn std::error::Error>> {
        let env = vision_gpu::GpuOnly::software()?;
        let (host, device) = coin_photo(env.gpu())?;
        let params = Params::new()
            .with(
                "region",
                ParamValue::Region(Region::Rect(tool_api::Rect::axis_aligned(
                    0.0, 150.0, 90.0, 120.0,
                ))),
            )
            .with("lines", ParamValue::Integer(12))
            .with("contrast", ParamValue::Number(15.0));
        let cpu = tool_api::execute(tool().as_ref(), &host, &params)?;
        // The image is on the GPU, so the edges are measured there.
        let gpu = tool_api::execute_in(tool().as_ref(), &device, &params, &env)?;
        assert_eq!(cpu.values.flag("found"), Ok(true));
        assert_eq!(gpu.values.flag("found"), Ok(true));
        let (a, b) = (cpu.values.line("line")?, gpu.values.line("line")?);
        assert!(
            a.a.distance_to(b.a) < 0.3 && a.b.distance_to(b.b) < 0.3,
            "{a:?} {b:?}"
        );
        vision_gpu::testing::assert_gpu_was_clean(env.gpu())?;
        Ok(())
    }
}

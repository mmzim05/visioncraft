//! Edge points: scans many parallel lines and reports the edge each one finds.

use std::sync::Arc;

use tool_api::{
    Descriptor, Environment, FnTool, IntKind, OverlayItem, OverlayRole, OverlayShape, ParamKind,
    ParamSpec, ParamValue, Params, PortSpec, PortType, Rect, Region, SheetCell, Tool, ToolError,
    ToolOutput, Value, Values,
};
use vision_gpu::Gpu;
use vision_ops::{EdgeSearch, Pick, Polarity, Profiler, edge_points_in_rect, rect_of, to_gray8};

/// The tool id.
pub const ID: &str = "vision.edge-points";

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
        name: "Edge points".to_owned(),
        category: "Measurement".to_owned(),
        keywords: ["edge", "contour", "boundary", "scan lines"]
            .map(str::to_owned)
            .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![
            PortSpec::required("points", PortType::List(Box::new(PortType::Point))),
            PortSpec::required("count", PortType::Integer(IntKind::DInt)),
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
            integer("lines", "Scan lines", 1, 500, 20),
            choice("polarity", "Edges", &["any", "rising", "falling"], "any"),
            choice("pick", "Keep", &["first", "last", "strongest"], "first"),
            number("contrast", "Smallest step (0 to 255)", 0.0, 255.0, 20.0),
            integer("smoothing", "Smoothing (samples)", 1, 20, 2),
        ],
        sheet: vec![SheetCell {
            output: "count".to_owned(),
            label: "Points".to_owned(),
            dx: 1,
            dy: 0,
        }],
        changelog:
            "First version. Scan lines run along the rectangle's x axis, spread evenly over \
                    its height. A line with no edge gives no point."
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
    let lines = usize::try_from(params.integer("lines")?).unwrap_or(1);
    let points = edge_points_in_rect(source, &rect, lines, &search)?;
    let mut overlay = vec![OverlayItem::new(
        OverlayRole::Search,
        OverlayShape::Region(Region::Rect(rect)),
    )];
    overlay.extend(
        points
            .iter()
            .map(|p| OverlayItem::new(OverlayRole::Found, OverlayShape::Point(*p))),
    );
    Ok(ToolOutput {
        values: Values::new().with("points", Value::points(&points)).with(
            "count",
            Value::integer(IntKind::DInt, i128::try_from(points.len()).unwrap_or(0))?,
        ),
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

    fn step() -> Result<Image, ToolError> {
        Image::from_u8(
            20,
            10,
            Layout::Mono,
            (0..200)
                .map(|i| if i % 20 >= 8 { 180 } else { 20 })
                .collect(),
        )
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn every_scan_line_finds_the_vertical_edge() -> Result<(), ToolError> {
        let inputs = Values::new().with("image", Value::Image(step()?));
        let region = Region::Rect(Rect::axis_aligned(0.0, 0.0, 20.0, 10.0));
        let params = Params::new()
            .with("region", ParamValue::Region(region))
            .with("lines", ParamValue::Integer(5));
        let output = execute(tool().as_ref(), &inputs, &params)?;
        assert_eq!(output.values.integer("count")?, 5);
        for point in output.values.points("points")? {
            assert!((point.x - 8.0).abs() < 0.2, "{point:?}");
        }
        Ok(())
    }

    #[test]
    fn a_flat_image_gives_no_points() -> Result<(), ToolError> {
        let flat = Image::from_u8(20, 10, Layout::Mono, vec![100; 200])?;
        let inputs = Values::new().with("image", Value::Image(flat));
        let region = Region::Rect(Rect::axis_aligned(0.0, 0.0, 20.0, 10.0));
        let params = Params::new().with("region", ParamValue::Region(region));
        let output = execute(tool().as_ref(), &inputs, &params)?;
        assert_eq!(output.values.integer("count")?, 0);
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
        assert!(
            cpu.values.integer("count")? >= 6,
            "the test region must cross an edge"
        );
        assert_eq!(cpu.values.integer("count")?, gpu.values.integer("count")?);
        for (x, y) in cpu
            .values
            .points("points")?
            .iter()
            .zip(gpu.values.points("points")?)
        {
            assert!(x.distance_to(y) < 0.05, "{x:?} {y:?}");
        }
        vision_gpu::testing::assert_gpu_was_clean(env.gpu())?;
        Ok(())
    }
}

//! Caliper: finds edges along a line inside a rotated rectangle.

use std::sync::Arc;

use tool_api::{
    Descriptor, Edge, Environment, FnTool, IntKind, OverlayItem, OverlayRole, OverlayShape,
    ParamKind, ParamSpec, ParamValue, Params, Point, PortSpec, PortType, Rect, Region, SheetCell,
    Tool, ToolError, ToolOutput, Value, Values,
};
use vision_gpu::Gpu;
use vision_ops::{Polarity, Profiler, find_edges, rect_axes, rect_of, rect_profile, to_gray8};

/// The tool id.
pub const ID: &str = "vision.caliper";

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
        name: "Caliper".to_owned(),
        category: "Measurement".to_owned(),
        keywords: ["edge", "width", "distance", "gap", "measure", "1d"]
            .map(str::to_owned)
            .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![
            PortSpec::required("edges", PortType::List(Box::new(PortType::Edge))),
            PortSpec::required("count", PortType::Integer(IntKind::DInt)),
            PortSpec::optional("width", PortType::LReal),
        ],
        params: vec![
            ParamSpec {
                name: "region".to_owned(),
                label: "Region (the scan runs along its x axis)".to_owned(),
                kind: ParamKind::Region,
                default: ParamValue::Region(Region::Rect(Rect::axis_aligned(
                    20.0, 20.0, 60.0, 20.0,
                ))),
            },
            choice("polarity", "Edges", &["any", "rising", "falling"], "any"),
            number("contrast", "Smallest step (0 to 255)", 0.0, 255.0, 20.0),
            integer("smoothing", "Smoothing (samples)", 1, 20, 2),
            integer("max_edges", "Most edges to report", 1, 100, 10),
        ],
        sheet: vec![
            SheetCell {
                output: "count".to_owned(),
                label: "Edges".to_owned(),
                dx: 1,
                dy: 0,
            },
            SheetCell {
                output: "width".to_owned(),
                label: "Width".to_owned(),
                dx: 1,
                dy: 1,
            },
        ],
        changelog:
            "First version. Averages the brightness across the rectangle, finds steps along \
                    its x axis with sub-pixel accuracy, strongest first when there are more than \
                    the maximum. Edges come in scan order. width is the distance between the \
                    first two edges, when there are two."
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
    let (profile, step) = rect_profile(source, &rect)?;
    let smoothing = usize::try_from(params.integer("smoothing")?).unwrap_or(1);
    let polarity = Polarity::from_name(params.text("polarity")?);
    let mut found = find_edges(
        &profile,
        smoothing,
        params.number("contrast")?,
        polarity,
        step,
    );
    let limit = usize::try_from(params.integer("max_edges")?).unwrap_or(1);
    if found.len() > limit {
        found.sort_by(|a, b| b.strength.total_cmp(&a.strength));
        found.truncate(limit);
        found.sort_by(|a, b| a.position.total_cmp(&b.position));
    }
    let (origin, along, across) = rect_axes(&rect);
    let middle = rect.height / 2.0;
    let edges: Vec<Edge> = found
        .iter()
        .map(|edge| Edge {
            position: Point::new(
                origin.x + along.x * edge.position + across.x * middle,
                origin.y + along.y * edge.position + across.y * middle,
            ),
            strength: edge.strength,
            rising: edge.rising,
        })
        .collect();
    let mut overlay = vec![OverlayItem::new(
        OverlayRole::Search,
        OverlayShape::Region(Region::Rect(rect)),
    )];
    overlay.extend(
        edges
            .iter()
            .map(|edge| OverlayItem::new(OverlayRole::Found, OverlayShape::Point(edge.position))),
    );
    let mut values = Values::new()
        .with(
            "count",
            Value::integer(IntKind::DInt, i128::try_from(edges.len()).unwrap_or(0))?,
        )
        .with(
            "edges",
            Value::list(
                PortType::Edge,
                edges.iter().copied().map(Value::Edge).collect(),
            ),
        );
    if let [first, second, ..] = found.as_slice() {
        values.insert("width", Value::LReal(second.position - first.position));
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

    /// 30 x 10: dark, a bright bar from x = 10 to 20, dark again.
    fn bar() -> Result<Image, ToolError> {
        let pixels = (0..300)
            .map(|i| {
                if (10..20).contains(&(i % 30)) {
                    200
                } else {
                    10
                }
            })
            .collect();
        Image::from_u8(30, 10, Layout::Mono, pixels)
    }

    fn measure(params: Params) -> Result<ToolOutput, ToolError> {
        let inputs = Values::new().with("image", Value::Image(bar()?));
        let region = Region::Rect(Rect::axis_aligned(0.0, 2.0, 30.0, 6.0));
        execute(
            tool().as_ref(),
            &inputs,
            &params.with("region", ParamValue::Region(region)),
        )
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn a_bar_gives_two_edges_and_its_width() -> Result<(), ToolError> {
        let output = measure(Params::new())?;
        assert_eq!(output.values.integer("count")?, 2);
        let width = output.values.number("width")?;
        assert!((width - 10.0).abs() < 0.2, "{width}");
        let edges = output.values.list("edges")?;
        let Some(Value::Edge(first)) = edges.first() else {
            return Err(ToolError::Failed("no edge".to_owned()));
        };
        assert!(
            first.rising && (first.position.x - 10.0).abs() < 0.2,
            "{first:?}"
        );
        assert!((first.position.y - 5.0).abs() < 1e-9);
        assert_eq!(output.overlay.len(), 3);
        Ok(())
    }

    #[test]
    fn polarity_and_the_edge_limit_apply() -> Result<(), ToolError> {
        let falling =
            measure(Params::new().with("polarity", ParamValue::Choice("falling".to_owned())))?;
        assert_eq!(falling.values.integer("count")?, 1);
        assert!(falling.values.get("width").is_none());
        let one = measure(Params::new().with("max_edges", ParamValue::Integer(1)))?;
        assert_eq!(one.values.integer("count")?, 1);
        Ok(())
    }

    #[test]
    fn a_region_that_is_not_a_rectangle_fails() -> Result<(), ToolError> {
        let inputs = Values::new().with("image", Value::Image(bar()?));
        let ring = Region::Ring {
            center: Point::new(10.0, 10.0),
            inner_radius: 1.0,
            outer_radius: 5.0,
        };
        let params = Params::new().with("region", ParamValue::Region(ring));
        assert!(execute(tool().as_ref(), &inputs, &params).is_err());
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
                    0.0, 190.0, 90.0, 20.0,
                ))),
            )
            .with("contrast", ParamValue::Number(15.0));
        let cpu = tool_api::execute(tool().as_ref(), &host, &params)?;
        // The image is on the GPU, so the edges are measured there.
        let gpu = tool_api::execute_in(tool().as_ref(), &device, &params, &env)?;
        assert!(
            cpu.values.integer("count")? >= 1,
            "the test region must cross an edge"
        );
        assert_eq!(cpu.values.integer("count")?, gpu.values.integer("count")?);
        let (a, b) = (cpu.values.list("edges")?, gpu.values.list("edges")?);
        for (x, y) in a.iter().zip(b) {
            let (Value::Edge(x), Value::Edge(y)) = (x, y) else {
                return Err("expected edges".into());
            };
            assert!(x.position.distance_to(y.position) < 0.05, "{x:?} {y:?}");
            assert_eq!(x.rising, y.rising);
        }
        vision_gpu::testing::assert_gpu_was_clean(env.gpu())?;
        Ok(())
    }
}

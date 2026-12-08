//! Find circle: scans outward from a center and fits a circle through the edges found.

use std::sync::Arc;

use tool_api::{
    Descriptor, Environment, FnTool, IntKind, OverlayItem, OverlayRole, OverlayShape, ParamKind,
    ParamSpec, ParamValue, Params, Point, PortSpec, PortType, Region, SheetCell, Tool, ToolError,
    ToolOutput, Value, Values,
};
use vision_gpu::Gpu;
use vision_ops::{
    EdgeSearch, Pick, Polarity, Profiler, edge_points_on_rays, ring_of, robust_circle, to_gray8,
};

/// The tool id.
pub const ID: &str = "vision.find-circle";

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
        name: "Find circle".to_owned(),
        category: "Measurement".to_owned(),
        keywords: ["hole", "disc", "round", "diameter", "radius", "ransac"]
            .map(str::to_owned)
            .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![
            PortSpec::required("found", PortType::Bool),
            PortSpec::optional("circle", PortType::Circle),
            PortSpec::optional("rms", PortType::LReal),
            PortSpec::required("points", PortType::List(Box::new(PortType::Point))),
            PortSpec::required("used", PortType::Integer(IntKind::DInt)),
        ],
        params: vec![
            ParamSpec {
                name: "region".to_owned(),
                label: "Search ring".to_owned(),
                kind: ParamKind::Region,
                default: ParamValue::Region(Region::Ring {
                    center: Point::new(50.0, 50.0),
                    inner_radius: 10.0,
                    outer_radius: 40.0,
                }),
            },
            integer("rays", "Rays", 3, 720, 36),
            choice(
                "polarity",
                "Edges (going outward)",
                &["any", "rising", "falling"],
                "any",
            ),
            choice("pick", "Keep", &["first", "last", "strongest"], "strongest"),
            number("contrast", "Smallest step (0 to 255)", 0.0, 255.0, 20.0),
            integer("smoothing", "Smoothing (samples)", 1, 20, 2),
            number("tolerance", "Outlier distance (pixels)", 0.1, 50.0, 1.5),
            integer("min_points", "Fewest points for a circle", 3, 720, 8),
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
        changelog: "First version. Rays from the ring's center between its radii, then a circle \
                    fitted to the points that agree (RANSAC). Finding no circle is a result \
                    (found is false), not a failure."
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
    let region = params.region("region")?;
    let (center, inner, outer) = ring_of(region)?;
    let search = EdgeSearch {
        polarity: Polarity::from_name(params.text("polarity")?),
        pick: Pick::from_name(params.text("pick")?),
        smoothing: usize::try_from(params.integer("smoothing")?).unwrap_or(1),
        contrast: params.number("contrast")?,
    };
    let rays = usize::try_from(params.integer("rays")?).unwrap_or(3);
    let scanned = edge_points_on_rays(source, center, inner, outer, rays, &search)?;
    let minimum = usize::try_from(params.integer("min_points")?).unwrap_or(3);
    let fitted = robust_circle(&scanned, params.number("tolerance")?)
        .filter(|(_, _, used)| used.len() >= minimum);
    let mut overlay = vec![OverlayItem::new(
        OverlayRole::Search,
        OverlayShape::Region(region.clone()),
    )];
    let mut values = Values::new();
    match fitted {
        Some((circle, rms, used)) => {
            overlay.extend(
                used.iter()
                    .map(|p| OverlayItem::new(OverlayRole::Info, OverlayShape::Point(*p))),
            );
            overlay.push(OverlayItem::new(
                OverlayRole::Found,
                OverlayShape::Circle(circle),
            ));
            values.insert("found", Value::Bool(true));
            values.insert("circle", Value::Circle(circle));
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

    /// 80 x 80: a bright disc of radius 20 centered at (42.5, 38).
    fn disc() -> Result<Image, ToolError> {
        let pixels = (0..6400)
            .map(|i| {
                let (x, y) = (f64::from(i % 80) + 0.5, f64::from(i / 80) + 0.5);
                if (x - 42.5).hypot(y - 38.0) <= 20.0 {
                    210
                } else {
                    30
                }
            })
            .collect();
        Image::from_u8(80, 80, Layout::Mono, pixels)
    }

    fn find(image: Image) -> Result<ToolOutput, ToolError> {
        let ring = Region::Ring {
            center: Point::new(40.0, 40.0),
            inner_radius: 6.0,
            outer_radius: 35.0,
        };
        let params = Params::new().with("region", ParamValue::Region(ring));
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
    fn a_disc_is_found_with_its_center_and_radius() -> Result<(), ToolError> {
        let output = find(disc()?)?;
        assert_eq!(output.values.flag("found"), Ok(true));
        let Some(Value::Circle(circle)) = output.values.get("circle") else {
            return Err(ToolError::Failed("no circle".to_owned()));
        };
        assert!((circle.radius - 20.0).abs() < 0.3, "{circle:?}");
        assert!(
            circle.center.distance_to(Point::new(42.5, 38.0)) < 0.3,
            "{circle:?}"
        );
        assert!(output.values.integer("used")? >= 30);
        Ok(())
    }

    #[test]
    fn nothing_to_find_is_not_a_failure() -> Result<(), ToolError> {
        let flat = Image::from_u8(80, 80, Layout::Mono, vec![60; 6400])?;
        let output = find(flat)?;
        assert_eq!(output.values.flag("found"), Ok(false));
        Ok(())
    }

    #[test]
    fn a_rectangle_region_is_refused() -> Result<(), ToolError> {
        let region = Region::Rect(tool_api::Rect::axis_aligned(0.0, 0.0, 10.0, 10.0));
        let params = Params::new().with("region", ParamValue::Region(region));
        let inputs = Values::new().with("image", Value::Image(disc()?));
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
                ParamValue::Region(Region::Ring {
                    center: tool_api::Point::new(230.0, 215.0),
                    inner_radius: 150.0,
                    outer_radius: 240.0,
                }),
            )
            .with("rays", ParamValue::Integer(48))
            .with("contrast", ParamValue::Number(10.0));
        let cpu = tool_api::execute(tool().as_ref(), &host, &params)?;
        // The image is on the GPU, so the edges are measured there.
        let gpu = tool_api::execute_in(tool().as_ref(), &device, &params, &env)?;
        assert_eq!(cpu.values.flag("found"), Ok(true));
        assert_eq!(gpu.values.flag("found"), Ok(true));
        let (Some(Value::Circle(a)), Some(Value::Circle(b))) =
            (cpu.values.get("circle"), gpu.values.get("circle"))
        else {
            return Err("expected circles".into());
        };
        assert!(
            a.center.distance_to(b.center) < 0.3 && (a.radius - b.radius).abs() < 0.3,
            "{a:?} {b:?}"
        );
        vision_gpu::testing::assert_gpu_was_clean(env.gpu())?;
        Ok(())
    }
}

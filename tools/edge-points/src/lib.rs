//! Edge points: scans many parallel lines and reports the edge each one finds.

use std::sync::Arc;

use tool_api::{
    Descriptor, FnTool, IntKind, OverlayItem, OverlayRole, OverlayShape, ParamKind, ParamSpec,
    ParamValue, Params, PortSpec, PortType, Rect, Region, SheetCell, Tool, ToolError, ToolOutput,
    Value, Values,
};
use vision_ops::{EdgeSearch, Pick, Polarity, edge_points_in_rect, rect_of, to_gray8};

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

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let gray = to_gray8(inputs.image("image")?)?;
    let rect = rect_of(params.region("region")?)?;
    let search = EdgeSearch {
        polarity: Polarity::from_name(params.text("polarity")?),
        pick: Pick::from_name(params.text("pick")?),
        smoothing: usize::try_from(params.integer("smoothing")?).unwrap_or(1),
        contrast: params.number("contrast")?,
    };
    let lines = usize::try_from(params.integer("lines")?).unwrap_or(1);
    let points = edge_points_in_rect(&gray, &rect, lines, &search);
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
    Arc::new(FnTool::new(descriptor(), run))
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
}

//! Region: defines a region of interest, moves it with a transform and measures it.

use std::sync::Arc;

use tool_api::{
    Descriptor, FnTool, OverlayItem, OverlayRole, OverlayShape, ParamKind, ParamSpec, ParamValue,
    Params, Point, PortSpec, PortType, Rect, Region, SheetCell, Tool, ToolError, ToolOutput, Value,
    Values,
};

/// The tool id.
pub const ID: &str = "vision.region";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Region".to_owned(),
        category: "Geometry".to_owned(),
        keywords: [
            "roi",
            "region of interest",
            "rectangle",
            "ellipse",
            "ring",
            "polygon",
            "mask",
            "area",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![PortSpec::optional("transform", PortType::Transform)],
        outputs: vec![
            PortSpec::required("region", PortType::Region),
            PortSpec::required("area", PortType::LReal),
            PortSpec::required("center", PortType::Point),
        ],
        params: vec![ParamSpec {
            name: "region".to_owned(),
            label: "Region".to_owned(),
            kind: ParamKind::Region,
            default: ParamValue::Region(Region::Rect(Rect::axis_aligned(0.0, 0.0, 100.0, 100.0))),
        }],
        sheet: vec![SheetCell {
            output: "area".to_owned(),
            label: "Area".to_owned(),
            dx: 1,
            dy: 0,
        }],
        changelog:
            "First version. Edit the region on the image; wire a transform in (from a fixture, \
                    say) to make it follow the part. area is in square pixels, or square world \
                    units after a calibration transform. center is the middle of the region's box \
                    (for a polygon, its centroid)."
                .to_owned(),
    }
}

fn area(region: &Region) -> f64 {
    match region {
        Region::Rect(rect) => rect.width * rect.height,
        Region::Ellipse(ellipse) => std::f64::consts::PI * ellipse.radius_x * ellipse.radius_y,
        Region::Ring {
            inner_radius,
            outer_radius,
            ..
        } => std::f64::consts::PI * (outer_radius.powi(2) - inner_radius.powi(2)),
        Region::Polygon(points) => {
            let doubled: f64 = points
                .iter()
                .zip(points.iter().cycle().skip(1))
                .map(|(a, b)| a.x * b.y - b.x * a.y)
                .sum();
            doubled.abs() / 2.0
        }
    }
}

fn center(region: &Region) -> Point {
    match region {
        Region::Rect(rect) => rect.center,
        Region::Ellipse(ellipse) => ellipse.center,
        Region::Ring { center, .. } => *center,
        Region::Polygon(points) => {
            let count = points.len().max(1) as f64;
            Point::new(
                points.iter().map(|p| p.x).sum::<f64>() / count,
                points.iter().map(|p| p.y).sum::<f64>() / count,
            )
        }
    }
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let region = params.region("region")?;
    let moved = match inputs.opt_transform("transform")? {
        Some(transform) => transform.apply_region(region),
        None => region.clone(),
    };
    Ok(ToolOutput {
        values: Values::new()
            .with("area", Value::LReal(area(&moved)))
            .with("center", Value::Point(center(&moved)))
            .with("region", Value::Region(moved.clone())),
        overlay: vec![OverlayItem::new(
            OverlayRole::Search,
            OverlayShape::Region(moved),
        )],
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::new(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::{Ellipse, Transform, execute};

    use super::*;

    fn measure(region: Region, transform: Option<Transform>) -> Result<ToolOutput, ToolError> {
        let mut inputs = Values::new();
        if let Some(transform) = transform {
            inputs.insert("transform", Value::Transform(transform));
        }
        execute(
            tool().as_ref(),
            &inputs,
            &Params::new().with("region", ParamValue::Region(region)),
        )
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn areas_of_every_shape() -> Result<(), ToolError> {
        let rect = measure(Region::Rect(Rect::axis_aligned(0.0, 0.0, 4.0, 5.0)), None)?;
        assert_eq!(rect.values.number("area")?, 20.0);
        assert_eq!(rect.values.point("center")?, Point::new(2.0, 2.5));
        let ellipse = Region::Ellipse(Ellipse {
            center: Point::new(0.0, 0.0),
            radius_x: 2.0,
            radius_y: 1.0,
            angle_deg: 0.0,
        });
        assert!(
            (measure(ellipse, None)?.values.number("area")? - 2.0 * std::f64::consts::PI).abs()
                < 1e-9
        );
        let ring = Region::Ring {
            center: Point::new(1.0, 1.0),
            inner_radius: 1.0,
            outer_radius: 2.0,
        };
        assert!(
            (measure(ring, None)?.values.number("area")? - 3.0 * std::f64::consts::PI).abs() < 1e-9
        );
        let triangle = Region::Polygon(vec![
            Point::new(0.0, 0.0),
            Point::new(4.0, 0.0),
            Point::new(0.0, 3.0),
        ]);
        assert_eq!(measure(triangle, None)?.values.number("area")?, 6.0);
        Ok(())
    }

    #[test]
    fn a_transform_moves_the_region() -> Result<(), ToolError> {
        let region = Region::Rect(Rect::axis_aligned(0.0, 0.0, 4.0, 4.0));
        let output = measure(region, Some(Transform::translation(10.0, 20.0)))?;
        assert_eq!(output.values.point("center")?, Point::new(12.0, 22.0));
        assert!(
            output
                .values
                .region("region")?
                .contains(Point::new(11.0, 21.0))
        );
        Ok(())
    }
}

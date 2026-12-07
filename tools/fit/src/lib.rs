//! Fit: finds the line or circle that best passes through a list of points.

use std::sync::Arc;

use tool_api::{
    Descriptor, FnTool, OverlayItem, OverlayRole, OverlayShape, ParamKind, ParamSpec, ParamValue,
    Params, PortSpec, PortType, Region, SheetCell, Tool, ToolError, ToolOutput, Value, Values,
};
use vision_ops::{fit_circle, fit_ellipse, fit_line};

/// The tool id.
pub const ID: &str = "vision.fit";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Fit".to_owned(),
        category: "Geometry".to_owned(),
        keywords: ["line", "circle", "least squares", "regression", "best fit"]
            .map(str::to_owned)
            .to_vec(),
        inputs: vec![PortSpec::required(
            "points",
            PortType::List(Box::new(PortType::Point)),
        )],
        outputs: vec![
            PortSpec::optional("line", PortType::Line),
            PortSpec::optional("circle", PortType::Circle),
            PortSpec::optional("ellipse", PortType::Ellipse),
            PortSpec::required("rms", PortType::LReal),
        ],
        params: vec![ParamSpec {
            name: "shape".to_owned(),
            label: "Shape".to_owned(),
            kind: ParamKind::Choice {
                options: ["line", "circle", "ellipse"].map(str::to_owned).to_vec(),
            },
            default: ParamValue::Choice("line".to_owned()),
        }],
        sheet: vec![SheetCell {
            output: "rms".to_owned(),
            label: "Fit error".to_owned(),
            dx: 1,
            dy: 0,
        }],
        changelog: "First version. Least squares line (any direction), circle and ellipse. Only the output \
                    for the chosen shape is set. The ellipse needs five points. rms is the root \
                    mean square distance of the points from the shape (first-order distance for \
                    the ellipse)."
            .to_owned(),
    }
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let points = inputs.points("points")?;
    let mut values = Values::new();
    let shape = params.text("shape")?;
    let (rms, overlay) = if shape == "ellipse" {
        let (ellipse, rms) = fit_ellipse(&points)
            .ok_or_else(|| ToolError::Failed("the points do not define an ellipse".to_owned()))?;
        values.insert("ellipse", Value::Ellipse(ellipse));
        (
            rms,
            OverlayItem::new(
                OverlayRole::Found,
                OverlayShape::Region(Region::Ellipse(ellipse)),
            ),
        )
    } else if shape == "circle" {
        let (circle, rms) = fit_circle(&points)
            .ok_or_else(|| ToolError::Failed("the points do not define a circle".to_owned()))?;
        values.insert("circle", Value::Circle(circle));
        (
            rms,
            OverlayItem::new(OverlayRole::Found, OverlayShape::Circle(circle)),
        )
    } else {
        let (line, rms) = fit_line(&points)
            .ok_or_else(|| ToolError::Failed("the points do not define a line".to_owned()))?;
        values.insert("line", Value::Line(line));
        (
            rms,
            OverlayItem::new(OverlayRole::Found, OverlayShape::Line(line)),
        )
    };
    values.insert("rms", Value::LReal(rms));
    Ok(ToolOutput {
        values,
        overlay: vec![overlay],
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::new(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::{Point, execute};

    use super::*;

    fn fit(shape: &str, points: &[Point]) -> Result<ToolOutput, ToolError> {
        let inputs = Values::new().with("points", Value::points(points));
        let params = Params::new().with("shape", ParamValue::Choice(shape.to_owned()));
        execute(tool().as_ref(), &inputs, &params)
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn a_line_is_fitted_and_only_the_line_output_is_set() -> Result<(), ToolError> {
        let points = [
            Point::new(0.0, 0.0),
            Point::new(5.0, 5.0),
            Point::new(10.0, 10.0),
        ];
        let output = fit("line", &points)?;
        let line = output.values.line("line")?;
        assert!((line.angle_deg() - 45.0).abs() < 1e-6);
        assert!(output.values.get("circle").is_none());
        assert!(output.values.number("rms")? < 1e-9);
        assert_eq!(output.overlay.len(), 1);
        Ok(())
    }

    #[test]
    fn a_circle_is_fitted() -> Result<(), ToolError> {
        let points = [
            Point::new(5.0, 0.0),
            Point::new(0.0, 5.0),
            Point::new(-5.0, 0.0),
            Point::new(0.0, -5.0),
        ];
        let output = fit("circle", &points)?;
        let Some(Value::Circle(circle)) = output.values.get("circle") else {
            return Err(ToolError::Failed("no circle".to_owned()));
        };
        assert!((circle.radius - 5.0).abs() < 1e-9);
        Ok(())
    }

    #[test]
    fn too_few_points_fail() {
        assert!(fit("line", &[Point::new(0.0, 0.0)]).is_err());
        assert!(fit("circle", &[Point::new(0.0, 0.0), Point::new(1.0, 1.0)]).is_err());
    }

    #[test]
    fn an_ellipse_is_fitted() -> Result<(), ToolError> {
        let points: Vec<Point> = (0..16)
            .map(|i| {
                let t = f64::from(i) * std::f64::consts::TAU / 16.0;
                Point::new(10.0 + 6.0 * t.cos(), 20.0 + 3.0 * t.sin())
            })
            .collect();
        let output = fit("ellipse", &points)?;
        let Some(Value::Ellipse(ellipse)) = output.values.get("ellipse") else {
            return Err(ToolError::Failed("no ellipse".to_owned()));
        };
        assert!((ellipse.radius_x - 6.0).abs() < 1e-6 && (ellipse.radius_y - 3.0).abs() < 1e-6);
        assert!(fit("ellipse", &points[..4]).is_err());
        Ok(())
    }
}

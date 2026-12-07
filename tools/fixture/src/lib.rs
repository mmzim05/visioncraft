//! Fixture: follows a part. Turns a found position and angle into a transform that moves
//! everything taught at the reference pose to the part's current pose.

use std::sync::Arc;

use tool_api::{
    Descriptor, FnTool, OverlayItem, OverlayRole, OverlayShape, ParamKind, ParamSpec, ParamValue,
    Params, Point, PortSpec, PortType, Tool, ToolError, ToolOutput, Transform, Value, Values,
};

/// The tool id.
pub const ID: &str = "vision.fixture";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Fixture".to_owned(),
        category: "Geometry".to_owned(),
        keywords: ["follow", "reference frame", "pose", "align", "locate part"]
            .map(str::to_owned)
            .to_vec(),
        inputs: vec![
            PortSpec::required("position", PortType::Point),
            PortSpec::optional("angle", PortType::LReal),
        ],
        outputs: vec![PortSpec::required("transform", PortType::Transform)],
        params: vec![
            ParamSpec {
                name: "reference_position".to_owned(),
                label: "Reference position".to_owned(),
                kind: ParamKind::Point,
                default: ParamValue::Point(Point::new(0.0, 0.0)),
            },
            ParamSpec {
                name: "reference_angle".to_owned(),
                label: "Reference angle (degrees)".to_owned(),
                kind: ParamKind::Number {
                    min: -360.0,
                    max: 360.0,
                },
                default: ParamValue::Number(0.0),
            },
        ],
        sheet: Vec::new(),
        changelog: "First version. The transform rotates by the angle change about the reference \
                    position, then moves the reference position to the current position. Angles \
                    are degrees, clockwise on screen. Without an angle only the position follows."
            .to_owned(),
    }
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let position = inputs.point("position")?;
    let reference = params.point("reference_position")?;
    let turn = match inputs.opt_number("angle")? {
        Some(angle) => angle - params.number("reference_angle")?,
        None => 0.0,
    };
    let transform = Transform::rotation_about(reference, turn).then(&Transform::translation(
        position.x - reference.x,
        position.y - reference.y,
    ));
    Ok(ToolOutput {
        values: Values::new().with("transform", Value::Transform(transform)),
        overlay: vec![OverlayItem::new(
            OverlayRole::Found,
            OverlayShape::Point(position),
        )],
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::new(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::execute;

    use super::*;

    fn fixture(position: Point, angle: Option<f64>) -> Result<Transform, ToolError> {
        let mut inputs = Values::new().with("position", Value::Point(position));
        if let Some(angle) = angle {
            inputs.insert("angle", Value::LReal(angle));
        }
        let params = Params::new()
            .with(
                "reference_position",
                ParamValue::Point(Point::new(100.0, 50.0)),
            )
            .with("reference_angle", ParamValue::Number(10.0));
        execute(tool().as_ref(), &inputs, &params)?
            .values
            .transform("transform")
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn the_reference_pose_maps_to_the_current_pose() -> Result<(), ToolError> {
        let transform = fixture(Point::new(120.0, 80.0), Some(10.0))?;
        let moved = transform.apply(Point::new(100.0, 50.0));
        assert!(moved.distance_to(Point::new(120.0, 80.0)) < 1e-9);
        // No turn: a point 10 right of the reference stays 10 right of the new position.
        let beside = transform.apply(Point::new(110.0, 50.0));
        assert!(beside.distance_to(Point::new(130.0, 80.0)) < 1e-9);
        Ok(())
    }

    #[test]
    fn a_turn_swings_points_around_the_part() -> Result<(), ToolError> {
        let transform = fixture(Point::new(100.0, 50.0), Some(100.0))?;
        // 90 degrees clockwise on screen: a point to the right of the reference ends below.
        let swung = transform.apply(Point::new(110.0, 50.0));
        assert!(
            swung.distance_to(Point::new(100.0, 60.0)) < 1e-9,
            "{swung:?}"
        );
        Ok(())
    }

    #[test]
    fn without_an_angle_only_the_position_follows() -> Result<(), ToolError> {
        let transform = fixture(Point::new(101.0, 52.0), None)?;
        assert!(
            transform
                .apply(Point::new(110.0, 50.0))
                .distance_to(Point::new(111.0, 52.0))
                < 1e-9
        );
        Ok(())
    }
}

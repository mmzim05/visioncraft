//! Point calibration: finds the transform between image pixels and a world frame.

use std::sync::Arc;

use tool_api::{
    Descriptor, FnTool, Params, PortSpec, PortType, SheetCell, Tool, ToolError, ToolOutput, Value,
    Values,
};
use vision_toolkit::fit_affine;

/// The tool id.
pub const ID: &str = "vision.calibrate";

fn descriptor() -> Descriptor {
    let points = PortType::List(Box::new(PortType::Point));
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Point calibration".to_owned(),
        category: "Geometry".to_owned(),
        keywords: [
            "calibrate",
            "mm per pixel",
            "world coordinates",
            "scale",
            "robot",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![
            PortSpec::required("image_points", points.clone()),
            PortSpec::required("world_points", points),
        ],
        outputs: vec![
            PortSpec::required("transform", PortType::Transform),
            PortSpec::required("scale", PortType::LReal),
            PortSpec::required("rms", PortType::LReal),
        ],
        params: Vec::new(),
        sheet: vec![
            SheetCell {
                output: "scale".to_owned(),
                label: "Scale".to_owned(),
                dx: 1,
                dy: 0,
            },
            SheetCell {
                output: "rms".to_owned(),
                label: "Error".to_owned(),
                dx: 1,
                dy: 1,
            },
        ],
        changelog: "First version. Affine transform from image points to world points, least \
                    squares, at least three points that are not on one line. scale is the world \
                    length of one pixel. The transform maps image to world: use the Transform \
                    tool with the inverse direction to go back."
            .to_owned(),
    }
}

fn run(inputs: &Values, _: &Params) -> Result<ToolOutput, ToolError> {
    let image = inputs.points("image_points")?;
    let world = inputs.points("world_points")?;
    if image.len() != world.len() {
        return Err(ToolError::Failed(format!(
            "{} image points but {} world points",
            image.len(),
            world.len()
        )));
    }
    let (transform, rms) = fit_affine(&image, &world).ok_or_else(|| {
        ToolError::Failed("need at least three points that are not on one line".to_owned())
    })?;
    Ok(ToolOutput {
        values: Values::new()
            .with("transform", Value::Transform(transform))
            .with("scale", Value::LReal(transform.scale_factor()))
            .with("rms", Value::LReal(rms)),
        overlay: Vec::new(),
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

    fn calibrate(image: &[Point], world: &[Point]) -> Result<ToolOutput, ToolError> {
        let inputs = Values::new()
            .with("image_points", Value::points(image))
            .with("world_points", Value::points(world));
        execute(tool().as_ref(), &inputs, &Params::new())
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn a_pure_scale_of_a_tenth_of_a_millimetre_per_pixel() -> Result<(), ToolError> {
        let image = [
            Point::new(0.0, 0.0),
            Point::new(1000.0, 0.0),
            Point::new(0.0, 500.0),
        ];
        let world = [
            Point::new(0.0, 0.0),
            Point::new(100.0, 0.0),
            Point::new(0.0, 50.0),
        ];
        let output = calibrate(&image, &world)?;
        assert!((output.values.number("scale")? - 0.1).abs() < 1e-9);
        assert!(output.values.number("rms")? < 1e-9);
        Ok(())
    }

    #[test]
    fn bad_input_fails() {
        let line = [
            Point::new(0.0, 0.0),
            Point::new(1.0, 1.0),
            Point::new(2.0, 2.0),
        ];
        assert!(calibrate(&line, &line).is_err());
        assert!(calibrate(&line, &line[..2]).is_err());
    }
}

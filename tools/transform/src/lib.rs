//! Transform: moves points and regions with a transform, forwards or backwards.

use std::sync::Arc;

use tool_api::{
    Descriptor, FnTool, ParamKind, ParamSpec, ParamValue, Params, PortSpec, PortType, Tool,
    ToolError, ToolOutput, Value, Values,
};

/// The tool id.
pub const ID: &str = "vision.transform";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Transform".to_owned(),
        category: "Geometry".to_owned(),
        keywords: [
            "move",
            "map",
            "convert coordinates",
            "image to world",
            "fixture",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![
            PortSpec::required("transform", PortType::Transform),
            PortSpec::optional("point", PortType::Point),
            PortSpec::optional("points", PortType::List(Box::new(PortType::Point))),
            PortSpec::optional("region", PortType::Region),
        ],
        outputs: vec![
            PortSpec::optional("point", PortType::Point),
            PortSpec::optional("points", PortType::List(Box::new(PortType::Point))),
            PortSpec::optional("region", PortType::Region),
        ],
        params: vec![ParamSpec {
            name: "direction".to_owned(),
            label: "Direction".to_owned(),
            kind: ParamKind::Choice {
                options: vec!["forward".to_owned(), "inverse".to_owned()],
            },
            default: ParamValue::Choice("forward".to_owned()),
        }],
        sheet: Vec::new(),
        changelog: "First version. Each output is set when the input of the same name is. \
                    Rotated regions stay exact only for rigid transforms."
            .to_owned(),
    }
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let forward = inputs.transform("transform")?;
    let transform = if params.text("direction")? == "inverse" {
        forward
            .inverse()
            .ok_or_else(|| ToolError::Failed("the transform cannot be inverted".to_owned()))?
    } else {
        forward
    };
    let mut values = Values::new();
    if let Some(point) = inputs.opt_point("point")? {
        values.insert("point", Value::Point(transform.apply(point)));
    }
    if inputs.get("points").is_some() {
        let moved: Vec<_> = inputs
            .points("points")?
            .into_iter()
            .map(|p| transform.apply(p))
            .collect();
        values.insert("points", Value::points(&moved));
    }
    if let Some(region) = inputs.opt_region("region")? {
        values.insert("region", Value::Region(transform.apply_region(region)));
    }
    if values.iter().next().is_none() {
        return Err(ToolError::Failed(
            "give a point, points or a region to transform".to_owned(),
        ));
    }
    Ok(ToolOutput {
        values,
        overlay: Vec::new(),
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::new(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::{Point, Rect, Region, Transform, execute};

    use super::*;

    fn shift() -> Transform {
        Transform::translation(10.0, -5.0)
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn points_and_regions_move_forward_and_back() -> Result<(), ToolError> {
        let region = Region::Rect(Rect::axis_aligned(0.0, 0.0, 4.0, 4.0));
        let inputs = Values::new()
            .with("transform", Value::Transform(shift()))
            .with("point", Value::Point(Point::new(1.0, 1.0)))
            .with(
                "points",
                Value::points(&[Point::new(0.0, 0.0), Point::new(2.0, 2.0)]),
            )
            .with("region", Value::Region(region));
        let output = execute(tool().as_ref(), &inputs, &Params::new())?;
        assert_eq!(output.values.point("point")?, Point::new(11.0, -4.0));
        assert_eq!(output.values.points("points")?[1], Point::new(12.0, -3.0));
        assert!(
            output
                .values
                .region("region")?
                .contains(Point::new(12.0, -3.0))
        );

        let back = Params::new().with("direction", ParamValue::Choice("inverse".to_owned()));
        let inputs = Values::new()
            .with("transform", Value::Transform(shift()))
            .with("point", Value::Point(Point::new(11.0, -4.0)));
        let output = execute(tool().as_ref(), &inputs, &back)?;
        assert_eq!(output.values.point("point")?, Point::new(1.0, 1.0));
        Ok(())
    }

    #[test]
    fn nothing_to_transform_fails() {
        let inputs = Values::new().with("transform", Value::Transform(shift()));
        assert!(execute(tool().as_ref(), &inputs, &Params::new()).is_err());
    }
}

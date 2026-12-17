//! Draw: puts shapes and text on an overlay, with a color, opacity and width of their own.
//!
//! The overlay goes along a wire to more draw nodes and to a render-overlay node, which burns it
//! into an image. The node also shows what it draws on the image in the studio.

use std::sync::Arc;

use tool_api::{
    Descriptor, DrawnItem, FnTool, OverlayItem, OverlayRole, OverlayShape, ParamSpec, Params,
    Point, PortSpec, PortType, SheetCell, Tool, ToolError, ToolOutput, Value, Values,
};

/// The tool id.
pub const ID: &str = "vision.draw";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Draw".to_owned(),
        category: "Image preparation".to_owned(),
        keywords: [
            "annotate",
            "label",
            "text",
            "shape",
            "rectangle",
            "circle",
            "line",
            "mark",
            "color",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![
            PortSpec::optional("overlay", PortType::Overlay),
            PortSpec::optional("point", PortType::Point),
            PortSpec::optional("line", PortType::Line),
            PortSpec::optional("circle", PortType::Circle),
            PortSpec::optional("region", PortType::Region),
            PortSpec::optional("text", PortType::Text),
            PortSpec::optional("at", PortType::Point),
        ],
        outputs: vec![PortSpec::required("overlay", PortType::Overlay)],
        params: vec![
            ParamSpec::text("text", "Text (when no text is connected)", ""),
            ParamSpec::text("color", "Color (#rrggbb)", "#ff3030"),
            ParamSpec::number("opacity", "Opacity (0 to 1)", 0.0, 1.0, 1.0),
            ParamSpec::number("width", "Line width (pixels)", 1.0, 100.0, 2.0),
            ParamSpec::number("text_height", "Text height (pixels)", 8.0, 400.0, 16.0),
        ],
        sheet: vec![SheetCell {
            output: "overlay".to_owned(),
            label: "Shapes".to_owned(),
            dx: 1,
            dy: 0,
        }],
        changelog: "First version. Adds a shape for each connected input (point, line, circle, \
                    region) and the text (the input, or the parameter when none is connected) at the point `at` (the top left corner when there is \
                    none) to the overlay that comes in, and gives the longer overlay out. The \
                    color is #rrggbb (or #rgb), opacity 0 to 1, width in pixels. All of them \
                    can be bound to tags. A point is drawn as a cross."
            .to_owned(),
    }
}

/// A color written as `#rrggbb`, `#rgb`, `rrggbb` or `rgb`.
fn parse_color(text: &str) -> Result<[u8; 3], ToolError> {
    let digits = text.trim().trim_start_matches('#');
    let wrong = || {
        ToolError::Failed(format!(
            "'{text}' is not a color: write it as #rrggbb, for example #ff3030"
        ))
    };
    if !digits.is_ascii() {
        return Err(wrong());
    }
    let pair = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).map_err(|_| wrong());
    let single = |at: usize| {
        u8::from_str_radix(&digits[at..=at], 16)
            .map(|value| value * 17)
            .map_err(|_| wrong())
    };
    match digits.len() {
        6 => Ok([pair(0)?, pair(2)?, pair(4)?]),
        3 => Ok([single(0)?, single(1)?, single(2)?]),
        _ => Err(wrong()),
    }
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let color = parse_color(params.text("color")?)?;
    let opacity = params.number("opacity")?;
    let width = params.number("width")?;
    let text_height = params.number("text_height")?;
    let mut items: Vec<DrawnItem> = inputs.opt_overlay("overlay")?.unwrap_or_default().to_vec();
    let before = items.len();
    let mut add = |shape: OverlayShape, width: f64| {
        items.push(DrawnItem {
            shape,
            color,
            opacity,
            width,
        });
    };
    if let Some(point) = inputs.opt_point("point")? {
        add(OverlayShape::Point(point), width);
    }
    if let Some(line) = inputs.opt_line("line")? {
        add(OverlayShape::Line(line), width);
    }
    if inputs.get("circle").is_some() {
        match inputs.get("circle") {
            Some(Value::Circle(circle)) => add(OverlayShape::Circle(*circle), width),
            _ => return Err(ToolError::Failed("'circle' is not a circle".to_owned())),
        }
    }
    if inputs.get("region").is_some() {
        add(
            OverlayShape::Region(inputs.region("region")?.clone()),
            width,
        );
    }
    // A connected text wins over the text of the parameter; no text at all draws no label.
    let label = if inputs.get("text").is_some() {
        inputs.text("text")?.to_owned()
    } else {
        params.text("text")?.to_owned()
    };
    if !label.is_empty() {
        let at = inputs.opt_point("at")?.unwrap_or(Point::new(4.0, 4.0));
        add(OverlayShape::Text { at, text: label }, text_height);
    }
    // The studio shows what this node drew, as helper marks.
    let seen = items[before..]
        .iter()
        .map(|item| OverlayItem::new(OverlayRole::Info, item.shape.clone()))
        .collect();
    Ok(ToolOutput {
        values: Values::new().with("overlay", Value::Overlay(items)),
        overlay: seen,
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::new(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::{Circle, Line, ParamValue, Rect, Region, execute};

    use super::*;

    fn drawn(inputs: &Values, params: &Params) -> Result<Vec<DrawnItem>, ToolError> {
        let output = execute(tool().as_ref(), inputs, params)?;
        Ok(output.values.overlay("overlay")?.to_vec())
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn colors_are_read_in_both_hex_forms() -> Result<(), ToolError> {
        assert_eq!(parse_color("#ff3000")?, [255, 48, 0]);
        assert_eq!(parse_color("0a0")?, [0, 170, 0]);
        assert_eq!(parse_color(" #FFF ")?, [255, 255, 255]);
        for bad in ["", "#12", "#12345", "red", "#gg0000", "#é00000"] {
            assert!(parse_color(bad).is_err(), "'{bad}' was accepted");
        }
        Ok(())
    }

    #[test]
    fn each_connected_input_adds_one_shape_with_the_look_of_the_node() -> Result<(), ToolError> {
        let line = Line {
            a: Point::new(0.0, 0.0),
            b: Point::new(10.0, 5.0),
        };
        let circle = Circle {
            center: Point::new(20.0, 20.0),
            radius: 6.0,
        };
        let region = Region::Rect(Rect::axis_aligned(1.0, 2.0, 30.0, 40.0));
        let inputs = Values::new()
            .with("point", Value::Point(Point::new(5.0, 6.0)))
            .with("line", Value::Line(line))
            .with("circle", Value::Circle(circle))
            .with("region", Value::Region(region.clone()))
            .with("text", Value::Text("OK".to_owned()))
            .with("at", Value::Point(Point::new(50.0, 60.0)));
        let params = Params::new()
            .with("color", ParamValue::Text("#00ff80".to_owned()))
            .with("opacity", ParamValue::Number(0.5))
            .with("width", ParamValue::Number(3.0))
            .with("text_height", ParamValue::Number(24.0));
        let items = drawn(&inputs, &params)?;
        let shapes: Vec<&OverlayShape> = items.iter().map(|item| &item.shape).collect();
        assert_eq!(
            shapes,
            [
                &OverlayShape::Point(Point::new(5.0, 6.0)),
                &OverlayShape::Line(line),
                &OverlayShape::Circle(circle),
                &OverlayShape::Region(region),
                &OverlayShape::Text {
                    at: Point::new(50.0, 60.0),
                    text: "OK".to_owned()
                },
            ]
        );
        assert!(
            items
                .iter()
                .all(|item| item.color == [0, 255, 128] && item.opacity == 0.5)
        );
        // Lines are 3 pixels wide; the text is 24 pixels high.
        assert_eq!(
            items.iter().map(|item| item.width).collect::<Vec<_>>(),
            [3.0, 3.0, 3.0, 3.0, 24.0]
        );
        Ok(())
    }

    #[test]
    fn the_incoming_overlay_stays_and_text_without_a_place_goes_top_left() -> Result<(), ToolError>
    {
        let before = DrawnItem {
            shape: OverlayShape::Point(Point::new(1.0, 1.0)),
            color: [1, 2, 3],
            opacity: 1.0,
            width: 2.0,
        };
        let inputs = Values::new()
            .with("overlay", Value::Overlay(vec![before.clone()]))
            .with("text", Value::Text("hi".to_owned()));
        let items = drawn(&inputs, &Params::new())?;
        assert_eq!(items.len(), 2);
        assert_eq!(items[0], before, "earlier shapes keep their own look");
        assert_eq!(
            items[1].shape,
            OverlayShape::Text {
                at: Point::new(4.0, 4.0),
                text: "hi".to_owned()
            }
        );
        Ok(())
    }

    #[test]
    fn the_node_reports_only_what_it_drew_for_the_viewer() -> Result<(), ToolError> {
        let earlier = DrawnItem {
            shape: OverlayShape::Point(Point::new(1.0, 1.0)),
            color: [1, 2, 3],
            opacity: 1.0,
            width: 2.0,
        };
        let inputs = Values::new()
            .with("overlay", Value::Overlay(vec![earlier]))
            .with("point", Value::Point(Point::new(9.0, 9.0)));
        let output = execute(tool().as_ref(), &inputs, &Params::new())?;
        assert_eq!(output.overlay.len(), 1);
        assert_eq!(
            output.overlay[0].shape,
            OverlayShape::Point(Point::new(9.0, 9.0))
        );
        Ok(())
    }

    #[test]
    fn the_text_parameter_is_drawn_when_no_text_is_connected_and_a_wire_wins()
    -> Result<(), ToolError> {
        let params = Params::new().with("text", ParamValue::Text("param".to_owned()));
        let from_param = drawn(&Values::new(), &params)?;
        assert_eq!(from_param.len(), 1);
        assert!(matches!(&from_param[0].shape, OverlayShape::Text { text, .. } if text == "param"));
        let wired = Values::new().with("text", Value::Text("wire".to_owned()));
        let from_wire = drawn(&wired, &params)?;
        assert!(matches!(&from_wire[0].shape, OverlayShape::Text { text, .. } if text == "wire"));
        assert!(
            drawn(&Values::new(), &Params::new())?.is_empty(),
            "no text, no label"
        );
        Ok(())
    }

    #[test]
    fn a_bad_color_fails_the_node() {
        let params = Params::new().with("color", ParamValue::Text("blue".to_owned()));
        assert!(drawn(&Values::new(), &params).is_err());
    }
}

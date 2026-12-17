//! Draw and render overlay on a real photograph (`testdata/coins.jpg`, CC0): a circle round the
//! big coin, a box round the knife money and a label, drawn by two draw nodes in a row and
//! burned into the picture.

use std::error::Error;

use tool_api::{
    Circle, Image, Layout, ParamValue, Params, Point, Rect, Region, Value, Values, execute,
};

#[test]
fn golden_circle_box_and_label_burned_into_the_coins() -> Result<(), Box<dyn Error>> {
    let (width, height, pixels) = testkit::real_rgb("coins.jpg", 640);
    let picture = Image::from_u8(width, height, Layout::Rgb, pixels)?;

    // First draw node: a circle and a box, in green.
    let shapes = Values::new()
        .with(
            "circle",
            Value::Circle(Circle {
                center: Point::new(154.0, 141.0),
                radius: 135.0,
            }),
        )
        .with(
            "region",
            Value::Region(Region::Rect(Rect::axis_aligned(5.0, 340.0, 615.0, 100.0))),
        );
    let green = Params::new()
        .with("color", ParamValue::Text("#00e040".to_owned()))
        .with("width", ParamValue::Number(3.0));
    let first = execute(tool_draw::tool().as_ref(), &shapes, &green)?;

    // Second draw node: a label on top of what the first one drew, half see-through yellow.
    let label = Values::new()
        .with(
            "overlay",
            first.values.get("overlay").cloned().ok_or("overlay")?,
        )
        .with("text", Value::Text("COIN 1".to_owned()))
        .with("at", Value::Point(Point::new(20.0, 8.0)));
    let yellow = Params::new()
        .with("color", ParamValue::Text("#ffe000".to_owned()))
        .with("opacity", ParamValue::Number(0.8))
        .with("text_height", ParamValue::Number(32.0));
    let second = execute(tool_draw::tool().as_ref(), &label, &yellow)?;
    let overlay = second.values.get("overlay").cloned().ok_or("overlay")?;
    assert!(matches!(&overlay, Value::Overlay(items) if items.len() == 3));

    let inputs = Values::new()
        .with("image", Value::Image(picture))
        .with("overlay", overlay);
    let rendered = execute(
        tool_render_overlay::tool().as_ref(),
        &inputs,
        &Params::new(),
    )?;
    testkit::assert_golden!(rendered.values.image("image")?, "coins_with_overlay");
    Ok(())
}

//! Find line on a real photograph: the long bottom edge of the circuit board in
//! `testdata/pcb.jpg` (CC0, see the README there). The edge runs from about (117, 552) to about
//! (480, 637) in the 1280-pixel-wide picture (read off an enlarged crop with the line drawn over
//! it),
//! which is an angle of about 13 degrees.

use std::error::Error;

use tool_api::{Layout, ParamValue, Params, Point, Rect, Region, Value, Values, execute};
use tool_find_line::tool;

#[test]
fn the_bottom_edge_of_the_board_is_found_at_its_angle() -> Result<(), Box<dyn Error>> {
    let (width, height, pixels) = testkit::real_gray("pcb.jpg", 1280);
    let image = tool_api::Image::from_u8(width, height, Layout::Mono, pixels)?;
    let inputs = Values::new().with("image", Value::Image(image));
    // The scan lines run along the box's own x axis, so the box is turned a quarter more than the
    // edge: its x axis points across the edge (down the picture) and its long side runs along it.
    let region = Region::Rect(Rect {
        center: Point::new(300.0, 595.0),
        width: 80.0,
        height: 260.0,
        angle_deg: 103.0,
    });
    let params = Params::new()
        .with("region", ParamValue::Region(region))
        .with("lines", ParamValue::Integer(40))
        // Going down the picture the board turns into the bright table: brightness rises, and the
        // edge is the last such step in the box.
        .with("polarity", ParamValue::Choice("rising".to_owned()))
        .with("pick", ParamValue::Choice("last".to_owned()))
        .with("contrast", ParamValue::Number(4.0))
        .with("tolerance", ParamValue::Number(3.0));
    let found = tool();
    let output = execute(found.as_ref(), &inputs, &params)?;
    assert_eq!(output.values.get("found"), Some(&Value::Bool(true)));
    let Some(Value::Line(line)) = output.values.get("line") else {
        return Err("no line".into());
    };
    // The angle of the line, folded to 0..180 degrees: the direction of a line has no sign.
    let angle = line.angle_deg().rem_euclid(180.0);
    assert!((angle - 13.2).abs() < 3.0, "{line:?} at {angle}");
    // The line passes within a few pixels of the point of the true edge below the box center
    // (the edge at x = 300 is at y = 552 + 183 * 0.234 = 595).
    let (dx, dy) = (line.b.x - line.a.x, line.b.y - line.a.y);
    let length = dx.hypot(dy);
    let away = ((300.0 - line.a.x) * dy - (595.0 - line.a.y) * dx).abs() / length;
    assert!(away < 8.0, "{line:?} is {away} pixels from the box center");
    Ok(())
}

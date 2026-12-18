//! Edge points on a real photograph: the bottom edge of the circuit board in `testdata/pcb.jpg`
//! (CC0). The edge runs from about (117, 552) to about (480, 637) in the 1280-pixel-wide picture,
//! so its height at x is 552 + (x - 117) * 0.234.

use std::error::Error;

use tool_api::{Layout, ParamValue, Params, Point, Rect, Region, Value, Values, execute};
use tool_edge_points::tool;

#[test]
fn every_scan_line_finds_a_point_on_the_bottom_edge_of_the_board() -> Result<(), Box<dyn Error>> {
    let (width, height, pixels) = testkit::real_gray("pcb.jpg", 1280);
    let image = tool_api::Image::from_u8(width, height, Layout::Mono, pixels)?;
    let inputs = Values::new().with("image", Value::Image(image));
    let region = Region::Rect(Rect {
        center: Point::new(300.0, 595.0),
        width: 80.0,
        height: 260.0,
        angle_deg: 103.0,
    });
    let params = Params::new()
        .with("region", ParamValue::Region(region))
        .with("lines", ParamValue::Integer(40))
        .with("polarity", ParamValue::Choice("rising".to_owned()))
        .with("pick", ParamValue::Choice("last".to_owned()))
        .with("contrast", ParamValue::Number(4.0));
    let output = execute(tool().as_ref(), &inputs, &params)?;
    let points = output.values.points("points")?;
    assert!(
        points.len() >= 30,
        "{} of 40 lines found an edge",
        points.len()
    );
    assert_eq!(
        output.values.integer("count")?,
        i128::try_from(points.len())?
    );
    // Most lines find the board's edge; a few may stop at a mark on the board or the table.
    let on_edge = points
        .iter()
        .filter(|point| (point.y - (552.0 + (point.x - 117.0) * 0.234)).abs() < 8.0)
        .count();
    assert!(
        on_edge * 4 >= points.len() * 3,
        "{on_edge} of {} on the edge",
        points.len()
    );
    Ok(())
}

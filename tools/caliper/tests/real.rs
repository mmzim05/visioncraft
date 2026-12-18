//! Caliper on a real photograph: across the bottom edge of the circuit board in
//! `testdata/pcb.jpg` (CC0). The edge passes through about (300, 595).

use std::error::Error;

use tool_api::{Layout, ParamValue, Params, Point, Rect, Region, Value, Values, execute};
use tool_caliper::tool;

#[test]
fn a_caliper_across_the_board_edge_reports_the_edge_where_the_board_ends()
-> Result<(), Box<dyn Error>> {
    let (width, height, pixels) = testkit::real_gray("pcb.jpg", 1280);
    let image = tool_api::Image::from_u8(width, height, Layout::Mono, pixels)?;
    let inputs = Values::new().with("image", Value::Image(image));
    // A box whose x axis points down the picture, across the edge.
    let region = Region::Rect(Rect {
        center: Point::new(300.0, 595.0),
        width: 120.0,
        height: 30.0,
        angle_deg: 90.0,
    });
    let params = Params::new()
        .with("region", ParamValue::Region(region))
        .with("polarity", ParamValue::Choice("rising".to_owned()))
        .with("contrast", ParamValue::Number(4.0));
    let output = execute(tool().as_ref(), &inputs, &params)?;
    let count = output.values.integer("count")?;
    assert!(count >= 1, "no edge found");
    let edges = output.values.list("edges")?;
    assert_eq!(i128::try_from(edges.len())?, count);
    // One of the edges is the board's edge, within 15 pixels of its true place near x = 300.
    let found: Vec<f64> = edges
        .iter()
        .filter_map(|value| match value {
            Value::Edge(edge) => Some(edge.position.y),
            _ => None,
        })
        .collect();
    assert!(
        found.iter().any(|y| (y - 595.0).abs() < 15.0),
        "edges at y = {found:?}"
    );
    Ok(())
}

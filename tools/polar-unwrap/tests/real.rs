//! Polar unwrap on a real photograph (`testdata/coins.jpg`, CC0): the big coin, a ring of bronze
//! around a square hole, unrolled into a strip.

use std::error::Error;

use tool_api::{Image, Layout, ParamValue, Params, Point, Value, Values, execute_in};
use tool_polar_unwrap::tool;
use vision_gpu::GpuOnly;

fn unwrap_big_coin(inner: f64, outer: f64) -> Result<tool_api::ToolOutput, Box<dyn Error>> {
    let (width, height, pixels) = testkit::real_rgb("coins.jpg", 640);
    let inputs = Values::new()
        .with(
            "image",
            Value::Image(Image::from_u8(width, height, Layout::Rgb, pixels)?),
        )
        .with("center", Value::Point(Point::new(154.0, 141.0)));
    let params = Params::new()
        .with("inner_radius", ParamValue::Number(inner))
        .with("outer_radius", ParamValue::Number(outer))
        .with("width", ParamValue::Integer(360))
        .with("height", ParamValue::Integer(96));
    Ok(execute_in(
        tool().as_ref(),
        &inputs,
        &params,
        &GpuOnly::software()?,
    )?)
}

#[test]
fn the_rim_of_the_coin_becomes_a_straight_band() -> Result<(), Box<dyn Error>> {
    // The coin's outer edge is about 135 pixels from its center; the paper is beyond it. Rows 0
    // to 95 run from radius 160 (paper) to 64 (the coin), so the edge is one row in every column
    // and the rows above it are paper, the rows below bronze.
    let output = unwrap_big_coin(64.0, 160.0)?;
    let strip = output.values.image("image")?;
    assert_eq!((strip.width(), strip.height()), (360, 96));
    let data = strip.data_u8().ok_or("8-bit strip")?;
    let red_at = |x: usize, y: usize| i32::from(data[(y * 360 + x) * 3]);
    let blue_at = |x: usize, y: usize| i32::from(data[(y * 360 + x) * 3 + 2]);
    // Paper is orange (red above blue), bronze is blue-green (blue above red).
    // Row 5 is radius 157, row 85 is radius 71.
    let mut paper = 0;
    let mut bronze = 0;
    for x in (0..360).step_by(10) {
        paper += usize::from(red_at(x, 5) > blue_at(x, 5));
        bronze += usize::from(blue_at(x, 85) >= red_at(x, 85));
    }
    assert!(paper >= 30, "paper in {paper} of 36 columns");
    assert!(bronze >= 30, "bronze in {bronze} of 36 columns");
    Ok(())
}

#[test]
fn golden_polar_unwrap_of_the_big_coin() -> Result<(), Box<dyn Error>> {
    let output = unwrap_big_coin(40.0, 150.0)?;
    testkit::assert_golden!(
        output.values.image("image")?,
        "polar_unwrap_of_the_big_coin"
    );
    Ok(())
}

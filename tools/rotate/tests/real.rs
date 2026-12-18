//! Rotate on a real photograph (`testdata/coins.jpg`, CC0).

use std::error::Error;

use tool_api::{Image, Layout, ParamValue, Params, Value, Values, execute_in};
use tool_rotate::tool;
use vision_gpu::GpuOnly;

fn turn(image: Image, degrees: &str) -> Result<Image, Box<dyn Error>> {
    let inputs = Values::new().with("image", Value::Image(image));
    let params = Params::new().with("rotate", ParamValue::Choice(degrees.to_owned()));
    let output = execute_in(tool().as_ref(), &inputs, &params, &GpuOnly::software()?)?;
    Ok(output.values.image("image")?.clone())
}

#[test]
fn a_quarter_turn_swaps_the_sides_and_the_opposite_turn_gives_the_picture_back()
-> Result<(), Box<dyn Error>> {
    let (width, height, pixels) = testkit::real_rgb("coins.jpg", 320);
    let original = Image::from_u8(width, height, Layout::Rgb, pixels.clone())?;
    let quarter = turn(original, "90")?;
    assert_eq!((quarter.width(), quarter.height()), (height, width));
    let back = turn(quarter, "270")?;
    assert_eq!((back.width(), back.height()), (width, height));
    assert_eq!(back.data_u8().ok_or("8-bit picture")?, pixels.as_slice());
    Ok(())
}

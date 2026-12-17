//! Color threshold on a real photograph (`testdata/coins.jpg`, CC0): green-gray bronze coins on
//! orange graph paper. The hue tells them apart where the gray values of the two overlap.

use std::error::Error;

use tool_api::{Image, Layout, ParamValue, Params, Value, Values, execute_in};
use tool_color_threshold::tool;
use vision_gpu::GpuOnly;

#[test]
fn the_green_coins_are_picked_out_of_the_orange_paper() -> Result<(), Box<dyn Error>> {
    let (width, height, pixels) = testkit::real_rgb("coins.jpg", 640);
    let image = Image::from_u8(width, height, Layout::Rgb, pixels)?;
    let params = Params::new()
        .with("hue_min", ParamValue::Number(150.0))
        .with("hue_max", ParamValue::Number(210.0))
        .with("saturation_min", ParamValue::Number(20.0))
        .with("value_min", ParamValue::Number(30.0));
    let inputs = Values::new().with("image", Value::Image(image));
    let output = execute_in(tool().as_ref(), &inputs, &params, &GpuOnly::software()?)?;
    let mask = output.values.image("image")?;
    let data = mask.data_u8().ok_or("8-bit mask")?;
    let at = |x: usize, y: usize| data[y * width as usize + x];
    // Pixels sampled from the photograph at 640 pixels wide: coins are blue-green (hue 174 to
    // 185), the paper is orange (hue 24) and nearly gray.
    assert_eq!(at(22, 150), 255, "big coin rim");
    assert_eq!(at(150, 100), 255, "big coin face");
    assert_eq!(at(390, 290), 255, "middle coin");
    assert_eq!(at(250, 390), 255, "knife blade");
    assert_eq!(at(560, 300), 0, "paper");
    assert_eq!(at(10, 330), 0, "paper at the left");
    assert_eq!(at(330, 30), 0, "paper at the top");
    let covered = data.iter().filter(|value| **value == 255).count() as f64 / data.len() as f64;
    assert!((0.15..0.45).contains(&covered), "coverage {covered}");
    Ok(())
}

#[test]
fn golden_color_threshold_on_the_coins() -> Result<(), Box<dyn Error>> {
    let (width, height, pixels) = testkit::real_rgb("coins.jpg", 160);
    let image = Image::from_u8(width, height, Layout::Rgb, pixels)?;
    let params = Params::new()
        .with("hue_min", ParamValue::Number(150.0))
        .with("hue_max", ParamValue::Number(210.0))
        .with("saturation_min", ParamValue::Number(20.0))
        .with("value_min", ParamValue::Number(30.0));
    let inputs = Values::new().with("image", Value::Image(image));
    let output = execute_in(tool().as_ref(), &inputs, &params, &GpuOnly::software()?)?;
    testkit::assert_golden!(
        output.values.image("image")?,
        "color_threshold_on_the_coins"
    );
    Ok(())
}

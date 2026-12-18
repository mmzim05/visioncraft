//! Resize on a real photograph (`testdata/coins.jpg`, CC0).

use std::error::Error;

use tool_api::{Image, Layout, ParamValue, Params, Value, Values, execute_in};
use tool_resize::tool;
use vision_gpu::GpuOnly;

fn mean(data: &[u8]) -> f64 {
    data.iter().map(|byte| f64::from(*byte)).sum::<f64>() / data.len() as f64
}

#[test]
fn a_photograph_made_smaller_keeps_its_size_and_its_brightness() -> Result<(), Box<dyn Error>> {
    let (width, height, pixels) = testkit::real_rgb("coins.jpg", 320);
    let before = mean(&pixels);
    let inputs = Values::new().with(
        "image",
        Value::Image(Image::from_u8(width, height, Layout::Rgb, pixels)?),
    );
    let params = Params::new()
        .with("width", ParamValue::Integer(160))
        .with("height", ParamValue::Integer(90))
        .with("filter", ParamValue::Choice("lanczos".to_owned()));
    let output = execute_in(tool().as_ref(), &inputs, &params, &GpuOnly::software()?)?;
    let small = output.values.image("image")?;
    assert_eq!((small.width(), small.height()), (160, 90));
    let after = mean(small.data_u8().ok_or("8-bit picture")?);
    // Shrinking a picture keeps its average brightness to within a few levels.
    assert!((after - before).abs() < 4.0, "{before} became {after}");
    Ok(())
}

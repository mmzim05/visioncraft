//! Convert on a real photograph (`testdata/coins.jpg`, CC0).

use std::error::Error;

use tool_api::{Image, Layout, ParamValue, Params, Value, Values, execute_in};
use tool_convert::tool;
use vision_gpu::GpuOnly;

#[test]
fn a_photograph_goes_to_rgb_and_back_to_mono_without_changing() -> Result<(), Box<dyn Error>> {
    let (width, height, pixels) = testkit::real_gray("coins.jpg", 320);
    let inputs = Values::new().with(
        "image",
        Value::Image(Image::from_u8(width, height, Layout::Mono, pixels.clone())?),
    );
    let to = |layout: &str| Params::new().with("layout", ParamValue::Choice(layout.to_owned()));
    let gpu = GpuOnly::software()?;
    let rgb = execute_in(tool().as_ref(), &inputs, &to("rgb"), &gpu)?;
    let color = rgb.values.image("image")?.clone();
    assert_eq!((color.width(), color.height()), (width, height));
    let data = color.data_u8().ok_or("8-bit picture")?;
    assert_eq!(data.len(), pixels.len() * 3);
    // Grey in colour: all three channels carry the grey value.
    assert!(
        data.chunks(3)
            .zip(&pixels)
            .all(|(rgb, grey)| rgb.iter().all(|c| c.abs_diff(*grey) <= 1))
    );
    let back = execute_in(
        tool().as_ref(),
        &Values::new().with("image", Value::Image(color)),
        &to("mono"),
        &gpu,
    )?;
    let mono = back
        .values
        .image("image")?
        .data_u8()
        .ok_or("8-bit picture")?
        .to_vec();
    assert_eq!(mono.len(), pixels.len());
    assert!(mono.iter().zip(&pixels).all(|(a, b)| a.abs_diff(*b) <= 1));
    Ok(())
}

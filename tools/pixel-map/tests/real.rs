//! Pixel map on a real photograph (`testdata/coins.jpg`, CC0).

use std::error::Error;

use tool_api::{Image, Layout, ParamValue, Params, Value, Values, execute_in};
use tool_pixel_map::tool;
use vision_gpu::GpuOnly;

/// The photograph as a mono picture, with its size and pixels.
/// The picture, its width and height, and its pixels.
type Photo = (Image, u32, u32, Vec<u8>);

fn photo() -> Result<Photo, Box<dyn Error>> {
    let (width, height, pixels) = testkit::real_gray("coins.jpg", 320);
    let image = Image::from_u8(width, height, Layout::Mono, pixels.clone())?;
    Ok((image, width, height, pixels))
}

fn run(inputs: &Values, params: &Params) -> Result<tool_api::ToolOutput, Box<dyn Error>> {
    Ok(execute_in(
        tool().as_ref(),
        inputs,
        params,
        &GpuOnly::software()?,
    )?)
}

fn pixels_of(output: &tool_api::ToolOutput) -> Result<Vec<u8>, Box<dyn Error>> {
    Ok(output
        .values
        .image("image")?
        .data_u8()
        .ok_or("8-bit picture")?
        .to_vec())
}

#[test]
fn invert_flips_every_grey_level_of_a_photograph_and_gain_brightens_it()
-> Result<(), Box<dyn Error>> {
    let (image, _, _, pixels) = photo()?;
    let inputs = Values::new().with("image", Value::Image(image));
    let mode = |name: &str| Params::new().with("mode", ParamValue::Choice(name.to_owned()));
    let inverted = pixels_of(&run(&inputs, &mode("invert"))?)?;
    assert!(
        inverted
            .iter()
            .zip(&pixels)
            .all(|(new, old)| u16::from(*new) + u16::from(*old) == 255)
    );
    let brighter = pixels_of(&run(
        &inputs,
        &mode("linear").with("gain", ParamValue::Number(1.5)),
    )?)?;
    let mean = |data: &[u8]| data.iter().map(|v| u64::from(*v)).sum::<u64>() / data.len() as u64;
    assert!(mean(&brighter) > mean(&pixels));
    Ok(())
}

//! Blur and sharpen on a real photograph (`testdata/coins.jpg`, CC0).

use std::error::Error;

use tool_api::{Image, Layout, ParamValue, Params, Value, Values, execute_in};
use tool_blur::tool;
use vision_gpu::GpuOnly;

/// The picture size, its pixels and the tool's input.
type Photo = (u32, u32, Vec<u8>, Values);

fn photo() -> Result<Photo, Box<dyn Error>> {
    let (width, height, pixels) = testkit::real_gray("coins.jpg", 320);
    let inputs = Values::new().with(
        "image",
        Value::Image(Image::from_u8(width, height, Layout::Mono, pixels.clone())?),
    );
    Ok((width, height, pixels, inputs))
}

fn run(params: &Params, inputs: &Values) -> Result<Vec<u8>, Box<dyn Error>> {
    let output = execute_in(tool().as_ref(), inputs, params, &GpuOnly::software()?)?;
    Ok(output
        .values
        .image("image")?
        .data_u8()
        .ok_or("8-bit picture")?
        .to_vec())
}

/// Total absolute difference between neighbouring pixels: how much detail there is.
fn detail(pixels: &[u8], width: u32) -> u64 {
    let width = width as usize;
    pixels
        .chunks(width)
        .flat_map(|row| {
            row.windows(2)
                .map(|pair| u64::from(pair[0].abs_diff(pair[1])))
        })
        .sum()
}

#[test]
fn blur_takes_detail_out_of_a_photograph_and_sharpen_puts_it_in() -> Result<(), Box<dyn Error>> {
    let (width, height, pixels, inputs) = photo()?;
    let before = detail(&pixels, width);
    let blurred = run(
        &Params::new().with("sigma", ParamValue::Number(3.0)),
        &inputs,
    )?;
    assert_eq!(blurred.len(), (width * height) as usize);
    assert!(
        detail(&blurred, width) * 2 < before,
        "blur kept too much detail"
    );
    let sharp = run(
        &Params::new().with("mode", ParamValue::Choice("sharpen".to_owned())),
        &inputs,
    )?;
    assert!(detail(&sharp, width) > before, "sharpen added no detail");
    Ok(())
}

//! Equalize on a real photograph (`testdata/coins.jpg`, CC0).

use std::error::Error;

use tool_api::{Image, Layout, Params, Value, Values, execute_in};
use tool_equalize::tool;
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

/// How many of the 256 grey levels the picture uses between its 5th and 95th percentile.
fn spread(pixels: &[u8]) -> (u8, u8) {
    let mut sorted = pixels.to_vec();
    sorted.sort_unstable();
    (sorted[sorted.len() / 20], sorted[sorted.len() * 19 / 20])
}

#[test]
fn equalizing_a_photograph_widens_the_range_the_grey_levels_cover() -> Result<(), Box<dyn Error>> {
    let (_, _, pixels, inputs) = photo()?;
    let (low, high) = spread(&pixels);
    let out = run(&Params::new(), &inputs)?;
    let (new_low, new_high) = spread(&out);
    assert!(
        i32::from(new_high) - i32::from(new_low) >= i32::from(high) - i32::from(low),
        "{low}..{high} became {new_low}..{new_high}"
    );
    assert!(new_high > 200 && new_low < 60, "{new_low}..{new_high}");
    Ok(())
}

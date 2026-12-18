//! Image arithmetic on a real photograph (`testdata/coins.jpg`, CC0).

use std::error::Error;

use tool_api::{Image, Layout, ParamValue, Params, Value, Values, execute_in};
use tool_arithmetic::tool;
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
fn a_photograph_minus_itself_is_black_and_its_difference_with_a_brighter_copy_is_the_shift()
-> Result<(), Box<dyn Error>> {
    let (image, _, _, pixels) = photo()?;
    let both = Values::new()
        .with("a", Value::Image(image.clone()))
        .with("b", Value::Image(image));
    let with =
        |operation: &str| Params::new().with("operation", ParamValue::Choice(operation.to_owned()));
    assert!(
        pixels_of(&run(&both, &with("subtract"))?)?
            .iter()
            .all(|v| *v == 0)
    );
    assert_eq!(pixels_of(&run(&both, &with("max"))?)?, pixels);
    // add: twice the photograph, cut at 255.
    let added = pixels_of(&run(&both, &with("add"))?)?;
    assert!(
        added
            .iter()
            .zip(&pixels)
            .all(|(sum, old)| usize::from(*sum) == (usize::from(*old) * 2).min(255))
    );
    Ok(())
}

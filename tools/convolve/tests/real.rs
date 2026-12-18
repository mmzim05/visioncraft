//! Convolve on a real photograph (`testdata/coins.jpg`, CC0).

use std::error::Error;

use tool_api::{Image, Layout, ParamValue, Params, Value, Values, execute_in};
use tool_convolve::tool;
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
fn a_box_filter_smooths_a_photograph_and_the_identity_kernel_leaves_it_alone()
-> Result<(), Box<dyn Error>> {
    let (image, _, _, pixels) = photo()?;
    let inputs = Values::new().with("image", Value::Image(image));
    let kernel = |text: &str| Params::new().with("kernel", ParamValue::Text(text.to_owned()));
    let same = pixels_of(&run(&inputs, &kernel("0 0 0; 0 1 0; 0 0 0"))?)?;
    assert!(same.iter().zip(&pixels).all(|(a, b)| a.abs_diff(*b) <= 1));
    let smooth = pixels_of(&run(&inputs, &kernel("1 1 1; 1 1 1; 1 1 1"))?)?;
    let roughness = |data: &[u8]| -> u64 {
        data.windows(2)
            .map(|pair| u64::from(pair[0].abs_diff(pair[1])))
            .sum()
    };
    assert!(roughness(&smooth) < roughness(&pixels));
    Ok(())
}

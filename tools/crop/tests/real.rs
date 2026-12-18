//! Crop on a real photograph (`testdata/coins.jpg`, CC0).

use std::error::Error;

use tool_api::{Image, Layout, Params, Value, Values, execute_in};
use tool_crop::tool;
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

#[test]
fn the_default_crop_is_the_top_left_corner_of_the_photograph_with_its_offset()
-> Result<(), Box<dyn Error>> {
    let (image, width, _, pixels) = photo()?;
    let output = run(
        &Values::new().with("image", Value::Image(image)),
        &Params::new(),
    )?;
    let cropped = output.values.image("image")?;
    assert_eq!((cropped.width(), cropped.height()), (64, 64));
    let data = cropped.data_u8().ok_or("8-bit picture")?;
    for row in 0..64usize {
        let start = row * width as usize;
        assert_eq!(&data[row * 64..row * 64 + 64], &pixels[start..start + 64]);
    }
    let offset = output.values.point("offset")?;
    assert!(offset.x.abs() < 1.0 && offset.y.abs() < 1.0, "{offset:?}");
    Ok(())
}

//! Morphology on a real photograph (`testdata/coins.jpg`, CC0).

use std::error::Error;

use tool_api::{Image, Layout, ParamValue, Params, Value, Values, execute_in};
use tool_morphology::tool;
use vision_gpu::GpuOnly;

/// The photograph cut into black and white at mid-grey: morphology works on binary images.
/// The picture size, its pixels and the tool's input.
type Photo = (u32, u32, Vec<u8>, Values);

fn photo() -> Result<Photo, Box<dyn Error>> {
    let (width, height, gray) = testkit::real_gray("coins.jpg", 320);
    let pixels: Vec<u8> = gray
        .iter()
        .map(|value| if *value > 110 { 255 } else { 0 })
        .collect();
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

#[test]
fn erode_never_adds_white_and_dilate_never_removes_it_on_a_cut_photograph()
-> Result<(), Box<dyn Error>> {
    let (width, height, pixels, inputs) = photo()?;
    let with = |operation: &str| {
        Params::new()
            .with("operation", ParamValue::Choice(operation.to_owned()))
            .with("radius", ParamValue::Integer(2))
    };
    let eroded = run(&with("erode"), &inputs)?;
    let dilated = run(&with("dilate"), &inputs)?;
    assert_eq!(eroded.len(), (width * height) as usize);
    assert!(eroded.iter().zip(&pixels).all(|(new, old)| new <= old));
    assert!(dilated.iter().zip(&pixels).all(|(new, old)| new >= old));
    // A real picture has edges, so both change something.
    assert!(eroded != pixels && dilated != pixels);
    // Opening and closing sit between the two.
    let opened = run(&with("open"), &inputs)?;
    assert!(
        opened
            .iter()
            .zip(&eroded)
            .all(|(open, erode)| open >= erode)
    );
    Ok(())
}

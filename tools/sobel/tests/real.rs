//! Sobel on a real photograph (`testdata/coins.jpg`, CC0).

use std::error::Error;

use tool_api::{Image, Layout, Params, Value, Values, execute_in};
use tool_sobel::tool;
use vision_gpu::GpuOnly;

#[test]
fn the_edges_of_the_coins_are_strong_and_the_paper_is_quiet() -> Result<(), Box<dyn Error>> {
    let (width, height, pixels) = testkit::real_rgb("coins.jpg", 320);
    let inputs = Values::new().with(
        "image",
        Value::Image(Image::from_u8(width, height, Layout::Rgb, pixels)?),
    );
    let output = execute_in(
        tool().as_ref(),
        &inputs,
        &Params::new(),
        &GpuOnly::software()?,
    )?;
    let edges = output.values.image("image")?;
    assert_eq!((edges.width(), edges.height()), (width, height));
    let values = edges.data_u16().ok_or("16-bit gradient")?;
    let strong = values.iter().filter(|value| **value > 400).count();
    let quiet = values.iter().filter(|value| **value < 40).count();
    assert!(strong > values.len() / 1000, "{strong} strong pixels");
    assert!(quiet > values.len() / 4, "{quiet} quiet pixels");
    Ok(())
}

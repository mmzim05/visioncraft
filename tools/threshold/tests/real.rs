//! Threshold on a real photograph (`testdata/coins.jpg`, CC0).

use std::error::Error;

use tool_api::{Image, Layout, ParamValue, Params, Value, Values, execute_in};
use tool_threshold::tool;
use vision_gpu::GpuOnly;

#[test]
fn otsu_splits_the_coins_from_the_paper_into_two_levels() -> Result<(), Box<dyn Error>> {
    let (width, height, pixels) = testkit::real_rgb("coins.jpg", 320);
    let inputs = Values::new().with(
        "image",
        Value::Image(Image::from_u8(width, height, Layout::Rgb, pixels)?),
    );
    let params = Params::new().with("mode", ParamValue::Choice("otsu".to_owned()));
    let output = execute_in(tool().as_ref(), &inputs, &params, &GpuOnly::software()?)?;
    let level = output.values.integer("level")?;
    assert!((1..255).contains(&level), "level {level}");
    let binary = output.values.image("image")?;
    assert_eq!((binary.width(), binary.height()), (width, height));
    let data = binary.data_u8().ok_or("8-bit picture")?;
    let mut levels: Vec<u8> = data.to_vec();
    levels.sort_unstable();
    levels.dedup();
    assert_eq!(levels.len(), 2, "{levels:?}");
    // Neither side is empty: a real picture has both light and dark pixels.
    let bright = data.iter().filter(|value| **value == levels[1]).count();
    assert!(bright > data.len() / 50 && bright < data.len() * 49 / 50);
    Ok(())
}

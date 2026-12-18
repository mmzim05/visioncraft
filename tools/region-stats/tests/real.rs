//! Region statistics on a real photograph (`testdata/coins.jpg`, CC0).

use std::error::Error;

use tool_api::{Image, Layout, Params, Value, Values, execute_in};
use tool_region_stats::tool;
use vision_gpu::GpuOnly;

#[test]
fn the_statistics_of_the_whole_photograph_are_consistent() -> Result<(), Box<dyn Error>> {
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
    let (mean, stddev) = (
        output.values.number("mean")?,
        output.values.number("stddev")?,
    );
    let (min, max) = (output.values.number("min")?, output.values.number("max")?);
    assert!(min < mean && mean < max, "{min} {mean} {max}");
    assert!(stddev > 5.0, "a photograph is not flat: {stddev}");
    assert!((0.0..=255.0).contains(&min) && (0.0..=255.0).contains(&max));
    assert_eq!(
        output.values.integer("count")?,
        i128::from(width) * i128::from(height)
    );
    Ok(())
}

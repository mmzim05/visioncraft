//! Color match on a real photograph (`testdata/coins.jpg`, CC0): a patch of the orange graph paper
//! is the reference. Other paper matches; a bronze coin does not.

use std::error::Error;

use tool_api::{Image, Layout, ParamValue, Params, Rect, Region, Value, Values, execute};
use tool_color_match::tool;

/// A rectangle as `(left, top, width, height)` in pixels.
type Box4 = (usize, usize, usize, usize);

fn run(region: Box4, reference: Box4) -> Result<tool_api::ToolOutput, Box<dyn Error>> {
    let (width, height, pixels) = testkit::real_rgb("coins.jpg", 640);
    let picture = Image::from_u8(width, height, Layout::Rgb, pixels)?;
    // The reference is a crop of the same photograph, as a user would learn it from a patch.
    let mut patch = Vec::new();
    let (left, top, patch_width, patch_height) = reference;
    let data = picture.data_u8().ok_or("8-bit picture")?;
    for row in top..top + patch_height {
        let start = (row * width as usize + left) * 3;
        patch.extend_from_slice(&data[start..start + patch_width * 3]);
    }
    let patch = Image::from_u8(patch_width as u32, patch_height as u32, Layout::Rgb, patch)?;
    let inputs = Values::new()
        .with("image", Value::Image(picture))
        .with(
            "region",
            Value::Region(Region::Rect(Rect::axis_aligned(
                region.0 as f64,
                region.1 as f64,
                region.2 as f64,
                region.3 as f64,
            ))),
        )
        .with("reference", Value::Image(patch));
    let params = Params::new().with("tolerance", ParamValue::Number(8.0));
    Ok(execute(tool().as_ref(), &inputs, &params)?)
}

#[test]
fn paper_matches_paper_and_a_coin_does_not() -> Result<(), Box<dyn Error>> {
    // Paper at the top right of the picture, 40 x 30 pixels at 640 wide.
    let reference = (560, 300, 40, 30);
    let other_paper = run((300, 10, 40, 30), reference)?;
    assert_eq!(
        other_paper.values.flag("match"),
        Ok(true),
        "{:?}",
        other_paper.values.number("distance")
    );
    let coin = run((135, 85, 30, 30), reference)?;
    assert_eq!(coin.values.flag("match"), Ok(false));
    let distance = coin.values.number("distance")?;
    assert!(distance > 15.0, "a coin is far from paper: {distance}");
    Ok(())
}

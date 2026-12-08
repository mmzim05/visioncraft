//! Find circle on a real photograph: the big coin of `testdata/coins.jpg` (CC0, see the README
//! there). The truth was read off the picture by eye: the coin's rim is a circle with its center
//! near (308, 295) and a radius near 268 pixels in the 1280-pixel-wide picture.

use std::error::Error;

use tool_api::{Layout, ParamValue, Params, Point, Region, Value, Values, execute};
use tool_find_circle::tool;

fn coins() -> Result<Values, Box<dyn Error>> {
    let (width, height, pixels) = testkit::real_gray("coins.jpg", 1280);
    let image = tool_api::Image::from_u8(width, height, Layout::Mono, pixels)?;
    Ok(Values::new().with("image", Value::Image(image)))
}

#[test]
fn the_big_coin_is_found_to_a_few_pixels() -> Result<(), Box<dyn Error>> {
    let found = tool();
    let params = Params::new()
        .with(
            "region",
            ParamValue::Region(Region::Ring {
                center: Point::new(300.0, 300.0),
                inner_radius: 200.0,
                outer_radius: 340.0,
            }),
        )
        .with("rays", ParamValue::Integer(72));
    let output = execute(found.as_ref(), &coins()?, &params)?;
    assert_eq!(output.values.get("found"), Some(&Value::Bool(true)));
    let Some(Value::Circle(circle)) = output.values.get("circle") else {
        return Err("no circle".into());
    };
    assert!(
        circle.center.distance_to(Point::new(308.0, 295.0)) < 6.0,
        "{circle:?}"
    );
    assert!((circle.radius - 268.0).abs() < 6.0, "{circle:?}");
    Ok(())
}

//! Blob on a real photograph: the five metal pieces on graph paper in `testdata/coins.jpg` (CC0,
//! see the README there). The truth was read off the picture by eye: four coins and a knife-shaped
//! piece, the small coin's center near (741, 100) with a radius near 85 pixels.

use std::error::Error;

use tool_api::{Blob, Image, Layout, ParamValue, Params, Point, Value, Values, execute};
use tool_blob::tool;

fn blobs(threshold: i64, min_area: i64) -> Result<Vec<Blob>, Box<dyn Error>> {
    let (width, height, pixels) = testkit::real_gray("coins.jpg", 1280);
    let image = Image::from_u8(width, height, Layout::Mono, pixels)?;
    let params = Params::new()
        .with("polarity", ParamValue::Choice("dark".to_owned()))
        .with("threshold", ParamValue::Integer(threshold))
        .with("min_area", ParamValue::Integer(min_area));
    let inputs = Values::new().with("image", Value::Image(image));
    let output = execute(tool().as_ref(), &inputs, &params)?;
    let Some(Value::List { items, .. }) = output.values.get("blobs") else {
        return Err("no blobs".into());
    };
    Ok(items
        .iter()
        .filter_map(|item| match item {
            Value::Blob(blob) => Some(blob.clone()),
            _ => None,
        })
        .collect())
}

#[test]
fn the_five_pieces_are_found_and_the_graph_paper_is_not() -> Result<(), Box<dyn Error>> {
    let found = blobs(120, 5000)?;
    assert_eq!(found.len(), 5, "{found:?}");
    // Largest first: the big coin, whose rim is a circle of radius about 268 pixels.
    assert!(
        found[0].area > 150_000.0 && found[0].area < 230_000.0,
        "{:?}",
        found[0]
    );
    assert!(found[0].center.distance_to(Point::new(308.0, 295.0)) < 25.0);
    // Each piece sits where the picture shows it (the center of mass of the knife is not the
    // center of its box, so it gets a wider margin).
    for (x, y, margin) in [
        (308.0, 295.0, 25.0),
        (785.0, 452.0, 25.0),
        (1095.0, 185.0, 25.0),
        (741.0, 100.0, 25.0),
        (620.0, 790.0, 80.0),
    ] {
        assert!(
            found
                .iter()
                .any(|blob| blob.center.distance_to(Point::new(x, y)) < margin),
            "nothing near ({x}, {y}): {found:?}"
        );
    }
    // The small coin spans x 657 to 826 in the picture and has the area of a disc of radius 85
    // less its square hole. A few dark pixels of its shadow hang on to the blob, so the box may be
    // wider than the coin but must hold all of it.
    let small = found
        .iter()
        .find(|blob| blob.center.distance_to(Point::new(741.0, 100.0)) < 25.0)
        .ok_or("no small coin")?;
    let left = small.bounding_box.center.x - small.bounding_box.width / 2.0;
    let right = small.bounding_box.center.x + small.bounding_box.width / 2.0;
    assert!(left <= 660.0 && right >= 823.0, "{small:?}");
    assert!(small.area > 17_000.0 && small.area < 25_000.0, "{small:?}");
    Ok(())
}

#[test]
fn a_threshold_that_joins_the_pieces_with_the_paper_makes_one_blob() -> Result<(), Box<dyn Error>> {
    // Too bright a threshold counts the paper as dark: everything is one piece. The tool reports
    // that as it is rather than guessing.
    assert_eq!(blobs(180, 5000)?.len(), 1);
    // A threshold that is too dark finds only the darkest parts of the coins, no paper.
    assert!(blobs(60, 5000)?.len() < 5);
    Ok(())
}

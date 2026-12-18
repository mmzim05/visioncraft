//! Flaw detection on a real photograph: the metal pieces on graph paper in `testdata/coins.jpg`
//! (CC0, see the README there). A scratch is drawn onto the picture, so the truth is known: where
//! the scratch is, and that the same picture without it is the baseline.

use std::error::Error;

use tool_api::{Blob, Image, Layout, ParamValue, Params, Rect, Value, Values, execute};
use tool_flaw_detection::tool;

fn flaws(
    pixels: &[u8],
    width: u32,
    height: u32,
    params: &Params,
) -> Result<Vec<Blob>, Box<dyn Error>> {
    let image = Image::from_u8(width, height, Layout::Mono, pixels.to_vec())?;
    let inputs = Values::new().with("image", Value::Image(image));
    let output = execute(tool().as_ref(), &inputs, params)?;
    let Some(Value::List { items, .. }) = output.values.get("flaws") else {
        return Err("no flaws".into());
    };
    Ok(items
        .iter()
        .filter_map(|item| match item {
            Value::Blob(blob) => Some(blob.clone()),
            _ => None,
        })
        .collect())
}

fn settings(threshold: i64) -> Params {
    Params::new()
        .with("window", ParamValue::Integer(61))
        .with("threshold", ParamValue::Integer(threshold))
        .with("min_area", ParamValue::Integer(30))
}

#[test]
fn a_drawn_scratch_on_the_graph_paper_is_found_where_it_was_drawn() -> Result<(), Box<dyn Error>> {
    let (width, height, mut pixels) = testkit::real_gray("coins.jpg", 640);
    let at = |x: u32, y: u32| (y * width + x) as usize;
    // A black scratch 60 pixels long and 3 thick near the top left corner, which is paper.
    let (x0, y0) = (20, 20);
    let before = flaws(&pixels, width, height, &settings(90))?;
    for dy in 0..3 {
        for x in x0..x0 + 60 {
            pixels[at(x, y0 + dy)] = 0;
        }
    }
    let after = flaws(&pixels, width, height, &settings(90))?;
    let scratch = Rect::axis_aligned(f64::from(x0), f64::from(y0), 60.0, 3.0);
    let on_it = |blob: &Blob| {
        let (b, s) = (blob.bounding_box, scratch);
        blob.area >= 150.0
            && (b.center.x - s.center.x).abs() <= 6.0
            && (b.center.y - s.center.y).abs() <= 6.0
    };
    assert!(
        after.iter().any(on_it),
        "the scratch is not among {after:?}"
    );
    assert!(
        !before.iter().any(on_it),
        "the picture had a flaw there before"
    );
    Ok(())
}

#[test]
fn a_higher_threshold_never_finds_more_flaws_in_the_photograph() -> Result<(), Box<dyn Error>> {
    let (width, height, pixels) = testkit::real_gray("coins.jpg", 640);
    let area = |threshold| -> Result<f64, Box<dyn Error>> {
        Ok(flaws(&pixels, width, height, &settings(threshold))?
            .iter()
            .map(|blob| blob.area)
            .sum())
    };
    let (low, middle, high) = (area(30)?, area(80)?, area(160)?);
    assert!(low >= middle && middle >= high, "{low} {middle} {high}");
    assert!(
        low > 0.0,
        "the pieces and their edges differ from their surroundings"
    );
    Ok(())
}

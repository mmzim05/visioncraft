//! Pattern match on real photographs (`testdata`, CC0, see the README there). The template is a
//! crop of a real coin; it is pasted turned and resized onto a real circuit board photograph, so
//! the truth (position, angle, scale) is exact while the texture and the busy background are real.

use std::error::Error;

use tool_api::{Image, Layout, ParamValue, Params, Point, Value, Values, execute_in};
use tool_pattern_match::tool;
use vision_gpu::GpuOnly;

/// The coin in the middle of `coins.jpg`, 160 pixels square, from the picture at 640 pixels wide.
fn coin_template() -> (usize, Vec<u8>) {
    let (width, _, pixels) = testkit::real_gray("coins.jpg", 640);
    let (side, left, top) = (160_usize, 392 - 80, 226 - 80);
    let mut crop = Vec::with_capacity(side * side);
    for row in top..top + side {
        let start = row * width as usize + left;
        crop.extend_from_slice(&pixels[start..start + side]);
    }
    (side, crop)
}

fn run(
    board: &[u8],
    (board_width, board_height): (u32, u32),
    template: &(usize, Vec<u8>),
    extra: Params,
) -> Result<tool_api::ToolOutput, Box<dyn Error>> {
    let image = Image::from_u8(board_width, board_height, Layout::Mono, board.to_vec())?;
    let template = Image::from_u8(
        template.0 as u32,
        (template.1.len() / template.0) as u32,
        Layout::Mono,
        template.1.clone(),
    )?;
    let inputs = Values::new()
        .with("image", Value::Image(image))
        .with("template", Value::Image(template));
    Ok(execute_in(
        tool().as_ref(),
        &inputs,
        &extra,
        &GpuOnly::software()?,
    )?)
}

#[test]
fn a_turned_and_resized_real_coin_is_found_on_a_real_busy_background() -> Result<(), Box<dyn Error>>
{
    let (width, height, mut board) = testkit::real_gray("pcb.jpg", 640);
    let template = coin_template();
    testkit::paste_posed(
        &mut board,
        width as usize,
        &template.1,
        template.0,
        (300.0, 230.0),
        25.0,
        1.2,
    );
    let ranges = Params::new()
        .with("min_score", ParamValue::Number(0.7))
        .with("angle_min", ParamValue::Number(-40.0))
        .with("angle_max", ParamValue::Number(40.0))
        .with("scale_min", ParamValue::Number(0.9))
        .with("scale_max", ParamValue::Number(1.4));
    let output = run(&board, (width, height), &template, ranges)?;
    assert_eq!(output.values.flag("found"), Ok(true));
    let position = output.values.point("position")?;
    assert!(
        position.distance_to(Point::new(300.0, 230.0)) < 2.0,
        "{position:?}"
    );
    let angle = output.values.number("angle")?;
    let scale = output.values.number("scale")?;
    assert!((angle - 25.0).abs() < 3.0, "angle {angle}");
    assert!((scale - 1.2).abs() < 0.07, "scale {scale}");
    assert!(output.values.number("score")? > 0.9);

    // Shift only, as with the defaults: the turned coin does not match well enough.
    let shift_only = run(
        &board,
        (width, height),
        &template,
        Params::new().with("min_score", ParamValue::Number(0.8)),
    )?;
    assert_eq!(shift_only.values.flag("found"), Ok(false));
    Ok(())
}

#[test]
fn the_coin_finds_itself_in_its_own_photograph_and_not_the_other_coins()
-> Result<(), Box<dyn Error>> {
    let (width, height, photo) = testkit::real_gray("coins.jpg", 640);
    let template = coin_template();
    let output = run(
        &photo,
        (width, height),
        &template,
        Params::new()
            .with("min_score", ParamValue::Number(0.6))
            .with("max_matches", ParamValue::Integer(5)),
    )?;
    assert_eq!(output.values.flag("found"), Ok(true));
    assert!(
        output
            .values
            .point("position")?
            .distance_to(Point::new(392.0, 226.0))
            < 1.0
    );
    assert!(output.values.number("score")? > 0.99);
    // The other coins look nothing like this crop: only the coin itself is a match.
    assert_eq!(
        output.values.integer("count")?,
        1,
        "{:?}",
        output.values.get("scores")
    );
    Ok(())
}

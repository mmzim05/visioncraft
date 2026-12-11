//! Edge-based pattern match on real photographs (`testdata`, CC0, see the README there). The
//! template is a crop of a real coin, pasted turned and resized onto a real circuit board photo, so
//! the truth is exact while the texture and the busy background are real. The picture is then
//! made darker and flatter, and part of the coin is covered: the match follows edge directions, so
//! it must still find the coin.

use std::error::Error;

use tool_api::{Image, Layout, ParamValue, Params, Point, Value, Values, execute_in};
use tool_pattern_match_edge::tool;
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

fn ranges() -> Params {
    Params::new()
        .with("min_score", ParamValue::Number(0.5))
        .with("angle_min", ParamValue::Number(-40.0))
        .with("angle_max", ParamValue::Number(40.0))
        .with("scale_min", ParamValue::Number(0.9))
        .with("scale_max", ParamValue::Number(1.4))
}

fn assert_pose(output: &tool_api::ToolOutput) -> Result<(), Box<dyn Error>> {
    assert_eq!(output.values.flag("found"), Ok(true));
    let position = output.values.point("position")?;
    assert!(
        position.distance_to(Point::new(300.0, 230.0)) < 3.0,
        "{position:?}"
    );
    let angle = output.values.number("angle")?;
    let scale = output.values.number("scale")?;
    assert!((angle - 25.0).abs() < 3.0, "angle {angle}");
    assert!((scale - 1.2).abs() < 0.08, "scale {scale}");
    Ok(())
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
    assert_pose(&run(&board, (width, height), &template, ranges())?)
}

/// The coin pasted onto the board at the known pose.
fn board_with_coin() -> (u32, u32, Vec<u8>, (usize, Vec<u8>)) {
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
    (width, height, board, template)
}

#[test]
fn a_darker_flatter_picture_still_matches_when_the_contrast_limit_allows_it()
-> Result<(), Box<dyn Error>> {
    let (width, height, mut board, template) = board_with_coin();
    // Half the contrast and a darker level, as a dimmer light would make it. The edges of the
    // coin are half as strong, so the smallest edge contrast has to come down with them: the
    // limit is in gray levels, not relative to the picture (a known limit, issue #35).
    for pixel in &mut board {
        *pixel = (f64::from(*pixel) * 0.5 + 20.0) as u8;
    }
    let params = ranges().with("scene_contrast", ParamValue::Number(3.0));
    assert_pose(&run(&board, (width, height), &template, params)?)
}

#[test]
fn a_coin_partly_covered_still_matches() -> Result<(), Box<dyn Error>> {
    let (width, height, mut board, template) = board_with_coin();
    // A flat gray patch over about a eighth of the coin, which is about 190 pixels across.
    for y in 225..265 {
        for x in 300..390 {
            board[y * width as usize + x] = 70;
        }
    }
    assert_pose(&run(&board, (width, height), &template, ranges())?)
}

#[test]
fn a_picture_without_the_coin_gives_no_match() -> Result<(), Box<dyn Error>> {
    let (width, height, board) = testkit::real_gray("pcb.jpg", 640);
    let output = run(
        &board,
        (width, height),
        &coin_template(),
        ranges().with("min_score", ParamValue::Number(0.7)),
    )?;
    assert_eq!(output.values.flag("found"), Ok(false));
    Ok(())
}

//! Edge classification on generated pictures and on real photographs.

use edge_classify::{Examples, Model, train};
use image::{GrayImage, Luma};

/// A picture with a bright vertical stripe at `x`, over a background of `level`, with a little
/// deterministic noise so no two are equal.
fn stripes(x: u32, level: u8, seed: u32) -> GrayImage {
    GrayImage::from_fn(64, 48, |px, py| {
        let noise = ((px * 7 + py * 13 + seed * 31) % 9) as u8;
        if (x..x + 6).contains(&px) {
            Luma([220 + noise])
        } else {
            Luma([level + noise])
        }
    })
}

fn examples<'a>(name: &'a str, pictures: Vec<GrayImage>) -> Examples<'a> {
    Examples {
        name,
        pictures: pictures.into_iter().map(|p| (p, None)).collect(),
    }
}

#[test]
fn three_pictures_per_class_tell_left_stripes_from_right_stripes_in_any_brightness()
-> Result<(), Box<dyn std::error::Error>> {
    let model = train(&[
        examples("left", (0..3).map(|i| stripes(8, 30, i)).collect()),
        examples("right", (0..3).map(|i| stripes(48, 30, i)).collect()),
    ])?;
    // New pictures, at another background brightness and stripe position.
    assert_eq!(model.classify(&stripes(10, 60, 7)).class, "left");
    assert_eq!(model.classify(&stripes(46, 90, 8)).class, "right");
    let verdict = model.classify(&stripes(8, 30, 9));
    assert!(verdict.confidence > 0.3, "{}", verdict.confidence);
    assert_eq!(verdict.distances.len(), 2);
    Ok(())
}

#[test]
fn the_model_survives_being_written_as_text_and_refuses_what_is_not_a_model()
-> Result<(), Box<dyn std::error::Error>> {
    let model = train(&[
        examples("a", vec![stripes(8, 30, 1)]),
        examples("b", vec![stripes(48, 30, 1)]),
    ])?;
    let again = Model::from_text(&model.to_text())?;
    assert_eq!(again, model);
    assert!(Model::from_text("not base64!").is_err());
    assert!(
        Model::from_text("e30=").is_err(),
        "an empty JSON object is no model"
    );
    // A model of another extractor version is refused with the versions in the message.
    let mut other = model.clone();
    other.extractor += 1;
    let text = other.to_text();
    assert!(Model::from_text(&text).is_err_and(|e| e.to_string().contains("feature extractor")));
    Ok(())
}

#[test]
fn bad_training_sets_are_refused_with_the_reason() {
    let one = [examples("only", vec![stripes(8, 30, 1)])];
    assert!(train(&one).is_err_and(|e| e.to_string().contains("two classes")));
    let empty = [
        examples("a", vec![stripes(8, 30, 1)]),
        examples("b", Vec::new()),
    ];
    assert!(train(&empty).is_err_and(|e| e.to_string().contains("'b' has no pictures")));
    let twice = [
        examples("a", vec![stripes(8, 30, 1)]),
        examples("a", vec![stripes(48, 30, 1)]),
    ];
    assert!(train(&twice).is_err_and(|e| e.to_string().contains("twice")));
}

#[test]
fn real_photographs_of_two_different_scenes_are_told_apart_from_their_crops()
-> Result<(), Box<dyn std::error::Error>> {
    // Coins on paper and a circuit board: crops of each, learned from the left halves and tested
    // on the right halves.
    let crops = |name: &str, columns: std::ops::Range<u32>| -> Vec<GrayImage> {
        let (width, height, pixels) = testkit::real_gray(name, 640);
        let Some(whole) = GrayImage::from_raw(width, height, pixels) else {
            return Vec::new();
        };
        let (crop_w, crop_h) = (width / 4, height / 3);
        columns
            .flat_map(|column| {
                let whole = whole.clone();
                (0..3).map(move |row| {
                    image::imageops::crop_imm(&whole, column * crop_w, row * crop_h, crop_w, crop_h)
                        .to_image()
                })
            })
            .collect()
    };
    let model = train(&[
        examples("coins", crops("coins.jpg", 0..2)),
        examples("board", crops("pcb.jpg", 0..2)),
    ])?;
    let right = |name: &str| crops(name, 2..4);
    let right_coins = right("coins.jpg");
    let right_board = right("pcb.jpg");
    let correct = right_coins
        .iter()
        .filter(|p| model.classify(p).class == "coins")
        .count()
        + right_board
            .iter()
            .filter(|p| model.classify(p).class == "board")
            .count();
    let total = right_coins.len() + right_board.len();
    assert!(correct * 10 >= total * 8, "{correct} of {total} right");
    Ok(())
}

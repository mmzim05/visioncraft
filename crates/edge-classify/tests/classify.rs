//! Edge classification on generated pictures and on real photographs.

use edge_classify::{Examples, Model, train, train_validated};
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

#[test]
fn a_model_is_checked_on_pictures_held_out_when_each_class_has_five()
-> Result<(), Box<dyn std::error::Error>> {
    let left: Vec<GrayImage> = (0..10).map(|i| stripes(6, 40 + i as u8 * 15, i)).collect();
    let right: Vec<GrayImage> = (0..10)
        .map(|i| stripes(26, 40 + i as u8 * 15, i + 50))
        .collect();
    let (model, validation) = train_validated(&[
        examples("left", left.clone()),
        examples("right", right.clone()),
    ])?;
    let validation = validation.ok_or("a split with ten pictures a class")?;
    // Every fifth picture of a class is held out: two of ten.
    assert_eq!(
        validation.per_class,
        vec![("left".to_owned(), 2, 2), ("right".to_owned(), 2, 2)]
    );
    assert_eq!((validation.held_out(), validation.correct()), (4, 4));
    assert!(validation.wrong.is_empty());
    // The model that is kept is fitted from every picture.
    assert_eq!(model.classify(&left[0]).class, "left");
    // With fewer than five pictures in a class nothing is held out.
    let (_, none) = train_validated(&[
        examples("left", left[..4].to_vec()),
        examples("right", right),
    ])?;
    assert!(none.is_none());
    Ok(())
}

#[test]
fn a_held_out_picture_taken_for_the_other_class_is_listed_with_its_hash()
-> Result<(), Box<dyn std::error::Error>> {
    // The fifth picture of "left" has its stripe on the right side, so it is mistaken.
    let mut left: Vec<(GrayImage, Option<String>)> = (0..5)
        .map(|i| (stripes(6, 60 + i as u8 * 20, i), Some(format!("l{i}"))))
        .collect();
    left[4] = (stripes(26, 100, 9), Some("odd-one".to_owned()));
    let right: Vec<(GrayImage, Option<String>)> = (0..5)
        .map(|i| (stripes(26, 60 + i as u8 * 20, i + 50), None))
        .collect();
    let (_, validation) = train_validated(&[
        Examples {
            name: "left",
            pictures: left,
        },
        Examples {
            name: "right",
            pictures: right,
        },
    ])?;
    let validation = validation.ok_or("five a class")?;
    assert_eq!(
        validation.wrong,
        vec![(
            "left".to_owned(),
            Some("odd-one".to_owned()),
            "right".to_owned()
        )]
    );
    assert_eq!(validation.correct(), 1);
    Ok(())
}

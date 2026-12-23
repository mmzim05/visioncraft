//! Edge segmentation on generated pictures and on a real photograph.

use edge_segment::{Holdout, Model, train, train_validated};
use image::{GrayImage, Luma};

/// Smooth grey ground, with a block of fine bright and dark stripes where `thing` says so: the
/// thing and the ground have the same average grey, so only the texture tells them apart.
fn textured(seed: u32, left: u32) -> (GrayImage, GrayImage) {
    let picture = GrayImage::from_fn(80, 60, |x, y| {
        let noise = ((x * 5 + y * 11 + seed * 7) % 5) as u8;
        if (left..left + 30).contains(&x) && (15..45).contains(&y) {
            Luma([if (x + y) % 2 == 0 { 60 } else { 190 }])
        } else {
            Luma([125 + noise])
        }
    });
    let mask = GrayImage::from_fn(80, 60, |x, y| {
        Luma(
            [if (left..left + 30).contains(&x) && (15..45).contains(&y) {
                255
            } else {
                0
            }],
        )
    });
    (picture, mask)
}

fn accuracy(found: &GrayImage, truth: &GrayImage) -> f64 {
    let same = found
        .pixels()
        .zip(truth.pixels())
        .filter(|(a, b)| a == b)
        .count();
    same as f64 / found.pixels().len() as f64
}

#[test]
fn texture_alone_separates_the_thing_in_a_new_picture() -> Result<(), Box<dyn std::error::Error>> {
    let model = train(&[textured(1, 10), textured(2, 25)])?;
    let (picture, truth) = textured(3, 40);
    let mask = model.segment(&picture);
    let score = accuracy(&mask, &truth);
    assert!(score > 0.95, "{score}");
    Ok(())
}

#[test]
fn the_model_round_trips_as_text_and_bad_training_is_refused()
-> Result<(), Box<dyn std::error::Error>> {
    let model = train(&[textured(1, 10)])?;
    // The numbers are written as text, so the last digit may move: the masks must not.
    let again = Model::from_text(&model.to_text())?;
    let (test, _) = textured(5, 30);
    assert_eq!(again.segment(&test), model.segment(&test));
    assert!(Model::from_text("zzz").is_err());
    let (picture, _) = textured(1, 10);
    let all_background = GrayImage::from_pixel(80, 60, Luma([0]));
    assert!(
        train(&[(picture.clone(), all_background)]).is_err_and(|e| e.to_string().contains("thing"))
    );
    let wrong_size = GrayImage::from_pixel(10, 10, Luma([0]));
    assert!(train(&[(picture, wrong_size)]).is_err_and(|e| e.to_string().contains("size")));
    Ok(())
}

#[test]
fn coins_on_paper_are_found_in_the_other_half_of_a_photograph()
-> Result<(), Box<dyn std::error::Error>> {
    let (width, height, pixels) = testkit::real_gray("coins.jpg", 480);
    let photo = GrayImage::from_raw(width, height, pixels).ok_or("picture")?;
    // The labels come from a threshold at the level halfway between the darkest and brightest
    // 5 per cent, which is a fair stand-in for a person's brush strokes on this photograph.
    let mut sorted: Vec<u8> = photo.as_raw().clone();
    sorted.sort_unstable();
    let level = ((u16::from(sorted[sorted.len() / 20]) + u16::from(sorted[sorted.len() * 19 / 20]))
        / 2) as u8;
    let mask = GrayImage::from_fn(width, height, |x, y| {
        Luma([if photo.get_pixel(x, y).0[0] < level {
            255
        } else {
            0
        }])
    });
    let half = width / 2;
    let crop = |image: &GrayImage, left: u32| {
        image::imageops::crop_imm(image, left, 0, half, height).to_image()
    };
    let model = train(&[(crop(&photo, 0), crop(&mask, 0))])?;
    let score = accuracy(&model.segment(&crop(&photo, half)), &crop(&mask, half));
    assert!(score > 0.9, "{score}");
    Ok(())
}

#[test]
fn ten_examples_are_checked_on_two_held_out_and_four_are_not_checked()
-> Result<(), Box<dyn std::error::Error>> {
    let examples: Vec<(GrayImage, GrayImage)> =
        (0..10).map(|i| textured(i, 5 + (i % 4) * 10)).collect();
    let (model, validation) = train_validated(&examples, Holdout::default())?;
    let validation = validation.ok_or("ten examples are enough to hold some out")?;
    let held: Vec<usize> = validation.checked.iter().map(|c| c.example).collect();
    assert_eq!(held, [0, 9]);
    for checked in &validation.checked {
        let truth = &examples[checked.example].1;
        assert_eq!(checked.found.dimensions(), truth.dimensions());
        assert!(accuracy(&checked.found, truth) > 0.95 && checked.overlap > 0.8);
    }
    assert!(
        validation.accuracy > 0.95 && validation.overlap > 0.85,
        "{validation:?}"
    );
    assert_eq!(model.samples.0 + model.samples.1, 10 * 80 * 60);
    let (_, none) = train_validated(&examples[..4], Holdout::default())?;
    assert!(none.is_none());
    Ok(())
}

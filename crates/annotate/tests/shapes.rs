//! The annotation shapes on small masks with counted pixels.

use annotate::{area, fill_polygon, fill_rect, stroke};
use image::{GrayImage, Luma};

fn blank() -> GrayImage {
    GrayImage::from_pixel(20, 20, Luma([0]))
}

#[test]
fn a_box_covers_the_pixels_whose_centres_are_inside_and_either_corner_order_works() {
    let mut mask = blank();
    fill_rect(&mut mask, (2.0, 3.0), (7.0, 5.0), true);
    // Columns 2..7 and rows 3..5 are 5 by 2 pixels.
    assert_eq!(area(&mask), 10);
    assert_eq!(mask.get_pixel(2, 3).0[0], 255);
    assert_eq!(mask.get_pixel(7, 3).0[0], 0);
    let mut other = blank();
    fill_rect(&mut other, (7.0, 5.0), (2.0, 3.0), true);
    assert_eq!(other, mask);
}

#[test]
fn a_triangle_is_filled_and_a_polygon_with_two_points_is_not() {
    let mut mask = blank();
    fill_polygon(&mut mask, &[(0.0, 0.0), (10.0, 0.0), (0.0, 10.0)], true);
    // Half of a 10 by 10 square, give or take the pixels on the slanted edge.
    assert!((45..=55).contains(&area(&mask)), "{}", area(&mask));
    assert_eq!(mask.get_pixel(1, 1).0[0], 255);
    assert_eq!(mask.get_pixel(9, 9).0[0], 0);
    let mut none = blank();
    fill_polygon(&mut none, &[(0.0, 0.0), (10.0, 0.0)], true);
    assert_eq!(area(&none), 0);
}

#[test]
fn a_brush_stroke_makes_a_band_that_the_eraser_takes_away_again() {
    let mut mask = blank();
    stroke(&mut mask, (3.0, 10.0), (16.0, 10.0), 2.0, true);
    // The band is about 4 pixels high and 13 + 4 wide, round at the ends.
    let painted = area(&mask);
    assert!((60..=75).contains(&painted), "{painted}");
    assert_eq!(mask.get_pixel(10, 9).0[0], 255);
    assert_eq!(mask.get_pixel(10, 14).0[0], 0);
    // A single click is a disc.
    let mut dot = blank();
    stroke(&mut dot, (10.0, 10.0), (10.0, 10.0), 3.0, true);
    assert!((24..=32).contains(&area(&dot)), "{}", area(&dot));
    // Erasing the same stroke clears it, and strokes past the edge are cut, not a panic.
    stroke(&mut mask, (3.0, 10.0), (16.0, 10.0), 2.0, false);
    assert_eq!(area(&mask), 0);
    stroke(&mut mask, (-5.0, -5.0), (3.0, 3.0), 4.0, true);
    assert!(area(&mask) > 0);
}

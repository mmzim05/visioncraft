//! Drawing on a mask: what the annotation tools of the studio do to a picture's mask.
//!
//! A mask is a grey picture of the same size as the picture it belongs to: 255 where the thing is,
//! 0 elsewhere. A brush stroke, a box and a polygon each switch pixels on or, when erasing, off.
//! Points are in picture pixels; a pixel is hit when its centre lies inside the shape.

use image::{GrayImage, Luma};

/// A point in picture pixels.
pub type Point = (f32, f32);

fn set(mask: &mut GrayImage, x: i64, y: i64, on: bool) {
    if x >= 0 && y >= 0 && (x as u32) < mask.width() && (y as u32) < mask.height() {
        mask.put_pixel(x as u32, y as u32, Luma([if on { 255 } else { 0 }]));
    }
}

/// A round brush dragged from `from` to `to`: every pixel within `radius` of the segment.
pub fn stroke(mask: &mut GrayImage, from: Point, to: Point, radius: f32, on: bool) {
    let reach = radius.ceil() as i64 + 1;
    let (min_x, max_x) = (
        from.0.min(to.0) as i64 - reach,
        from.0.max(to.0) as i64 + reach,
    );
    let (min_y, max_y) = (
        from.1.min(to.1) as i64 - reach,
        from.1.max(to.1) as i64 + reach,
    );
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let length_squared = dx * dx + dy * dy;
    for y in min_y.max(0)..=max_y.min(i64::from(mask.height()) - 1) {
        for x in min_x.max(0)..=max_x.min(i64::from(mask.width()) - 1) {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let along = if length_squared == 0.0 {
                0.0
            } else {
                (((px - from.0) * dx + (py - from.1) * dy) / length_squared).clamp(0.0, 1.0)
            };
            let (nx, ny) = (from.0 + along * dx, from.1 + along * dy);
            if (px - nx).powi(2) + (py - ny).powi(2) <= radius * radius {
                set(mask, x, y, on);
            }
        }
    }
}

/// The box between two opposite corners.
pub fn fill_rect(mask: &mut GrayImage, a: Point, b: Point, on: bool) {
    fill_polygon(mask, &[a, (b.0, a.1), b, (a.0, b.1)], on);
}

/// The inside of a polygon (even-odd rule). Fewer than three points change nothing.
pub fn fill_polygon(mask: &mut GrayImage, points: &[Point], on: bool) {
    if points.len() < 3 {
        return;
    }
    for y in 0..mask.height() {
        let row = y as f32 + 0.5;
        let mut crossings: Vec<f32> = Vec::new();
        for (index, &(x0, y0)) in points.iter().enumerate() {
            let (x1, y1) = points[(index + 1) % points.len()];
            if (y0 <= row) != (y1 <= row) {
                crossings.push(x0 + (row - y0) / (y1 - y0) * (x1 - x0));
            }
        }
        crossings.sort_by(f32::total_cmp);
        for pair in crossings.windows(2).step_by(2) {
            let first = (pair[0] - 0.5).ceil() as i64;
            let last = (pair[1] - 0.5).floor() as i64;
            for x in first..=last {
                set(mask, x, i64::from(y), on);
            }
        }
    }
}

/// How many pixels of the mask are on.
#[must_use]
pub fn area(mask: &GrayImage) -> usize {
    mask.pixels().filter(|pixel| pixel.0[0] > 127).count()
}

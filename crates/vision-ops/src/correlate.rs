use image::GrayImage;

/// A place where a template matches: the top-left corner of the template in the image, and
/// the zero-mean normalized cross-correlation there (1.0 is a perfect match).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Match {
    /// Column of the template's left edge.
    pub x: u32,
    /// Row of the template's top edge.
    pub y: u32,
    /// Correlation, from -1.0 to 1.0.
    pub score: f64,
}

/// A gray image as floats, with running sums so any window's sum and sum of squares take
/// constant time.
struct Plane {
    width: usize,
    height: usize,
    data: Vec<f32>,
    sum: Vec<f64>,
    sum_squares: Vec<f64>,
}

impl Plane {
    fn new(width: usize, height: usize, data: Vec<f32>) -> Self {
        let stride = width + 1;
        let mut sum = vec![0.0; stride * (height + 1)];
        let mut sum_squares = vec![0.0; stride * (height + 1)];
        for y in 0..height {
            let (mut row, mut row_squares) = (0.0, 0.0);
            for x in 0..width {
                let value = f64::from(data[y * width + x]);
                row += value;
                row_squares += value * value;
                sum[(y + 1) * stride + x + 1] = sum[y * stride + x + 1] + row;
                sum_squares[(y + 1) * stride + x + 1] =
                    sum_squares[y * stride + x + 1] + row_squares;
            }
        }
        Self {
            width,
            height,
            data,
            sum,
            sum_squares,
        }
    }

    fn from_gray(gray: &GrayImage) -> Self {
        let data = gray.as_raw().iter().map(|v| f32::from(*v)).collect();
        Self::new(gray.width() as usize, gray.height() as usize, data)
    }

    /// Averages every 2x2 block. An odd last row or column is dropped.
    fn halved(&self) -> Self {
        let (width, height) = (self.width / 2, self.height / 2);
        let mut data = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                let at = |dx: usize, dy: usize| self.data[(2 * y + dy) * self.width + 2 * x + dx];
                data.push((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) / 4.0);
            }
        }
        Self::new(width, height, data)
    }

    fn window(&self, table: &[f64], x: usize, y: usize, w: usize, h: usize) -> f64 {
        let stride = self.width + 1;
        table[(y + h) * stride + x + w] - table[y * stride + x + w] - table[(y + h) * stride + x]
            + table[y * stride + x]
    }
}

/// A template with its mean removed.
struct Template {
    width: usize,
    height: usize,
    centered: Vec<f32>,
    energy: f64,
}

impl Template {
    fn new(plane: &Plane) -> Self {
        let count = (plane.width * plane.height) as f32;
        let mean = plane.data.iter().sum::<f32>() / count;
        let centered: Vec<f32> = plane.data.iter().map(|v| v - mean).collect();
        let energy = centered.iter().map(|v| f64::from(*v) * f64::from(*v)).sum();
        Self {
            width: plane.width,
            height: plane.height,
            centered,
            energy,
        }
    }
}

fn zncc(plane: &Plane, template: &Template, x: usize, y: usize) -> f64 {
    let (w, h) = (template.width, template.height);
    let count = (w * h) as f64;
    let sum = plane.window(&plane.sum, x, y, w, h);
    let variance = plane.window(&plane.sum_squares, x, y, w, h) - sum * sum / count;
    if variance <= 1e-6 || template.energy <= 1e-6 {
        return 0.0;
    }
    let mut dot = 0.0_f64;
    for row in 0..h {
        let image_row = &plane.data[(y + row) * plane.width + x..(y + row) * plane.width + x + w];
        let template_row = &template.centered[row * w..(row + 1) * w];
        dot += image_row
            .iter()
            .zip(template_row)
            .map(|(a, b)| f64::from(a * b))
            .sum::<f64>();
    }
    dot / (variance * template.energy).sqrt()
}

/// Finds where `template` appears in `image`, best first.
///
/// The score is the zero-mean normalized cross-correlation, so a uniform change of brightness
/// or contrast does not matter. The search starts on a shrunken copy and refines the best
/// candidates at full size, which keeps large images fast. Matches scoring below `min_score`
/// are dropped, and a match within `gap` pixels of a better one is dropped too.
pub fn match_zncc(
    image: &GrayImage,
    template: &GrayImage,
    min_score: f64,
    max_matches: usize,
    gap: f64,
) -> Vec<Match> {
    let (iw, ih) = (image.width() as usize, image.height() as usize);
    let (tw, th) = (template.width() as usize, template.height() as usize);
    if tw == 0 || th == 0 || tw > iw || th > ih || max_matches == 0 {
        return Vec::new();
    }
    let mut images = vec![Plane::from_gray(image)];
    let mut templates = vec![Plane::from_gray(template)];
    while images.len() < 4 {
        let (Some(last_image), Some(last_template)) = (images.last(), templates.last()) else {
            break;
        };
        if last_template.width.min(last_template.height) < 24
            || last_image.width < 2 * last_template.width
        {
            break;
        }
        let (next_image, next_template) = (last_image.halved(), last_template.halved());
        images.push(next_image);
        templates.push(next_template);
    }
    let prepared: Vec<Template> = templates.iter().map(Template::new).collect();
    let top = images.len() - 1;
    let (plane, tpl) = (&images[top], &prepared[top]);
    let wanted = (4 * max_matches).max(8);
    let slack = if top == 0 { 0.0 } else { 0.25 };
    let mut found: Vec<Match> = Vec::new();
    for y in 0..=plane.height - tpl.height {
        for x in 0..=plane.width - tpl.width {
            let score = zncc(plane, tpl, x, y);
            if score >= min_score - slack {
                found.push(Match {
                    x: x as u32,
                    y: y as u32,
                    score,
                });
            }
        }
    }
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    found.truncate(wanted * 4);
    for level in (0..top).rev() {
        let (plane, tpl) = (&images[level], &prepared[level]);
        let slack = if level == 0 { 0.0 } else { 0.25 };
        let mut refined: Vec<Match> = Vec::new();
        for candidate in &found {
            let (cx, cy) = (candidate.x as usize * 2, candidate.y as usize * 2);
            let mut best: Option<Match> = None;
            for y in cy.saturating_sub(2)..=(cy + 2).min(plane.height - tpl.height) {
                for x in cx.saturating_sub(2)..=(cx + 2).min(plane.width - tpl.width) {
                    let score = zncc(plane, tpl, x, y);
                    if best.is_none_or(|b| score > b.score) {
                        best = Some(Match {
                            x: x as u32,
                            y: y as u32,
                            score,
                        });
                    }
                }
            }
            if let Some(best) = best.filter(|b| b.score >= min_score - slack) {
                refined.push(best);
            }
        }
        refined.sort_by(|a, b| b.score.total_cmp(&a.score));
        refined.dedup_by(|a, b| a.x == b.x && a.y == b.y);
        refined.truncate(wanted * 2);
        found = refined;
    }
    let mut kept: Vec<Match> = Vec::new();
    for candidate in found {
        if candidate.score < min_score || kept.len() >= max_matches {
            continue;
        }
        let far_enough = kept.iter().all(|other| {
            (f64::from(other.x) - f64::from(candidate.x))
                .hypot(f64::from(other.y) - f64::from(candidate.y))
                >= gap
        });
        if far_enough {
            kept.push(candidate);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(width: u32, height: u32, seed: u32) -> Vec<u8> {
        let mut state = seed;
        (0..width * height)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 24) as u8
            })
            .collect()
    }

    fn scene(width: u32, height: u32, pattern: &GrayImage, at: &[(u32, u32)]) -> GrayImage {
        let mut image =
            GrayImage::from_raw(width, height, noise(width, height, 99)).unwrap_or_default();
        for (ox, oy) in at {
            for (x, y, pixel) in pattern.enumerate_pixels() {
                image.put_pixel(ox + x, oy + y, *pixel);
            }
        }
        image
    }

    #[test]
    fn a_pasted_pattern_is_found_exactly() {
        let pattern = GrayImage::from_raw(12, 10, noise(12, 10, 7)).unwrap_or_default();
        let image = scene(80, 50, &pattern, &[(30, 15)]);
        let matches = match_zncc(&image, &pattern, 0.8, 1, 6.0);
        assert_eq!(matches.len(), 1);
        assert_eq!((matches[0].x, matches[0].y), (30, 15));
        assert!(matches[0].score > 0.999);
    }

    #[test]
    fn brightness_and_contrast_changes_do_not_matter() {
        let pattern = GrayImage::from_raw(12, 10, noise(12, 10, 7)).unwrap_or_default();
        let mut image = scene(80, 50, &pattern, &[(30, 15)]);
        for pixel in image.pixels_mut() {
            pixel.0[0] = (f64::from(pixel.0[0]) * 0.5 + 20.0) as u8;
        }
        let matches = match_zncc(&image, &pattern, 0.8, 1, 6.0);
        assert!(
            matches
                .first()
                .is_some_and(|m| (m.x, m.y) == (30, 15) && m.score > 0.95),
            "{matches:?}"
        );
    }

    #[test]
    fn random_noise_does_not_match() {
        let pattern = GrayImage::from_raw(12, 10, noise(12, 10, 7)).unwrap_or_default();
        let image = GrayImage::from_raw(80, 50, noise(80, 50, 5)).unwrap_or_default();
        assert!(match_zncc(&image, &pattern, 0.8, 3, 6.0).is_empty());
    }

    #[test]
    fn several_copies_are_found_best_first_and_close_ones_are_merged() {
        let pattern = GrayImage::from_raw(12, 10, noise(12, 10, 7)).unwrap_or_default();
        let image = scene(80, 50, &pattern, &[(30, 15), (55, 30)]);
        let matches = match_zncc(&image, &pattern, 0.8, 5, 6.0);
        assert_eq!(matches.len(), 2);
    }

    #[test]
    fn a_flat_template_or_a_template_too_big_gives_nothing() {
        let flat = GrayImage::from_pixel(8, 8, image::Luma([100]));
        let image = GrayImage::from_raw(40, 40, noise(40, 40, 3)).unwrap_or_default();
        assert!(match_zncc(&image, &flat, 0.5, 1, 4.0).is_empty());
        let big = GrayImage::from_raw(50, 50, noise(50, 50, 3)).unwrap_or_default();
        assert!(match_zncc(&image, &big, 0.5, 1, 4.0).is_empty());
    }

    #[test]
    fn the_pyramid_finds_a_large_template_in_a_large_image() {
        // 400 x 300 scene with a 64 x 48 pattern: searched on shrunken copies first.
        let pattern = GrayImage::from_raw(64, 48, noise(64, 48, 21)).unwrap_or_default();
        // Smooth the noise a little so shrinking keeps the structure.
        let smooth = imageproc::filter::gaussian_blur_f32(&pattern, 1.5);
        let image = scene(400, 300, &smooth, &[(211, 137)]);
        let matches = match_zncc(&image, &smooth, 0.7, 1, 20.0);
        assert!(
            matches.first().is_some_and(|m| (m.x, m.y) == (211, 137)),
            "{matches:?}"
        );
    }
}

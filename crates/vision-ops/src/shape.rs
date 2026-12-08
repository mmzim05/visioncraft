//! Edge-based shape matching: finds a template by the direction of its edges.
//!
//! The model is a set of edge points of the template, each with the direction of the
//! brightness gradient there. A pose (position, angle, scale) scores the mean agreement
//! (the dot product of unit directions) between the model's points and the image's
//! gradients under them. Because only edge directions count, the score ignores brightness
//! and contrast, and a part that is partly hidden or damaged loses only the points that are
//! missing.
//!
//! The search is coarse to fine: every pose is tried on a shrunken copy of the image, the
//! best candidates are tracked down to full size, and the last step reaches sub-pixel
//! position. Angles are in degrees, positive clockwise on screen, like `Rect`.

use image::GrayImage;
use tool_api::ToolError;

/// The most model points kept. More points score slower without finding the part better.
const MAX_POINTS: usize = 400;
/// A pyramid level is used only while the model still has this many points.
const MIN_POINTS: usize = 8;
/// The most pyramid levels, full size included.
const MAX_LEVELS: usize = 4;
/// Candidates kept after the coarse search, per wanted match.
const CANDIDATES_PER_MATCH: usize = 8;

/// How the direction of an image edge must relate to the template's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sense {
    /// Light and dark must be the same way round as in the template.
    Same,
    /// A part that is dark on light may match a template that is light on dark.
    Either,
}

/// What to search for.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeSearch {
    /// The smallest score to report, from 0 to 1.
    pub min_score: f64,
    /// The most matches to report.
    pub max_matches: usize,
    /// Matches whose centers are closer than this many pixels count as one.
    pub gap: f64,
    /// The smallest brightness change per pixel that counts as an edge.
    pub contrast: f64,
    /// Angles to try, in degrees, from the first to the second.
    pub angle_range: (f64, f64),
    /// Scales to try, from the first to the second. Equal values turn the scale search off.
    pub scale_range: (f64, f64),
    /// Whether the edge direction must keep its light and dark side.
    pub sense: Sense,
}

/// A place where the template matches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeMatch {
    /// Column of the template's center in the image (pixel edges are whole numbers).
    pub x: f64,
    /// Row of the template's center.
    pub y: f64,
    /// Angle of the part relative to the template, in degrees.
    pub angle_deg: f64,
    /// Size of the part relative to the template.
    pub scale: f64,
    /// Agreement of edge directions, 1.0 is perfect.
    pub score: f64,
}

/// Unit gradient directions of an image; zero where the edge is weaker than the contrast.
struct Field {
    width: usize,
    height: usize,
    ux: Vec<f32>,
    uy: Vec<f32>,
}

impl Field {
    fn new(gray: &GrayImage, contrast: f32) -> Self {
        let (width, height) = (gray.width() as usize, gray.height() as usize);
        let raw = gray.as_raw();
        let mut ux = vec![0.0; width * height];
        let mut uy = vec![0.0; width * height];
        if width >= 3 && height >= 3 {
            let at = |x: usize, y: usize| f32::from(raw[y * width + x]);
            for y in 1..height - 1 {
                for x in 1..width - 1 {
                    // Sobel, divided by 8 so the length is the brightness change per pixel.
                    let gx = (at(x + 1, y - 1) + 2.0 * at(x + 1, y) + at(x + 1, y + 1)
                        - at(x - 1, y - 1)
                        - 2.0 * at(x - 1, y)
                        - at(x - 1, y + 1))
                        / 8.0;
                    let gy = (at(x - 1, y + 1) + 2.0 * at(x, y + 1) + at(x + 1, y + 1)
                        - at(x - 1, y - 1)
                        - 2.0 * at(x, y - 1)
                        - at(x + 1, y - 1))
                        / 8.0;
                    let length = gx.hypot(gy);
                    if length >= contrast && length > 0.0 {
                        ux[y * width + x] = gx / length;
                        uy[y * width + x] = gy / length;
                    }
                }
            }
        }
        Self {
            width,
            height,
            ux,
            uy,
        }
    }
}

/// An edge point of the model: its offset from the template center and its direction.
#[derive(Clone, Copy)]
struct ModelPoint {
    x: f32,
    y: f32,
    ux: f32,
    uy: f32,
}

fn model_of(field: &Field) -> Vec<ModelPoint> {
    let strong: Vec<usize> = (0..field.ux.len())
        .filter(|&index| field.ux[index] != 0.0 || field.uy[index] != 0.0)
        .collect();
    let stride = strong.len().div_ceil(MAX_POINTS).max(1);
    let (half_width, half_height) = (field.width as f32 / 2.0, field.height as f32 / 2.0);
    strong
        .iter()
        .step_by(stride)
        .map(|&index| ModelPoint {
            x: (index % field.width) as f32 + 0.5 - half_width,
            y: (index / field.width) as f32 + 0.5 - half_height,
            ux: field.ux[index],
            uy: field.uy[index],
        })
        .collect()
}

/// A model point placed for one pose: a whole-pixel offset and the turned direction.
struct Placed {
    dx: i32,
    dy: i32,
    ux: f32,
    uy: f32,
}

fn place(model: &[ModelPoint], angle: f64, scale: f64) -> Vec<Placed> {
    let (sin, cos) = angle.sin_cos();
    let (sin, cos, scale) = (sin as f32, cos as f32, scale as f32);
    model
        .iter()
        .map(|point| Placed {
            dx: (scale * (point.x * cos - point.y * sin)).floor() as i32,
            dy: (scale * (point.x * sin + point.y * cos)).floor() as i32,
            ux: point.ux * cos - point.uy * sin,
            uy: point.ux * sin + point.uy * cos,
        })
        .collect()
}

/// The mean direction agreement of `placed` with the field when the template center is at
/// `(x, y)`. Stops early, returning 0, once the total can no longer reach `need`.
fn score(field: &Field, placed: &[Placed], (x, y): (i32, i32), sense: Sense, need: f32) -> f32 {
    let (width, height) = (field.width as i32, field.height as i32);
    let mut sum = 0.0_f32;
    for (index, point) in placed.iter().enumerate() {
        let (px, py) = (x + point.dx, y + point.dy);
        if (0..width).contains(&px) && (0..height).contains(&py) {
            let at = (py * width + px) as usize;
            let dot = point.ux * field.ux[at] + point.uy * field.uy[at];
            sum += match sense {
                Sense::Same => dot,
                Sense::Either => dot.abs(),
            };
        }
        if index % 8 == 7 && sum + ((placed.len() - index - 1) as f32) < need {
            return 0.0;
        }
    }
    sum / placed.len() as f32
}

/// Averages every 2x2 block. An odd last row or column is dropped.
fn halved(gray: &GrayImage) -> GrayImage {
    let (width, height) = (gray.width() / 2, gray.height() / 2);
    GrayImage::from_fn(width, height, |x, y| {
        let sum: u32 = [(0, 0), (1, 0), (0, 1), (1, 1)]
            .iter()
            .map(|(dx, dy)| u32::from(gray.get_pixel(x * 2 + dx, y * 2 + dy).0[0]))
            .sum();
        image::Luma([((sum + 2) / 4) as u8])
    })
}

/// The values from `low` to `high` in steps of at most `step`, both ends included. A span of
/// a full turn or more leaves out the last value, which equals the first.
pub(crate) fn steps(low: f64, high: f64, step: f64, full_turn: bool) -> Vec<f64> {
    let span = high - low;
    if span < 1e-9 {
        return vec![low];
    }
    let mut count = (span / step).ceil() as usize;
    if full_turn && span >= std::f64::consts::TAU - 1e-9 {
        count = count.saturating_sub(1).max(1);
        let step = span / (count + 1) as f64;
        return (0..=count).map(|index| low + index as f64 * step).collect();
    }
    (0..=count)
        .map(|index| (low + index as f64 * span / count as f64).min(high))
        .collect()
}

/// One level of the pyramid.
struct Level {
    field: Field,
    model: Vec<ModelPoint>,
    /// Pose steps that move the farthest model point by about one pixel.
    angle_step: f64,
    scale_step: f64,
}

#[derive(Clone, Copy)]
struct Candidate {
    x: i32,
    y: i32,
    angle: f64,
    scale: f64,
    score: f32,
}

/// Finds `template` in `image`, best first.
///
/// # Errors
///
/// Fails when the template has too few edges at this contrast to describe a shape, or when
/// the template is larger than the image.
pub fn match_shape(
    image: &GrayImage,
    template: &GrayImage,
    search: &ShapeSearch,
) -> Result<Vec<ShapeMatch>, ToolError> {
    if template.width() > image.width() || template.height() > image.height() {
        return Err(ToolError::Failed(
            "the template is larger than the search area".to_owned(),
        ));
    }
    let levels = build_levels(image, template, search)?;
    let top = levels.len() - 1;
    let (angle_low, angle_high) = (
        search.angle_range.0.to_radians(),
        search.angle_range.1.to_radians(),
    );
    let (scale_low, scale_high) = search.scale_range;
    let scale_search = scale_high - scale_low > 1e-9;

    let wanted = search.max_matches.max(1);
    let mut candidates = coarse_search(
        &levels[top],
        search,
        (angle_low, angle_high),
        (scale_low, scale_high),
        (search.min_score * 0.6).max(0.05) as f32,
        wanted * CANDIDATES_PER_MATCH,
        search.gap / f64::from(1_u32 << top),
    );
    for level_index in (0..top).rev() {
        let level = &levels[level_index];
        for candidate in &mut candidates {
            *candidate = refine(
                level,
                Candidate {
                    x: candidate.x * 2,
                    y: candidate.y * 2,
                    ..*candidate
                },
                2,
                (level.angle_step, level.scale_step),
                scale_search.then_some((scale_low, scale_high)),
                search.sense,
            );
        }
    }
    // Polish at full size with half steps, then read the position to a fraction of a pixel.
    let full = &levels[0];
    let mut found: Vec<ShapeMatch> = candidates
        .iter()
        .map(|candidate| {
            let polished = refine(
                full,
                *candidate,
                1,
                (full.angle_step / 2.0, full.scale_step / 2.0),
                scale_search.then_some((scale_low, scale_high)),
                search.sense,
            );
            subpixel(full, polished, search.sense)
        })
        .filter(|found| found.score >= search.min_score)
        .collect();
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<ShapeMatch> = Vec::new();
    for hit in found {
        if kept.len() >= wanted {
            break;
        }
        if kept
            .iter()
            .all(|other| (other.x - hit.x).hypot(other.y - hit.y) >= search.gap)
        {
            kept.push(hit);
        }
    }
    Ok(kept)
}

fn build_levels(
    image: &GrayImage,
    template: &GrayImage,
    search: &ShapeSearch,
) -> Result<Vec<Level>, ToolError> {
    let contrast = search.contrast as f32;
    let max_scale = search.scale_range.0.max(search.scale_range.1);
    let mut levels: Vec<Level> = Vec::new();
    let (mut image, mut template) = (image.clone(), template.clone());
    for index in 0..MAX_LEVELS {
        let model = model_of(&Field::new(&template, contrast));
        if model.len() < MIN_POINTS {
            if index == 0 {
                return Err(ToolError::Failed(
                    "the template has too few edges at this contrast".to_owned(),
                ));
            }
            break;
        }
        let radius = model
            .iter()
            .map(|point| f64::from(point.x.hypot(point.y)))
            .fold(1.0, f64::max);
        levels.push(Level {
            field: Field::new(&image, contrast),
            model,
            angle_step: (1.0 / (radius * max_scale))
                .clamp(0.2_f64.to_radians(), 8.0_f64.to_radians()),
            scale_step: (1.0 / radius).clamp(0.005, 0.05),
        });
        if template.width() < 24 || template.height() < 24 {
            break;
        }
        image = halved(&image);
        template = halved(&template);
    }
    Ok(levels)
}

/// Tries every pose at every position of the top level and keeps the best distinct places.
fn coarse_search(
    level: &Level,
    search: &ShapeSearch,
    angles: (f64, f64),
    scales: (f64, f64),
    threshold: f32,
    keep: usize,
    gap: f64,
) -> Vec<Candidate> {
    let (width, height) = (level.field.width, level.field.height);
    let angle_list = steps(angles.0, angles.1, level.angle_step, true);
    let scale_list = steps(scales.0, scales.1, level.scale_step, false);
    let need = threshold * level.model.len() as f32;
    let mut best = vec![(-1.0_f32, 0.0_f64, 0.0_f64); width * height];
    for &angle in &angle_list {
        for &scale in &scale_list {
            let placed = place(&level.model, angle, scale);
            for y in 0..height {
                for x in 0..width {
                    let value = score(
                        &level.field,
                        &placed,
                        (x as i32, y as i32),
                        search.sense,
                        need,
                    );
                    let slot = &mut best[y * width + x];
                    if value > slot.0 {
                        *slot = (value, angle, scale);
                    }
                }
            }
        }
    }
    let mut found = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let (value, angle, scale) = best[y * width + x];
            if value < threshold {
                continue;
            }
            let beaten = (y.saturating_sub(1)..=(y + 1).min(height - 1)).any(|ny| {
                (x.saturating_sub(1)..=(x + 1).min(width - 1))
                    .any(|nx| best[ny * width + nx].0 > value)
            });
            if !beaten {
                found.push(Candidate {
                    x: x as i32,
                    y: y as i32,
                    angle,
                    scale,
                    score: value,
                });
            }
        }
    }
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Candidate> = Vec::new();
    for candidate in found {
        if kept.len() >= keep {
            break;
        }
        let near = kept.iter().any(|other| {
            f64::from(other.x - candidate.x).hypot(f64::from(other.y - candidate.y)) < gap
        });
        if !near {
            kept.push(candidate);
        }
    }
    kept
}

/// Looks around a candidate: `radius` pixels either way, one step of angle and of scale
/// either way, and returns the best pose found (the candidate itself at worst).
fn refine(
    level: &Level,
    from: Candidate,
    radius: i32,
    (angle_step, scale_step): (f64, f64),
    scales: Option<(f64, f64)>,
    sense: Sense,
) -> Candidate {
    let mut best = Candidate {
        score: f32::NEG_INFINITY,
        ..from
    };
    let scale_offsets: &[f64] = if scales.is_some() {
        &[-1.0, 0.0, 1.0]
    } else {
        &[0.0]
    };
    for angle_offset in [-1.0, 0.0, 1.0] {
        for &scale_offset in scale_offsets {
            let angle = from.angle + angle_offset * angle_step;
            let mut scale = from.scale + scale_offset * scale_step;
            if let Some((low, high)) = scales {
                scale = scale.clamp(low, high);
            }
            let placed = place(&level.model, angle, scale);
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    let at = (from.x + dx, from.y + dy);
                    let value = score(&level.field, &placed, at, sense, f32::NEG_INFINITY);
                    if value > best.score {
                        best = Candidate {
                            x: at.0,
                            y: at.1,
                            angle,
                            scale,
                            score: value,
                        };
                    }
                }
            }
        }
    }
    best
}

/// Turns a whole-pixel pose into a match with the position refined by a parabola through
/// the scores at its four neighbors.
fn subpixel(level: &Level, pose: Candidate, sense: Sense) -> ShapeMatch {
    let placed = place(&level.model, pose.angle, pose.scale);
    let at = |dx: i32, dy: i32| {
        score(
            &level.field,
            &placed,
            (pose.x + dx, pose.y + dy),
            sense,
            f32::NEG_INFINITY,
        )
    };
    let peak = |before: f32, after: f32| {
        let curve = before - 2.0 * pose.score + after;
        if curve < -1e-6 {
            f64::from((0.5 * (before - after) / curve).clamp(-0.5, 0.5))
        } else {
            0.0
        }
    };
    ShapeMatch {
        x: f64::from(pose.x) + peak(at(-1, 0), at(1, 0)),
        y: f64::from(pose.y) + peak(at(0, -1), at(0, 1)),
        angle_deg: pose.angle.to_degrees(),
        scale: pose.scale,
        score: f64::from(pose.score),
    }
}

#[cfg(test)]
mod tests {
    use testkit::{PART_SIZE, part, paste_posed};

    use super::*;

    const WIDTH: usize = 160;
    const HEIGHT: usize = 120;

    fn template() -> Result<GrayImage, ToolError> {
        GrayImage::from_raw(PART_SIZE.0 as u32, PART_SIZE.1 as u32, part())
            .ok_or_else(|| ToolError::Failed("bad template".to_owned()))
    }

    /// A scene with the part at the given poses on a mid-gray background.
    fn scene(poses: &[((f64, f64), f64, f64)], background: u8) -> Result<GrayImage, ToolError> {
        let mut pixels = vec![background; WIDTH * HEIGHT];
        for (center, angle, scale) in poses {
            paste_posed(
                &mut pixels,
                WIDTH,
                &part(),
                PART_SIZE.0,
                *center,
                *angle,
                *scale,
            );
        }
        GrayImage::from_raw(WIDTH as u32, HEIGHT as u32, pixels)
            .ok_or_else(|| ToolError::Failed("bad scene".to_owned()))
    }

    fn search() -> ShapeSearch {
        ShapeSearch {
            min_score: 0.7,
            max_matches: 1,
            gap: 20.0,
            contrast: 12.0,
            angle_range: (-45.0, 45.0),
            scale_range: (1.0, 1.0),
            sense: Sense::Same,
        }
    }

    #[test]
    fn an_unturned_part_is_found_at_its_center() -> Result<(), ToolError> {
        let image = scene(&[((90.0, 60.0), 0.0, 1.0)], 100)?;
        let found = match_shape(&image, &template()?, &search())?;
        assert_eq!(found.len(), 1);
        let hit = found[0];
        assert!((hit.x - 90.0).hypot(hit.y - 60.0) < 1.0, "{hit:?}");
        assert!(hit.angle_deg.abs() < 2.0, "{hit:?}");
        assert!(hit.score > 0.9, "{hit:?}");
        Ok(())
    }

    #[test]
    fn a_turned_part_gives_its_angle() -> Result<(), ToolError> {
        for angle in [-30.0, 17.0, 40.0] {
            let image = scene(&[((70.0, 55.0), angle, 1.0)], 100)?;
            let found = match_shape(&image, &template()?, &search())?;
            let hit = *found
                .first()
                .ok_or_else(|| ToolError::Failed("not found".to_owned()))?;
            assert!((hit.x - 70.0).hypot(hit.y - 55.0) < 1.5, "{angle}: {hit:?}");
            assert!((hit.angle_deg - angle).abs() < 3.0, "{angle}: {hit:?}");
        }
        Ok(())
    }

    #[test]
    fn a_larger_part_gives_its_scale() -> Result<(), ToolError> {
        let image = scene(&[((80.0, 60.0), 10.0, 1.25)], 100)?;
        let wanted = ShapeSearch {
            scale_range: (0.8, 1.4),
            ..search()
        };
        let found = match_shape(&image, &template()?, &wanted)?;
        let hit = *found
            .first()
            .ok_or_else(|| ToolError::Failed("not found".to_owned()))?;
        assert!((hit.scale - 1.25).abs() < 0.08, "{hit:?}");
        assert!((hit.angle_deg - 10.0).abs() < 4.0, "{hit:?}");
        assert!((hit.x - 80.0).hypot(hit.y - 60.0) < 2.0, "{hit:?}");
        Ok(())
    }

    #[test]
    fn brightness_and_contrast_do_not_matter_but_polarity_does() -> Result<(), ToolError> {
        // The same part drawn dark on light: every edge direction flips.
        let mut image = scene(&[((90.0, 60.0), 0.0, 1.0)], 100)?;
        for pixel in image.pixels_mut() {
            pixel.0[0] = 255 - pixel.0[0];
        }
        let same = match_shape(&image, &template()?, &search())?;
        assert!(same.is_empty(), "{same:?}");
        let either = match_shape(
            &image,
            &template()?,
            &ShapeSearch {
                sense: Sense::Either,
                ..search()
            },
        )?;
        assert_eq!(either.len(), 1);
        assert!((either[0].x - 90.0).hypot(either[0].y - 60.0) < 1.0);
        // A dimmer picture of the part still matches.
        let dim = scene(&[((90.0, 60.0), 0.0, 1.0)], 100)?;
        let dim = GrayImage::from_fn(dim.width(), dim.height(), |x, y| {
            image::Luma([(dim.get_pixel(x, y).0[0] / 2) + 20])
        });
        assert_eq!(match_shape(&dim, &template()?, &search())?.len(), 1);
        Ok(())
    }

    #[test]
    fn a_partly_hidden_part_still_matches_with_a_lower_score() -> Result<(), ToolError> {
        let mut image = scene(&[((90.0, 60.0), 0.0, 1.0)], 100)?;
        // Cover the lower third of the part with background.
        for y in 70..90 {
            for x in 60..120 {
                image.put_pixel(x, y, image::Luma([100]));
            }
        }
        let found = match_shape(
            &image,
            &template()?,
            &ShapeSearch {
                min_score: 0.5,
                ..search()
            },
        )?;
        let hit = *found
            .first()
            .ok_or_else(|| ToolError::Failed("not found".to_owned()))?;
        assert!((hit.x - 90.0).hypot(hit.y - 60.0) < 2.0, "{hit:?}");
        assert!(hit.score < 0.9, "{hit:?}");
        Ok(())
    }

    #[test]
    fn several_parts_are_found_best_first_and_none_in_a_blank_image() -> Result<(), ToolError> {
        let image = scene(&[((45.0, 40.0), 0.0, 1.0), ((115.0, 80.0), 25.0, 1.0)], 100)?;
        let found = match_shape(
            &image,
            &template()?,
            &ShapeSearch {
                max_matches: 5,
                ..search()
            },
        )?;
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].score >= found[1].score);
        let blank = scene(&[], 100)?;
        assert!(match_shape(&blank, &template()?, &search())?.is_empty());
        Ok(())
    }

    #[test]
    fn a_featureless_or_oversized_template_is_an_error() -> Result<(), ToolError> {
        let flat = GrayImage::from_pixel(30, 30, image::Luma([90]));
        assert!(match_shape(&scene(&[], 100)?, &flat, &search()).is_err());
        let big = GrayImage::from_pixel(300, 300, image::Luma([90]));
        assert!(match_shape(&scene(&[], 100)?, &big, &search()).is_err());
        Ok(())
    }

    #[test]
    fn steps_cover_the_range() {
        assert_eq!(steps(1.0, 1.0, 0.1, false), vec![1.0]);
        let list = steps(0.0, 1.0, 0.3, false);
        assert_eq!(list.first(), Some(&0.0));
        assert_eq!(list.last(), Some(&1.0));
        assert!(list.windows(2).all(|pair| pair[1] - pair[0] <= 0.3 + 1e-9));
        let turn = steps(0.0, std::f64::consts::TAU, 0.5, true);
        assert!(*turn.last().unwrap_or(&0.0) < std::f64::consts::TAU - 0.1);
    }
}

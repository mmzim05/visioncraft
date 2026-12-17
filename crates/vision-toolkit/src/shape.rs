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

#[cfg(any(test, feature = "reference"))]
use std::collections::HashMap;

use image::GrayImage;
#[cfg(any(test, feature = "reference"))]
use rayon::prelude::*;
use tool_api::ToolError;

#[cfg(any(test, feature = "reference"))]
use crate::pose::{PoseScorer, PoseSearch, Request, search as search_poses};

/// The most model points kept. More points score slower without finding the part better.
const MAX_POINTS: usize = 400;
/// A pyramid level is used only while the model still has this many points.
const MIN_POINTS: usize = 8;
/// The most pyramid levels, full size included.
const MAX_LEVELS: usize = 4;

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
    /// The smallest brightness change per pixel that counts as an edge of the template.
    pub contrast: f64,
    /// The same for the picture searched. A dimmer or flatter picture than the template has
    /// weaker edges, so this can be lower than `contrast`. Zero means the same as `contrast`.
    pub scene_contrast: f64,
    /// Angles to try, in degrees, from the first to the second.
    pub angle_range: (f64, f64),
    /// Scales to try, from the first to the second. Equal values turn the scale search off.
    pub scale_range: (f64, f64),
    /// Whether the edge direction must keep its light and dark side.
    pub sense: Sense,
}

impl ShapeSearch {
    /// The edge limit for the picture searched.
    #[must_use]
    pub fn scene_limit(&self) -> f64 {
        if self.scene_contrast > 0.0 {
            self.scene_contrast
        } else {
            self.contrast
        }
    }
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

/// Sobel gradient at `(x, y)`, divided by 8 so its length is the brightness change per pixel.
fn sobel(at: &impl Fn(usize, usize) -> f32, x: usize, y: usize) -> (f32, f32) {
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
    (gx, gy)
}

/// How strong the strong edges of an image are: the gradient length (brightness change per
/// pixel) that 2 % of the pixels reach or pass. Zero for an image smaller than 3 x 3.
#[must_use]
pub fn edge_strength(gray: &GrayImage) -> f32 {
    let (width, height) = (gray.width() as usize, gray.height() as usize);
    if width < 3 || height < 3 {
        return 0.0;
    }
    let raw = gray.as_raw();
    let at = |x: usize, y: usize| f32::from(raw[y * width + x]);
    // A histogram in tenths of a gray level: a length is at most about 360.
    const BINS: usize = 4096;
    let mut counts = vec![0_usize; BINS];
    for y in 1..height - 1 {
        for x in 1..width - 1 {
            let (gx, gy) = sobel(&at, x, y);
            let bin = (gx.hypot(gy) * 10.0) as usize;
            counts[bin.min(BINS - 1)] += 1;
        }
    }
    let wanted = (width - 2) * (height - 2) / 50;
    let mut passed = 0;
    for (bin, count) in counts.iter().enumerate().rev() {
        passed += count;
        if passed > wanted {
            return bin as f32 / 10.0;
        }
    }
    0.0
}

/// The edge limit for a picture whose edges are weaker or stronger than the template's: the
/// template's `contrast` scaled by the ratio of the two pictures' [`edge_strength`] and halved
/// (a busy picture's strong edges make the ratio too high, and a limit too low costs less than
/// one too high), never above `contrast` and never below 2 gray levels (the noise of a
/// camera) or `contrast` itself when that is lower.
#[must_use]
pub fn relative_scene_limit(scene: &GrayImage, template: &GrayImage, contrast: f64) -> f64 {
    let (scene, template) = (edge_strength(scene), edge_strength(template));
    if template <= 0.0 {
        return contrast;
    }
    let ratio = (f64::from(scene) / f64::from(template)).min(1.0);
    (contrast * ratio * 0.5).max(contrast.min(2.0))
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
                    let (gx, gy) = sobel(&at, x, y);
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
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelPoint {
    /// Offset from the template center, to the right.
    pub x: f32,
    /// Offset from the template center, down.
    pub y: f32,
    /// Direction of the brightness gradient there (unit length), to the right.
    pub ux: f32,
    /// Direction of the brightness gradient there, down.
    pub uy: f32,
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

#[cfg(any(test, feature = "reference"))]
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

#[cfg(any(test, feature = "reference"))]
/// One level of the pyramid.
struct Level {
    field: Field,
    model: Vec<ModelPoint>,
}

#[cfg(any(test, feature = "reference"))]
/// The shape matcher as the pose search sees it, on the CPU.
struct Shaper {
    levels: Vec<Level>,
    sense: Sense,
    radius: f64,
}

#[cfg(any(test, feature = "reference"))]
impl Shaper {
    fn new(
        image: &GrayImage,
        template: &GrayImage,
        search: &ShapeSearch,
    ) -> Result<Self, ToolError> {
        let levels = build_levels(image, template, search)?;
        let radius = model_radius(&levels[0].model);
        Ok(Self {
            levels,
            sense: search.sense,
            radius,
        })
    }
}

#[cfg(any(test, feature = "reference"))]
impl PoseScorer for Shaper {
    fn top_level(&self) -> usize {
        self.levels.len() - 1
    }

    fn radius(&self) -> f64 {
        self.radius
    }

    fn image_size(&self, level: usize) -> (usize, usize) {
        (
            self.levels[level].field.width,
            self.levels[level].field.height,
        )
    }

    fn extent(&self, _: f64, _: f64, _: usize) -> (usize, usize) {
        (0, 0)
    }

    fn scan(&self, level: usize, poses: &[(f64, f64)], threshold: f32) -> Vec<(f32, u32)> {
        let level = &self.levels[level];
        let width = level.field.width;
        let need = threshold * level.model.len() as f32;
        let placed: Vec<Vec<Placed>> = poses
            .par_iter()
            .map(|&(angle, scale)| place(&level.model, angle, scale))
            .collect();
        let mut best = vec![(-1.0_f32, 0_u32); width * level.field.height];
        best.par_chunks_mut(width).enumerate().for_each(|(y, row)| {
            for (x, slot) in row.iter_mut().enumerate() {
                for (index, pose) in placed.iter().enumerate() {
                    let value = score(&level.field, pose, (x as i32, y as i32), self.sense, need);
                    if value > slot.0 {
                        *slot = (value, index as u32);
                    }
                }
            }
        });
        best
    }

    fn score(&self, level: usize, requests: &[Request]) -> Vec<f64> {
        let level = &self.levels[level];
        // One placed model per distinct pose, however many positions ask for it.
        let mut group_of: HashMap<(u64, u64), usize> = HashMap::new();
        let mut distinct: Vec<(f64, f64)> = Vec::new();
        let groups: Vec<usize> = requests
            .iter()
            .map(|request| {
                *group_of
                    .entry((request.angle.to_bits(), request.scale.to_bits()))
                    .or_insert_with(|| {
                        distinct.push((request.angle, request.scale));
                        distinct.len() - 1
                    })
            })
            .collect();
        let placed: Vec<Vec<Placed>> = distinct
            .par_iter()
            .map(|&(angle, scale)| place(&level.model, angle, scale))
            .collect();
        let (width, height) = (level.field.width as i64, level.field.height as i64);
        requests
            .par_iter()
            .zip(&groups)
            .map(|(request, &group)| {
                if !(0..width).contains(&request.left) || !(0..height).contains(&request.top) {
                    return f64::NEG_INFINITY;
                }
                f64::from(score(
                    &level.field,
                    &placed[group],
                    (request.left as i32, request.top as i32),
                    self.sense,
                    f32::NEG_INFINITY,
                ))
            })
            .collect()
    }

    fn coarse_threshold(&self, min_score: f64, _: usize) -> f64 {
        shape_coarse_threshold(min_score)
    }

    fn refine_floor(&self, _: f64, _: usize) -> f64 {
        -1.0
    }
}

/// Finds `template` in `image`, best first.
///
/// # Errors
///
/// Fails when the template has too few edges at this contrast to describe a shape, or when
/// the template is larger than the image.
#[cfg(any(test, feature = "reference"))]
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
    let shaper = Shaper::new(image, template, search)?;
    let found = search_poses(
        &shaper,
        &PoseSearch {
            min_score: search.min_score,
            max_matches: search.max_matches.max(1),
            gap: search.gap,
            angle_range: search.angle_range,
            scale_range: search.scale_range,
        },
    );
    Ok(found
        .into_iter()
        .map(|hit| ShapeMatch {
            x: hit.x,
            y: hit.y,
            angle_deg: hit.angle_deg,
            scale: hit.scale,
            score: hit.score,
        })
        .collect())
}

/// The edge points of `template` on each pyramid level, from full size down: the models a
/// shape search scores. Levels stop when the template gets small or loses its edges.
///
/// # Errors
///
/// Fails when the template has too few edges at this contrast to describe a shape.
pub fn shape_models(
    template: &GrayImage,
    contrast: f64,
) -> Result<Vec<Vec<ModelPoint>>, ToolError> {
    let mut models: Vec<Vec<ModelPoint>> = Vec::new();
    let mut template = template.clone();
    for index in 0..MAX_LEVELS {
        let model = model_of(&Field::new(&template, contrast as f32));
        if model.len() < MIN_POINTS {
            if index == 0 {
                return Err(ToolError::Failed(
                    "the template has too few edges at this contrast".to_owned(),
                ));
            }
            break;
        }
        models.push(model);
        if template.width() < 24 || template.height() < 24 {
            break;
        }
        template = halved(&template);
    }
    Ok(models)
}

/// A model point placed for one pose: whole-pixel offset `(dx, dy)` from the template center
/// and the turned direction `(ux, uy)`, as `[dx, dy, ux, uy]`.
#[must_use]
pub fn place_model(model: &[ModelPoint], angle: f64, scale: f64) -> Vec<[f32; 4]> {
    place(model, angle, scale)
        .into_iter()
        .map(|point| [point.dx as f32, point.dy as f32, point.ux, point.uy])
        .collect()
}

/// The radius of a model: how far its farthest point is from the template center.
#[must_use]
pub fn model_radius(model: &[ModelPoint]) -> f64 {
    model
        .iter()
        .map(|point| f64::from(point.x.hypot(point.y)))
        .fold(1.0, f64::max)
}

/// The score a place needs on the top level to stay a candidate.
#[must_use]
pub fn shape_coarse_threshold(min_score: f64) -> f64 {
    (min_score * 0.6).max(0.05)
}

#[cfg(any(test, feature = "reference"))]
fn build_levels(
    image: &GrayImage,
    template: &GrayImage,
    search: &ShapeSearch,
) -> Result<Vec<Level>, ToolError> {
    let contrast = search.contrast as f32;
    let scene_contrast = search.scene_limit() as f32;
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
        levels.push(Level {
            field: Field::new(&image, scene_contrast),
            model,
        });
        if template.width() < 24 || template.height() < 24 {
            break;
        }
        image = halved(&image);
        template = halved(&template);
    }
    Ok(levels)
}

#[cfg(test)]
mod tests {
    use testkit::{PART_SIZE, part, paste_posed};

    use super::*;

    fn ramp(step: u8) -> GrayImage {
        // Left half 50, right half 50 + step: one vertical edge of `step` gray levels.
        GrayImage::from_fn(40, 40, |x, _| {
            image::Luma([if x < 20 { 50 } else { 50 + step }])
        })
    }

    #[test]
    fn a_weaker_picture_gets_a_lower_edge_limit_and_never_a_higher_one() {
        // Strong edge pixels: 2 % of the picture is more than the 2 columns the edge touches
        // (5 %), so the strength is the edge's own gradient: Sobel / 8 of a step is step / 2.
        let strong = ramp(200);
        let weak = ramp(100);
        assert!((edge_strength(&strong) - 100.0).abs() < 0.2);
        assert!((edge_strength(&weak) - 50.0).abs() < 0.2);
        // Half as strong: 12 * 0.5 * 0.5 = 3.
        assert!((relative_scene_limit(&weak, &strong, 12.0) - 3.0).abs() < 0.01);
        // Stronger than the template: not above the template's limit (12 * 1 * 0.5 = 6).
        assert!((relative_scene_limit(&strong, &weak, 12.0) - 6.0).abs() < 0.01);
        // Very weak: not below 2 gray levels.
        assert!((relative_scene_limit(&ramp(10), &strong, 12.0) - 2.0).abs() < 0.01);
    }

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
            scene_contrast: 0.0,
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
    fn a_much_dimmer_picture_needs_its_own_lower_edge_limit() -> Result<(), ToolError> {
        // Edges a twenty-fifth as strong as the template's: below the template's limit of 12.
        let bright = scene(&[((90.0, 60.0), 0.0, 1.0)], 100)?;
        let dim = GrayImage::from_fn(bright.width(), bright.height(), |x, y| {
            image::Luma([(bright.get_pixel(x, y).0[0] / 25) + 20])
        });
        assert!(match_shape(&dim, &template()?, &search())?.is_empty());
        let lower = ShapeSearch {
            scene_contrast: 1.0,
            ..search()
        };
        let found = match_shape(&dim, &template()?, &lower)?;
        assert_eq!(found.len(), 1, "{found:?}");
        assert!((found[0].x - 90.0).hypot(found[0].y - 60.0) < 1.5);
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
}

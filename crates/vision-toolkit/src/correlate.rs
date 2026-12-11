//! Correlation matching: finds a template by comparing gray values.
//!
//! The score is the zero-mean normalized cross-correlation, so a uniform change of
//! brightness or contrast does not matter. [`match_zncc`] finds a shifted copy;
//! [`match_zncc_pose`] also tries turned and resized copies.

#[cfg(any(test, feature = "reference"))]
use std::collections::HashMap;

use image::GrayImage;
#[cfg(any(test, feature = "reference"))]
use rayon::prelude::*;

#[cfg(any(test, feature = "reference"))]
use crate::pose::{PoseMatch, PoseScorer, PoseSearch, Request, search as search_poses};

#[cfg(any(test, feature = "reference"))]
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

#[cfg(any(test, feature = "reference"))]
/// A gray image as floats, with running sums so any window's sum and sum of squares take
/// constant time.
struct Plane {
    width: usize,
    height: usize,
    data: Vec<f32>,
    sum: Vec<f64>,
    sum_squares: Vec<f64>,
}

#[cfg(any(test, feature = "reference"))]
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

#[cfg(any(test, feature = "reference"))]
/// The image at full size and shrunken by half up to three times.
fn pyramid(image: &GrayImage) -> Vec<Plane> {
    let mut planes = vec![Plane::from_gray(image)];
    while planes.len() < 4 {
        let Some(last) = planes.last() else { break };
        if last.width.min(last.height) < 16 {
            break;
        }
        let next = last.halved();
        planes.push(next);
    }
    planes
}

/// A template as gray values, and how much each pixel counts (1 inside the picture, 0 outside
/// it, in between where shrinking mixed the two). No weights means every pixel counts fully.
struct Raw {
    width: usize,
    height: usize,
    data: Vec<f32>,
    weight: Option<Vec<f32>>,
}

impl Raw {
    fn from_gray(gray: &GrayImage) -> Self {
        Self {
            width: gray.width() as usize,
            height: gray.height() as usize,
            data: gray.as_raw().iter().map(|v| f32::from(*v)).collect(),
            weight: None,
        }
    }

    /// Averages every 2x2 block, weighted by how much of each pixel counts.
    fn halved(&self) -> Self {
        let (width, height) = (self.width / 2, self.height / 2);
        let mut data = Vec::with_capacity(width * height);
        let mut weight = self
            .weight
            .as_ref()
            .map(|_| Vec::with_capacity(width * height));
        for y in 0..height {
            for x in 0..width {
                let (mut value, mut total) = (0.0_f32, 0.0_f32);
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let at = (2 * y + dy) * self.width + 2 * x + dx;
                    let w = self.weight.as_ref().map_or(1.0, |weights| weights[at]);
                    value += w * self.data[at];
                    total += w;
                }
                data.push(if total > 0.0 { value / total } else { 0.0 });
                if let Some(weight) = weight.as_mut() {
                    weight.push(total / 4.0);
                }
            }
        }
        Self {
            width,
            height,
            data,
            weight,
        }
    }
}

/// A template with its (weighted) mean removed.
struct Template {
    width: usize,
    height: usize,
    centered: Vec<f32>,
    #[cfg(any(test, feature = "reference"))]
    weight: Option<Vec<f32>>,
    /// Sum of the weights: the number of pixels that count.
    count: f64,
    energy: f64,
}

impl Template {
    fn new(raw: &Raw) -> Self {
        let weight_of = |index: usize| raw.weight.as_ref().map_or(1.0, |weights| weights[index]);
        let count: f64 = (0..raw.data.len()).map(|i| f64::from(weight_of(i))).sum();
        let mean = if count > 0.0 {
            (0..raw.data.len())
                .map(|i| f64::from(weight_of(i)) * f64::from(raw.data[i]))
                .sum::<f64>()
                / count
        } else {
            0.0
        };
        let mut energy = 0.0;
        let centered: Vec<f32> = (0..raw.data.len())
            .map(|i| {
                let (w, d) = (f64::from(weight_of(i)), f64::from(raw.data[i]) - mean);
                energy += w * d * d;
                (w * d) as f32
            })
            .collect();
        Self {
            width: raw.width,
            height: raw.height,
            centered,
            #[cfg(any(test, feature = "reference"))]
            weight: raw.weight.clone(),
            count,
            energy,
        }
    }
}

/// A window whose pixels differ from their mean by less than this (mean square, in gray
/// levels) is flat: it matches nothing.
const FLAT: f64 = 0.01;

#[cfg(any(test, feature = "reference"))]
/// Sums of products over one row, in eight independent lanes so the compiler can use SIMD.
fn row_dot(image: &[f32], centered: &[f32]) -> f32 {
    let mut lanes = [0.0_f32; 8];
    let ((image_chunks, image_tail), (template_chunks, template_tail)) =
        (image.as_chunks::<8>(), centered.as_chunks::<8>());
    let tail: f32 = image_tail
        .iter()
        .zip(template_tail)
        .map(|(a, b)| a * b)
        .sum();
    for (a, b) in image_chunks.iter().zip(template_chunks) {
        for lane in 0..8 {
            lanes[lane] += a[lane] * b[lane];
        }
    }
    lanes.iter().sum::<f32>() + tail
}

#[cfg(any(test, feature = "reference"))]
/// Like [`row_dot`], and also the weighted sum and sum of squares of the image row.
fn row_sums(image: &[f32], centered: &[f32], weight: &[f32]) -> (f32, f32, f32) {
    let mut dot = [0.0_f32; 8];
    let mut sum = [0.0_f32; 8];
    let mut squares = [0.0_f32; 8];
    let (image_chunks, image_tail) = image.as_chunks::<8>();
    let (template_chunks, template_tail) = centered.as_chunks::<8>();
    let (weight_chunks, weight_tail) = weight.as_chunks::<8>();
    let (mut tail_dot, mut tail_sum, mut tail_squares) = (0.0_f32, 0.0_f32, 0.0_f32);
    for ((a, c), w) in image_tail.iter().zip(template_tail).zip(weight_tail) {
        tail_dot += a * c;
        tail_sum += w * a;
        tail_squares += w * a * a;
    }
    for ((a, c), w) in image_chunks.iter().zip(template_chunks).zip(weight_chunks) {
        for lane in 0..8 {
            dot[lane] += a[lane] * c[lane];
            let weighted = w[lane] * a[lane];
            sum[lane] += weighted;
            squares[lane] += weighted * a[lane];
        }
    }
    (
        dot.iter().sum::<f32>() + tail_dot,
        sum.iter().sum::<f32>() + tail_sum,
        squares.iter().sum::<f32>() + tail_squares,
    )
}

#[cfg(any(test, feature = "reference"))]
fn zncc(plane: &Plane, template: &Template, x: usize, y: usize) -> f64 {
    let (w, h) = (template.width, template.height);
    let box_sum = plane.window(&plane.sum, x, y, w, h);
    let box_squares = plane.window(&plane.sum_squares, x, y, w, h);
    let deviation = box_squares - box_sum * box_sum / (w * h) as f64;
    if deviation <= FLAT * template.count || template.energy <= 1e-6 {
        return 0.0;
    }
    let row = |index: usize| (y + index) * plane.width + x;
    let (sum, sum_squares, dot) = match &template.weight {
        None => {
            let dot: f64 = (0..h)
                .map(|index| {
                    f64::from(row_dot(
                        &plane.data[row(index)..row(index) + w],
                        &template.centered[index * w..(index + 1) * w],
                    ))
                })
                .sum();
            (box_sum, box_squares, dot)
        }
        Some(weight) => {
            let (mut sum, mut sum_squares, mut dot) = (0.0_f64, 0.0_f64, 0.0_f64);
            for index in 0..h {
                let (d, s, q) = row_sums(
                    &plane.data[row(index)..row(index) + w],
                    &template.centered[index * w..(index + 1) * w],
                    &weight[index * w..(index + 1) * w],
                );
                dot += f64::from(d);
                sum += f64::from(s);
                sum_squares += f64::from(q);
            }
            (sum, sum_squares, dot)
        }
    };
    let variance = sum_squares - sum * sum / template.count;
    if variance <= FLAT * template.count {
        return 0.0;
    }
    dot / (variance * template.energy).sqrt()
}

/// Finds where `template` appears in `image`, best first.
///
/// The score is the zero-mean normalized cross-correlation, so a uniform change of brightness
/// or contrast does not matter. The search starts on a shrunken copy and refines the best
/// candidates at full size, which keeps large images fast. Matches scoring below `min_score`
/// are dropped, and a match within `gap` pixels of a better one is dropped too.
#[cfg(any(test, feature = "reference"))]
pub fn match_zncc(
    image: &GrayImage,
    template: &GrayImage,
    min_score: f64,
    max_matches: usize,
    gap: f64,
) -> Vec<Match> {
    search(
        &pyramid(image),
        &Raw::from_gray(template),
        min_score,
        max_matches,
        gap,
    )
}

#[cfg(any(test, feature = "reference"))]
/// The search behind [`match_zncc`], on an image pyramid built once for many templates.
fn search(
    images: &[Plane],
    template: &Raw,
    min_score: f64,
    max_matches: usize,
    gap: f64,
) -> Vec<Match> {
    let (iw, ih) = (images[0].width, images[0].height);
    let (tw, th) = (template.width, template.height);
    if tw == 0 || th == 0 || tw > iw || th > ih || max_matches == 0 {
        return Vec::new();
    }
    let mut templates = vec![Raw {
        width: tw,
        height: th,
        data: template.data.clone(),
        weight: template.weight.clone(),
    }];
    while templates.len() < images.len() {
        let (Some(last_image), Some(last_template)) =
            (images.get(templates.len() - 1), templates.last())
        else {
            break;
        };
        if last_template.width.min(last_template.height) < 24
            || last_image.width < 2 * last_template.width
        {
            break;
        }
        let next = last_template.halved();
        templates.push(next);
    }
    let prepared: Vec<Template> = templates.iter().map(Template::new).collect();
    let top = prepared.len() - 1;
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

/// The template as it looks when the part is turned by `angle` (radians, clockwise on screen)
/// and resized by `scale`, on the smallest box that holds it. Pixels of the box that lie
/// outside the template do not count.
fn posed(template: &GrayImage, angle: f64, scale: f64) -> Raw {
    if angle == 0.0 && (scale - 1.0).abs() < 1e-12 {
        return Raw::from_gray(template);
    }
    let (w, h) = (f64::from(template.width()), f64::from(template.height()));
    let (sin, cos) = angle.sin_cos();
    let width = (scale * (w * cos.abs() + h * sin.abs())).ceil().max(1.0) as usize;
    let height = (scale * (w * sin.abs() + h * cos.abs())).ceil().max(1.0) as usize;
    let at = |x: i64, y: i64| {
        let x = x.clamp(0, i64::from(template.width()) - 1) as u32;
        let y = y.clamp(0, i64::from(template.height()) - 1) as u32;
        f64::from(template.get_pixel(x, y).0[0])
    };
    let mut data = vec![0.0_f32; width * height];
    let mut weight = vec![0.0_f32; width * height];
    for y in 0..height {
        for x in 0..width {
            let (dx, dy) = (
                x as f64 + 0.5 - width as f64 / 2.0,
                y as f64 + 0.5 - height as f64 / 2.0,
            );
            let u = (dx * cos + dy * sin) / scale + w / 2.0 - 0.5;
            let v = (-dx * sin + dy * cos) / scale + h / 2.0 - 0.5;
            if u < -0.5 || v < -0.5 || u > w - 0.5 || v > h - 0.5 {
                continue;
            }
            let (x0, y0) = (u.floor() as i64, v.floor() as i64);
            let (fx, fy) = (u - x0 as f64, v - y0 as f64);
            let top = at(x0, y0) * (1.0 - fx) + at(x0 + 1, y0) * fx;
            let bottom = at(x0, y0 + 1) * (1.0 - fx) + at(x0 + 1, y0 + 1) * fx;
            data[y * width + x] = (top * (1.0 - fy) + bottom * fy) as f32;
            weight[y * width + x] = 1.0;
        }
    }
    Raw {
        width,
        height,
        data,
        weight: Some(weight),
    }
}

/// A window whose pixels differ from their mean by less than this (mean square, in gray
/// levels) is flat: it matches nothing. Exported so a GPU scorer applies the same rule.
pub const FLAT_WINDOW: f64 = FLAT;

/// A template at a pose, shrunken, as the numbers a scorer needs: the weighted, mean-removed
/// pixels, the weights, how many pixels count and the template's energy.
#[derive(Clone, Debug)]
pub struct PosedTemplate {
    /// Width of the box in pixels.
    pub width: usize,
    /// Height of the box in pixels.
    pub height: usize,
    /// Weight times (value minus the weighted mean), row by row.
    pub centered: Vec<f32>,
    /// How much each pixel counts, 0 outside the template and 1 inside it.
    pub weight: Vec<f32>,
    /// The sum of the weights.
    pub count: f64,
    /// The weighted sum of squares of the mean-removed values.
    pub energy: f64,
}

/// The template turned by `angle` (radians, clockwise on screen) and sized by `scale`, then
/// shrunken `level` times by halving.
#[must_use]
pub fn posed_template(template: &GrayImage, angle: f64, scale: f64, level: usize) -> PosedTemplate {
    let mut raw = posed(template, angle, scale);
    for _ in 0..level {
        raw = raw.halved();
    }
    let prepared = Template::new(&raw);
    let weight = raw
        .weight
        .unwrap_or_else(|| vec![1.0; prepared.width * prepared.height]);
    PosedTemplate {
        width: prepared.width,
        height: prepared.height,
        centered: prepared.centered,
        weight,
        count: prepared.count,
        energy: prepared.energy,
    }
}

/// The size of the box of [`posed_template`], without building it.
#[must_use]
pub fn posed_extent(size: (u32, u32), angle: f64, scale: f64, level: usize) -> (usize, usize) {
    let (w, h) = (f64::from(size.0), f64::from(size.1));
    let (width, height) = if angle == 0.0 && (scale - 1.0).abs() < 1e-12 {
        (w as usize, h as usize)
    } else {
        let (sin, cos) = angle.sin_cos();
        (
            (scale * (w * cos.abs() + h * sin.abs())).ceil().max(1.0) as usize,
            (scale * (w * sin.abs() + h * cos.abs())).ceil().max(1.0) as usize,
        )
    };
    (width >> level, height >> level)
}

/// The pyramid level where the correlation search tries every pose: the deepest one where the
/// template's short side is still at least 8 pixels, out of `levels` levels.
#[must_use]
pub fn correlation_top_level(template_size: (u32, u32), levels: usize) -> usize {
    let short = template_size.0.min(template_size.1) as usize;
    let mut top = 0;
    while top + 1 < levels && (short >> (top + 1)) >= 8 {
        top += 1;
    }
    top
}

/// Thresholds the correlation search uses.
#[must_use]
pub fn correlation_thresholds(min_score: f64, level: usize, top: usize) -> (f64, f64) {
    (
        min_score - if top == 0 { 0.1 } else { 0.3 },
        min_score - if level == 0 { 0.1 } else { 0.25 },
    )
}

#[cfg(any(test, feature = "reference"))]
/// The correlation matcher as the pose search sees it, on the CPU.
struct Correlator {
    images: Vec<Plane>,
    template: GrayImage,
    top: usize,
    radius: f64,
}

#[cfg(any(test, feature = "reference"))]
impl Correlator {
    fn new(image: &GrayImage, template: &GrayImage) -> Self {
        let images = pyramid(image);
        let (tw, th) = (template.width() as usize, template.height() as usize);
        let top = correlation_top_level(template.dimensions(), images.len());
        Self {
            images,
            template: template.clone(),
            top,
            radius: (tw as f64).hypot(th as f64) / 2.0,
        }
    }

    /// The template at a pose, shrunken `level` times, ready to score.
    fn at(&self, angle: f64, scale: f64, level: usize) -> Template {
        let mut raw = posed(&self.template, angle, scale);
        for _ in 0..level {
            raw = raw.halved();
        }
        Template::new(&raw)
    }
}

#[cfg(any(test, feature = "reference"))]
impl PoseScorer for Correlator {
    fn top_level(&self) -> usize {
        self.top
    }

    fn radius(&self) -> f64 {
        self.radius
    }

    fn image_size(&self, level: usize) -> (usize, usize) {
        (self.images[level].width, self.images[level].height)
    }

    fn extent(&self, angle: f64, scale: f64, level: usize) -> (usize, usize) {
        posed_extent(self.template.dimensions(), angle, scale, level)
    }

    fn scan(&self, level: usize, poses: &[(f64, f64)], _threshold: f32) -> Vec<(f32, u32)> {
        let plane = &self.images[level];
        let templates: Vec<Template> = poses
            .par_iter()
            .map(|&(angle, scale)| self.at(angle, scale, level))
            .collect();
        let mut best = vec![(-1.0_f32, 0_u32); plane.width * plane.height];
        best.par_chunks_mut(plane.width)
            .enumerate()
            .for_each(|(cy, row)| {
                for (cx, slot) in row.iter_mut().enumerate() {
                    for (index, tpl) in templates.iter().enumerate() {
                        // Place the template so its center falls in this cell.
                        let (Some(x), Some(y)) = (
                            cx.checked_sub(tpl.width / 2),
                            cy.checked_sub(tpl.height / 2),
                        ) else {
                            continue;
                        };
                        if x + tpl.width > plane.width || y + tpl.height > plane.height {
                            continue;
                        }
                        let value = zncc(plane, tpl, x, y) as f32;
                        if value > slot.0 {
                            *slot = (value, index as u32);
                        }
                    }
                }
            });
        best
    }

    fn score(&self, level: usize, requests: &[Request]) -> Vec<f64> {
        // One template per distinct pose, however many positions ask for it.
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
        let templates: Vec<Template> = distinct
            .par_iter()
            .map(|&(angle, scale)| self.at(angle, scale, level))
            .collect();
        let plane = &self.images[level];
        requests
            .par_iter()
            .zip(&groups)
            .map(|(request, &group)| {
                let tpl = &templates[group];
                let (Ok(x), Ok(y)) = (usize::try_from(request.left), usize::try_from(request.top))
                else {
                    return f64::NEG_INFINITY;
                };
                if x + tpl.width > plane.width || y + tpl.height > plane.height {
                    return f64::NEG_INFINITY;
                }
                zncc(plane, tpl, x, y)
            })
            .collect()
    }

    fn coarse_threshold(&self, min_score: f64, top: usize) -> f64 {
        correlation_thresholds(min_score, 0, top).0
    }

    fn refine_floor(&self, min_score: f64, level: usize) -> f64 {
        correlation_thresholds(min_score, level, 1).1
    }
}

/// Finds `template` in `image` turned and resized, best first.
///
/// Every angle and scale of the ranges is tried on a shrunken copy, the best places are
/// tracked down the pyramid with finer angle, scale and position, and the last step reads the
/// position to a fraction of a pixel. Pixels of a turned template's box that lie outside the
/// template do not count. A range of one value turns that search off.
#[cfg(any(test, feature = "reference"))]
pub fn match_zncc_pose(
    image: &GrayImage,
    template: &GrayImage,
    search_for: &PoseSearch,
) -> Vec<PoseMatch> {
    if template.width() == 0
        || template.height() == 0
        || template.width() > image.width()
        || template.height() > image.height()
    {
        return Vec::new();
    }
    search_poses(&Correlator::new(image, template), search_for)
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

    mod posed_parts {
        use testkit::{PART_SIZE, part, paste_posed};

        use super::*;

        const WIDTH: usize = 160;
        const HEIGHT: usize = 120;

        fn template() -> GrayImage {
            GrayImage::from_raw(PART_SIZE.0 as u32, PART_SIZE.1 as u32, part()).unwrap_or_default()
        }

        fn scene(poses: &[((f64, f64), f64, f64)]) -> GrayImage {
            // A gentle ramp so the background is not perfectly flat.
            let mut pixels: Vec<u8> = (0..WIDTH * HEIGHT)
                .map(|index| 90 + ((index % WIDTH) / 16) as u8)
                .collect();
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
            GrayImage::from_raw(WIDTH as u32, HEIGHT as u32, pixels).unwrap_or_default()
        }

        fn search() -> PoseSearch {
            PoseSearch {
                min_score: 0.8,
                max_matches: 1,
                gap: 20.0,
                angle_range: (-45.0, 45.0),
                scale_range: (1.0, 1.0),
            }
        }

        #[test]
        fn a_turned_part_gives_its_angle_and_center() {
            for angle in [-30.0, 17.0, 40.0] {
                let image = scene(&[((70.0, 55.0), angle, 1.0)]);
                let found = match_zncc_pose(&image, &template(), &search());
                let hit = found.first().copied();
                assert!(
                    hit.is_some_and(|h| (h.x - 70.0).hypot(h.y - 55.0) < 1.5
                        && (h.angle_deg - angle).abs() < 2.5
                        && h.score > 0.9),
                    "{angle}: {hit:?}"
                );
            }
        }

        #[test]
        fn a_larger_turned_part_gives_its_scale() {
            let image = scene(&[((80.0, 60.0), 10.0, 1.25)]);
            let wanted = PoseSearch {
                scale_range: (0.8, 1.4),
                ..search()
            };
            let hit = match_zncc_pose(&image, &template(), &wanted)
                .first()
                .copied();
            assert!(
                hit.is_some_and(|h| (h.scale - 1.25).abs() < 0.06
                    && (h.angle_deg - 10.0).abs() < 3.0
                    && (h.x - 80.0).hypot(h.y - 60.0) < 2.0),
                "{hit:?}"
            );
        }

        #[test]
        fn one_pose_is_the_same_as_a_shift_only_search() {
            let image = scene(&[((90.0, 60.0), 0.0, 1.0)]);
            let single = PoseSearch {
                angle_range: (0.0, 0.0),
                ..search()
            };
            let pose = match_zncc_pose(&image, &template(), &single);
            let plain = match_zncc(&image, &template(), 0.8, 1, 20.0);
            assert_eq!((pose.len(), plain.len()), (1, 1));
            let (pose, plain) = (pose[0], plain[0]);
            let (cx, cy) = (
                f64::from(plain.x) + f64::from(PART_SIZE.0 as u32) / 2.0,
                f64::from(plain.y) + f64::from(PART_SIZE.1 as u32) / 2.0,
            );
            assert!(
                (pose.x - cx).abs() <= 0.5 && (pose.y - cy).abs() <= 0.5,
                "{pose:?} {plain:?}"
            );
        }

        #[test]
        fn several_parts_and_no_part() {
            let image = scene(&[((45.0, 40.0), 0.0, 1.0), ((115.0, 80.0), 25.0, 1.0)]);
            let found = match_zncc_pose(
                &image,
                &template(),
                &PoseSearch {
                    max_matches: 5,
                    ..search()
                },
            );
            assert_eq!(found.len(), 2, "{found:?}");
            assert!(found[0].score >= found[1].score);
            assert!(match_zncc_pose(&scene(&[]), &template(), &search()).is_empty());
        }
    }
}

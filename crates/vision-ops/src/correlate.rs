//! Correlation matching: finds a template by comparing gray values.
//!
//! The score is the zero-mean normalized cross-correlation, so a uniform change of
//! brightness or contrast does not matter. [`match_zncc`] finds a shifted copy;
//! [`match_zncc_pose`] also tries turned and resized copies.

use image::GrayImage;

use crate::shape::steps;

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
            weight: raw.weight.clone(),
            count,
            energy,
        }
    }
}

/// A window whose pixels differ from their mean by less than this (mean square, in gray
/// levels) is flat: it matches nothing.
const FLAT: f64 = 0.01;

/// Sums of products over one row, in eight independent lanes so the compiler can use SIMD.
fn row_dot(image: &[f32], centered: &[f32]) -> f32 {
    let mut lanes = [0.0_f32; 8];
    let (image_chunks, template_chunks) = (image.chunks_exact(8), centered.chunks_exact(8));
    let tail: f32 = image_chunks
        .remainder()
        .iter()
        .zip(template_chunks.remainder())
        .map(|(a, b)| a * b)
        .sum();
    for (a, b) in image_chunks.zip(template_chunks) {
        for lane in 0..8 {
            lanes[lane] += a[lane] * b[lane];
        }
    }
    lanes.iter().sum::<f32>() + tail
}

/// Like [`row_dot`], and also the weighted sum and sum of squares of the image row.
fn row_sums(image: &[f32], centered: &[f32], weight: &[f32]) -> (f32, f32, f32) {
    let mut dot = [0.0_f32; 8];
    let mut sum = [0.0_f32; 8];
    let mut squares = [0.0_f32; 8];
    let image_chunks = image.chunks_exact(8);
    let template_chunks = centered.chunks_exact(8);
    let weight_chunks = weight.chunks_exact(8);
    let (mut tail_dot, mut tail_sum, mut tail_squares) = (0.0_f32, 0.0_f32, 0.0_f32);
    for ((a, c), w) in image_chunks
        .remainder()
        .iter()
        .zip(template_chunks.remainder())
        .zip(weight_chunks.remainder())
    {
        tail_dot += a * c;
        tail_sum += w * a;
        tail_squares += w * a * a;
    }
    for ((a, c), w) in image_chunks.zip(template_chunks).zip(weight_chunks) {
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

/// What to search for with [`match_zncc_pose`].
#[derive(Clone, Debug, PartialEq)]
pub struct PoseSearch {
    /// The smallest score to report.
    pub min_score: f64,
    /// The most matches to report.
    pub max_matches: usize,
    /// Matches whose centers are closer than this many pixels count as one.
    pub gap: f64,
    /// Angles to try, in degrees, from the first to the second.
    pub angle_range: (f64, f64),
    /// Scales to try, from the first to the second.
    pub scale_range: (f64, f64),
}

/// A place where a turned and resized template matches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PoseMatch {
    /// Column of the template's center in the image (pixel edges are whole numbers).
    pub x: f64,
    /// Row of the template's center.
    pub y: f64,
    /// Angle of the part relative to the template, in degrees, positive clockwise on screen.
    pub angle_deg: f64,
    /// Size of the part relative to the template.
    pub scale: f64,
    /// Correlation, from -1.0 to 1.0.
    pub score: f64,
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

/// A candidate pose: where the template's center is (in full-size pixels) and how it is
/// turned and sized.
#[derive(Clone, Copy)]
struct Pose {
    x: f64,
    y: f64,
    angle: f64,
    scale: f64,
    score: f64,
}

/// The template at `pose`, shrunken `level` times, ready to score.
fn level_template(template: &GrayImage, angle: f64, scale: f64, level: usize) -> Template {
    let mut raw = posed(template, angle, scale);
    for _ in 0..level {
        raw = raw.halved();
    }
    Template::new(&raw)
}

/// Scores `pose` on pyramid `level` with its template moved `shift` whole pixels (of that
/// level) from the nearest placement. `None` when the template's box leaves the image.
fn place_at(
    images: &[Plane],
    level: usize,
    tpl: &Template,
    pose: Pose,
    shift: (i32, i32),
) -> Option<Pose> {
    let plane = &images[level];
    let factor = f64::from(1_u32 << level);
    let left = (pose.x / factor - tpl.width as f64 / 2.0).round() as i64 + i64::from(shift.0);
    let top = (pose.y / factor - tpl.height as f64 / 2.0).round() as i64 + i64::from(shift.1);
    if left < 0
        || top < 0
        || left as usize + tpl.width > plane.width
        || top as usize + tpl.height > plane.height
    {
        return None;
    }
    Some(Pose {
        x: (left as f64 + tpl.width as f64 / 2.0) * factor,
        y: (top as f64 + tpl.height as f64 / 2.0) * factor,
        score: zncc(plane, tpl, left as usize, top as usize),
        ..pose
    })
}

/// Angle and scale steps that move the farthest template pixel by about one pixel of `level`.
fn pose_steps(radius: f64, level: usize) -> (f64, f64) {
    let factor = f64::from(1_u32 << level);
    (
        (factor / radius).clamp(0.25_f64.to_radians(), 10.0_f64.to_radians()),
        (factor / radius).clamp(0.005, 0.1),
    )
}

/// Finds `template` in `image` turned and resized, best first.
///
/// Every angle and scale of the ranges is tried on a shrunken copy, the best places are
/// tracked down the pyramid with finer angle, scale and position, and the last step reads the
/// position to a fraction of a pixel. Pixels of a turned template's box that lie outside the
/// template do not count. A range of one value turns that search off.
pub fn match_zncc_pose(
    image: &GrayImage,
    template: &GrayImage,
    search_for: &PoseSearch,
) -> Vec<PoseMatch> {
    let (tw, th) = (template.width() as usize, template.height() as usize);
    if tw == 0 || th == 0 || search_for.max_matches == 0 {
        return Vec::new();
    }
    let images = pyramid(image);
    let radius = (tw as f64).hypot(th as f64) / 2.0;
    let mut top = 0;
    while top + 1 < images.len() && (tw.min(th) >> (top + 1)) >= 8 {
        top += 1;
    }
    let (angle_top, scale_top) = pose_steps(radius, top);
    let angles = steps(
        search_for.angle_range.0.to_radians(),
        search_for.angle_range.1.to_radians(),
        angle_top,
        true,
    );
    let scales = steps(
        search_for.scale_range.0,
        search_for.scale_range.1,
        scale_top,
        false,
    );
    let (vary_angle, vary_scale) = (angles.len() > 1, scales.len() > 1);
    let slack = if top == 0 { 0.1 } else { 0.3 };
    let mut candidates = coarse_poses(
        &images,
        template,
        top,
        (&angles, &scales),
        search_for,
        search_for.min_score - slack,
    );
    for level in (0..top).rev() {
        let (angle_step, scale_step) = pose_steps(radius, level);
        let floor = search_for.min_score - if level == 0 { 0.1 } else { 0.25 };
        candidates = candidates
            .into_iter()
            .map(|candidate| {
                refine(
                    &images,
                    template,
                    level,
                    candidate,
                    2,
                    (
                        vary_angle.then_some(angle_step),
                        vary_scale.then_some(scale_step),
                    ),
                    search_for.scale_range,
                )
            })
            .filter(|candidate| candidate.score >= floor)
            .collect();
    }
    let (angle_full, scale_full) = pose_steps(radius, 0);
    let mut tuned: Vec<PoseMatch> = candidates
        .into_iter()
        .map(|candidate| {
            tune(
                &images,
                template,
                candidate,
                (
                    vary_angle.then_some(angle_full / 2.0),
                    vary_scale.then_some(scale_full / 2.0),
                ),
                search_for.scale_range,
            )
        })
        .filter(|found| found.score >= search_for.min_score)
        .collect();
    tuned.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<PoseMatch> = Vec::new();
    for found in tuned {
        if kept.len() >= search_for.max_matches {
            break;
        }
        if kept
            .iter()
            .all(|other| (other.x - found.x).hypot(other.y - found.y) >= search_for.gap)
        {
            kept.push(found);
        }
    }
    kept
}

/// Tries every pose at every position of pyramid level `top` and keeps the best distinct
/// places, as poses in full-size pixels.
fn coarse_poses(
    images: &[Plane],
    template: &GrayImage,
    top: usize,
    (angles, scales): (&[f64], &[f64]),
    search_for: &PoseSearch,
    threshold: f64,
) -> Vec<Pose> {
    let plane = &images[top];
    let factor = f64::from(1_u32 << top);
    let mut best: Vec<Option<(f64, f64, f64)>> = vec![None; plane.width * plane.height];
    let mut sizes: Vec<(usize, usize)> = vec![(0, 0); plane.width * plane.height];
    for &angle in angles {
        for &scale in scales {
            let tpl = level_template(template, angle, scale, top);
            if tpl.width > plane.width || tpl.height > plane.height {
                continue;
            }
            for y in 0..=plane.height - tpl.height {
                for x in 0..=plane.width - tpl.width {
                    let value = zncc(plane, &tpl, x, y);
                    // Index by the template's center so poses of different sizes compete.
                    let cx = (x + tpl.width / 2).min(plane.width - 1);
                    let cy = (y + tpl.height / 2).min(plane.height - 1);
                    let slot = cy * plane.width + cx;
                    if best[slot].is_none_or(|(score, _, _)| value > score) {
                        best[slot] = Some((value, angle, scale));
                        sizes[slot] = (tpl.width, tpl.height);
                    }
                }
            }
        }
    }
    let mut found: Vec<Pose> = Vec::new();
    for cy in 0..plane.height {
        for cx in 0..plane.width {
            let Some((value, angle, scale)) = best[cy * plane.width + cx] else {
                continue;
            };
            if value < threshold {
                continue;
            }
            let beaten = (cy.saturating_sub(1)..=(cy + 1).min(plane.height - 1)).any(|ny| {
                (cx.saturating_sub(1)..=(cx + 1).min(plane.width - 1)).any(|nx| {
                    best[ny * plane.width + nx].is_some_and(|(other, _, _)| other > value)
                })
            });
            if beaten {
                continue;
            }
            let (width, height) = sizes[cy * plane.width + cx];
            let left = cx - width / 2;
            let top_row = cy - height / 2;
            found.push(Pose {
                x: (left as f64 + width as f64 / 2.0) * factor,
                y: (top_row as f64 + height as f64 / 2.0) * factor,
                angle,
                scale,
                score: value,
            });
        }
    }
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let keep = search_for.max_matches * 8;
    let mut kept: Vec<Pose> = Vec::new();
    for pose in found {
        if kept.len() >= keep {
            break;
        }
        if kept
            .iter()
            .all(|other| (other.x - pose.x).hypot(other.y - pose.y) >= search_for.gap)
        {
            kept.push(pose);
        }
    }
    kept
}

/// Looks around a pose on pyramid `level`: `radius` pixels of that level either way, and one
/// step of angle and of scale either way where a step is given. Repeats from the best pose
/// found until nothing better is near (at most four times) and returns it.
fn refine(
    images: &[Plane],
    template: &GrayImage,
    level: usize,
    from: Pose,
    radius: i32,
    (angle_step, scale_step): (Option<f64>, Option<f64>),
    (scale_low, scale_high): (f64, f64),
) -> Pose {
    let angle_offsets: &[f64] = if angle_step.is_some() {
        &[-1.0, 0.0, 1.0]
    } else {
        &[0.0]
    };
    let scale_offsets: &[f64] = if scale_step.is_some() {
        &[-1.0, 0.0, 1.0]
    } else {
        &[0.0]
    };
    let mut center = from;
    for _ in 0..4 {
        let mut best = Pose {
            score: f64::NEG_INFINITY,
            ..center
        };
        for &angle_offset in angle_offsets {
            for &scale_offset in scale_offsets {
                let angle = center.angle + angle_offset * angle_step.unwrap_or(0.0);
                let scale = (center.scale + scale_offset * scale_step.unwrap_or(0.0))
                    .clamp(scale_low, scale_high);
                let tpl = level_template(template, angle, scale, level);
                let trial = Pose {
                    angle,
                    scale,
                    ..center
                };
                for dy in -radius..=radius {
                    for dx in -radius..=radius {
                        if let Some(moved) = place_at(images, level, &tpl, trial, (dx, dy)) {
                            if moved.score > best.score {
                                best = moved;
                            }
                        }
                    }
                }
            }
        }
        if best.score == f64::NEG_INFINITY {
            break;
        }
        let unchanged = best.angle == center.angle
            && best.scale == center.scale
            && (best.x - center.x).abs() < 1e-9
            && (best.y - center.y).abs() < 1e-9;
        center = best;
        if unchanged {
            break;
        }
    }
    center
}

/// Tunes a pose at full size: two rounds with the angle and scale steps halved each time, and
/// one pixel either way. Then reads the position to a fraction of a pixel.
fn tune(
    images: &[Plane],
    template: &GrayImage,
    start: Pose,
    (angle_step, scale_step): (Option<f64>, Option<f64>),
    scale_range: (f64, f64),
) -> PoseMatch {
    let mut best = refine(
        images,
        template,
        0,
        start,
        1,
        (angle_step, scale_step),
        scale_range,
    );
    let (angle_step, scale_step) = (angle_step.map(|s| s / 2.0), scale_step.map(|s| s / 2.0));
    best = refine(
        images,
        template,
        0,
        best,
        1,
        (angle_step, scale_step),
        scale_range,
    );
    let tpl = level_template(template, best.angle, best.scale, 0);
    let around = |dx: i32, dy: i32| {
        place_at(images, 0, &tpl, best, (dx, dy)).map_or(best.score, |pose| pose.score)
    };
    let peak = |before: f64, after: f64| {
        let curve = before - 2.0 * best.score + after;
        if curve < -1e-9 {
            (0.5 * (before - after) / curve).clamp(-0.5, 0.5)
        } else {
            0.0
        }
    };
    PoseMatch {
        x: best.x + peak(around(-1, 0), around(1, 0)),
        y: best.y + peak(around(0, -1), around(0, 1)),
        angle_deg: best.angle.to_degrees(),
        scale: best.scale,
        score: best.score,
    }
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

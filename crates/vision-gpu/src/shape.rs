//! Edge-based shape matching on the GPU: the same search as `vision_toolkit::match_shape`, with the
//! gradients and the scoring done by compute shaders.

use std::collections::HashMap;
use std::sync::Mutex;

use image::GrayImage;
use rayon::prelude::*;
use vision_toolkit::{
    ModelPoint, PoseMatch, PoseScorer, PoseSearch, Request, Sense, ShapeMatch, ShapeSearch,
    model_radius, place_model, shape_coarse_threshold, shape_models,
};

use crate::pyramid::{Level, Pyramid};
use crate::{Gpu, GpuError, GpuImage};

/// Unit gradient directions of every pyramid level, or zero where the edge is weaker than the
/// contrast. Sobel divided by 8, like the CPU path.
#[cfg(feature = "compile")]
const GRADIENT: &str = r"
@group(0) @binding(0) var<storage, read> gray: array<f32>;
@group(0) @binding(1) var<storage, read_write> units: array<f32>;
struct Params { offset: u32, width: u32, height: u32, contrast: f32 }
@group(0) @binding(2) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.width * p.height) { return; }
    let x = i % p.width;
    let y = i / p.width;
    let at = p.offset + i;
    units[2u * at] = 0.0;
    units[2u * at + 1u] = 0.0;
    if (x < 1u || y < 1u || x + 1u >= p.width || y + 1u >= p.height) { return; }
    let w = p.width;
    let o = p.offset;
    let a = gray[o + (y - 1u) * w + x - 1u];
    let b = gray[o + (y - 1u) * w + x];
    let c = gray[o + (y - 1u) * w + x + 1u];
    let d = gray[o + y * w + x - 1u];
    let f = gray[o + y * w + x + 1u];
    let g = gray[o + (y + 1u) * w + x - 1u];
    let h = gray[o + (y + 1u) * w + x];
    let k = gray[o + (y + 1u) * w + x + 1u];
    let gx = (c + 2.0 * f + k - a - 2.0 * d - g) / 8.0;
    let gy = (g + 2.0 * h + k - a - 2.0 * b - c) / 8.0;
    let length = sqrt(gx * gx + gy * gy);
    if (length >= p.contrast && length > 0.0) {
        units[2u * at] = gx / length;
        units[2u * at + 1u] = gy / length;
    }
}
";

/// Every pose at every cell of a level: the best score per cell. One thread per cell.
#[cfg(feature = "compile")]
const SCAN: &str = r"
@group(0) @binding(0) var<storage, read> units: array<f32>;
@group(0) @binding(1) var<storage, read> points: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> table: array<u32>;
@group(0) @binding(3) var<storage, read_write> best: array<f32>;
struct Params { offset: u32, width: u32, height: u32, poses: u32, threshold: f32, either: u32 }
@group(0) @binding(4) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.width * p.height) { return; }
    let cx = i32(i % p.width);
    let cy = i32(i / p.width);
    var top = -1.0;
    var index = 0u;
    for (var t = 0u; t < p.poses; t = t + 1u) {
        let start = table[2u * t];
        let n = table[2u * t + 1u];
        let need = p.threshold * f32(n);
        var sum = 0.0;
        var stopped = false;
        for (var k = 0u; k < n; k = k + 1u) {
            let point = points[start + k];
            let px = cx + i32(point.x);
            let py = cy + i32(point.y);
            if (px >= 0 && px < i32(p.width) && py >= 0 && py < i32(p.height)) {
                let at = p.offset + u32(py) * p.width + u32(px);
                let dot = point.z * units[2u * at] + point.w * units[2u * at + 1u];
                if (p.either == 1u) { sum = sum + abs(dot); } else { sum = sum + dot; }
            }
            if (k % 8u == 7u && sum + f32(n - k - 1u) < need) { stopped = true; break; }
        }
        var score = 0.0;
        if (!stopped) { score = sum / f32(n); }
        if (score > top) {
            top = score;
            index = t;
        }
    }
    best[2u * i] = top;
    best[2u * i + 1u] = f32(index);
}
";

/// A batch of placements: the score of one pose at one place. One thread per request.
#[cfg(feature = "compile")]
const SCORE: &str = r"
@group(0) @binding(0) var<storage, read> units: array<f32>;
@group(0) @binding(1) var<storage, read> points: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> table: array<u32>;
@group(0) @binding(3) var<storage, read> requests: array<i32>;
@group(0) @binding(4) var<storage, read_write> scores: array<f32>;
struct Params { offset: u32, width: u32, height: u32, count: u32, either: u32 }
@group(0) @binding(5) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.count) { return; }
    let t = u32(requests[3u * i]);
    let cx = requests[3u * i + 1u];
    let cy = requests[3u * i + 2u];
    if (cx < 0 || cx >= i32(p.width) || cy < 0 || cy >= i32(p.height)) {
        scores[i] = -1.0e30;
        return;
    }
    let start = table[2u * t];
    let n = table[2u * t + 1u];
    var sum = 0.0;
    for (var k = 0u; k < n; k = k + 1u) {
        let point = points[start + k];
        let px = cx + i32(point.x);
        let py = cy + i32(point.y);
        if (px >= 0 && px < i32(p.width) && py >= 0 && py < i32(p.height)) {
            let at = p.offset + u32(py) * p.width + u32(px);
            let dot = point.z * units[2u * at] + point.w * units[2u * at + 1u];
            if (p.either == 1u) { sum = sum + abs(dot); } else { sum = sum + dot; }
        }
    }
    scores[i] = sum / f32(n);
}
";

/// The most bytes of placed points one dispatch carries.
const POINT_BUDGET: u64 = 48 * 1024 * 1024;

/// The shape matcher on the GPU, as the pose search sees it.
struct GpuShaper<'a> {
    gpu: &'a Gpu,
    pyramid: Pyramid,
    units: wgpu::Buffer,
    models: Vec<Vec<ModelPoint>>,
    either: u32,
    radius: f64,
    error: Mutex<Option<GpuError>>,
}

/// Placed points packed for the GPU: the points, and a start and a count per pose.
struct Packed {
    points: wgpu::Buffer,
    table: wgpu::Buffer,
}

impl GpuShaper<'_> {
    fn level(&self, level: usize) -> Level {
        self.pyramid.levels[level]
    }

    fn fail(&self, error: GpuError) {
        let mut slot = self
            .error
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        slot.get_or_insert(error);
    }

    /// Places the model of `level` for every pose, in parallel, then packs them.
    fn place_all(&self, level: usize, poses: &[(f64, f64)]) -> Vec<Vec<[f32; 4]>> {
        poses
            .par_iter()
            .map(|&(angle, scale)| place_model(&self.models[level], angle, scale))
            .collect()
    }

    fn pack(&self, placed: &[Vec<[f32; 4]>]) -> Packed {
        let mut points: Vec<[f32; 4]> = Vec::new();
        let mut table: Vec<u32> = Vec::with_capacity(placed.len() * 2);
        for pose in placed {
            table.extend([points.len() as u32, pose.len() as u32]);
            points.extend(pose);
        }
        Packed {
            points: self.gpu.storage_from(bytemuck::cast_slice(&points)),
            table: self.gpu.storage_from(bytemuck::cast_slice(&table)),
        }
    }

    fn chunks(placed: &[Vec<[f32; 4]>]) -> Vec<std::ops::Range<usize>> {
        let mut ranges = Vec::new();
        let (mut start, mut bytes) = (0, 0_u64);
        for (index, pose) in placed.iter().enumerate() {
            let size = pose.len() as u64 * 16;
            if index > start && bytes + size > POINT_BUDGET {
                ranges.push(start..index);
                (start, bytes) = (index, 0);
            }
            bytes += size;
        }
        if start < placed.len() {
            ranges.push(start..placed.len());
        }
        ranges
    }

    fn try_scan(
        &self,
        level: usize,
        poses: &[(f64, f64)],
        threshold: f32,
    ) -> Result<Vec<(f32, u32)>, GpuError> {
        let info = self.level(level);
        let cells = (info.width * info.height) as usize;
        let placed = self.place_all(level, poses);
        let mut best = vec![(-1.0_f32, 0_u32); cells];
        for range in Self::chunks(&placed) {
            let packed = self.pack(&placed[range.clone()]);
            let out = self.gpu.storage(cells as u64 * 8);
            self.gpu.run(
                "shape_scan",
                &[&self.units, &packed.points, &packed.table, &out],
                bytemuck::cast_slice(&[
                    info.offset,
                    info.width,
                    info.height,
                    range.len() as u32,
                    threshold.to_bits(),
                    self.either,
                ]),
                cells as u64,
            );
            let floats = self.gpu.read_floats(&out, cells as u64 * 2)?;
            for (slot, pair) in best.iter_mut().zip(floats.as_chunks::<2>().0.iter()) {
                if pair[0] > slot.0 {
                    *slot = (pair[0], range.start as u32 + pair[1] as u32);
                }
            }
        }
        Ok(best)
    }

    fn try_score(&self, level: usize, requests: &[Request]) -> Result<Vec<f64>, GpuError> {
        let info = self.level(level);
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
        let placed = self.place_all(level, &distinct);
        let mut scores = vec![f64::NEG_INFINITY; requests.len()];
        for range in Self::chunks(&placed) {
            let packed = self.pack(&placed[range.clone()]);
            let mut owners: Vec<usize> = Vec::new();
            let mut words: Vec<i32> = Vec::new();
            for (index, (request, &group)) in requests.iter().zip(&groups).enumerate() {
                if range.contains(&group) {
                    owners.push(index);
                    words.extend([
                        (group - range.start) as i32,
                        i32::try_from(request.left).unwrap_or(i32::MIN),
                        i32::try_from(request.top).unwrap_or(i32::MIN),
                    ]);
                }
            }
            if owners.is_empty() {
                continue;
            }
            let wanted = self.gpu.storage_from(bytemuck::cast_slice(&words));
            let out = self.gpu.storage(owners.len() as u64 * 4);
            self.gpu.run(
                "shape_score",
                &[&self.units, &packed.points, &packed.table, &wanted, &out],
                bytemuck::cast_slice(&[
                    info.offset,
                    info.width,
                    info.height,
                    owners.len() as u32,
                    self.either,
                ]),
                owners.len() as u64,
            );
            let floats = self.gpu.read_floats(&out, owners.len() as u64)?;
            for (owner, value) in owners.iter().zip(floats) {
                if value > -1.0e29 {
                    scores[*owner] = f64::from(value);
                }
            }
        }
        Ok(scores)
    }
}

impl PoseScorer for GpuShaper<'_> {
    fn top_level(&self) -> usize {
        self.models.len() - 1
    }

    fn radius(&self) -> f64 {
        self.radius
    }

    fn image_size(&self, level: usize) -> (usize, usize) {
        let info = self.level(level);
        (info.width as usize, info.height as usize)
    }

    fn extent(&self, _: f64, _: f64, _: usize) -> (usize, usize) {
        (0, 0)
    }

    fn scan(&self, level: usize, poses: &[(f64, f64)], threshold: f32) -> Vec<(f32, u32)> {
        self.try_scan(level, poses, threshold)
            .unwrap_or_else(|error| {
                self.fail(error);
                let (w, h) = self.image_size(level);
                vec![(-1.0, 0); w * h]
            })
    }

    fn score(&self, level: usize, requests: &[Request]) -> Vec<f64> {
        self.try_score(level, requests).unwrap_or_else(|error| {
            self.fail(error);
            vec![f64::NEG_INFINITY; requests.len()]
        })
    }

    fn coarse_threshold(&self, min_score: f64, _: usize) -> f64 {
        shape_coarse_threshold(min_score)
    }

    fn refine_floor(&self, _: f64, _: usize) -> f64 {
        -1.0
    }
}

/// Finds `template` in `image` by the direction of its edges, on the GPU, best first.
///
/// The same search and scores as `vision_toolkit::match_shape`, up to the rounding of 32-bit
/// floats on the GPU. The image stays on the GPU.
///
/// # Errors
///
/// A GPU error, a template with too few edges at this contrast, a template larger than the
/// image, or an image the GPU cannot hold.
pub fn match_shape(
    gpu: &Gpu,
    image: &GpuImage,
    template: &GrayImage,
    search: &ShapeSearch,
) -> Result<Vec<ShapeMatch>, GpuError> {
    if template.width() > image.width() || template.height() > image.height() {
        return Err(GpuError::Invalid(
            "the template is larger than the search area".to_owned(),
        ));
    }
    let mut models = shape_models(template, search.contrast)
        .map_err(|error| GpuError::Invalid(error.to_string()))?;
    let pyramid = Pyramid::new(gpu, image)?;
    models.truncate(pyramid.levels.len());
    // Gradient directions of every level, in one buffer laid out like the pyramid.
    let total: u64 = pyramid
        .levels
        .iter()
        .map(|level| u64::from(level.width) * u64::from(level.height))
        .sum();
    gpu.check_size(total * 8)?;
    let units = gpu.storage(total * 8);
    for level in &pyramid.levels {
        gpu.run(
            "gradient",
            &[&pyramid.buffer, &units],
            bytemuck::cast_slice(&[
                level.offset,
                level.width,
                level.height,
                (search.scene_limit() as f32).to_bits(),
            ]),
            u64::from(level.width) * u64::from(level.height),
        );
    }
    let radius = model_radius(&models[0]);
    let scorer = GpuShaper {
        gpu,
        pyramid,
        units,
        models,
        either: u32::from(search.sense == Sense::Either),
        radius,
        error: Mutex::new(None),
    };
    let found: Vec<PoseMatch> = vision_toolkit::search_poses(
        &scorer,
        &PoseSearch {
            min_score: search.min_score,
            max_matches: search.max_matches.max(1),
            gap: search.gap,
            angle_range: search.angle_range,
            scale_range: search.scale_range,
        },
    );
    let error = scorer
        .error
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some(error) = error {
        return Err(error);
    }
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

#[cfg(feature = "compile")]
/// Every kernel of this file: its name and its WGSL text.
pub(crate) fn kernels() -> Vec<(&'static str, String)> {
    vec![
        ("gradient", GRADIENT.to_owned()),
        ("shape_scan", SCAN.to_owned()),
        ("shape_score", SCORE.to_owned()),
    ]
}

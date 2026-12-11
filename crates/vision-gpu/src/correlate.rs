//! Correlation matching on the GPU: the same search as `vision_toolkit::match_zncc_pose`, with the
//! scoring done by compute shaders.

use parking_lot::Mutex;

use image::GrayImage;
use vision_toolkit::{
    PoseMatch, PoseScorer, PoseSearch, PosedTemplate, Request, correlation_thresholds,
    correlation_top_level, posed_extent, posed_template,
};

use crate::poses::{self, PoseKernels};
use crate::pyramid::{Level, Pyramid};
use crate::{Gpu, GpuError, GpuImage};

/// Every pose at every cell: the best score per cell. One thread per cell.
#[cfg(feature = "compile")]
const SCAN: &str = r"
@group(0) @binding(0) var<storage, read> image: array<f32>;
@group(0) @binding(1) var<storage, read> tpl: array<f32>;
@group(0) @binding(2) var<storage, read> table: array<u32>;
@group(0) @binding(3) var<storage, read_write> best: array<f32>;
struct Params { offset: u32, width: u32, height: u32, count: u32, flat: f32 }
@group(0) @binding(4) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    let cells = p.width * p.height;
    if (i >= cells) { return; }
    let cx = i % p.width;
    let cy = i / p.width;
    var top = -1.0;
    var index = 0u;
    for (var t = 0u; t < p.count; t = t + 1u) {
        let at = table[t * 5u];
        let w = table[t * 5u + 1u];
        let h = table[t * 5u + 2u];
        let n = bitcast<f32>(table[t * 5u + 3u]);
        let energy = bitcast<f32>(table[t * 5u + 4u]);
        if (cx < w / 2u || cy < h / 2u) { continue; }
        let x = cx - w / 2u;
        let y = cy - h / 2u;
        if (x + w > p.width || y + h > p.height) { continue; }
        var sum = 0.0;
        var squares = 0.0;
        var dot = 0.0;
        for (var r = 0u; r < h; r = r + 1u) {
            let row = p.offset + (y + r) * p.width + x;
            let t_row = at + r * w;
            let w_row = at + w * h + r * w;
            for (var c = 0u; c < w; c = c + 1u) {
                let v = image[row + c] - 128.0;
                let weight = tpl[w_row + c];
                sum = sum + weight * v;
                squares = squares + weight * v * v;
                dot = dot + tpl[t_row + c] * v;
            }
        }
        let variance = squares - sum * sum / n;
        var score = 0.0;
        if (variance > p.flat * n && energy > 0.000001) {
            score = dot / sqrt(variance * energy);
        }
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
@group(0) @binding(0) var<storage, read> image: array<f32>;
@group(0) @binding(1) var<storage, read> tpl: array<f32>;
@group(0) @binding(2) var<storage, read> table: array<u32>;
@group(0) @binding(3) var<storage, read> requests: array<i32>;
@group(0) @binding(4) var<storage, read_write> scores: array<f32>;
struct Params { offset: u32, width: u32, height: u32, count: u32, flat: f32 }
@group(0) @binding(5) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.count) { return; }
    let t = u32(requests[3u * i]);
    let left = requests[3u * i + 1u];
    let top = requests[3u * i + 2u];
    let at = table[t * 5u];
    let w = table[t * 5u + 1u];
    let h = table[t * 5u + 2u];
    let n = bitcast<f32>(table[t * 5u + 3u]);
    let energy = bitcast<f32>(table[t * 5u + 4u]);
    if (left < 0 || top < 0 || u32(left) + w > p.width || u32(top) + h > p.height) {
        scores[i] = -1.0e30;
        return;
    }
    let x = u32(left);
    let y = u32(top);
    var sum = 0.0;
    var squares = 0.0;
    var dot = 0.0;
    for (var r = 0u; r < h; r = r + 1u) {
        let row = p.offset + (y + r) * p.width + x;
        let t_row = at + r * w;
        let w_row = at + w * h + r * w;
        for (var c = 0u; c < w; c = c + 1u) {
            let v = image[row + c] - 128.0;
            let weight = tpl[w_row + c];
            sum = sum + weight * v;
            squares = squares + weight * v * v;
            dot = dot + tpl[t_row + c] * v;
        }
    }
    let variance = squares - sum * sum / n;
    var score = 0.0;
    if (variance > p.flat * n && energy > 0.000001) {
        score = dot / sqrt(variance * energy);
    }
    scores[i] = score;
}
";

/// The most bytes of templates one dispatch carries.
const TEMPLATE_BUDGET: u64 = 48 * 1024 * 1024;

/// The correlation matcher on the GPU, as the pose search sees it.
struct GpuCorrelator<'a> {
    gpu: &'a Gpu,
    pyramid: Pyramid,
    template: GrayImage,
    top: usize,
    radius: f64,
    error: Mutex<Option<GpuError>>,
}

/// Templates packed for the GPU: pixel data, and five words per template.
struct Packed {
    data: wgpu::Buffer,
    meta: wgpu::Buffer,
    count: u32,
}

impl GpuCorrelator<'_> {
    fn fail(&self, error: GpuError) {
        let mut slot = self.error.lock();
        slot.get_or_insert(error);
    }

    fn pack(&self, templates: &[PosedTemplate]) -> Packed {
        let mut data: Vec<f32> = Vec::new();
        let mut meta: Vec<u32> = Vec::with_capacity(templates.len() * 5);
        for template in templates {
            meta.extend([
                data.len() as u32,
                template.width as u32,
                template.height as u32,
                (template.count as f32).to_bits(),
                (template.energy as f32).to_bits(),
            ]);
            data.extend(&template.centered);
            data.extend(&template.weight);
        }
        Packed {
            data: self.gpu.storage_from(bytemuck::cast_slice(&data)),
            meta: self.gpu.storage_from(bytemuck::cast_slice(&meta)),
            count: templates.len() as u32,
        }
    }

    fn params(&self, level: Level, count: u32) -> Vec<u8> {
        bytemuck::cast_slice(&[
            level.offset,
            level.width,
            level.height,
            count,
            (vision_toolkit::FLAT_WINDOW as f32).to_bits(),
        ])
        .to_vec()
    }
}

impl PoseKernels for GpuCorrelator<'_> {
    type Pose = PosedTemplate;
    const BUDGET: u64 = TEMPLATE_BUDGET;

    fn gpu(&self) -> &Gpu {
        self.gpu
    }

    fn level(&self, level: usize) -> Level {
        self.pyramid.levels[level]
    }

    fn make(&self, level: usize, angle: f64, scale: f64) -> PosedTemplate {
        posed_template(&self.template, angle, scale, level)
    }

    fn bytes(pose: &PosedTemplate) -> u64 {
        (pose.centered.len() + pose.weight.len()) as u64 * 4
    }

    fn run_scan(&self, info: Level, group: &[PosedTemplate], _: f32, cells: u64) -> wgpu::Buffer {
        let packed = self.pack(group);
        let out = self.gpu.storage(cells * 8);
        self.gpu.run(
            "zncc_scan",
            &[&self.pyramid.buffer, &packed.data, &packed.meta, &out],
            &self.params(info, packed.count),
            cells,
        );
        out
    }

    fn run_score(
        &self,
        info: Level,
        group: &[PosedTemplate],
        wanted: &wgpu::Buffer,
        places: u32,
    ) -> wgpu::Buffer {
        let packed = self.pack(group);
        let out = self.gpu.storage(u64::from(places) * 4);
        self.gpu.run(
            "zncc_score",
            &[
                &self.pyramid.buffer,
                &packed.data,
                &packed.meta,
                wanted,
                &out,
            ],
            &self.params(info, places),
            u64::from(places),
        );
        out
    }
}

impl PoseScorer for GpuCorrelator<'_> {
    fn top_level(&self) -> usize {
        self.top
    }

    fn radius(&self) -> f64 {
        self.radius
    }

    fn image_size(&self, level: usize) -> (usize, usize) {
        let info = self.level(level);
        (info.width as usize, info.height as usize)
    }

    fn extent(&self, angle: f64, scale: f64, level: usize) -> (usize, usize) {
        posed_extent(self.template.dimensions(), angle, scale, level)
    }

    fn scan(&self, level: usize, poses: &[(f64, f64)], _threshold: f32) -> Vec<(f32, u32)> {
        poses::scan(self, level, poses, 0.0).unwrap_or_else(|error| {
            self.fail(error);
            let (w, h) = self.image_size(level);
            vec![(-1.0, 0); w * h]
        })
    }

    fn score(&self, level: usize, requests: &[Request]) -> Vec<f64> {
        poses::score(self, level, requests).unwrap_or_else(|error| {
            self.fail(error);
            vec![f64::NEG_INFINITY; requests.len()]
        })
    }

    fn coarse_threshold(&self, min_score: f64, top: usize) -> f64 {
        correlation_thresholds(min_score, 0, top).0
    }

    fn refine_floor(&self, min_score: f64, level: usize) -> f64 {
        correlation_thresholds(min_score, level, 1).1
    }
}

/// Finds `template` in `image` turned and resized, on the GPU, best first.
///
/// The same search and scores as `vision_toolkit::match_zncc_pose`, up to the rounding of
/// 32-bit floats on the GPU. The image stays on the GPU: only the best score of each cell
/// and the scores of the candidates come back.
///
/// # Errors
///
/// A GPU error, or an image the GPU cannot hold.
pub fn match_zncc_pose(
    gpu: &Gpu,
    image: &GpuImage,
    template: &GrayImage,
    wanted: &PoseSearch,
) -> Result<Vec<PoseMatch>, GpuError> {
    if template.width() == 0
        || template.height() == 0
        || template.width() > image.width()
        || template.height() > image.height()
    {
        return Ok(Vec::new());
    }
    let pyramid = Pyramid::new(gpu, image)?;
    let top = correlation_top_level(template.dimensions(), pyramid.levels.len());
    let scorer = GpuCorrelator {
        gpu,
        pyramid,
        template: template.clone(),
        top,
        radius: f64::from(template.width()).hypot(f64::from(template.height())) / 2.0,
        error: Mutex::new(None),
    };
    let found = vision_toolkit::search_poses(&scorer, wanted);
    let error = scorer.error.lock().take();
    match error {
        Some(error) => Err(error),
        None => Ok(found),
    }
}

#[cfg(feature = "compile")]
/// Every kernel of this file: its name and its WGSL text.
pub(crate) fn kernels() -> Vec<(&'static str, String)> {
    vec![
        ("zncc_scan", SCAN.to_owned()),
        ("zncc_score", SCORE.to_owned()),
    ]
}

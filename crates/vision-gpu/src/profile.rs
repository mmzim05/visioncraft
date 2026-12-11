//! Brightness profiles along lines and across rectangles on the GPU, for the edge tools.
//!
//! The image stays on the GPU. Every scan line of a measurement is sampled in one dispatch and
//! only the profiles come back, a few thousand numbers instead of the whole picture.

use tool_api::{Environment, Point, Rect, ToolError, ToolOutput, Values};
use vision_toolkit::{Profiler, rect_axes, to_gray8};

use crate::{Gpu, GpuError, GpuImage};

/// Runs an edge tool's `measure` on the brightness profiles of the `image` input. When the image
/// is already on the GPU the profiles are sampled there: copying a picture in to sample a few
/// thousand points would cost more than the CPU takes, so a picture in host memory is measured on
/// the CPU. So is one the GPU fails on.
///
/// # Errors
///
/// The input is not an image, or `measure` fails on the CPU.
pub fn measure_profiles(
    environment: &dyn Environment,
    inputs: &Values,
    measure: impl Fn(&dyn Profiler) -> Result<ToolOutput, ToolError>,
) -> Result<ToolOutput, ToolError> {
    if let Some(gpu) = Gpu::from_environment(environment)
        && inputs.device_image("image")?.is_some()
    {
        let profiler = gpu
            .input(inputs, "image")
            .and_then(|image| Ok(gpu.profiler(&image)?));
        if let Ok(output) = profiler.and_then(|source| measure(&source)) {
            return Ok(output);
        }
    }
    measure(&to_gray8(inputs.image("image")?)?)
}

/// The two sampling kernels share this: bilinear brightness at an image coordinate, with the
/// border pixels repeated, exactly like `vision_toolkit::sample`.
#[cfg(feature = "compile")]
const SAMPLE: &str = r"
fn sample(x: f32, y: f32) -> f32 {
    let fx = clamp(x - 0.5, 0.0, f32(p.width) - 1.0);
    let fy = clamp(y - 0.5, 0.0, f32(p.height) - 1.0);
    let x0 = u32(floor(fx));
    let y0 = u32(floor(fy));
    let x1 = min(x0 + 1u, p.width - 1u);
    let y1 = min(y0 + 1u, p.height - 1u);
    let tx = fx - f32(x0);
    let ty = fy - f32(y0);
    let top = gray[y0 * p.width + x0] * (1.0 - tx) + gray[y0 * p.width + x1] * tx;
    let bottom = gray[y1 * p.width + x0] * (1.0 - tx) + gray[y1 * p.width + x1] * tx;
    return top * (1.0 - ty) + bottom * ty;
}

// The index of the scan whose samples include sample number `i`: the last one that starts at or
// before it.
fn owner(i: u32) -> u32 {
    var low = 0u;
    var high = p.scans;
    while (high - low > 1u) {
        let middle = (low + high) / 2u;
        if (table[3u * middle] <= i) { low = middle; } else { high = middle; }
    }
    return low;
}
";

#[cfg(feature = "compile")]
const LINES: &str = r"
@group(0) @binding(0) var<storage, read> gray: array<f32>;
@group(0) @binding(1) var<storage, read> table: array<u32>;
@group(0) @binding(2) var<storage, read> coords: array<f32>;
@group(0) @binding(3) var<storage, read_write> out: array<f32>;
struct Params { width: u32, height: u32, scans: u32, total: u32 }
@group(0) @binding(4) var<uniform> p: Params;
%SAMPLE%
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.total) { return; }
    let line = owner(i);
    let first = table[3u * line];
    let count = table[3u * line + 1u];
    let t = (f32(i - first) + 0.5) / f32(count);
    let sx = coords[4u * line];
    let sy = coords[4u * line + 1u];
    let ex = coords[4u * line + 2u];
    let ey = coords[4u * line + 3u];
    out[i] = sample(sx + (ex - sx) * t, sy + (ey - sy) * t);
}
";

#[cfg(feature = "compile")]
const RECTS: &str = r"
@group(0) @binding(0) var<storage, read> gray: array<f32>;
@group(0) @binding(1) var<storage, read> table: array<u32>;
@group(0) @binding(2) var<storage, read> coords: array<f32>;
@group(0) @binding(3) var<storage, read_write> out: array<f32>;
struct Params { width: u32, height: u32, scans: u32, total: u32 }
@group(0) @binding(4) var<uniform> p: Params;
%SAMPLE%
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.total) { return; }
    let rect = owner(i);
    let first = table[3u * rect];
    let taps = table[3u * rect + 2u];
    let ox = coords[9u * rect];
    let oy = coords[9u * rect + 1u];
    let ax = coords[9u * rect + 2u];
    let ay = coords[9u * rect + 3u];
    let bx = coords[9u * rect + 4u];
    let by = coords[9u * rect + 5u];
    let height = coords[9u * rect + 7u];
    let step = coords[9u * rect + 8u];
    let x = (f32(i - first) + 0.5) * step;
    var total = 0.0;
    for (var k = 0u; k < taps; k = k + 1u) {
        let y = (f32(k) + 0.5) * height / f32(taps);
        total = total + sample(ox + ax * x + bx * y, oy + ay * x + by * y);
    }
    out[i] = total / f32(taps);
}
";

/// An 8-bit gray image on the GPU that edge tools take profiles from.
pub struct GpuProfiler {
    gpu: Gpu,
    gray: GpuImage,
}

impl Gpu {
    /// A profile source for the gray values of `image`, which stays on the GPU.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] for an image the GPU path does not handle (it must be 8-bit mono,
    /// RGB or RGBA).
    pub fn profiler(&self, image: &GpuImage) -> Result<GpuProfiler, GpuError> {
        Ok(GpuProfiler {
            gpu: self.clone(),
            gray: self.to_gray(image)?,
        })
    }
}

fn failed(error: GpuError) -> ToolError {
    ToolError::from(error)
}

impl GpuProfiler {
    /// Runs `kernel` over `total` samples of scans described by `table` (first sample, count and
    /// taps per scan) and `coords`, and gives the samples back.
    fn run(
        &self,
        name: &'static str,
        table: &[u32],
        coords: &[f32],
        total: usize,
    ) -> Result<Vec<f32>, ToolError> {
        let scans = (table.len() / 3) as u32;
        let table = self.gpu.storage_from(bytemuck::cast_slice(table));
        let coords = self.gpu.storage_from(bytemuck::cast_slice(coords));
        let out = self.gpu.storage(total as u64 * 4);
        self.gpu.run(
            name,
            &[&self.gray.buffer, &table, &coords, &out],
            bytemuck::cast_slice(&[self.gray.width(), self.gray.height(), scans, total as u32]),
            total as u64,
        );
        self.gpu.read_floats(&out, total as u64).map_err(failed)
    }
}

/// Cuts a flat list of samples into one list per scan.
fn split(samples: &[f32], counts: &[usize]) -> Vec<Vec<f64>> {
    let mut at = 0;
    counts
        .iter()
        .map(|count| {
            let part = samples[at..at + count]
                .iter()
                .map(|v| f64::from(*v))
                .collect();
            at += count;
            part
        })
        .collect()
}

impl Profiler for GpuProfiler {
    fn lines(&self, lines: &[(Point, Point)]) -> Result<Vec<Vec<f64>>, ToolError> {
        if lines.is_empty() {
            return Ok(Vec::new());
        }
        let counts: Vec<usize> = lines
            .iter()
            .map(|(start, end)| (start.distance_to(*end).ceil() as usize).max(2))
            .collect();
        let mut table = Vec::with_capacity(lines.len() * 3);
        let mut first = 0_u32;
        for count in &counts {
            table.extend([first, *count as u32, 0]);
            first += *count as u32;
        }
        let coords: Vec<f32> = lines
            .iter()
            .flat_map(|(start, end)| [start.x as f32, start.y as f32, end.x as f32, end.y as f32])
            .collect();
        let samples = self.run("profile_lines", &table, &coords, first as usize)?;
        Ok(split(&samples, &counts))
    }

    fn rects(&self, rects: &[Rect]) -> Result<Vec<(Vec<f64>, f64)>, ToolError> {
        if rects.is_empty() {
            return Ok(Vec::new());
        }
        let counts: Vec<usize> = rects
            .iter()
            .map(|rect| (rect.width.ceil() as usize).max(2))
            .collect();
        let mut table = Vec::with_capacity(rects.len() * 3);
        let mut coords: Vec<f32> = Vec::with_capacity(rects.len() * 9);
        let mut first = 0_u32;
        for (rect, count) in rects.iter().zip(&counts) {
            let taps = (rect.height.ceil() as usize).max(1) as u32;
            table.extend([first, *count as u32, taps]);
            first += *count as u32;
            let (origin, along, across) = rect_axes(rect);
            coords.extend([
                origin.x as f32,
                origin.y as f32,
                along.x as f32,
                along.y as f32,
                across.x as f32,
                across.y as f32,
                rect.width as f32,
                rect.height as f32,
                (rect.width / *count as f64) as f32,
            ]);
        }
        let samples = self.run("profile_rects", &table, &coords, first as usize)?;
        Ok(split(&samples, &counts)
            .into_iter()
            .zip(rects.iter().zip(&counts))
            .map(|(profile, (rect, count))| (profile, rect.width / *count as f64))
            .collect())
    }
}

#[cfg(feature = "compile")]
/// Every kernel of this file: its name and its WGSL text.
pub(crate) fn kernels() -> Vec<(&'static str, String)> {
    vec![
        ("profile_lines", LINES.replace("%SAMPLE%", SAMPLE)),
        ("profile_rects", RECTS.replace("%SAMPLE%", SAMPLE)),
    ]
}

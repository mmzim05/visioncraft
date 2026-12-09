//! Resizing on the GPU, with the same filters and weights as the CPU resize tool (the `image`
//! crate): the weights are worked out on the CPU, the weighted sums on the GPU.

use crate::{Gpu, GpuError, GpuImage};

/// One axis of the resampling: for every output pixel, the first input pixel it reads, how many
/// it reads, and where its weights start.
#[cfg(feature = "compile")]
const RESAMPLE: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read> spans: array<u32>;
@group(0) @binding(2) var<storage, read> weights: array<f32>;
@group(0) @binding(3) var<storage, read_write> dst: array<f32>;
struct Params {
    src_width: u32, src_height: u32, dst_width: u32, dst_height: u32,
    channels: u32, vertical: u32, round: u32,
}
@group(0) @binding(4) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.dst_width * p.dst_height * p.channels) { return; }
    let c = i % p.channels;
    let pixel = i / p.channels;
    let x = pixel % p.dst_width;
    let y = pixel / p.dst_width;
    var axis = x;
    if (p.vertical == 1u) { axis = y; }
    let first = spans[3u * axis];
    let count = spans[3u * axis + 1u];
    let at = spans[3u * axis + 2u];
    var total = 0.0;
    for (var k = 0u; k < count; k = k + 1u) {
        var sx = x;
        var sy = y;
        if (p.vertical == 1u) { sy = first + k; } else { sx = first + k; }
        total = total + src[(sy * p.src_width + sx) * p.channels + c] * weights[at + k];
    }
    if (p.round == 1u) { total = clamp(floor(total + 0.5), 0.0, 255.0); }
    dst[i] = total;
}
";

/// The filters of the resize tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeFilter {
    /// The nearest pixel.
    Nearest,
    /// Linear interpolation (the triangle filter).
    Bilinear,
    /// Catmull-Rom cubic interpolation.
    Bicubic,
    /// Lanczos with three lobes.
    Lanczos,
}

impl ResizeFilter {
    fn support(self) -> f32 {
        match self {
            Self::Nearest => 0.0,
            Self::Bilinear => 1.0,
            Self::Bicubic => 2.0,
            Self::Lanczos => 3.0,
        }
    }

    fn kernel(self, x: f32) -> f32 {
        match self {
            Self::Nearest => 1.0,
            Self::Bilinear => {
                if x.abs() < 1.0 {
                    1.0 - x.abs()
                } else {
                    0.0
                }
            }
            Self::Bicubic => cubic_spline(x, 0.0, 0.5),
            Self::Lanczos => lanczos(x, 3.0),
        }
    }
}

fn sinc(t: f32) -> f32 {
    let a = t * std::f32::consts::PI;
    if t == 0.0 { 1.0 } else { a.sin() / a }
}

fn lanczos(x: f32, t: f32) -> f32 {
    if x.abs() < t {
        sinc(x) * sinc(x / t)
    } else {
        0.0
    }
}

fn cubic_spline(x: f32, b: f32, c: f32) -> f32 {
    let a = x.abs();
    let k = if a < 1.0 {
        (12.0 - 9.0 * b - 6.0 * c) * a.powi(3)
            + (-18.0 + 12.0 * b + 6.0 * c) * a.powi(2)
            + (6.0 - 2.0 * b)
    } else if a < 2.0 {
        (-b - 6.0 * c) * a.powi(3)
            + (6.0 * b + 30.0 * c) * a.powi(2)
            + (-12.0 * b - 48.0 * c) * a
            + (8.0 * b + 24.0 * c)
    } else {
        0.0
    };
    k / 6.0
}

/// The spans and weights of one axis, worked out the way the `image` crate does.
fn axis_weights(filter: ResizeFilter, from: u32, to: u32) -> (Vec<u32>, Vec<f32>) {
    let ratio = from as f32 / to as f32;
    let scale = ratio.max(1.0);
    let support = filter.support() * scale;
    let mut spans = Vec::with_capacity(to as usize * 3);
    let mut weights: Vec<f32> = Vec::new();
    for out in 0..to {
        let center = (out as f32 + 0.5) * ratio;
        let left = ((center - support).floor() as i64).clamp(0, i64::from(from) - 1) as u32;
        let right =
            ((center + support).ceil() as i64).clamp(i64::from(left) + 1, i64::from(from)) as u32;
        let center = center - 0.5;
        let start = weights.len();
        let mut sum = 0.0_f32;
        for index in left..right {
            let weight = filter.kernel((index as f32 - center) / scale);
            weights.push(weight);
            sum += weight;
        }
        for weight in &mut weights[start..] {
            *weight /= sum;
        }
        spans.extend([left, right - left, start as u32]);
    }
    (spans, weights)
}

impl Gpu {
    /// Resizes an image to `width` by `height` pixels. Like the CPU tool, the result is 8-bit RGB
    /// for color images and 8-bit mono for the rest.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] for a size of zero.
    pub fn resize(
        &self,
        image: &GpuImage,
        width: u32,
        height: u32,
        filter: ResizeFilter,
    ) -> Result<GpuImage, GpuError> {
        let image = &self.to_8bit(image)?;
        let format = image.format();
        if width == 0 || height == 0 || image.width() == 0 || image.height() == 0 {
            return Err(GpuError::Invalid(
                "an image cannot have a side of zero".to_owned(),
            ));
        }
        if (width, height) == (image.width(), image.height()) {
            return Ok(image.clone());
        }
        let channels = format.channels() as u32;
        // Rows first, as the `image` crate does, into a float image; then columns.
        let middle = self.create_image(image.width(), height, format)?;
        let out = self.create_image(width, height, format)?;
        let passes = [
            (image, &middle, image.height(), height, 1_u32, 0_u32),
            (&middle, &out, image.width(), width, 0, 1),
        ];
        for (source, target, from, to, vertical, round) in passes {
            let (spans, weights) = axis_weights(filter, from, to);
            let spans = self.storage_from(bytemuck::cast_slice(&spans));
            let weights = self.storage_from(bytemuck::cast_slice(&weights));
            self.run(
                "resample",
                &[&source.buffer, &spans, &weights, &target.buffer],
                bytemuck::cast_slice(&[
                    source.width(),
                    source.height(),
                    target.width(),
                    target.height(),
                    channels,
                    vertical,
                    round,
                ]),
                u64::from(target.width()) * u64::from(target.height()) * u64::from(channels),
            );
        }
        Ok(out)
    }
}

#[cfg(feature = "compile")]
/// Every kernel of this file: its name and its WGSL text.
pub(crate) fn kernels() -> Vec<(&'static str, String)> {
    vec![("resample", RESAMPLE.to_owned())]
}

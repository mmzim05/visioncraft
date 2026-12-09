use tool_api::{PixelFormat, SampleType};

use crate::{Gpu, GpuError, GpuImage};

#[cfg(feature = "compile")]
const TO_MONO: &str = r"
@group(0) @binding(0) var<storage, read> samples: array<f32>;
@group(0) @binding(1) var<storage, read_write> data: array<f32>;
struct Params { pixels: u32, channels: u32, scale: f32, offset: u32 }
@group(0) @binding(2) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.pixels) { return; }
    var value: f32;
    if (p.channels == 1u) {
        value = samples[i];
    } else {
        let b = i * p.channels;
        value = 0.299 * samples[b] + 0.587 * samples[b + 1u] + 0.114 * samples[b + 2u];
    }
    data[p.offset + i] = value * p.scale;
}
";

#[cfg(feature = "compile")]
const HALVE: &str = r"
@group(0) @binding(0) var<storage, read_write> data: array<f32>;
struct Params { src_offset: u32, src_width: u32, dst_offset: u32, dst_width: u32, dst_height: u32 }
@group(0) @binding(1) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.dst_width * p.dst_height) { return; }
    let x = i % p.dst_width;
    let y = i / p.dst_width;
    let a = p.src_offset + (2u * y) * p.src_width + 2u * x;
    let sum = data[a] + data[a + 1u] + data[a + p.src_width] + data[a + p.src_width + 1u];
    data[p.dst_offset + i] = sum * 0.25;
}
";

/// Where one pyramid level sits in the buffer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Level {
    pub offset: u32,
    pub width: u32,
    pub height: u32,
}

/// An image as 8-bit-range gray values, then shrunken by half up to three times, all in one
/// GPU buffer.
pub(crate) struct Pyramid {
    pub buffer: wgpu::Buffer,
    pub levels: Vec<Level>,
}

impl Pyramid {
    pub(crate) fn new(gpu: &Gpu, image: &GpuImage) -> Result<Self, GpuError> {
        let channels = image.format().channels();
        if !matches!(channels, 1 | 3 | 4) {
            return Err(GpuError::Invalid(format!(
                "cannot match on an image with {channels} channels"
            )));
        }
        // Gray values in the 0 to 255 range, whatever the storage: the CPU path does the same.
        let scale = gray_scale(image.format());
        let mut levels = vec![Level {
            offset: 0,
            width: image.width(),
            height: image.height(),
        }];
        let mut total = u64::from(image.width()) * u64::from(image.height());
        while levels.len() < 4 {
            let last = levels[levels.len() - 1];
            if last.width.min(last.height) < 16 {
                break;
            }
            let next = Level {
                offset: u32::try_from(total)
                    .map_err(|_| GpuError::TooLarge("the image is too large".to_owned()))?,
                width: last.width / 2,
                height: last.height / 2,
            };
            total += u64::from(next.width) * u64::from(next.height);
            levels.push(next);
        }
        gpu.check_size(total * 4)?;
        let buffer = gpu.storage(total * 4);
        let pixels = image.width() * image.height();
        gpu.run(
            "to_mono",
            &[&image.buffer, &buffer],
            bytemuck::cast_slice(&[pixels, channels as u32, scale.to_bits(), 0]),
            u64::from(pixels),
        );
        for pair in levels.windows(2) {
            let (src, dst) = (pair[0], pair[1]);
            gpu.run(
                "halve",
                &[&buffer],
                bytemuck::cast_slice(&[src.offset, src.width, dst.offset, dst.width, dst.height]),
                u64::from(dst.width) * u64::from(dst.height),
            );
        }
        Ok(Self { buffer, levels })
    }
}

/// What a stored sample is multiplied by to land in the 0 to 255 range.
fn gray_scale(format: PixelFormat) -> f32 {
    match format.sample() {
        SampleType::U8 => 1.0,
        SampleType::U16 => 255.0 / (((1_u32 << format.bit_depth()) - 1) as f32),
        SampleType::F32 => 255.0,
    }
}

#[cfg(feature = "compile")]
/// Every kernel of this file: its name and its WGSL text.
pub(crate) fn kernels() -> Vec<(&'static str, String)> {
    vec![("to_mono", TO_MONO.to_owned()), ("halve", HALVE.to_owned())]
}

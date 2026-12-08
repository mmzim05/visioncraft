use std::sync::Arc;

use tool_api::{DeviceImage, Image, PixelFormat, Samples, ToolError};
use wgpu::util::DeviceExt;

use crate::{Gpu, GpuError};

const UNPACK_U8: &str = r"
@group(0) @binding(0) var<storage, read> packed: array<u32>;
@group(0) @binding(1) var<storage, read_write> samples: array<f32>;
struct Params { count: u32 }
@group(0) @binding(2) var<uniform> params: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= params.count) { return; }
    samples[i] = f32((packed[i / 4u] >> ((i % 4u) * 8u)) & 255u);
}
";

const PACK_U8: &str = r"
@group(0) @binding(0) var<storage, read> samples: array<f32>;
@group(0) @binding(1) var<storage, read_write> packed: array<u32>;
struct Params { count: u32 }
@group(0) @binding(2) var<uniform> params: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let word = gid.y * (groups.x * 64u) + gid.x;
    if (word * 4u >= params.count) { return; }
    var value = 0u;
    for (var k = 0u; k < 4u; k = k + 1u) {
        let i = word * 4u + k;
        if (i < params.count) {
            value = value | (u32(clamp(round(samples[i]), 0.0, 255.0)) << (k * 8u));
        }
    }
    packed[word] = value;
}
";

/// An image on the GPU: one 32-bit float per sample, row by row, channels interleaved. It
/// remembers the pixel format it came from so [`Gpu::download`] gives the same format back.
#[derive(Clone)]
pub struct GpuImage {
    pub(crate) gpu: Gpu,
    pub(crate) buffer: Arc<wgpu::Buffer>,
    width: u32,
    height: u32,
    format: PixelFormat,
}

impl GpuImage {
    /// Width in pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The pixel format the image had before it was uploaded.
    #[must_use]
    pub const fn format(&self) -> PixelFormat {
        self.format
    }

    /// The GPU buffer that holds the samples.
    #[must_use]
    pub fn buffer(&self) -> Arc<wgpu::Buffer> {
        Arc::clone(&self.buffer)
    }

    /// Samples in the image.
    #[must_use]
    pub fn sample_count(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height) * self.format.channels() as u64
    }

    /// Bytes the image takes on the GPU.
    #[must_use]
    pub fn gpu_bytes(&self) -> u64 {
        self.sample_count() * 4
    }
}

impl Gpu {
    /// An empty (zero-filled) float image of the given size and format, for a kernel to write.
    ///
    /// # Errors
    ///
    /// [`GpuError::TooLarge`] when the image does not fit in one storage buffer.
    pub fn create_image(
        &self,
        width: u32,
        height: u32,
        format: PixelFormat,
    ) -> Result<GpuImage, GpuError> {
        let bytes = u64::from(width) * u64::from(height) * format.channels() as u64 * 4;
        self.check_size(bytes)?;
        Ok(GpuImage {
            gpu: self.clone(),
            buffer: Arc::new(self.storage(bytes)),
            width,
            height,
            format,
        })
    }

    fn check_size(&self, bytes: u64) -> Result<(), GpuError> {
        if bytes > self.max_buffer_bytes() {
            return Err(GpuError::TooLarge(format!(
                "an image of {bytes} bytes does not fit in a GPU buffer of {} bytes",
                self.max_buffer_bytes()
            )));
        }
        Ok(())
    }

    fn storage(&self, bytes: u64) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("image"),
            size: bytes.max(4),
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Copies an image to the GPU.
    ///
    /// # Errors
    ///
    /// [`GpuError::TooLarge`] when the image does not fit in one storage buffer.
    pub fn upload(&self, image: &Image) -> Result<GpuImage, GpuError> {
        let target = self.create_image(image.width(), image.height(), image.format())?;
        let count = u32::try_from(target.sample_count())
            .map_err(|_| GpuError::TooLarge("the image has too many samples".to_owned()))?;
        match image.samples() {
            Samples::U8(bytes) => {
                let mut padded = bytes.to_vec();
                padded.resize(padded.len().div_ceil(4) * 4, 0);
                let packed = self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("upload"),
                        contents: &padded,
                        usage: wgpu::BufferUsages::STORAGE,
                    });
                self.run(
                    "unpack_u8",
                    UNPACK_U8,
                    &[&packed, &target.buffer],
                    bytemuck::bytes_of(&count),
                    u64::from(count),
                );
            }
            Samples::U16(values) => {
                let floats: Vec<f32> = values.iter().map(|v| f32::from(*v)).collect();
                self.queue
                    .write_buffer(&target.buffer, 0, bytemuck::cast_slice(&floats));
            }
            Samples::F32(values) => {
                self.queue
                    .write_buffer(&target.buffer, 0, bytemuck::cast_slice(values));
            }
        }
        Ok(target)
    }

    /// Copies an image back to the CPU, in the pixel format it was uploaded with. 8-bit and
    /// 16-bit samples are rounded and clamped.
    ///
    /// # Errors
    ///
    /// [`GpuError::Readback`] when the GPU buffer cannot be mapped.
    pub fn download(&self, image: &GpuImage) -> Result<Image, GpuError> {
        let count = u32::try_from(image.sample_count())
            .map_err(|_| GpuError::TooLarge("the image has too many samples".to_owned()))?;
        let format = image.format;
        let samples = match format.sample() {
            tool_api::SampleType::U8 => {
                let words = u64::from(count).div_ceil(4);
                let packed = self.storage(words * 4);
                self.run(
                    "pack_u8",
                    PACK_U8,
                    &[&image.buffer, &packed],
                    bytemuck::bytes_of(&count),
                    words,
                );
                let mut bytes = self.read(&packed, words * 4)?;
                bytes.truncate(count as usize);
                Samples::U8(bytes.into())
            }
            tool_api::SampleType::U16 => {
                let floats = self.read_floats(&image.buffer, u64::from(count))?;
                let max = f32::from(u16::MAX);
                Samples::U16(
                    floats
                        .iter()
                        .map(|v| v.round().clamp(0.0, max) as u16)
                        .collect(),
                )
            }
            tool_api::SampleType::F32 => {
                Samples::F32(self.read_floats(&image.buffer, u64::from(count))?.into())
            }
        };
        Image::new(image.width, image.height, format, samples)
            .map_err(|error| GpuError::Invalid(error.to_string()))
    }

    fn read_floats(&self, buffer: &wgpu::Buffer, count: u64) -> Result<Vec<f32>, GpuError> {
        let bytes = self.read(buffer, count * 4)?;
        Ok(bytemuck::cast_slice::<u8, f32>(&bytes).to_vec())
    }

    /// Reads `bytes` bytes from the start of `buffer`.
    pub(crate) fn read(&self, buffer: &wgpu::Buffer, bytes: u64) -> Result<Vec<u8>, GpuError> {
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: bytes.max(4),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("readback"),
            });
        encoder.copy_buffer_to_buffer(buffer, 0, &staging, 0, bytes.max(4));
        self.queue.submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        staging
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                // The receiver is waiting below; a send failure only means it gave up.
                let _ = sender.send(result);
            });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| GpuError::Readback(error.to_string()))?;
        receiver
            .recv()
            .map_err(|error| GpuError::Readback(error.to_string()))?
            .map_err(|error| GpuError::Readback(error.to_string()))?;
        let data = staging
            .slice(..)
            .get_mapped_range()
            .map_err(|error| GpuError::Readback(error.to_string()))?;
        let mut bytes_out = data.to_vec();
        drop(data);
        staging.unmap();
        bytes_out.truncate(bytes as usize);
        Ok(bytes_out)
    }
}

impl DeviceImage for GpuImage {
    fn width(&self) -> u32 {
        self.width
    }

    fn height(&self) -> u32 {
        self.height
    }

    fn format(&self) -> PixelFormat {
        self.format
    }

    fn device_bytes(&self) -> u64 {
        self.gpu_bytes()
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn read_back(&self) -> Result<Image, ToolError> {
        Ok(self.gpu.download(self)?)
    }
}

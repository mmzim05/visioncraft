//! Image filters on the GPU: gray conversion, Gaussian blur and sharpening, threshold, histogram
//! and Sobel gradients.
//!
//! Every filter takes and gives a [`GpuImage`]. The 8-bit filters work on mono images of 8-bit
//! values (0 to 255 in the float samples) and give the same values as the CPU tools, which are
//! built on `imageproc`: results are cut to whole numbers the same way (truncated, not
//! rounded), so a chain of GPU tools matches the chain of CPU tools to within a gray level.

use tool_api::{Layout, PixelFormat, SampleType};

use crate::{Gpu, GpuError, GpuImage};

const TO_GRAY: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read_write> dst: array<f32>;
struct Params { pixels: u32, channels: u32 }
@group(0) @binding(2) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.pixels) { return; }
    if (p.channels == 1u) {
        dst[i] = src[i];
        return;
    }
    let b = i * p.channels;
    let weighted = 299u * u32(src[b]) + 587u * u32(src[b + 1u]) + 114u * u32(src[b + 2u]);
    dst[i] = f32((weighted + 500u) / 1000u);
}
";

const THRESHOLD: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read_write> dst: array<f32>;
struct Params { count: u32, level: f32, invert: u32 }
@group(0) @binding(2) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.count) { return; }
    let above = src[i] > p.level;
    if (p.invert == 1u) { dst[i] = select(255.0, 0.0, above); } else { dst[i] = select(0.0, 255.0, above); }
}
";

const HISTOGRAM: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read_write> bins: array<atomic<u32>>;
struct Params { count: u32 }
@group(0) @binding(2) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.count) { return; }
    atomicAdd(&bins[u32(src[i])], 1u);
}
";

/// One pass of a separable filter along a row (`vertical` = 0) or a column (`vertical` = 1),
/// with the border pixels repeated. `cut` = 1 truncates the result to a whole gray level, like
/// an 8-bit image; 0 keeps the float.
const SEPARABLE: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read> taps: array<f32>;
@group(0) @binding(2) var<storage, read_write> dst: array<f32>;
struct Params { width: u32, height: u32, radius: u32, vertical: u32, cut: u32 }
@group(0) @binding(3) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.width * p.height) { return; }
    let x = i32(i % p.width);
    let y = i32(i / p.width);
    var acc = 0.0;
    for (var k = 0u; k < 2u * p.radius + 1u; k = k + 1u) {
        let offset = i32(k) - i32(p.radius);
        var at: u32;
        if (p.vertical == 1u) {
            at = u32(clamp(y + offset, 0, i32(p.height) - 1)) * p.width + u32(x);
        } else {
            at = u32(y) * p.width + u32(clamp(x + offset, 0, i32(p.width) - 1));
        }
        acc = acc + taps[k] * src[at];
    }
    if (p.cut == 1u) { acc = clamp(floor(acc), 0.0, 255.0); }
    dst[i] = acc;
}
";

/// Unsharp masking: `(1 + amount) * original - amount * blurred`, cut to a gray level.
const UNSHARP: &str = r"
@group(0) @binding(0) var<storage, read> original: array<f32>;
@group(0) @binding(1) var<storage, read> blurred: array<f32>;
@group(0) @binding(2) var<storage, read_write> dst: array<f32>;
struct Params { count: u32, amount: f32 }
@group(0) @binding(3) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.count) { return; }
    let v = (1.0 + p.amount) * original[i] - p.amount * blurred[i];
    dst[i] = clamp(floor(v), 0.0, 255.0);
}
";

/// The length of the Sobel gradient, cut to a whole number: `sqrt(h^2 + v^2)`.
const SOBEL: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read_write> dst: array<f32>;
struct Params { width: u32, height: u32 }
@group(0) @binding(2) var<uniform> p: Params;

fn at(x: i32, y: i32) -> f32 {
    let cx = clamp(x, 0, i32(p.width) - 1);
    let cy = clamp(y, 0, i32(p.height) - 1);
    return src[u32(cy) * p.width + u32(cx)];
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.width * p.height) { return; }
    let x = i32(i % p.width);
    let y = i32(i / p.width);
    let h = (at(x + 1, y - 1) + 2.0 * at(x + 1, y) + at(x + 1, y + 1))
          - (at(x - 1, y - 1) + 2.0 * at(x - 1, y) + at(x - 1, y + 1));
    let v = (at(x - 1, y + 1) + 2.0 * at(x, y + 1) + at(x + 1, y + 1))
          - (at(x - 1, y - 1) + 2.0 * at(x, y - 1) + at(x + 1, y - 1));
    dst[i] = floor(sqrt(h * h + v * v));
}
";

/// The taps of a Gaussian of standard deviation `sigma`, as `imageproc` builds them: a radius
/// of twice the sigma rounded up, normalised to a sum of one.
fn gaussian_taps(sigma: f32) -> Vec<f32> {
    let radius = (2.0 * sigma).ceil() as usize;
    let pdf = |x: f32| {
        (1.0 / (sigma * (2.0 * std::f32::consts::PI).sqrt()))
            * (-x * x / (2.0 * sigma * sigma)).exp()
    };
    let mut taps = vec![0.0_f32; 2 * radius + 1];
    for i in 0..=radius {
        taps[radius + i] = pdf(i as f32);
        taps[radius - i] = pdf(i as f32);
    }
    let sum: f32 = taps.iter().sum();
    taps.iter_mut().for_each(|tap| *tap /= sum);
    taps
}

fn mono8() -> PixelFormat {
    PixelFormat::MONO8
}

impl Gpu {
    /// An 8-bit mono image of the 8-bit gray values of `image`: luma with the usual weights
    /// for color, rounded to a whole number like the CPU tools.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] for an image that is not 8-bit mono, RGB or RGBA: the CPU path
    /// handles those.
    pub fn to_gray(&self, image: &GpuImage) -> Result<GpuImage, GpuError> {
        let format = image.format();
        let usable = format.sample() == SampleType::U8
            && matches!(format.layout(), Layout::Mono | Layout::Rgb | Layout::Rgba);
        if !usable {
            return Err(GpuError::Invalid(format!(
                "no GPU path for {format} images"
            )));
        }
        if format == mono8() {
            return Ok(image.clone());
        }
        let out = self.create_image(image.width(), image.height(), mono8())?;
        let pixels = image.width() * image.height();
        self.run(
            "to_gray",
            TO_GRAY,
            &[&image.buffer, &out.buffer],
            bytemuck::cast_slice(&[pixels, format.channels() as u32]),
            u64::from(pixels),
        );
        Ok(out)
    }

    fn require_mono8(image: &GpuImage) -> Result<(), GpuError> {
        if image.format() == mono8() {
            Ok(())
        } else {
            Err(GpuError::Invalid(format!(
                "expected an 8-bit mono image, got {}",
                image.format()
            )))
        }
    }

    /// Black and white: 255 where the gray value is above `level`, else 0; the other way round
    /// when `invert` is set.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when `gray` is not 8-bit mono.
    pub fn threshold(
        &self,
        gray: &GpuImage,
        level: u8,
        invert: bool,
    ) -> Result<GpuImage, GpuError> {
        Self::require_mono8(gray)?;
        let out = self.create_image(gray.width(), gray.height(), mono8())?;
        let count = gray.width() * gray.height();
        self.run(
            "threshold",
            THRESHOLD,
            &[&gray.buffer, &out.buffer],
            bytemuck::cast_slice(&[count, f32::from(level).to_bits(), u32::from(invert)]),
            u64::from(count),
        );
        Ok(out)
    }

    /// How many pixels have each gray value, 0 to 255.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when `gray` is not 8-bit mono.
    pub fn histogram(&self, gray: &GpuImage) -> Result<[u32; 256], GpuError> {
        Self::require_mono8(gray)?;
        let bins = self.storage(256 * 4);
        let count = gray.width() * gray.height();
        self.run(
            "histogram",
            HISTOGRAM,
            &[&gray.buffer, &bins],
            bytemuck::cast_slice(&[count]),
            u64::from(count),
        );
        let bytes = self.read(&bins, 256 * 4)?;
        let mut histogram = [0_u32; 256];
        for (slot, chunk) in histogram.iter_mut().zip(bytes.chunks_exact(4)) {
            *slot = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        Ok(histogram)
    }

    /// Two passes of a Gaussian along rows and columns. `cut` truncates each pass to a whole
    /// gray level, which is what the 8-bit CPU blur does.
    fn separable(&self, gray: &GpuImage, sigma: f32, cut: bool) -> Result<GpuImage, GpuError> {
        let taps = gaussian_taps(sigma);
        let radius = (taps.len() / 2) as u32;
        let taps = self.storage_from(bytemuck::cast_slice(&taps));
        let (width, height) = (gray.width(), gray.height());
        let middle = self.create_image(width, height, gray.format())?;
        let out = self.create_image(width, height, gray.format())?;
        for (source, target, vertical) in [(gray, &middle, 0_u32), (&middle, &out, 1_u32)] {
            self.run(
                "separable",
                SEPARABLE,
                &[&source.buffer, &taps, &target.buffer],
                bytemuck::cast_slice(&[width, height, radius, vertical, u32::from(cut)]),
                u64::from(width) * u64::from(height),
            );
        }
        Ok(out)
    }

    /// Gaussian blur of an 8-bit mono image.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when `gray` is not 8-bit mono.
    pub fn gaussian_blur(&self, gray: &GpuImage, sigma: f32) -> Result<GpuImage, GpuError> {
        Self::require_mono8(gray)?;
        self.separable(gray, sigma, true)
    }

    /// Unsharp masking of an 8-bit mono image: `output = input + amount * (input - blurred)`.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when `gray` is not 8-bit mono.
    pub fn sharpen(&self, gray: &GpuImage, sigma: f32, amount: f32) -> Result<GpuImage, GpuError> {
        Self::require_mono8(gray)?;
        let blurred = self.separable(gray, sigma, false)?;
        let out = self.create_image(gray.width(), gray.height(), mono8())?;
        let count = gray.width() * gray.height();
        self.run(
            "unsharp",
            UNSHARP,
            &[&gray.buffer, &blurred.buffer, &out.buffer],
            bytemuck::cast_slice(&[count, amount.to_bits()]),
            u64::from(count),
        );
        Ok(out)
    }

    /// The length of the Sobel gradient of an 8-bit mono image, as a 16-bit mono image.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when `gray` is not 8-bit mono.
    pub fn sobel_magnitude(&self, gray: &GpuImage) -> Result<GpuImage, GpuError> {
        Self::require_mono8(gray)?;
        let format = PixelFormat::new(SampleType::U16, Layout::Mono, 16)
            .map_err(|error| GpuError::Invalid(error.to_string()))?;
        let out = self.create_image(gray.width(), gray.height(), format)?;
        self.run(
            "sobel",
            SOBEL,
            &[&gray.buffer, &out.buffer],
            bytemuck::cast_slice(&[gray.width(), gray.height()]),
            u64::from(gray.width()) * u64::from(gray.height()),
        );
        Ok(out)
    }
}

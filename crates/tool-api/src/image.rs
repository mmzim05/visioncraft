use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::error::ToolError;

/// The type of one sample (one channel of one pixel).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SampleType {
    /// Unsigned 8-bit integer.
    U8,
    /// Unsigned 16-bit integer.
    U16,
    /// 32-bit float.
    F32,
}

impl SampleType {
    /// Number of bits in one sample.
    pub const fn bits(self) -> u8 {
        match self {
            Self::U8 => 8,
            Self::U16 => 16,
            Self::F32 => 32,
        }
    }
}

/// Where the color filter of a raw Bayer image starts, read from its top-left 2x2 block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BayerPattern {
    /// Red, green / green, blue.
    Rggb,
    /// Blue, green / green, red.
    Bggr,
    /// Green, blue / red, green.
    Gbrg,
    /// Green, red / blue, green.
    Grbg,
}

/// How the channels of a pixel are arranged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Layout {
    /// One channel.
    Mono,
    /// Three interleaved channels: red, green, blue.
    Rgb,
    /// Four interleaved channels: red, green, blue, alpha.
    Rgba,
    /// One channel of raw sensor data with a color filter pattern.
    Bayer(BayerPattern),
}

impl Layout {
    /// Number of samples per pixel.
    pub const fn channels(self) -> usize {
        match self {
            Self::Mono | Self::Bayer(_) => 1,
            Self::Rgb => 3,
            Self::Rgba => 4,
        }
    }
}

/// The storage type, layout and bit depth of an [`Image`].
///
/// The bit depth is metadata: 12-bit camera data sits in 16-bit samples with a bit depth
/// of 12. Float images always have a bit depth of 32.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PixelFormat {
    sample: SampleType,
    layout: Layout,
    bit_depth: u8,
}

impl PixelFormat {
    /// 8-bit mono.
    pub const MONO8: Self = Self {
        sample: SampleType::U8,
        layout: Layout::Mono,
        bit_depth: 8,
    };
    /// 8-bit RGB.
    pub const RGB8: Self = Self {
        sample: SampleType::U8,
        layout: Layout::Rgb,
        bit_depth: 8,
    };
    /// 8-bit RGBA.
    pub const RGBA8: Self = Self {
        sample: SampleType::U8,
        layout: Layout::Rgba,
        bit_depth: 8,
    };
    /// 16-bit mono.
    pub const MONO16: Self = Self {
        sample: SampleType::U16,
        layout: Layout::Mono,
        bit_depth: 16,
    };
    /// 32-bit float mono.
    pub const MONO_F32: Self = Self {
        sample: SampleType::F32,
        layout: Layout::Mono,
        bit_depth: 32,
    };

    /// Builds a format. The bit depth must be at least 1 and fit the sample type, and a
    /// float format must have bit depth 32.
    pub fn new(sample: SampleType, layout: Layout, bit_depth: u8) -> Result<Self, ToolError> {
        let valid = match sample {
            SampleType::F32 => bit_depth == 32,
            _ => (1..=sample.bits()).contains(&bit_depth),
        };
        if valid {
            Ok(Self {
                sample,
                layout,
                bit_depth,
            })
        } else {
            Err(ToolError::UnsupportedFormat(format!(
                "bit depth {bit_depth} does not fit {sample:?} samples"
            )))
        }
    }

    /// The sample type.
    pub const fn sample(self) -> SampleType {
        self.sample
    }

    /// The channel layout.
    pub const fn layout(self) -> Layout {
        self.layout
    }

    /// The number of meaningful bits in each sample.
    pub const fn bit_depth(self) -> u8 {
        self.bit_depth
    }

    /// Number of samples per pixel.
    pub const fn channels(self) -> usize {
        self.layout.channels()
    }
}

impl fmt::Display for PixelFormat {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{:?} {:?} {}-bit",
            self.layout, self.sample, self.bit_depth
        )
    }
}

/// The pixel data of an [`Image`], one shared buffer per sample type.
#[derive(Clone, Debug, PartialEq)]
pub enum Samples {
    /// Unsigned 8-bit samples.
    U8(Arc<[u8]>),
    /// Unsigned 16-bit samples.
    U16(Arc<[u16]>),
    /// 32-bit float samples.
    F32(Arc<[f32]>),
}

impl Samples {
    /// The sample type of the buffer.
    pub const fn sample_type(&self) -> SampleType {
        match self {
            Self::U8(_) => SampleType::U8,
            Self::U16(_) => SampleType::U16,
            Self::F32(_) => SampleType::F32,
        }
    }

    /// Number of samples.
    pub fn len(&self) -> usize {
        match self {
            Self::U8(data) => data.len(),
            Self::U16(data) => data.len(),
            Self::F32(data) => data.len(),
        }
    }

    /// Whether there are no samples.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A plain-data image with a shared pixel buffer.
///
/// Cloning an image clones the [`Arc`], not the pixels, so passing an image from node
/// to node is cheap. Samples are row-major with no row padding. The origin is the
/// top-left corner, and pixel `(x, y)` is at row `y`, column `x`.
#[derive(Clone, PartialEq)]
pub struct Image {
    width: u32,
    height: u32,
    format: PixelFormat,
    samples: Samples,
}

impl Image {
    /// Builds an image, checking that the buffer matches the format and the size.
    pub fn new(
        width: u32,
        height: u32,
        format: PixelFormat,
        samples: Samples,
    ) -> Result<Self, ToolError> {
        if samples.sample_type() != format.sample() {
            return Err(ToolError::UnsupportedFormat(format!(
                "{:?} samples in a {format} image",
                samples.sample_type()
            )));
        }
        let expected = Self::sample_count(width, height, format)?;
        if samples.len() != expected {
            return Err(ToolError::Failed(format!(
                "a {width}x{height} {format} image needs {expected} samples, got {}",
                samples.len()
            )));
        }
        Ok(Self {
            width,
            height,
            format,
            samples,
        })
    }

    fn sample_count(width: u32, height: u32, format: PixelFormat) -> Result<usize, ToolError> {
        usize::try_from(u64::from(width) * u64::from(height))
            .ok()
            .and_then(|pixels| pixels.checked_mul(format.channels()))
            .ok_or_else(|| ToolError::Failed(format!("a {width}x{height} image is too large")))
    }

    /// Builds an 8-bit image from raw samples.
    pub fn from_u8(
        width: u32,
        height: u32,
        layout: Layout,
        data: Vec<u8>,
    ) -> Result<Self, ToolError> {
        let format = PixelFormat::new(SampleType::U8, layout, 8)?;
        Self::new(width, height, format, Samples::U8(data.into()))
    }

    /// Builds a 16-bit image from raw samples. `bit_depth` says how many bits are used.
    pub fn from_u16(
        width: u32,
        height: u32,
        layout: Layout,
        bit_depth: u8,
        data: Vec<u16>,
    ) -> Result<Self, ToolError> {
        let format = PixelFormat::new(SampleType::U16, layout, bit_depth)?;
        Self::new(width, height, format, Samples::U16(data.into()))
    }

    /// Builds a float image from raw samples.
    pub fn from_f32(
        width: u32,
        height: u32,
        layout: Layout,
        data: Vec<f32>,
    ) -> Result<Self, ToolError> {
        let format = PixelFormat::new(SampleType::F32, layout, 32)?;
        Self::new(width, height, format, Samples::F32(data.into()))
    }

    /// Builds an image with every sample set to `value`, cut to the sample type's range.
    pub fn filled(
        width: u32,
        height: u32,
        format: PixelFormat,
        value: f64,
    ) -> Result<Self, ToolError> {
        let count = Self::sample_count(width, height, format)?;
        let samples = match format.sample() {
            SampleType::U8 => Samples::U8(vec![value.clamp(0.0, 255.0) as u8; count].into()),
            SampleType::U16 => Samples::U16(vec![value.clamp(0.0, 65535.0) as u16; count].into()),
            SampleType::F32 => Samples::F32(vec![value as f32; count].into()),
        };
        Self::new(width, height, format, samples)
    }

    /// Width in pixels.
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Storage type, layout and bit depth.
    pub const fn format(&self) -> PixelFormat {
        self.format
    }

    /// Samples per pixel.
    pub const fn channels(&self) -> usize {
        self.format.channels()
    }

    /// The pixel buffer.
    pub const fn samples(&self) -> &Samples {
        &self.samples
    }

    /// The samples when the image is 8-bit, row-major.
    pub fn data_u8(&self) -> Option<&[u8]> {
        match &self.samples {
            Samples::U8(data) => Some(data),
            _ => None,
        }
    }

    /// The samples when the image is 16-bit, row-major.
    pub fn data_u16(&self) -> Option<&[u16]> {
        match &self.samples {
            Samples::U16(data) => Some(data),
            _ => None,
        }
    }

    /// The samples when the image is float, row-major.
    pub fn data_f32(&self) -> Option<&[f32]> {
        match &self.samples {
            Samples::F32(data) => Some(data),
            _ => None,
        }
    }

    /// Index of the first sample of a pixel, or `None` when it is outside the image.
    fn offset(&self, x: u32, y: u32) -> Option<usize> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let index = usize::try_from(u64::from(y) * u64::from(self.width) + u64::from(x)).ok()?;
        Some(index * self.channels())
    }

    /// The samples of one pixel of an 8-bit image.
    pub fn pixel_u8(&self, x: u32, y: u32) -> Option<&[u8]> {
        let start = self.offset(x, y)?;
        self.data_u8()?.get(start..start + self.channels())
    }

    /// The samples of one pixel of a 16-bit image.
    pub fn pixel_u16(&self, x: u32, y: u32) -> Option<&[u16]> {
        let start = self.offset(x, y)?;
        self.data_u16()?.get(start..start + self.channels())
    }

    /// The samples of one pixel of a float image.
    pub fn pixel_f32(&self, x: u32, y: u32) -> Option<&[f32]> {
        let start = self.offset(x, y)?;
        self.data_f32()?.get(start..start + self.channels())
    }
}

impl fmt::Debug for Image {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "Image {}x{} {}",
            self.width, self.height, self.format
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_rejects_wrong_length_and_wrong_sample_type() {
        assert!(Image::from_u8(2, 2, Layout::Mono, vec![0; 3]).is_err());
        assert!(Image::from_u8(2, 2, Layout::Rgb, vec![0; 12]).is_ok());
        let wrong = Samples::U16(vec![0u16; 4].into());
        assert!(Image::new(2, 2, PixelFormat::MONO8, wrong).is_err());
    }

    #[test]
    fn bit_depth_must_fit_the_sample_type() {
        assert!(PixelFormat::new(SampleType::U16, Layout::Mono, 12).is_ok());
        assert!(PixelFormat::new(SampleType::U8, Layout::Mono, 12).is_err());
        assert!(PixelFormat::new(SampleType::U16, Layout::Mono, 0).is_err());
        assert!(PixelFormat::new(SampleType::F32, Layout::Mono, 16).is_err());
    }

    #[test]
    fn pixel_returns_the_samples_of_each_type() -> Result<(), ToolError> {
        let rgb = Image::from_u8(2, 1, Layout::Rgb, vec![1, 2, 3, 4, 5, 6])?;
        assert_eq!(rgb.pixel_u8(1, 0), Some(&[4u8, 5, 6][..]));
        assert_eq!(rgb.pixel_u8(2, 0), None);
        assert_eq!(rgb.pixel_u16(0, 0), None);
        let deep = Image::from_u16(2, 1, Layout::Mono, 12, vec![100, 4095])?;
        assert_eq!(deep.pixel_u16(1, 0), Some(&[4095u16][..]));
        assert_eq!(deep.format().bit_depth(), 12);
        let float = Image::from_f32(1, 2, Layout::Mono, vec![0.5, 1.5])?;
        assert_eq!(float.pixel_f32(0, 1), Some(&[1.5f32][..]));
        Ok(())
    }

    #[test]
    fn bayer_images_have_one_channel() -> Result<(), ToolError> {
        let raw = Image::from_u16(4, 2, Layout::Bayer(BayerPattern::Rggb), 10, vec![0; 8])?;
        assert_eq!(raw.channels(), 1);
        Ok(())
    }

    #[test]
    fn filled_cuts_the_value_to_the_range() -> Result<(), ToolError> {
        let image = Image::filled(2, 2, PixelFormat::MONO8, 300.0)?;
        assert_eq!(image.pixel_u8(0, 0), Some(&[255u8][..]));
        Ok(())
    }

    #[test]
    fn clone_shares_the_buffer() -> Result<(), ToolError> {
        let image = Image::filled(4, 4, PixelFormat::MONO8, 7.0)?;
        let copy = image.clone();
        let same = match (image.samples(), copy.samples()) {
            (Samples::U8(first), Samples::U8(second)) => Arc::ptr_eq(first, second),
            _ => false,
        };
        assert!(same);
        Ok(())
    }
}

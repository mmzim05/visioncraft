use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::error::ToolError;

/// Pixel layout of an [`Image`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PixelFormat {
    /// One 8-bit channel.
    Gray8,
    /// Three interleaved 8-bit channels: red, green, blue.
    Rgb8,
}

impl PixelFormat {
    /// Number of bytes per pixel.
    pub const fn channels(self) -> usize {
        match self {
            Self::Gray8 => 1,
            Self::Rgb8 => 3,
        }
    }
}

/// A plain-data image with a shared pixel buffer.
///
/// Cloning an image clones the [`Arc`], not the pixels, so passing an image
/// from node to node is cheap. Pixels are row-major with no row padding.
#[derive(Clone, PartialEq)]
pub struct Image {
    width: u32,
    height: u32,
    format: PixelFormat,
    data: Arc<[u8]>,
}

impl Image {
    /// Builds an image from raw pixels, checking that the length matches.
    pub fn new(
        width: u32,
        height: u32,
        format: PixelFormat,
        data: Vec<u8>,
    ) -> Result<Self, ToolError> {
        let expected = width as usize * height as usize * format.channels();
        if data.len() != expected {
            return Err(ToolError::Failed(format!(
                "image data has {} bytes, expected {expected} for {width}x{height} {format:?}",
                data.len()
            )));
        }
        Ok(Self {
            width,
            height,
            format,
            data: data.into(),
        })
    }

    /// Builds an image with every byte set to `value`.
    pub fn filled(width: u32, height: u32, format: PixelFormat, value: u8) -> Self {
        let length = width as usize * height as usize * format.channels();
        Self {
            width,
            height,
            format,
            data: vec![value; length].into(),
        }
    }

    /// Width in pixels.
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Pixel layout.
    pub const fn format(&self) -> PixelFormat {
        self.format
    }

    /// Bytes per pixel.
    pub const fn channels(&self) -> usize {
        self.format.channels()
    }

    /// All pixel bytes, row-major.
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// The bytes of one pixel, or `None` when the position is outside the image.
    pub fn get(&self, x: u32, y: u32) -> Option<&[u8]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let channels = self.channels();
        let start = (y as usize * self.width as usize + x as usize) * channels;
        self.data.get(start..start + channels)
    }
}

impl fmt::Debug for Image {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "Image({}x{} {:?})",
            self.width, self.height, self.format
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_rejects_wrong_length() {
        assert!(Image::new(2, 2, PixelFormat::Gray8, vec![0; 3]).is_err());
        assert!(Image::new(2, 2, PixelFormat::Rgb8, vec![0; 12]).is_ok());
    }

    #[test]
    fn get_returns_pixel_bytes() -> Result<(), ToolError> {
        let image = Image::new(2, 1, PixelFormat::Rgb8, vec![1, 2, 3, 4, 5, 6])?;
        assert_eq!(image.get(1, 0), Some(&[4u8, 5, 6][..]));
        assert_eq!(image.get(2, 0), None);
        Ok(())
    }

    #[test]
    fn clone_shares_the_buffer() {
        let image = Image::filled(4, 4, PixelFormat::Gray8, 7);
        let copy = image.clone();
        assert!(std::ptr::eq(image.data().as_ptr(), copy.data().as_ptr()));
    }
}

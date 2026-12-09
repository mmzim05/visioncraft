//! A GigE Vision frame as a `tool-api` image.

use driver_api::DriverError;
use tool_api::{BayerPattern, Image, Layout};
use viva_genicam::Frame;
use viva_genicam::pfnc::PixelFormat as Pfnc;

fn unsupported(format: Pfnc) -> DriverError {
    DriverError::Device(format!(
        "the camera sends pixel format {} which VisionCraft cannot read yet (use Mono8, \
         Mono10 to Mono16, RGB8, BGR8 or Bayer 8 or 16 bit)",
        format
            .name()
            .map_or_else(|| format!("code {:#x}", format.code()), str::to_owned)
    ))
}

/// The bytes of the image without the padding the camera adds to each line.
fn lines(frame: &Frame, bytes_per_pixel: usize) -> Result<Vec<u8>, DriverError> {
    let width = frame.width as usize;
    let height = frame.height as usize;
    let line = width * bytes_per_pixel;
    let stride = frame.row_stride().unwrap_or(line);
    if stride < line || frame.payload.len() < stride * (height.saturating_sub(1)) + line {
        return Err(DriverError::Device(format!(
            "a {width}x{height} frame of {bytes_per_pixel} byte(s) a pixel has only {} bytes",
            frame.payload.len()
        )));
    }
    let mut bytes = Vec::with_capacity(line * height);
    for row in 0..height {
        let start = row * stride;
        bytes.extend_from_slice(&frame.payload[start..start + line]);
    }
    Ok(bytes)
}

/// 16-bit little-endian words.
fn words(bytes: &[u8]) -> Vec<u16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect()
}

/// Turns a frame into an image.
///
/// # Errors
///
/// The pixel format is one VisionCraft does not read (packed formats, YUV), or the payload is
/// shorter than the frame says.
pub fn to_image(frame: &Frame) -> Result<Image, DriverError> {
    let (width, height) = (frame.width, frame.height);
    let make = |error: tool_api::ToolError| DriverError::Device(error.to_string());
    let bayer = |pattern| Layout::Bayer(pattern);
    let format = frame.pixel_format;
    let eight = |layout: Layout, channels: usize| {
        lines(frame, channels)
            .and_then(|bytes| Image::from_u8(width, height, layout, bytes).map_err(make))
    };
    let sixteen = |layout: Layout, depth: u8| {
        lines(frame, 2).and_then(|bytes| {
            Image::from_u16(width, height, layout, depth, words(&bytes)).map_err(make)
        })
    };
    match format {
        Pfnc::Mono8 => eight(Layout::Mono, 1),
        Pfnc::Mono10 => sixteen(Layout::Mono, 10),
        Pfnc::Mono12 => sixteen(Layout::Mono, 12),
        Pfnc::Mono14 => sixteen(Layout::Mono, 14),
        Pfnc::Mono16 => sixteen(Layout::Mono, 16),
        Pfnc::RGB8Packed => eight(Layout::Rgb, 3),
        Pfnc::BGR8Packed => {
            let mut bytes = lines(frame, 3)?;
            for pixel in bytes.as_chunks_mut::<3>().0 {
                pixel.swap(0, 2);
            }
            Image::from_u8(width, height, Layout::Rgb, bytes).map_err(make)
        }
        Pfnc::BayerRG8 => eight(bayer(BayerPattern::Rggb), 1),
        Pfnc::BayerBG8 => eight(bayer(BayerPattern::Bggr), 1),
        Pfnc::BayerGB8 => eight(bayer(BayerPattern::Gbrg), 1),
        Pfnc::BayerGR8 => eight(bayer(BayerPattern::Grbg), 1),
        Pfnc::BayerRG10 => sixteen(bayer(BayerPattern::Rggb), 10),
        Pfnc::BayerBG10 => sixteen(bayer(BayerPattern::Bggr), 10),
        Pfnc::BayerGB10 => sixteen(bayer(BayerPattern::Gbrg), 10),
        Pfnc::BayerGR10 => sixteen(bayer(BayerPattern::Grbg), 10),
        Pfnc::BayerRG12 => sixteen(bayer(BayerPattern::Rggb), 12),
        Pfnc::BayerBG12 => sixteen(bayer(BayerPattern::Bggr), 12),
        Pfnc::BayerGB12 => sixteen(bayer(BayerPattern::Gbrg), 12),
        Pfnc::BayerGR12 => sixteen(bayer(BayerPattern::Grbg), 12),
        Pfnc::BayerRG16 => sixteen(bayer(BayerPattern::Rggb), 16),
        Pfnc::BayerBG16 => sixteen(bayer(BayerPattern::Bggr), 16),
        Pfnc::BayerGB16 => sixteen(bayer(BayerPattern::Gbrg), 16),
        Pfnc::BayerGR16 => sixteen(bayer(BayerPattern::Grbg), 16),
        other => Err(unsupported(other)),
    }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use tool_api::Samples;

    use super::*;

    fn frame(payload: Vec<u8>, width: u32, height: u32, format: Pfnc) -> Frame {
        Frame::new(Bytes::from(payload), width, height, format)
    }

    #[test]
    fn mono8_and_rgb_keep_their_samples_and_bgr_is_turned_to_rgb() -> Result<(), DriverError> {
        let gray = to_image(&frame(vec![1, 2, 3, 4], 2, 2, Pfnc::Mono8))?;
        assert_eq!(gray.width(), 2);
        assert!(matches!(gray.samples(), Samples::U8(data) if data[..] == [1, 2, 3, 4]));
        let bgr = to_image(&frame(vec![10, 20, 30], 1, 1, Pfnc::BGR8Packed))?;
        assert!(matches!(bgr.samples(), Samples::U8(data) if data[..] == [30, 20, 10]));
        Ok(())
    }

    #[test]
    fn sixteen_bit_words_are_little_endian_and_keep_the_bit_depth() -> Result<(), DriverError> {
        let image = to_image(&frame(vec![0x34, 0x02, 0xFF, 0x03], 2, 1, Pfnc::Mono10))?;
        assert_eq!(image.format().bit_depth(), 10);
        assert!(matches!(image.samples(), Samples::U16(data) if data[..] == [0x0234, 0x03FF]));
        Ok(())
    }

    #[test]
    fn bayer_frames_keep_their_pattern() -> Result<(), DriverError> {
        let image = to_image(&frame(vec![0; 4], 2, 2, Pfnc::BayerGR8))?;
        assert_eq!(image.format().layout(), Layout::Bayer(BayerPattern::Grbg));
        Ok(())
    }

    #[test]
    fn a_frame_that_is_too_short_or_in_a_format_we_cannot_read_is_an_error() {
        assert!(to_image(&frame(vec![0; 3], 2, 2, Pfnc::Mono8)).is_err());
        let error = to_image(&frame(vec![0; 8], 2, 2, Pfnc::Mono12p)).err();
        assert!(error.is_some_and(|error| error.to_string().contains("Mono12p")));
    }
}

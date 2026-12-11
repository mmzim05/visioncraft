use image::{GrayImage, RgbImage};
use tool_api::{Image, Layout, Samples, ToolError};

/// Scales a sample of `bit_depth` bits to 0..=255.
fn scale_u16(value: u16, bit_depth: u8) -> u8 {
    let max = (1u32 << bit_depth) - 1;
    let scaled = (u32::from(value).min(max) * 255 + max / 2) / max;
    u8::try_from(scaled).unwrap_or(u8::MAX)
}

fn scale_f32(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn luma(red: u8, green: u8, blue: u8) -> u8 {
    let weighted = 299 * u32::from(red) + 587 * u32::from(green) + 114 * u32::from(blue);
    u8::try_from((weighted + 500) / 1000).unwrap_or(u8::MAX)
}

/// The samples of an image as 8-bit values, whatever the storage type.
///
/// 16-bit samples are scaled by the bit depth, and float samples are taken as 0.0 to 1.0.
fn samples_u8(image: &Image) -> Vec<u8> {
    let depth = image.format().bit_depth();
    match image.samples() {
        Samples::U8(data) => data.to_vec(),
        Samples::U16(data) => data.iter().map(|value| scale_u16(*value, depth)).collect(),
        Samples::F32(data) => data.iter().map(|value| scale_f32(*value)).collect(),
    }
}

/// Every sample of an image as a float from 0.0 to 1.0: 8-bit divided by 255, 16-bit by its
/// bit depth's maximum, and float samples as they are.
pub fn to_unit(image: &Image) -> Vec<f32> {
    let depth = image.format().bit_depth();
    match image.samples() {
        Samples::U8(data) => data.iter().map(|value| f32::from(*value) / 255.0).collect(),
        Samples::U16(data) => {
            let max = ((1u32 << depth) - 1) as f32;
            data.iter()
                .map(|value| (f32::from(*value) / max).min(1.0))
                .collect()
        }
        Samples::F32(data) => data.to_vec(),
    }
}

/// Converts any image to 8-bit mono. Color is mixed with the usual luma weights and alpha
/// is ignored. Raw Bayer data is not demosaiced and is taken as it is.
pub fn to_gray8(image: &Image) -> Result<GrayImage, ToolError> {
    let data = samples_u8(image);
    let gray = match image.format().layout() {
        Layout::Mono | Layout::Bayer(_) => data,
        Layout::Rgb => data
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| luma(p[0], p[1], p[2]))
            .collect(),
        Layout::Rgba => data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| luma(p[0], p[1], p[2]))
            .collect(),
    };
    GrayImage::from_raw(image.width(), image.height(), gray)
        .ok_or_else(|| ToolError::Failed("the image buffer has the wrong size".to_owned()))
}

/// Wraps an 8-bit mono image.
pub fn from_gray8(gray: GrayImage) -> Result<Image, ToolError> {
    let (width, height) = gray.dimensions();
    Image::from_u8(width, height, Layout::Mono, gray.into_raw())
}

/// Converts any image to 8-bit RGB. Mono and Bayer data are copied to all three channels.
pub fn to_rgb8(image: &Image) -> Result<RgbImage, ToolError> {
    let data = samples_u8(image);
    let rgb = match image.format().layout() {
        Layout::Mono | Layout::Bayer(_) => data.iter().flat_map(|value| [*value; 3]).collect(),
        Layout::Rgb => data,
        Layout::Rgba => data
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect(),
    };
    RgbImage::from_raw(image.width(), image.height(), rgb)
        .ok_or_else(|| ToolError::Failed("the image buffer has the wrong size".to_owned()))
}

/// Wraps an 8-bit RGB image.
pub fn from_rgb8(rgb: RgbImage) -> Result<Image, ToolError> {
    let (width, height) = rgb.dimensions();
    Image::from_u8(width, height, Layout::Rgb, rgb.into_raw())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_unit_scales_by_the_bit_depth() -> Result<(), ToolError> {
        let image = Image::from_u16(2, 1, Layout::Mono, 12, vec![0, 4095])?;
        assert_eq!(to_unit(&image), vec![0.0, 1.0]);
        Ok(())
    }

    #[test]
    fn rgb_becomes_gray_with_luma_weights() -> Result<(), ToolError> {
        let image = Image::from_u8(2, 1, Layout::Rgb, vec![255, 0, 0, 0, 255, 0])?;
        let gray = to_gray8(&image)?;
        assert_eq!(gray.as_raw(), &vec![76, 150]);
        Ok(())
    }

    #[test]
    fn sixteen_bit_data_is_scaled_by_its_bit_depth() -> Result<(), ToolError> {
        let image = Image::from_u16(3, 1, Layout::Mono, 12, vec![0, 2048, 4095])?;
        assert_eq!(to_gray8(&image)?.as_raw(), &vec![0, 128, 255]);
        Ok(())
    }

    #[test]
    fn float_data_is_taken_as_zero_to_one() -> Result<(), ToolError> {
        let image = Image::from_f32(3, 1, Layout::Mono, vec![-1.0, 0.5, 2.0])?;
        assert_eq!(to_gray8(&image)?.as_raw(), &vec![0, 128, 255]);
        Ok(())
    }

    #[test]
    fn mono_becomes_rgb_and_back() -> Result<(), ToolError> {
        let image = Image::from_u8(2, 1, Layout::Mono, vec![10, 20])?;
        let rgb = to_rgb8(&image)?;
        assert_eq!(rgb.as_raw(), &vec![10, 10, 10, 20, 20, 20]);
        let back = from_rgb8(rgb)?;
        assert_eq!(back.channels(), 3);
        Ok(())
    }
}

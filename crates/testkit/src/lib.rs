//! Golden-image tests: compare a tool's output image with a stored PNG.
//!
//! ```ignore
//! testkit::assert_golden!(&image, "threshold_gradient");
//! ```
//!
//! The PNG lives in `tests/golden/<name>.png` of the crate that calls the macro. When it is
//! missing, or when the environment variable `UPDATE_GOLDEN` is set, the test writes it and
//! passes: look at the new picture and commit it. On a mismatch the test writes
//! `<name>.actual.png` next to the golden file (git ignores it) and fails.
//!
//! Golden images must be generated or CC0 / CC BY, never taken from non-commercial datasets.

use std::path::{Path, PathBuf};

use image::{ColorType, ImageEncoder, codecs::png::PngEncoder};
use tool_api::{Image, Layout, SampleType, Samples};

/// A generated 64 x 48 test picture: a brightness ramp, a bright disc, a dark box and a little
/// deterministic noise. Tools run on it in their golden-image tests.
pub fn scene() -> Image {
    let mut state = 12_345_u32;
    let pixels = (0..64 * 48)
        .map(|index| {
            let (x, y) = ((index % 64) as f64 + 0.5, (index / 64) as f64 + 0.5);
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = f64::from(state >> 28) - 8.0;
            let base = if (x - 22.0).hypot(y - 20.0) <= 10.0 {
                220.0
            } else if (40.0..56.0).contains(&x) && (28.0..40.0).contains(&y) {
                15.0
            } else {
                40.0 + x * 2.0
            };
            (base + noise).clamp(0.0, 255.0) as u8
        })
        .collect();
    Image::from_u8(64, 48, Layout::Mono, pixels).unwrap_or_else(|error| panic!("{error}"))
}

/// A generated 64 x 48 black and white picture: a white disc and a white box on black.
pub fn binary_scene() -> Image {
    let pixels = (0..64 * 48)
        .map(|index| {
            let (x, y) = ((index % 64) as f64 + 0.5, (index / 64) as f64 + 0.5);
            let inside = (x - 22.0).hypot(y - 20.0) <= 10.0
                || ((40.0..56.0).contains(&x) && (28.0..40.0).contains(&y));
            if inside { 255 } else { 0 }
        })
        .collect();
    Image::from_u8(64, 48, Layout::Mono, pixels).unwrap_or_else(|error| panic!("{error}"))
}

/// Checks `image` against the golden file `name` in `manifest_dir/tests/golden`.
pub fn check(manifest_dir: &str, name: &str, image: &Image) -> Result<(), String> {
    let folder = Path::new(manifest_dir).join("tests").join("golden");
    let golden = folder.join(format!("{name}.png"));
    let (width, height, color, bytes) = to_png_parts(image)?;
    if !golden.exists() || std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        return write_png(&golden, width, height, color, &bytes);
    }
    let stored = image::open(&golden).map_err(|error| format!("{}: {error}", golden.display()))?;
    let (stored_width, stored_height) = (stored.width(), stored.height());
    let stored_bytes = match color {
        ColorType::L8 => stored.to_luma8().into_raw(),
        ColorType::Rgb8 => stored.to_rgb8().into_raw(),
        ColorType::Rgba8 => stored.to_rgba8().into_raw(),
        _ => stored
            .to_luma16()
            .into_raw()
            .iter()
            .flat_map(|v| v.to_ne_bytes())
            .collect(),
    };
    if (stored_width, stored_height) == (width, height) && stored_bytes == bytes {
        return Ok(());
    }
    let actual = folder.join(format!("{name}.actual.png"));
    write_png(&actual, width, height, color, &bytes)?;
    let differing = stored_bytes
        .iter()
        .zip(&bytes)
        .filter(|(a, b)| a != b)
        .count();
    Err(format!(
        "{name}: the image differs from {} ({width}x{height} against {stored_width}x{stored_height}, {differing} bytes differ). \
         The new image is in {}. If the change is right, run again with UPDATE_GOLDEN=1.",
        golden.display(),
        actual.display()
    ))
}

/// Fails the test when the image does not match the golden file of this name.
#[macro_export]
macro_rules! assert_golden {
    ($image:expr, $name:expr) => {
        if let Err(message) = $crate::check(env!("CARGO_MANIFEST_DIR"), $name, $image) {
            panic!("{message}");
        }
    };
}

fn to_png_parts(image: &Image) -> Result<(u32, u32, ColorType, Vec<u8>), String> {
    let (width, height) = (image.width(), image.height());
    match (image.samples(), image.format().layout()) {
        (Samples::U8(data), Layout::Mono | Layout::Bayer(_)) => {
            Ok((width, height, ColorType::L8, data.to_vec()))
        }
        (Samples::U8(data), Layout::Rgb) => Ok((width, height, ColorType::Rgb8, data.to_vec())),
        (Samples::U8(data), Layout::Rgba) => Ok((width, height, ColorType::Rgba8, data.to_vec())),
        (Samples::U16(data), Layout::Mono | Layout::Bayer(_)) => Ok((
            width,
            height,
            ColorType::L16,
            data.iter().flat_map(|v| v.to_ne_bytes()).collect(),
        )),
        _ => Err(format!(
            "golden images support 8-bit mono, RGB and RGBA and 16-bit mono, not {} samples with {:?}",
            match image.format().sample() {
                SampleType::U8 => "8-bit",
                SampleType::U16 => "16-bit",
                SampleType::F32 => "float",
            },
            image.format().layout()
        )),
    }
}

fn write_png(
    path: &PathBuf,
    width: u32,
    height: u32,
    color: ColorType,
    bytes: &[u8],
) -> Result<(), String> {
    let file =
        std::fs::File::create(path).map_err(|error| format!("{}: {error}", path.display()))?;
    PngEncoder::new(std::io::BufWriter::new(file))
        .write_image(bytes, width, height, color.into())
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("testkit-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    #[test]
    fn a_missing_golden_file_is_created_then_matched_then_a_change_fails() -> Result<(), String> {
        let folder = temp_folder("cycle");
        let manifest = folder.to_string_lossy().into_owned();
        let image =
            Image::from_u8(2, 2, Layout::Mono, vec![0, 50, 100, 255]).map_err(|e| e.to_string())?;
        check(&manifest, "case", &image)?;
        assert!(folder.join("tests/golden/case.png").exists());
        check(&manifest, "case", &image)?;
        let changed =
            Image::from_u8(2, 2, Layout::Mono, vec![0, 50, 101, 255]).map_err(|e| e.to_string())?;
        let error = check(&manifest, "case", &changed).err().unwrap_or_default();
        assert!(error.contains("1 bytes differ"), "{error}");
        assert!(folder.join("tests/golden/case.actual.png").exists());
        let _ = std::fs::remove_dir_all(&folder);
        Ok(())
    }

    #[test]
    fn color_and_sixteen_bit_images_round_trip() -> Result<(), String> {
        let folder = temp_folder("formats");
        let manifest = folder.to_string_lossy().into_owned();
        let rgb =
            Image::from_u8(2, 1, Layout::Rgb, vec![1, 2, 3, 4, 5, 6]).map_err(|e| e.to_string())?;
        let deep = Image::from_u16(2, 1, Layout::Mono, 16, vec![1000, 60000])
            .map_err(|e| e.to_string())?;
        for (name, image) in [("rgb", &rgb), ("deep", &deep)] {
            check(&manifest, name, image)?;
            check(&manifest, name, image)?;
        }
        let float = Image::from_f32(1, 1, Layout::Mono, vec![0.5]).map_err(|e| e.to_string())?;
        assert!(check(&manifest, "float", &float).is_err());
        let _ = std::fs::remove_dir_all(&folder);
        Ok(())
    }
}

//! Images go to the GPU and come back unchanged. These tests use the software adapter, so
//! they run the same on every machine and never touch a real GPU.

use std::error::Error;

use tool_api::{Image, Layout, PixelFormat, SampleType};
use vision_gpu::{Gpu, Preference};

type TestResult = Result<(), Box<dyn Error>>;

fn gpu() -> Result<Gpu, Box<dyn Error>> {
    Ok(Gpu::new(Preference::Software)?)
}

/// Deterministic bytes covering every value.
fn bytes(count: usize) -> Vec<u8> {
    (0..count)
        .map(|index| (index.wrapping_mul(31) % 256) as u8)
        .collect()
}

#[test]
fn the_software_adapter_opens() -> TestResult {
    let gpu = gpu()?;
    assert!(gpu.is_software(), "{}", gpu.adapter_name());
    assert!(gpu.max_buffer_bytes() >= 128 * 1024 * 1024);
    Ok(())
}

#[test]
fn u8_images_come_back_unchanged() -> TestResult {
    let gpu = gpu()?;
    // Sizes that are not a multiple of four samples, for every layout.
    for (width, height, layout) in [
        (7, 5, Layout::Mono),
        (7, 5, Layout::Rgb),
        (6, 3, Layout::Rgba),
    ] {
        let channels = match layout {
            Layout::Mono => 1,
            Layout::Rgb => 3,
            _ => 4,
        };
        let image = Image::from_u8(
            width,
            height,
            layout,
            bytes((width * height) as usize * channels),
        )?;
        let back = gpu.download(&gpu.upload(&image)?)?;
        assert_eq!(back, image, "{layout:?}");
    }
    Ok(())
}

#[test]
fn a_four_megapixel_image_crosses_the_grid_limit() -> TestResult {
    // 12 million samples need more workgroups than one grid row holds.
    let gpu = gpu()?;
    let image = Image::from_u8(2048, 2048, Layout::Rgb, bytes(2048 * 2048 * 3))?;
    let on_gpu = gpu.upload(&image)?;
    assert_eq!(on_gpu.gpu_bytes(), 2048 * 2048 * 3 * 4);
    assert_eq!(gpu.download(&on_gpu)?, image);
    Ok(())
}

#[test]
fn u16_and_float_images_come_back_unchanged() -> TestResult {
    let gpu = gpu()?;
    let wide = Image::from_u16(5, 4, Layout::Mono, 12, (0..20).map(|v| v * 200).collect())?;
    assert_eq!(gpu.download(&gpu.upload(&wide)?)?, wide);
    let floats = Image::from_f32(
        3,
        3,
        Layout::Mono,
        (0..9).map(|v| v as f32 * 0.37 - 1.0).collect(),
    )?;
    assert_eq!(gpu.download(&gpu.upload(&floats)?)?, floats);
    Ok(())
}

#[test]
fn an_empty_image_is_zero_and_keeps_its_format() -> TestResult {
    let gpu = gpu()?;
    let blank = gpu.create_image(4, 3, PixelFormat::MONO8)?;
    let back = gpu.download(&blank)?;
    assert_eq!(back.format().sample(), SampleType::U8);
    assert_eq!(back.data_u8(), Some(&[0_u8; 12][..]));
    Ok(())
}

#[test]
fn a_device_value_reads_back_once_and_is_used_in_place() -> TestResult {
    use std::sync::Arc;

    use tool_api::Values;

    let gpu = gpu()?;
    let image = Image::from_u8(9, 4, Layout::Mono, bytes(36))?;
    let on_gpu = gpu.upload(&image)?;
    let values = Values::new().with("image", Gpu::value(on_gpu.clone()));
    // A tool that does not know the GPU still gets the picture.
    assert_eq!(values.image("image")?, &image);
    // A GPU tool gets the same buffer back, with no copy.
    let device = values
        .device_image("image")?
        .ok_or("expected a device image")?;
    assert_eq!(device.handle().device_bytes(), on_gpu.gpu_bytes());
    let used = gpu.input(&values, "image")?;
    assert!(Arc::ptr_eq(&used.buffer(), &on_gpu.buffer()));
    // A host image is uploaded.
    let host = Values::new().with("image", tool_api::Value::Image(image.clone()));
    assert!(host.device_image("image")?.is_none());
    assert_eq!(gpu.download(&gpu.input(&host, "image")?)?, image);
    Ok(())
}

#[test]
fn a_broken_kernel_is_an_error_not_a_panic() -> TestResult {
    let gpu = gpu()?;
    let image = Image::from_u8(4, 4, Layout::Mono, bytes(16))?;
    let on_gpu = gpu.upload(&image)?;
    gpu.run_for_test("broken", "this is not wgsl", &[&on_gpu]);
    assert!(gpu.download(&on_gpu).is_err());
    Ok(())
}

#[test]
fn a_crop_is_the_same_part_of_the_picture() -> TestResult {
    let gpu = gpu()?;
    let data = bytes(10 * 8 * 3);
    let image = Image::from_u8(10, 8, Layout::Rgb, data.clone())?;
    let part = gpu.crop(&gpu.upload(&image)?, 3, 2, 4, 5)?;
    let back = gpu.download(&part)?;
    let mut expected = Vec::new();
    for y in 2..7 {
        for x in 3..7 {
            expected.extend_from_slice(&data[(y * 10 + x) * 3..(y * 10 + x) * 3 + 3]);
        }
    }
    assert_eq!(back, Image::from_u8(4, 5, Layout::Rgb, expected)?);
    assert!(gpu.crop(&gpu.upload(&image)?, 8, 0, 4, 4).is_err());
    Ok(())
}

//! Helpers for tests that compare a tool on the GPU with the same tool on the CPU.

use tool_api::{Image, Layout, Samples, ToolError, Value, Values};

use crate::Gpu;

/// The largest difference between two images, sample by sample. The images must have the
/// same size.
///
/// # Errors
///
/// A float image, or images of different sizes.
pub fn largest_difference(a: &Image, b: &Image) -> Result<u32, ToolError> {
    if (a.width(), a.height(), a.channels()) != (b.width(), b.height(), b.channels()) {
        return Err(ToolError::Failed(format!(
            "the images differ in size: {}x{}x{} and {}x{}x{}",
            a.width(),
            a.height(),
            a.channels(),
            b.width(),
            b.height(),
            b.channels()
        )));
    }
    let (x, y) = (widen(a)?, widen(b)?);
    Ok(x.iter()
        .zip(&y)
        .map(|(p, q)| p.abs_diff(*q))
        .max()
        .unwrap_or(0))
}

fn widen(image: &Image) -> Result<Vec<u32>, ToolError> {
    match image.samples() {
        Samples::U8(data) => Ok(data.iter().map(|v| u32::from(*v)).collect()),
        Samples::U16(data) => Ok(data.iter().map(|v| u32::from(*v)).collect()),
        Samples::F32(_) => Err(ToolError::Failed(
            "float images are not compared".to_owned(),
        )),
    }
}

/// The same 8-bit mono picture as inputs named `name`, in every pixel format the tools take: 8-bit
/// mono, RGB and RGBA, a Bayer mosaic, 12-bit mono and RGB, float mono and RGB, and two of them
/// already on the GPU.
///
/// # Errors
///
/// An image that is not 8-bit mono, or an upload that fails.
pub fn pictures(gpu: &Gpu, name: &str, mono: &Image) -> Result<Vec<Values>, ToolError> {
    let data = mono
        .data_u8()
        .ok_or_else(|| ToolError::Failed("the picture must be 8-bit".to_owned()))?;
    let (width, height) = (mono.width(), mono.height());
    let colour = |v: u8| [v, v.saturating_add(20), v.saturating_sub(15)];
    let rgb: Vec<u8> = data.iter().flat_map(|v| colour(*v)).collect();
    let rgba: Vec<u8> = data
        .iter()
        .flat_map(|v| {
            let [r, g, b] = colour(*v);
            [r, g, b, 255]
        })
        .collect();
    let wide_mono: Vec<u16> = data.iter().map(|v| u16::from(*v) * 16).collect();
    let wide_rgb: Vec<u16> = data
        .iter()
        .flat_map(|v| colour(*v).map(|c| u16::from(c) * 16))
        .collect();
    let float_mono: Vec<f32> = data.iter().map(|v| f32::from(*v) / 255.0).collect();
    let float_rgb: Vec<f32> = data
        .iter()
        .flat_map(|v| colour(*v).map(|c| f32::from(c) / 255.0))
        .collect();
    let host = vec![
        mono.clone(),
        Image::from_u8(width, height, Layout::Rgb, rgb)?,
        Image::from_u8(width, height, Layout::Rgba, rgba)?,
        Image::from_u8(
            width,
            height,
            Layout::Bayer(tool_api::BayerPattern::Rggb),
            data.to_vec(),
        )?,
        Image::from_u16(width, height, Layout::Mono, 12, wide_mono)?,
        Image::from_u16(width, height, Layout::Rgb, 12, wide_rgb)?,
        Image::from_f32(width, height, Layout::Mono, float_mono)?,
        Image::from_f32(width, height, Layout::Rgb, float_rgb)?,
    ];
    let mut inputs: Vec<Values> = host
        .iter()
        .map(|image| Values::new().with(name, Value::Image(image.clone())))
        .collect();
    for image in [&host[0], &host[5]] {
        inputs.push(Values::new().with(name, Gpu::value(gpu.upload(image)?)));
    }
    Ok(inputs)
}

/// Fails when the GPU has reported an error since it was opened. The tools fall back to the
/// CPU when the GPU path fails, so a test that compares a tool's GPU result with its CPU result
/// calls this to know the result really came from the GPU.
///
/// # Errors
///
/// The messages of the errors the GPU reported.
pub fn assert_gpu_was_clean(gpu: &Gpu) -> Result<(), String> {
    let log = gpu.error_log();
    if log.is_empty() {
        Ok(())
    } else {
        Err(format!("the GPU reported errors: {}", log.join("; ")))
    }
}

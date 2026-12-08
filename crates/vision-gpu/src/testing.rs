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

/// The same 8-bit mono picture as inputs named `name`: as it is, as a color picture with
/// the same gray values in the first channel, and already on the GPU.
///
/// # Errors
///
/// An image that is not 8-bit, or an upload that fails.
pub fn pictures(gpu: &Gpu, name: &str, mono: &Image) -> Result<Vec<Values>, ToolError> {
    let data = mono
        .data_u8()
        .ok_or_else(|| ToolError::Failed("the picture must be 8-bit".to_owned()))?;
    let rgb: Vec<u8> = data
        .iter()
        .flat_map(|v| [*v, v.saturating_add(20), v.saturating_sub(15)])
        .collect();
    let color = Image::from_u8(mono.width(), mono.height(), Layout::Rgb, rgb)?;
    Ok(vec![
        Values::new().with(name, Value::Image(mono.clone())),
        Values::new().with(name, Value::Image(color)),
        Values::new().with(name, Gpu::value(gpu.upload(mono)?)),
    ])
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

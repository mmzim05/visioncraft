//! Every pixel tool runs on the GPU for every kind of picture: there is no CPU to fall back to.

use std::error::Error;

use tool_api::{Image, Layout, Params, PortType, Registry, Value, Values};
use vision_gpu::GpuOnly;

/// The tools whose pixels are processed on the GPU, by id.
const PIXEL_TOOLS: [&str; 13] = [
    "vision.arithmetic",
    "vision.blur",
    "vision.convert",
    "vision.convolve",
    "vision.crop",
    "vision.equalize",
    "vision.golden-compare",
    "vision.morphology",
    "vision.pixel-map",
    "vision.resize",
    "vision.rotate",
    "vision.sobel",
    "vision.threshold",
];

fn pictures() -> Result<Vec<(&'static str, Image)>, Box<dyn Error>> {
    let (width, height) = (96u32, 80u32);
    let count = (width * height) as usize;
    let ramp = |at: usize| (at % 251) as u8;
    Ok(vec![
        (
            "8-bit mono",
            Image::from_u8(width, height, Layout::Mono, (0..count).map(ramp).collect())?,
        ),
        (
            "8-bit rgb",
            Image::from_u8(
                width,
                height,
                Layout::Rgb,
                (0..count * 3).map(ramp).collect(),
            )?,
        ),
        (
            "16-bit mono",
            Image::from_u16(
                width,
                height,
                Layout::Mono,
                16,
                (0..count).map(|at| (at * 17 % 65_000) as u16).collect(),
            )?,
        ),
        (
            "float mono",
            Image::from_f32(
                width,
                height,
                Layout::Mono,
                (0..count).map(|at| (at % 100) as f32 / 100.0).collect(),
            )?,
        ),
    ])
}

#[test]
fn the_pixel_tools_run_on_the_gpu_for_every_kind_of_picture() -> Result<(), Box<dyn Error>> {
    let mut tools = Registry::new();
    visiontools::register_all(&mut tools)?;
    let env = GpuOnly::software()?;
    let mut failures = Vec::new();
    for id in PIXEL_TOOLS {
        let tool = tools.get(id, 1)?;
        let image_ports: Vec<String> = tool
            .descriptor()
            .inputs
            .iter()
            .filter(|port| port.port_type == PortType::Image)
            .map(|port| port.name.clone())
            .collect();
        for (kind, picture) in pictures()? {
            let mut inputs = Values::new();
            for port in &image_ports {
                inputs = inputs.with(port, Value::Image(picture.clone()));
            }
            if let Err(error) = tool_api::execute_in(tool.as_ref(), &inputs, &Params::new(), &env) {
                failures.push(format!("{id} on {kind}: {error}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

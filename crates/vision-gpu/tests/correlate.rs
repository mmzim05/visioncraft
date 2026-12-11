//! The GPU correlation search finds what the CPU search finds. Runs on the software adapter.

use std::error::Error;

use image::GrayImage;
use testkit::{PART_SIZE, part, paste_posed};
use tool_api::{Image, Layout};
use vision_gpu::{Gpu, Preference};
use vision_toolkit::{PoseSearch, match_zncc_pose};

type TestResult = Result<(), Box<dyn Error>>;

const WIDTH: usize = 160;
const HEIGHT: usize = 120;

fn template() -> Result<GrayImage, Box<dyn Error>> {
    GrayImage::from_raw(PART_SIZE.0 as u32, PART_SIZE.1 as u32, part())
        .ok_or_else(|| "bad template".into())
}

/// Noisy background with the part pasted at the given poses.
fn scene(poses: &[((f64, f64), f64, f64)]) -> Result<GrayImage, Box<dyn Error>> {
    let mut state = 11_u32;
    let mut pixels: Vec<u8> = (0..WIDTH * HEIGHT)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (90 + (state >> 28)) as u8
        })
        .collect();
    for (center, angle, scale) in poses {
        paste_posed(
            &mut pixels,
            WIDTH,
            &part(),
            PART_SIZE.0,
            *center,
            *angle,
            *scale,
        );
    }
    GrayImage::from_raw(WIDTH as u32, HEIGHT as u32, pixels).ok_or_else(|| "bad scene".into())
}

fn search(angles: (f64, f64), scales: (f64, f64)) -> PoseSearch {
    PoseSearch {
        min_score: 0.8,
        max_matches: 3,
        gap: 20.0,
        angle_range: angles,
        scale_range: scales,
    }
}

fn on_gpu(gpu: &Gpu, gray: &GrayImage) -> Result<vision_gpu::GpuImage, Box<dyn Error>> {
    let image = Image::from_u8(
        gray.width(),
        gray.height(),
        Layout::Mono,
        gray.as_raw().clone(),
    )?;
    Ok(gpu.upload(&image)?)
}

fn same(gpu_hit: &vision_toolkit::PoseMatch, cpu_hit: &vision_toolkit::PoseMatch) -> bool {
    (gpu_hit.x - cpu_hit.x).hypot(gpu_hit.y - cpu_hit.y) < 0.7
        && (gpu_hit.angle_deg - cpu_hit.angle_deg).abs() < 2.0
        && (gpu_hit.scale - cpu_hit.scale).abs() < 0.05
        && (gpu_hit.score - cpu_hit.score).abs() < 0.03
}

#[test]
fn a_shifted_part_matches_the_cpu() -> TestResult {
    let gpu = Gpu::new(Preference::Software)?;
    let gray = scene(&[((90.0, 60.0), 0.0, 1.0)])?;
    let wanted = search((0.0, 0.0), (1.0, 1.0));
    let cpu = match_zncc_pose(&gray, &template()?, &wanted);
    let found = vision_gpu::match_zncc_pose(&gpu, &on_gpu(&gpu, &gray)?, &template()?, &wanted)?;
    assert_eq!((found.len(), cpu.len()), (1, 1), "{found:?} {cpu:?}");
    assert!(same(&found[0], &cpu[0]), "{:?} {:?}", found[0], cpu[0]);
    Ok(())
}

#[test]
fn a_turned_and_resized_part_matches_the_cpu() -> TestResult {
    let gpu = Gpu::new(Preference::Software)?;
    let gray = scene(&[((80.0, 55.0), 25.0, 1.2)])?;
    let wanted = search((-45.0, 45.0), (0.9, 1.4));
    let cpu = match_zncc_pose(&gray, &template()?, &wanted);
    let found = vision_gpu::match_zncc_pose(&gpu, &on_gpu(&gpu, &gray)?, &template()?, &wanted)?;
    assert_eq!((found.len(), cpu.len()), (1, 1), "{found:?} {cpu:?}");
    assert!(same(&found[0], &cpu[0]), "{:?} {:?}", found[0], cpu[0]);
    assert!((found[0].angle_deg - 25.0).abs() < 3.0, "{:?}", found[0]);
    assert!((found[0].scale - 1.2).abs() < 0.07, "{:?}", found[0]);
    Ok(())
}

#[test]
fn several_parts_and_no_part() -> TestResult {
    let gpu = Gpu::new(Preference::Software)?;
    let gray = scene(&[((45.0, 40.0), 0.0, 1.0), ((115.0, 80.0), 20.0, 1.0)])?;
    let wanted = search((-30.0, 30.0), (1.0, 1.0));
    let found = vision_gpu::match_zncc_pose(&gpu, &on_gpu(&gpu, &gray)?, &template()?, &wanted)?;
    assert_eq!(found.len(), 2, "{found:?}");
    let blank = scene(&[])?;
    let none = vision_gpu::match_zncc_pose(&gpu, &on_gpu(&gpu, &blank)?, &template()?, &wanted)?;
    assert!(none.is_empty(), "{none:?}");
    Ok(())
}

#[test]
fn rgb_and_wide_images_are_matched_as_gray() -> TestResult {
    let gpu = Gpu::new(Preference::Software)?;
    let gray = scene(&[((90.0, 60.0), 0.0, 1.0)])?;
    let rgb: Vec<u8> = gray.as_raw().iter().flat_map(|v| [*v, *v, *v]).collect();
    let color = gpu.upload(&Image::from_u8(
        WIDTH as u32,
        HEIGHT as u32,
        Layout::Rgb,
        rgb,
    )?)?;
    let wanted = search((0.0, 0.0), (1.0, 1.0));
    let found = vision_gpu::match_zncc_pose(&gpu, &color, &template()?, &wanted)?;
    assert_eq!(found.len(), 1, "{found:?}");
    // The same picture at 16 bits per sample.
    let wide: Vec<u16> = gray.as_raw().iter().map(|v| u16::from(*v) * 16).collect();
    let image = Image::from_u16(WIDTH as u32, HEIGHT as u32, Layout::Mono, 12, wide)?;
    let found = vision_gpu::match_zncc_pose(&gpu, &gpu.upload(&image)?, &template()?, &wanted)?;
    assert_eq!(found.len(), 1, "{found:?}");
    Ok(())
}

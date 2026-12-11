//! The GPU shape search finds what the CPU search finds. Runs on the software adapter.

use std::error::Error;

use image::GrayImage;
use testkit::{PART_SIZE, part, paste_posed};
use tool_api::{Image, Layout};
use vision_gpu::{Gpu, Preference};
use vision_toolkit::{Sense, ShapeMatch, ShapeSearch, match_shape};

type TestResult = Result<(), Box<dyn Error>>;

const WIDTH: usize = 160;
const HEIGHT: usize = 120;

fn template() -> Result<GrayImage, Box<dyn Error>> {
    GrayImage::from_raw(PART_SIZE.0 as u32, PART_SIZE.1 as u32, part())
        .ok_or_else(|| "bad template".into())
}

fn scene(poses: &[((f64, f64), f64, f64)], invert: bool) -> Result<GrayImage, Box<dyn Error>> {
    let mut pixels = vec![100_u8; WIDTH * HEIGHT];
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
    if invert {
        for pixel in &mut pixels {
            *pixel = 255 - *pixel;
        }
    }
    GrayImage::from_raw(WIDTH as u32, HEIGHT as u32, pixels).ok_or_else(|| "bad scene".into())
}

fn search(angles: (f64, f64), scales: (f64, f64), sense: Sense) -> ShapeSearch {
    ShapeSearch {
        min_score: 0.7,
        max_matches: 3,
        gap: 20.0,
        contrast: 12.0,
        scene_contrast: 0.0,
        angle_range: angles,
        scale_range: scales,
        sense,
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

fn same(gpu_hit: &ShapeMatch, cpu_hit: &ShapeMatch) -> bool {
    (gpu_hit.x - cpu_hit.x).hypot(gpu_hit.y - cpu_hit.y) < 1.0
        && (gpu_hit.angle_deg - cpu_hit.angle_deg).abs() < 3.0
        && (gpu_hit.scale - cpu_hit.scale).abs() < 0.06
        && (gpu_hit.score - cpu_hit.score).abs() < 0.06
}

#[test]
fn a_turned_and_resized_part_matches_the_cpu() -> TestResult {
    let gpu = Gpu::new(Preference::Software)?;
    let gray = scene(&[((80.0, 55.0), 25.0, 1.2)], false)?;
    let wanted = search((-45.0, 45.0), (0.9, 1.4), Sense::Same);
    let cpu = match_shape(&gray, &template()?, &wanted)?;
    let found = vision_gpu::match_shape(&gpu, &on_gpu(&gpu, &gray)?, &template()?, &wanted)?;
    assert_eq!((found.len(), cpu.len()), (1, 1), "{found:?} {cpu:?}");
    assert!(same(&found[0], &cpu[0]), "{:?} {:?}", found[0], cpu[0]);
    assert!((found[0].angle_deg - 25.0).abs() < 3.0, "{:?}", found[0]);
    assert!((found[0].scale - 1.2).abs() < 0.08, "{:?}", found[0]);
    Ok(())
}

#[test]
fn polarity_several_parts_and_no_part() -> TestResult {
    let gpu = Gpu::new(Preference::Software)?;
    let wanted = search((-30.0, 30.0), (1.0, 1.0), Sense::Same);
    let gray = scene(
        &[((45.0, 40.0), 0.0, 1.0), ((115.0, 80.0), 20.0, 1.0)],
        false,
    )?;
    let found = vision_gpu::match_shape(&gpu, &on_gpu(&gpu, &gray)?, &template()?, &wanted)?;
    assert_eq!(found.len(), 2, "{found:?}");
    // Dark on light: only the either-way search finds it.
    let inverted = on_gpu(&gpu, &scene(&[((90.0, 60.0), 0.0, 1.0)], true)?)?;
    assert!(vision_gpu::match_shape(&gpu, &inverted, &template()?, &wanted)?.is_empty());
    let either = search((-30.0, 30.0), (1.0, 1.0), Sense::Either);
    assert_eq!(
        vision_gpu::match_shape(&gpu, &inverted, &template()?, &either)?.len(),
        1
    );
    let blank = on_gpu(&gpu, &scene(&[], false)?)?;
    assert!(vision_gpu::match_shape(&gpu, &blank, &template()?, &wanted)?.is_empty());
    Ok(())
}

#[test]
fn a_flat_template_is_an_error() -> TestResult {
    let gpu = Gpu::new(Preference::Software)?;
    let flat = GrayImage::from_pixel(30, 30, image::Luma([90]));
    let gray = on_gpu(&gpu, &scene(&[], false)?)?;
    assert!(
        vision_gpu::match_shape(
            &gpu,
            &gray,
            &flat,
            &search((0.0, 0.0), (1.0, 1.0), Sense::Same)
        )
        .is_err()
    );
    Ok(())
}

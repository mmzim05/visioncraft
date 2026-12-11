//! Both pattern matches on real photographs (CC0, see `testdata/README.md`), on the CPU and the
//! GPU.
//!
//! A piece of a photograph is the template. The whole photograph is then turned and resized by
//! a known amount and pasted onto a plain canvas, so the true place, angle and scale of the
//! template are known exactly, while the texture, noise and JPEG blocks are real.

use std::error::Error;

use image::GrayImage;
use testkit::{paste_posed, real_gray};
use tool_api::{Image, Layout};
use vision_gpu::{Gpu, Preference};
use vision_toolkit::{PoseSearch, Sense, ShapeSearch, match_shape, match_zncc_pose};

type TestResult = Result<(), Box<dyn Error>>;

/// A photograph, the part of it used as the template (left, top, width, height), and a name.
struct Case {
    name: &'static str,
    file: &'static str,
    part: (u32, u32, u32, u32),
}

const WIDTH: u32 = 640;

const CASES: [Case; 3] = [
    Case {
        name: "a small coin",
        file: "coins.jpg",
        part: (322, 6, 76, 80),
    },
    Case {
        name: "a piece of circuit board",
        file: "pcb.jpg",
        part: (330, 230, 76, 72),
    },
    Case {
        name: "a washer",
        file: "washers.jpg",
        part: (250, 278, 64, 64),
    },
];

/// The photograph turned and resized about its center, on a canvas of mid gray; and where the
/// center of the template ends up in it.
struct Scene {
    canvas: GrayImage,
    template: GrayImage,
    center: (f64, f64),
}

fn scene(case: &Case, angle: f64, scale: f64) -> Result<Scene, Box<dyn Error>> {
    let (width, height, pixels) = real_gray(case.file, WIDTH);
    let (left, top, part_w, part_h) = case.part;
    let mut template = Vec::new();
    for y in top..top + part_h {
        for x in left..left + part_w {
            template.push(pixels[(y * width + x) as usize]);
        }
    }
    let template = GrayImage::from_raw(part_w, part_h, template).ok_or("bad template")?;
    let (canvas_w, canvas_h) = (1100_usize, 1000_usize);
    let mut canvas = vec![120_u8; canvas_w * canvas_h];
    let middle = (canvas_w as f64 / 2.0, canvas_h as f64 / 2.0);
    paste_posed(
        &mut canvas,
        canvas_w,
        &pixels,
        width as usize,
        middle,
        angle,
        scale,
    );
    // Where the template's center went: turn and scale its offset from the photograph's center.
    let offset = (
        f64::from(left) + f64::from(part_w) / 2.0 - f64::from(width) / 2.0,
        f64::from(top) + f64::from(part_h) / 2.0 - f64::from(height) / 2.0,
    );
    let (sin, cos) = angle.to_radians().sin_cos();
    let center = (
        middle.0 + scale * (offset.0 * cos - offset.1 * sin),
        middle.1 + scale * (offset.0 * sin + offset.1 * cos),
    );
    Ok(Scene {
        canvas: GrayImage::from_raw(canvas_w as u32, canvas_h as u32, canvas)
            .ok_or("bad canvas")?,
        template,
        center,
    })
}

const POSES: [(f64, f64); 3] = [(0.0, 1.0), (25.0, 0.9), (-40.0, 1.15)];

fn close(found: (f64, f64, f64, f64), truth: (f64, f64, f64, f64), what: &str) {
    let distance = (found.0 - truth.0).hypot(found.1 - truth.1);
    assert!(
        distance < 3.0,
        "{what}: position off by {distance:.2} ({found:?} vs {truth:?})"
    );
    assert!(
        (found.2 - truth.2).abs() < 4.0,
        "{what}: angle {found:?} vs {truth:?}"
    );
    assert!(
        (found.3 - truth.3).abs() < 0.08,
        "{what}: scale {found:?} vs {truth:?}"
    );
}

fn correlation_search() -> PoseSearch {
    PoseSearch {
        min_score: 0.6,
        max_matches: 1,
        gap: 30.0,
        angle_range: (-60.0, 60.0),
        scale_range: (0.8, 1.25),
    }
}

fn edge_search() -> ShapeSearch {
    ShapeSearch {
        min_score: 0.4,
        max_matches: 1,
        gap: 30.0,
        contrast: 8.0,
        scene_contrast: 0.0,
        angle_range: (-60.0, 60.0),
        scale_range: (0.8, 1.25),
        sense: Sense::Same,
    }
}

#[test]
fn correlation_finds_a_real_part_on_the_cpu() -> TestResult {
    for case in &CASES {
        for (angle, scale) in POSES {
            let scene = scene(case, angle, scale)?;
            let found = match_zncc_pose(&scene.canvas, &scene.template, &correlation_search());
            let hit = found.first().ok_or_else(|| {
                format!(
                    "{} at {angle} degrees, scale {scale}: nothing found",
                    case.name
                )
            })?;
            close(
                (hit.x, hit.y, hit.angle_deg, hit.scale),
                (scene.center.0, scene.center.1, angle, scale),
                case.name,
            );
        }
    }
    Ok(())
}

#[test]
fn correlation_finds_a_real_part_on_the_gpu() -> TestResult {
    let gpu = Gpu::new(Preference::Software)?;
    for case in &CASES {
        for (angle, scale) in POSES {
            let scene = scene(case, angle, scale)?;
            let image = Image::from_u8(
                scene.canvas.width(),
                scene.canvas.height(),
                Layout::Mono,
                scene.canvas.as_raw().clone(),
            )?;
            let found = vision_gpu::match_zncc_pose(
                &gpu,
                &gpu.upload(&image)?,
                &scene.template,
                &correlation_search(),
            )?;
            let hit = found.first().ok_or_else(|| {
                format!(
                    "{} at {angle} degrees, scale {scale}: nothing found",
                    case.name
                )
            })?;
            close(
                (hit.x, hit.y, hit.angle_deg, hit.scale),
                (scene.center.0, scene.center.1, angle, scale),
                case.name,
            );
        }
    }
    Ok(())
}

#[test]
fn edge_matching_finds_a_real_part_on_the_cpu_and_the_gpu() -> TestResult {
    let gpu = Gpu::new(Preference::Software)?;
    for case in &CASES {
        for (angle, scale) in POSES {
            let scene = scene(case, angle, scale)?;
            let truth = (scene.center.0, scene.center.1, angle, scale);
            let cpu = match_shape(&scene.canvas, &scene.template, &edge_search())?;
            let hit = cpu.first().ok_or_else(|| {
                format!(
                    "{} at {angle} degrees, scale {scale}: nothing found on the CPU",
                    case.name
                )
            })?;
            close((hit.x, hit.y, hit.angle_deg, hit.scale), truth, case.name);
            let image = Image::from_u8(
                scene.canvas.width(),
                scene.canvas.height(),
                Layout::Mono,
                scene.canvas.as_raw().clone(),
            )?;
            let found = vision_gpu::match_shape(
                &gpu,
                &gpu.upload(&image)?,
                &scene.template,
                &edge_search(),
            )?;
            let hit = found.first().ok_or_else(|| {
                format!(
                    "{} at {angle} degrees, scale {scale}: nothing found on the GPU",
                    case.name
                )
            })?;
            close((hit.x, hit.y, hit.angle_deg, hit.scale), truth, case.name);
        }
    }
    Ok(())
}

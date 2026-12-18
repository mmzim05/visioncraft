//! Polar unwrap: turns a ring around a center into a straight strip, so a round feature can be
//! read with the line tools.

use std::sync::Arc;

use tool_api::{
    Descriptor, FnTool, ParamSpec, Params, Point, PortSpec, PortType, Tool, ToolError, ToolOutput,
    Values,
};
use vision_gpu::Gpu;
#[cfg(test)]
use vision_toolkit::{to_gray8, to_rgb8};

/// The tool id.
pub const ID: &str = "vision.polar-unwrap";

/// The largest side of the strip, as for any image.
const MAX_SIDE: i64 = 16_384;

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 2,
        name: "Polar unwrap".to_owned(),
        category: "Image preparation".to_owned(),
        keywords: ["ring", "circle", "unroll", "polar", "annulus", "round"]
            .map(str::to_owned)
            .to_vec(),
        inputs: vec![
            PortSpec::required("image", PortType::Image),
            PortSpec::optional("center", PortType::Point),
        ],
        outputs: vec![PortSpec::required("image", PortType::Image)],
        params: vec![
            ParamSpec::point(
                "center",
                "Center (when no center is connected)",
                Point::new(0.0, 0.0),
            ),
            ParamSpec::number(
                "inner_radius",
                "Inner radius (pixels)",
                0.0,
                100_000.0,
                20.0,
            ),
            ParamSpec::number(
                "outer_radius",
                "Outer radius (pixels)",
                0.0,
                100_000.0,
                100.0,
            ),
            ParamSpec::number("start_angle", "Start angle (degrees)", -360.0, 360.0, 0.0),
            ParamSpec::integer(
                "width",
                "Strip width (0 = one pixel per pixel of the outer circle)",
                0,
                MAX_SIDE,
                0,
            ),
            ParamSpec::integer(
                "height",
                "Strip height (0 = one row per pixel of the ring)",
                0,
                MAX_SIDE,
                0,
            ),
        ],
        sheet: Vec::new(),
        changelog: "Version 2: the center can be typed (or set on the picture) when no center is \
                    connected; a wire wins. Version 1: the ring between the inner and the outer radius around the \
                    center becomes a strip. Columns go once around, clockwise on screen, from \
                    the start angle (0 is to the right of the center, 90 below it); rows go \
                    from the outer radius at the top to the inner radius at the bottom. Pixels \
                    are interpolated bilinearly; a ring that leaves the image repeats the \
                    border pixels. The result is 8-bit, RGB for color images and mono for the \
                    rest."
            .to_owned(),
    }
}

/// The center: the connected one, or else the one set in the parameters.
fn center(inputs: &Values, params: &Params) -> Result<Point, ToolError> {
    if inputs.get("center").is_some() {
        inputs.point("center")
    } else {
        params.point("center")
    }
}

/// What the parameters ask for: radii, start angle in degrees, and the strip size.
struct Ring {
    radii: (f32, f32),
    start: f32,
    size: (u32, u32),
}

fn ring(params: &Params) -> Result<Ring, ToolError> {
    let (inner, outer) = (
        params.number("inner_radius")?,
        params.number("outer_radius")?,
    );
    if !(0.0 <= inner && inner < outer) {
        return Err(ToolError::Failed(
            "the inner radius must be at least 0 and below the outer radius".to_owned(),
        ));
    }
    let side = |name: &str, automatic: f64| -> Result<u32, ToolError> {
        let asked = params.integer(name)?;
        let value = if asked == 0 {
            automatic.round() as i64
        } else {
            asked
        };
        u32::try_from(value.clamp(1, MAX_SIDE))
            .map_err(|_| ToolError::Failed("the strip size is out of range".to_owned()))
    };
    Ok(Ring {
        radii: (inner as f32, outer as f32),
        start: params.number("start_angle")? as f32,
        size: (
            side("width", std::f64::consts::TAU * outer)?,
            side("height", outer - inner)?,
        ),
    })
}

vision_gpu::gpu_run!(run_on_gpu, run_on_cpu);

fn run_on_gpu(gpu: &Gpu, inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let ring = ring(params)?;
    let center = center(inputs, params)?;
    let strip = gpu.polar_unwrap(
        &gpu.input(inputs, "image")?,
        (center.x as f32, center.y as f32),
        ring.radii,
        ring.start,
        ring.size,
    )?;
    Ok(ToolOutput {
        values: Values::new().with("image", Gpu::value(strip)),
        overlay: Vec::new(),
    })
}

/// The reference the GPU result is compared with: the same sampling in plain code.
#[cfg(test)]
fn run_on_cpu(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    use tool_api::{Image, Layout, Value};

    let ring = ring(params)?;
    let center = center(inputs, params)?;
    let image = inputs.image("image")?;
    let color = matches!(image.format().layout(), Layout::Rgb | Layout::Rgba);
    let (data, channels) = if color {
        (to_rgb8(image)?.into_raw(), 3_usize)
    } else {
        (to_gray8(image)?.into_raw(), 1)
    };
    let (src_width, src_height) = (image.width() as i64, image.height() as i64);
    let texel = |x: i64, y: i64, c: usize| -> f32 {
        let (x, y) = (x.clamp(0, src_width - 1), y.clamp(0, src_height - 1));
        f32::from(data[(y as usize * src_width as usize + x as usize) * channels + c])
    };
    let (width, height) = ring.size;
    let mut strip = Vec::with_capacity(width as usize * height as usize * channels);
    for y in 0..height {
        let radius =
            ring.radii.1 - (ring.radii.1 - ring.radii.0) * (y as f32 + 0.5) / height as f32;
        for x in 0..width {
            let angle =
                ring.start.to_radians() + std::f32::consts::TAU * (x as f32 + 0.5) / width as f32;
            let gx = center.x as f32 + radius * angle.cos() - 0.5;
            let gy = center.y as f32 + radius * angle.sin() - 0.5;
            let (x0, y0) = (gx.floor(), gy.floor());
            let (fx, fy) = (gx - x0, gy - y0);
            for c in 0..channels {
                let (x0, y0) = (x0 as i64, y0 as i64);
                let top = texel(x0, y0, c) * (1.0 - fx) + texel(x0 + 1, y0, c) * fx;
                let bottom = texel(x0, y0 + 1, c) * (1.0 - fx) + texel(x0 + 1, y0 + 1, c) * fx;
                strip.push(
                    (top * (1.0 - fy) + bottom * fy + 0.5)
                        .floor()
                        .clamp(0.0, 255.0) as u8,
                );
            }
        }
    }
    let layout = if color { Layout::Rgb } else { Layout::Mono };
    Ok(ToolOutput {
        values: Values::new().with(
            "image",
            Value::Image(Image::from_u8(width, height, layout, strip)?),
        ),
        overlay: Vec::new(),
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::with_accelerator(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::{Image, Layout, ParamValue, Point, Value, execute};

    use super::*;

    /// A 40 x 40 picture of four quadrants around (20, 20): 50 right-below, 100 left-below,
    /// 150 left-above, 200 right-above, and a dark disc of radius 5 in the middle.
    fn quadrants() -> Result<Image, ToolError> {
        let mut pixels = Vec::new();
        for y in 0..40_i32 {
            for x in 0..40_i32 {
                let (dx, dy) = (x - 20, y - 20);
                pixels.push(if dx * dx + dy * dy < 25 {
                    0
                } else {
                    match (dx >= 0, dy >= 0) {
                        (true, true) => 50,
                        (false, true) => 100,
                        (false, false) => 150,
                        (true, false) => 200,
                    }
                });
            }
        }
        Image::from_u8(40, 40, Layout::Mono, pixels)
    }

    fn unwrap(image: Image, params: &Params) -> Result<(u32, u32, Vec<u8>), ToolError> {
        let inputs = Values::new()
            .with("image", Value::Image(image))
            .with("center", Value::Point(Point::new(20.0, 20.0)));
        let output = execute(tool().as_ref(), &inputs, params)?;
        let strip = output.values.image("image")?;
        Ok((
            strip.width(),
            strip.height(),
            strip.data_u8().map(<[u8]>::to_vec).unwrap_or_default(),
        ))
    }

    fn ring_params(start: f64) -> Params {
        Params::new()
            .with("inner_radius", ParamValue::Number(8.0))
            .with("outer_radius", ParamValue::Number(16.0))
            .with("start_angle", ParamValue::Number(start))
            .with("width", ParamValue::Integer(8))
            .with("height", ParamValue::Integer(2))
    }

    #[test]
    fn a_center_typed_in_the_parameters_is_used_when_none_is_connected() -> Result<(), ToolError> {
        let wired = unwrap(quadrants()?, &ring_params(0.0))?;
        let inputs = Values::new().with("image", Value::Image(quadrants()?));
        let params = ring_params(0.0).with("center", ParamValue::Point(Point::new(20.0, 20.0)));
        let output = execute(tool().as_ref(), &inputs, &params)?;
        let strip = output.values.image("image")?;
        assert_eq!(
            (
                strip.width(),
                strip.height(),
                strip.data_u8().map(<[u8]>::to_vec)
            ),
            (wired.0, wired.1, Some(wired.2))
        );
        Ok(())
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn the_quadrants_come_in_clockwise_order_from_the_right() -> Result<(), ToolError> {
        let (width, height, pixels) = unwrap(quadrants()?, &ring_params(0.0))?;
        assert_eq!((width, height), (8, 2));
        // Clockwise on screen from 3 o'clock: below-right, below-left, above-left, above-right.
        // Columns 1 and 5 etc. sit in the middle of a quadrant, away from the seams.
        let row: Vec<u8> = pixels[..8].to_vec();
        assert_eq!([row[1], row[3], row[5], row[7]], [50, 100, 150, 200]);
        assert_eq!(
            pixels[..8],
            pixels[8..],
            "both rows cross the same quadrants"
        );
        Ok(())
    }

    #[test]
    fn the_start_angle_moves_the_strip_around() -> Result<(), ToolError> {
        let (_, _, pixels) = unwrap(quadrants()?, &ring_params(90.0))?;
        // Starting below the center, the first quadrant is below-left.
        assert_eq!(
            [pixels[1], pixels[3], pixels[5], pixels[7]],
            [100, 150, 200, 50]
        );
        Ok(())
    }

    #[test]
    fn the_outer_radius_is_on_top() -> Result<(), ToolError> {
        // Radius 0 to 10 in two rows: row 0 reads radius 7.5 (a quadrant), row 1 reads
        // radius 2.5, inside the dark disc of radius 5.
        let params = Params::new()
            .with("inner_radius", ParamValue::Number(0.0))
            .with("outer_radius", ParamValue::Number(10.0))
            .with("width", ParamValue::Integer(8))
            .with("height", ParamValue::Integer(2));
        let (_, _, pixels) = unwrap(quadrants()?, &params)?;
        assert_eq!(pixels[1], 50);
        assert_eq!(pixels[8 + 1], 0, "row 1 is the dark disc");
        Ok(())
    }

    #[test]
    fn automatic_sizes_follow_the_radii() -> Result<(), ToolError> {
        let params = Params::new()
            .with("inner_radius", ParamValue::Number(8.0))
            .with("outer_radius", ParamValue::Number(16.0));
        let (width, height, pixels) = unwrap(quadrants()?, &params)?;
        // 2 pi * 16 = 100.5, rounded; 16 - 8 = 8 rows.
        assert_eq!((width, height), (101, 8));
        assert_eq!(pixels.len(), 101 * 8);
        Ok(())
    }

    #[test]
    fn a_backwards_ring_is_refused() -> Result<(), ToolError> {
        let params = Params::new()
            .with("inner_radius", ParamValue::Number(30.0))
            .with("outer_radius", ParamValue::Number(10.0));
        assert!(unwrap(quadrants()?, &params).is_err());
        Ok(())
    }

    #[test]
    fn the_gpu_gives_the_cpu_result() -> Result<(), Box<dyn std::error::Error>> {
        let env = vision_gpu::GpuOnly::software()?;
        let mono = testkit::scene();
        let rgb: Vec<u8> = mono
            .data_u8()
            .ok_or("scene is 8-bit")?
            .iter()
            .flat_map(|v| [*v, v.saturating_add(20), v.saturating_sub(15)])
            .collect();
        let color = Image::from_u8(mono.width(), mono.height(), Layout::Rgb, rgb)?;
        for picture in [mono, color] {
            // A center and a ring that leave the picture on one side, to test the border.
            for (center, start) in [((80.0, 60.0), 0.0), ((20.0, 30.0), 123.0)] {
                let inputs = Values::new()
                    .with("image", Value::Image(picture.clone()))
                    .with("center", Value::Point(Point::new(center.0, center.1)));
                let params = Params::new()
                    .with("inner_radius", ParamValue::Number(10.0))
                    .with("outer_radius", ParamValue::Number(45.0))
                    .with("start_angle", ParamValue::Number(start));
                let cpu = execute(tool().as_ref(), &inputs, &params)?;
                let gpu = tool_api::execute_in(tool().as_ref(), &inputs, &params, &env)?;
                // The GPU's sine and cosine may round a value across a half: one gray level.
                assert!(
                    vision_gpu::testing::largest_difference(
                        cpu.values.image("image")?,
                        gpu.values.image("image")?
                    )? <= 1,
                    "{center:?} {start}"
                );
            }
        }
        vision_gpu::testing::assert_gpu_was_clean(env.gpu())?;
        Ok(())
    }
}
